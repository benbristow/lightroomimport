use crate::formats::{classify_extension, format_badge, FolderTemplate, MediaKind, TypeFilter};
use crate::metadata::read_photo_meta;
use chrono::{DateTime, Local};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct VolumeEntry {
    pub name: String,
    pub path: PathBuf,
    pub has_dcim: bool,
}

#[derive(Debug, Clone)]
pub struct PhotoItem {
    pub id: usize,
    pub path: PathBuf,
    pub file_name: String,
    pub ext_badge: String,
    pub brand: &'static str,
    pub kind: MediaKind,
    pub size_bytes: u64,
    pub capture_date: DateTime<Local>,
    pub camera_model: Option<String>,
    pub orientation: u32,
    pub selected: bool,
    pub is_duplicate: bool,
}

fn is_system_volume_name(name: &str) -> bool {
    matches!(
        name,
        "Recovery"
            | "Preboot"
            | "VM"
            | "Update"
            | "xART"
            | "iSCPreboot"
            | "Hardware"
            | "Macintosh HD"
            | "Macintosh HD - Data"
    ) || name.starts_with('.')
}

/// Discovers mounted volumes under `/Volumes` on macOS, prioritizing volumes with a `DCIM` directory.
pub fn detect_volumes() -> Vec<VolumeEntry> {
    let mut volumes = Vec::new();
    let volumes_dir = Path::new("/Volumes");
    if let Ok(entries) = fs::read_dir(volumes_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            // Skip macOS boot volume symlinks that point to "/"
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.file_type().is_symlink() {
                    if let Ok(target) = fs::read_link(&path) {
                        if target == Path::new("/") {
                            continue;
                        }
                    }
                }
            }
            let has_dcim = path.join("DCIM").is_dir() || path.join("dcim").is_dir();
            if !has_dcim && is_system_volume_name(&name) {
                continue;
            }
            volumes.push(VolumeEntry {
                name,
                path,
                has_dcim,
            });
        }
    }
    volumes.sort_by(|a, b| b.has_dcim.cmp(&a.has_dcim).then_with(|| a.name.cmp(&b.name)));
    volumes
}

/// Recursively scans `root` for supported RAW and image files.
/// Ignores hidden macOS metadata files (`._*`, `.Spotlight-V100`, `.Trashes`, etc.).
pub fn scan_directory(root: &Path) -> Vec<PhotoItem> {
    let mut items = Vec::new();
    let mut next_id = 0usize;

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            if e.depth() == 0 {
                return true;
            }
            !name.starts_with('.')
                && name != "System Volume Information"
                && name != "$RECYCLE.BIN"
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) if !n.starts_with("._") => n.to_string(),
            _ => continue,
        };
        let Some(info) = classify_extension(path) else {
            continue;
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let meta = read_photo_meta(path);

        items.push(PhotoItem {
            id: next_id,
            path: path.to_path_buf(),
            file_name,
            ext_badge: format_badge(path),
            brand: info.brand,
            kind: info.kind,
            size_bytes,
            capture_date: meta.capture_date,
            camera_model: meta.camera_model,
            orientation: meta.orientation,
            selected: true,
            is_duplicate: false,
        });
        next_id += 1;
    }

    items.sort_by(|a, b| {
        a.capture_date
            .cmp(&b.capture_date)
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    items
}

pub fn default_pictures_dir() -> PathBuf {
    dirs::picture_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Photos Library Imports")
}

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub dest_dir: PathBuf,
    pub template: FolderTemplate,
    pub type_filter: TypeFilter,
    pub skip_duplicates: bool,
    pub copy_xmp_sidecars: bool,
    pub auto_eject: bool,
    pub thumb_size: f32,
    pub jpg_quality: u8,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dest_dir: default_pictures_dir(),
            template: FolderTemplate::YearDate,
            type_filter: TypeFilter::All,
            skip_duplicates: true,
            copy_xmp_sidecars: true,
            auto_eject: false,
            thumb_size: 168.0,
            jpg_quality: 92,
        }
    }
}

fn config_dir_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("me.bristow.lightroomimport"))
}

fn settings_file_path() -> Option<PathBuf> {
    config_dir_path().map(|d| d.join("settings.txt"))
}

fn legacy_dest_file_path() -> Option<PathBuf> {
    config_dir_path().map(|d| d.join("destination.txt"))
}

pub fn load_settings() -> AppSettings {
    let mut settings = AppSettings::default();

    // Legacy fallback if only destination.txt exists
    if let Some(legacy) = legacy_dest_file_path() {
        if let Ok(contents) = fs::read_to_string(legacy) {
            let trimmed = contents.trim();
            if !trimmed.is_empty() {
                settings.dest_dir = PathBuf::from(trimmed);
            }
        }
    }

    let Some(path) = settings_file_path() else {
        return settings;
    };
    let Ok(contents) = fs::read_to_string(path) else {
        return settings;
    };

    for line in contents.lines() {
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "dest_dir" if !val.is_empty() => settings.dest_dir = PathBuf::from(val),
            "template" => {
                settings.template = match val {
                    "YearDate" => FolderTemplate::YearDate,
                    "YearMonthDate" => FolderTemplate::YearMonthDate,
                    "YearYearMonthDate" => FolderTemplate::YearYearMonthDate,
                    "YearDateWithEvent" => FolderTemplate::YearDateWithEvent,
                    "YearMonth" => FolderTemplate::YearMonth,
                    _ => settings.template,
                };
            }
            "type_filter" => {
                settings.type_filter = match val {
                    "All" => TypeFilter::All,
                    "RawAndJpg" => TypeFilter::RawAndJpg,
                    "RawOnly" => TypeFilter::RawOnly,
                    "JpgOnly" => TypeFilter::JpgOnly,
                    "VideoOnly" => TypeFilter::VideoOnly,
                    _ => settings.type_filter,
                };
            }
            "skip_duplicates" => settings.skip_duplicates = val == "true",
            "copy_xmp_sidecars" => settings.copy_xmp_sidecars = val == "true",
            "auto_eject" => settings.auto_eject = val == "true",
            "thumb_size" => {
                if let Ok(sz) = val.parse::<f32>() {
                    settings.thumb_size = sz.clamp(115.0, 260.0);
                }
            }
            "jpg_quality" => {
                if let Ok(q) = val.parse::<u8>() {
                    settings.jpg_quality = q.clamp(50, 100);
                }
            }
            _ => {}
        }
    }

    settings
}

pub fn save_settings(settings: &AppSettings) {
    let Some(path) = settings_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let template = match settings.template {
        FolderTemplate::YearDate => "YearDate",
        FolderTemplate::YearMonthDate => "YearMonthDate",
        FolderTemplate::YearYearMonthDate => "YearYearMonthDate",
        FolderTemplate::YearDateWithEvent => "YearDateWithEvent",
        FolderTemplate::YearMonth => "YearMonth",
    };
    let type_filter = match settings.type_filter {
        TypeFilter::All => "All",
        TypeFilter::RawAndJpg => "RawAndJpg",
        TypeFilter::RawOnly => "RawOnly",
        TypeFilter::JpgOnly => "JpgOnly",
        TypeFilter::VideoOnly => "VideoOnly",
    };
    let body = format!(
        "dest_dir={}\ntemplate={}\ntype_filter={}\nskip_duplicates={}\ncopy_xmp_sidecars={}\nauto_eject={}\nthumb_size={:.0}\njpg_quality={}\n",
        settings.dest_dir.to_string_lossy(),
        template,
        type_filter,
        settings.skip_duplicates,
        settings.copy_xmp_sidecars,
        settings.auto_eject,
        settings.thumb_size,
        settings.jpg_quality,
    );
    let _ = fs::write(path, body.as_bytes());
}

/// If `path` resides on a mounted volume under `/Volumes/<name>`, returns `/Volumes/<name>`.
pub fn find_volume_for_path(path: &Path) -> Option<PathBuf> {
    let mut comps = path.components();
    let first = comps.next()?.as_os_str();
    let second = comps.next()?.as_os_str();
    let third = comps.next()?.as_os_str();
    if first == "/" && second == "Volumes" && !third.is_empty() {
        Some(PathBuf::from("/Volumes").join(third))
    } else {
        None
    }
}

/// Safely ejects a mounted macOS volume via `diskutil eject`.
pub fn eject_volume(volume: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Eject is only supported on macOS".to_string());
    }
    let output = std::process::Command::new("/usr/sbin/diskutil")
        .arg("eject")
        .arg(volume)
        .output()
        .map_err(|e| format!("Failed to run diskutil: {}", e))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        Err(if detail.is_empty() {
            "diskutil eject failed".to_string()
        } else {
            detail
        })
    }
}
