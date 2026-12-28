use chrono::{DateTime, Local, NaiveDateTime};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Raw,
    Jpg,
    OtherImage,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeFilter {
    All,
    RawAndJpg,
    RawOnly,
    JpgOnly,
    VideoOnly,
}

impl TypeFilter {
    pub fn label(self) -> &'static str {
        match self {
            TypeFilter::All => "All Media",
            TypeFilter::RawAndJpg => "RAW + JPG",
            TypeFilter::RawOnly => "RAW Only",
            TypeFilter::JpgOnly => "JPG Only",
            TypeFilter::VideoOnly => "Video Only",
        }
    }

    pub fn matches(self, kind: MediaKind) -> bool {
        match self {
            TypeFilter::All => true,
            TypeFilter::RawAndJpg => matches!(kind, MediaKind::Raw | MediaKind::Jpg),
            TypeFilter::RawOnly => kind == MediaKind::Raw,
            TypeFilter::JpgOnly => kind == MediaKind::Jpg,
            TypeFilter::VideoOnly => kind == MediaKind::Video,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderTemplate {
    /// Lightroom Classic default: 2026/2026-12-22
    YearDate,
    /// 2026/12/2026-12-22
    YearMonthDate,
    /// 2026/2026-12/2026-12-22
    YearYearMonthDate,
    /// 2026/2026-12-22 Event
    YearDateWithEvent,
    /// 2026/12
    YearMonth,
}

impl FolderTemplate {
    pub const ALL: &'static [FolderTemplate] = &[
        FolderTemplate::YearDate,
        FolderTemplate::YearMonthDate,
        FolderTemplate::YearYearMonthDate,
        FolderTemplate::YearDateWithEvent,
        FolderTemplate::YearMonth,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FolderTemplate::YearDate => "YYYY / YYYY-MM-DD (Lightroom Default)",
            FolderTemplate::YearMonthDate => "YYYY / MM / YYYY-MM-DD",
            FolderTemplate::YearYearMonthDate => "YYYY / YYYY-MM / YYYY-MM-DD",
            FolderTemplate::YearDateWithEvent => "YYYY / YYYY-MM-DD_Event",
            FolderTemplate::YearMonth => "YYYY / MM",
        }
    }

    pub fn example(self, sample_event: &str) -> String {
        let dt = NaiveDateTime::parse_from_str("2026-12-22 14:30:00", "%Y-%m-%d %H:%M:%S")
            .unwrap()
            .and_local_timezone(Local)
            .single()
            .unwrap_or_else(Local::now);
        self.relative_dir(dt, sample_event)
            .to_string_lossy()
            .into_owned()
    }

    pub fn relative_dir(self, date: DateTime<Local>, event_name: &str) -> PathBuf {
        let year = date.format("%Y").to_string();
        let month = date.format("%m").to_string();
        let ymd = date.format("%Y-%m-%d").to_string();
        let ym = date.format("%Y-%m").to_string();
        let sanitized = sanitize_folder_segment(event_name);

        match self {
            FolderTemplate::YearDate => PathBuf::from(&year).join(&ymd),
            FolderTemplate::YearMonthDate => PathBuf::from(&year).join(&month).join(&ymd),
            FolderTemplate::YearYearMonthDate => PathBuf::from(&year).join(&ym).join(&ymd),
            FolderTemplate::YearDateWithEvent => {
                let leaf = if sanitized.is_empty() {
                    ymd
                } else {
                    format!("{}_{}", ymd, sanitized)
                };
                PathBuf::from(&year).join(leaf)
            }
            FolderTemplate::YearMonth => PathBuf::from(&year).join(&month),
        }
    }
}

pub fn sanitize_folder_segment(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect::<String>()
        .trim_matches(|c: char| c == ' ' || c == '.')
        .to_string()
}

pub struct FormatInfo {
    pub kind: MediaKind,
    pub brand: &'static str,
}

/// Classifies supported image, camera RAW, and video extensions (case-insensitive).
/// Covers OM System / Olympus, Canon, Nikon, Sony, Fujifilm, Panasonic/Lumix,
/// Leica, DNG, Pentax, Hasselblad, Phase One, Sigma, Epson, GoPro, standard raster formats,
/// and common camera video containers.
pub fn classify_extension(path: &Path) -> Option<FormatInfo> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let info = match ext.as_str() {
        // OM System / Olympus
        "orf" | "ori" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "OM System / Olympus",
        },
        // Canon
        "cr2" | "cr3" | "crw" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Canon",
        },
        // Nikon
        "nef" | "nrw" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Nikon",
        },
        // Sony
        "arw" | "sr2" | "srf" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Sony",
        },
        // Fujifilm
        "raf" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Fujifilm",
        },
        // Panasonic / Lumix
        "rw2" | "raw" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Panasonic / Lumix",
        },
        // Leica / Adobe DNG / Ricoh / DJI / Apple ProRAW
        "dng" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "DNG",
        },
        "rwl" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Leica",
        },
        // Pentax / Ricoh
        "pef" | "ptx" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Pentax",
        },
        // Hasselblad
        "3fr" | "fff" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Hasselblad",
        },
        // Phase One / Leaf
        "iiq" | "mos" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Phase One",
        },
        // Sigma
        "x3f" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Sigma",
        },
        // Epson / Minolta / Samsung
        "erf" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Epson",
        },
        "mrw" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Minolta",
        },
        "srw" => FormatInfo {
            kind: MediaKind::Raw,
            brand: "Samsung",
        },
        // Standard JPEG
        "jpg" | "jpeg" | "jpe" => FormatInfo {
            kind: MediaKind::Jpg,
            brand: "JPEG",
        },
        // Other image formats
        "heic" | "heif" => FormatInfo {
            kind: MediaKind::OtherImage,
            brand: "HEIF",
        },
        "tif" | "tiff" => FormatInfo {
            kind: MediaKind::OtherImage,
            brand: "TIFF",
        },
        "png" => FormatInfo {
            kind: MediaKind::OtherImage,
            brand: "PNG",
        },
        // Camera video formats
        "mp4" | "m4v" => FormatInfo {
            kind: MediaKind::Video,
            brand: "MP4 Video",
        },
        "mov" => FormatInfo {
            kind: MediaKind::Video,
            brand: "QuickTime Video",
        },
        "mts" | "m2ts" => FormatInfo {
            kind: MediaKind::Video,
            brand: "AVCHD Video",
        },
        "avi" => FormatInfo {
            kind: MediaKind::Video,
            brand: "AVI Video",
        },
        "mxf" => FormatInfo {
            kind: MediaKind::Video,
            brand: "MXF Video",
        },
        "mpg" | "mpeg" | "3gp" | "mkv" => FormatInfo {
            kind: MediaKind::Video,
            brand: "Video",
        },
        _ => return None,
    };
    Some(info)
}

pub fn format_badge(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "IMG".to_string())
}

pub fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_om_system_and_major_raws() {
        for ext in [
            "ORF", "orf", "ori", "CR3", "cr2", "NEF", "ARW", "RAF", "RW2", "DNG", "PEF", "3FR",
            "IIQ", "X3F",
        ] {
            let p = PathBuf::from(format!("P1010001.{}", ext));
            let info = classify_extension(&p).expect("should recognize RAW");
            assert_eq!(info.kind, MediaKind::Raw, "failed for {}", ext);
        }
        assert_eq!(
            classify_extension(Path::new("IMG_0001.JPG")).unwrap().kind,
            MediaKind::Jpg
        );
        for ext in ["MOV", "mp4", "M4V", "MTS", "m2ts", "AVI", "MXF", "mkv"] {
            let p = PathBuf::from(format!("CLIP0001.{}", ext));
            let info = classify_extension(&p).expect("should recognize video");
            assert_eq!(info.kind, MediaKind::Video, "failed for {}", ext);
            assert!(TypeFilter::All.matches(info.kind));
            assert!(TypeFilter::VideoOnly.matches(info.kind));
            assert!(!TypeFilter::RawAndJpg.matches(info.kind));
            assert!(!TypeFilter::RawOnly.matches(info.kind));
            assert!(!TypeFilter::JpgOnly.matches(info.kind));
        }
        assert!(classify_extension(Path::new("notes.txt")).is_none());
    }

    #[test]
    fn formats_lightroom_folder_templates() {
        let dt = NaiveDateTime::parse_from_str("2026-12-22 10:15:00", "%Y-%m-%d %H:%M:%S")
            .unwrap()
            .and_local_timezone(Local)
            .single()
            .unwrap();
        assert_eq!(
            FolderTemplate::YearDate.relative_dir(dt, ""),
            PathBuf::from("2026/2026-12-22")
        );
        assert_eq!(
            FolderTemplate::YearMonthDate.relative_dir(dt, ""),
            PathBuf::from("2026/12/2026-12-22")
        );
        assert_eq!(
            FolderTemplate::YearYearMonthDate.relative_dir(dt, ""),
            PathBuf::from("2026/2026-12/2026-12-22")
        );
        assert_eq!(
            FolderTemplate::YearDateWithEvent.relative_dir(dt, "Coastal Walk"),
            PathBuf::from("2026/2026-12-22_Coastal Walk")
        );
        assert_eq!(
            FolderTemplate::YearMonth.relative_dir(dt, ""),
            PathBuf::from("2026/12")
        );
    }
}
