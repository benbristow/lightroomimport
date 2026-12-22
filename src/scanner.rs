use crate::formats::{classify_extension, format_badge, MediaKind};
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

fn config_file_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("me.bristow.lightroomimport").join("destination.txt"))
}

pub fn load_saved_dest_dir() -> Option<PathBuf> {
    let path = config_file_path()?;
    let contents = fs::read_to_string(path).ok()?;
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

pub fn save_dest_dir(dest: &Path) {
    let Some(path) = config_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, dest.to_string_lossy().as_bytes());
}
