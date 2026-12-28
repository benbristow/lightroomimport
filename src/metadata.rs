use crate::formats::MediaKind;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use egui::ColorImage;
use exif::{In, Reader, Tag};
use image::{imageops::FilterType, DynamicImage, GenericImageView};
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone)]
pub struct PhotoMeta {
    pub capture_date: DateTime<Local>,
    pub camera_model: Option<String>,
    pub orientation: u32,
}

pub fn read_photo_meta(path: &Path) -> PhotoMeta {
    let fallback_date = fs::metadata(path)
        .and_then(|m| m.modified())
        .map(DateTime::<Local>::from)
        .unwrap_or_else(|_| Local::now());

    let Ok(file) = File::open(path) else {
        return PhotoMeta {
            capture_date: fallback_date,
            camera_model: None,
            orientation: 1,
        };
    };

    let mut buf = BufReader::new(file);
    let Ok(exif_data) = Reader::new().read_from_container(&mut buf) else {
        return PhotoMeta {
            capture_date: fallback_date,
            camera_model: None,
            orientation: 1,
        };
    };

    let date_tags = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime];
    let mut capture_date = None;
    for tag in date_tags {
        if let Some(field) = exif_data.get_field(tag, In::PRIMARY) {
            let text = field.display_value().to_string();
            if let Some(dt) = parse_exif_datetime(&text) {
                capture_date = Some(dt);
                break;
            }
        }
    }

    let camera_model = exif_data
        .get_field(Tag::Model, In::PRIMARY)
        .map(|f| f.display_value().to_string().trim_matches('"').trim().to_string())
        .filter(|s| !s.is_empty());

    let orientation = exif_data
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);

    PhotoMeta {
        capture_date: capture_date.unwrap_or(fallback_date),
        camera_model,
        orientation,
    }
}

fn parse_exif_datetime(raw: &str) -> Option<DateTime<Local>> {
    let cleaned = raw.trim().trim_matches('"');
    // Handles "2026-12-22 14:30:05" (kamadak-exif display format) and "2026:12:22 14:30:05"
    let formats = ["%Y-%m-%d %H:%M:%S", "%Y:%m:%d %H:%M:%S"];
    for fmt in formats {
        if let Ok(naive) = NaiveDateTime::parse_from_str(cleaned, fmt) {
            if let Some(local) = Local.from_local_datetime(&naive).earliest() {
                return Some(local);
            }
        }
    }
    None
}

/// Decodes a thumbnail or larger preview for display in egui.
pub fn load_preview_image(path: &Path, kind: MediaKind, max_dim: u32, orientation: u32) -> Option<DecodedImage> {
    let dyn_img = match kind {
        MediaKind::Jpg => {
            let bytes = fs::read(path).ok()?;
            image::load_from_memory(&bytes).ok()?
        }
        MediaKind::OtherImage => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "heic" || ext == "heif" {
                decode_via_sips(path, max_dim)?
            } else {
                image::open(path).ok()?
            }
        }
        MediaKind::Raw => {
            // Fast path: extract embedded JPEG preview straight from RAW container (ORF, CR2, CR3, NEF, ARW, RAF, RW2, DNG, etc.)
            if let Some(jpeg_bytes) = extract_raw_embedded_jpeg(path, max_dim <= 420) {
                image::load_from_memory(&jpeg_bytes)
                    .ok()
                    .or_else(|| decode_via_sips(path, max_dim))?
            } else {
                // Reliable macOS fallback using ImageIO via `sips` (supports OM System OM-1/OM-1 II/OM-3/OM-5, CR3, etc.)
                decode_via_sips(path, max_dim)?
            }
        }
        MediaKind::Video => decode_video_thumbnail_via_qlmanage(path, max_dim)?,
    };

    let oriented = apply_orientation(dyn_img, orientation);
    let (w, h) = oriented.dimensions();
    let resized = if w > max_dim || h > max_dim {
        oriented.resize(max_dim, max_dim, FilterType::Triangle)
    } else {
        oriented
    };

    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(DecodedImage {
        width: size[0],
        height: size[1],
        pixels: rgba.into_raw(),
    })
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

fn apply_orientation(img: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Fast pure-Rust embedded JPEG extraction from major camera RAW formats.
/// Supports:
/// - OM System / Olympus (.orf, .ori) — TIFF-based with Olympus `IIRO`/`IIRS` magic
/// - Canon (.cr2, .cr3)
/// - Nikon (.nef, .nrw)
/// - Sony (.arw, .sr2)
/// - Fujifilm (.raf)
/// - Panasonic (.rw2)
/// - DNG / Leica / Pentax / Hasselblad TIFF-based RAWs
fn extract_raw_embedded_jpeg(path: &Path, prefer_small: bool) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 32];
    let n = file.read(&mut header).ok()?;
    if n < 16 {
        return None;
    }

    // Fujifilm RAF: magic "FUJIFILMCCD-RAW "
    if header.starts_with(b"FUJIFILMCCD-RAW") {
        file.seek(SeekFrom::Start(84)).ok()?;
        let mut buf = [0u8; 8];
        file.read_exact(&mut buf).ok()?;
        let offset = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64;
        let len = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
        if len > 1024 && len < 40_000_000 {
            let mut jpeg = vec![0u8; len];
            file.seek(SeekFrom::Start(offset)).ok()?;
            if file.read_exact(&mut jpeg).is_ok() && jpeg.starts_with(&[0xFF, 0xD8]) {
                return Some(jpeg);
            }
        }
        return None;
    }

    // Canon CR3 / ISO BMFF container: look for "ftyp" at offset 4
    if n >= 12 && &header[4..8] == b"ftyp" {
        return extract_jpeg_stream_scan(&mut file, prefer_small);
    }

    // TIFF-based RAW (including OM System ORF: "IIRO" / "IIRS", Panasonic RW2: "IIU\0", standard "II*\0" / "MM\0*")
    let is_tiff_like = (header[0] == b'I' && header[1] == b'I')
        || (header[0] == b'M' && header[1] == b'M');
    if is_tiff_like {
        if let Some(jpeg) = extract_tiff_jpeg_ifd(&mut file, prefer_small) {
            return Some(jpeg);
        }
    }

    // Generic fallback: scan first few megabytes for embedded SOI..EOI JPEG stream
    extract_jpeg_stream_scan(&mut file, prefer_small)
}

fn read_u16(bytes: &[u8], le: bool) -> u16 {
    if le {
        u16::from_le_bytes([bytes[0], bytes[1]])
    } else {
        u16::from_be_bytes([bytes[0], bytes[1]])
    }
}

fn read_u32(bytes: &[u8], le: bool) -> u32 {
    if le {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    } else {
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

/// Scans TIFF IFDs/SubIFDs to find JPEG interchange format offset+length (tags 0x0201 / 0x0202).
/// Works smoothly for OM System ORF, Nikon NEF, Sony ARW, Canon CR2, DNG, Pentax PEF.
fn extract_tiff_jpeg_ifd(file: &mut File, prefer_small: bool) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut head = [0u8; 8];
    file.read_exact(&mut head).ok()?;
    let le = &head[0..2] == b"II";
    let first_ifd = read_u32(&head[4..8], le) as u64;
    let file_len = file.metadata().ok()?.len();
    if first_ifd == 0 || first_ifd >= file_len {
        return None;
    }

    let mut candidates: Vec<(u64, u64)> = Vec::new();
    let mut to_visit = vec![first_ifd];
    let mut visited = 0usize;

    while let Some(ifd_off) = to_visit.pop() {
        if visited > 32 || ifd_off == 0 || ifd_off + 2 > file_len {
            continue;
        }
        visited += 1;
        if file.seek(SeekFrom::Start(ifd_off)).is_err() {
            continue;
        }
        let mut count_buf = [0u8; 2];
        if file.read_exact(&mut count_buf).is_err() {
            continue;
        }
        let count = read_u16(&count_buf, le) as usize;
        if count == 0 || count > 512 {
            continue;
        }

        let entries_len = count * 12;
        let mut entries = vec![0u8; entries_len];
        if file.read_exact(&mut entries).is_err() {
            continue;
        }

        let mut jpg_off: Option<u64> = None;
        let mut jpg_len: Option<u64> = None;

        for i in 0..count {
            let e = &entries[i * 12..(i + 1) * 12];
            let tag = read_u16(&e[0..2], le);
            let field_type = read_u16(&e[2..4], le);
            let num = read_u32(&e[4..8], le) as usize;
            let val_or_off = read_u32(&e[8..12], le) as u64;

            match tag {
                // JPEGInterchangeFormat
                0x0201 => jpg_off = Some(val_or_off),
                // JPEGInterchangeFormatLength
                0x0202 => jpg_len = Some(val_or_off),
                // SubIFDs
                0x014A => {
                    if num == 1 {
                        to_visit.push(val_or_off);
                    } else if num <= 8 && val_or_off + (num as u64 * 4) <= file_len {
                        let cur = file.stream_position().ok();
                        if file.seek(SeekFrom::Start(val_or_off)).is_ok() {
                            let mut buf = vec![0u8; num * 4];
                            if file.read_exact(&mut buf).is_ok() {
                                for s in 0..num {
                                    to_visit.push(read_u32(&buf[s * 4..(s + 1) * 4], le) as u64);
                                }
                            }
                        }
                        if let Some(pos) = cur {
                            let _ = file.seek(SeekFrom::Start(pos));
                        }
                    }
                }
                // StripOffsets/Counts sometimes store JPEG preview in IFD0
                0x0111 if field_type == 4 && num == 1 => {
                    if jpg_off.is_none() {
                        jpg_off = Some(val_or_off);
                    }
                }
                0x0117 if field_type == 4 && num == 1 => {
                    if jpg_len.is_none() {
                        jpg_len = Some(val_or_off);
                    }
                }
                _ => {}
            }
        }

        if let (Some(off), Some(len)) = (jpg_off, jpg_len) {
            if len >= 4_096 && len <= 30_000_000 && off + len <= file_len {
                candidates.push((off, len));
            }
        }

        let mut next_buf = [0u8; 4];
        if file.read_exact(&mut next_buf).is_ok() {
            let next = read_u32(&next_buf, le) as u64;
            if next != 0 && next < file_len {
                to_visit.push(next);
            }
        }
    }

    if candidates.is_empty() {
        return None;
    }

    // For thumbnails prefer a medium embedded JPEG (>= 15KB if available); for lightbox pick largest
    candidates.sort_by_key(|c| c.1);
    let chosen = if prefer_small {
        candidates
            .iter()
            .find(|c| c.1 >= 25_000)
            .copied()
            .unwrap_or_else(|| *candidates.last().unwrap())
    } else {
        *candidates.last().unwrap()
    };

    let (off, len) = chosen;
    file.seek(SeekFrom::Start(off)).ok()?;
    let mut data = vec![0u8; len as usize];
    file.read_exact(&mut data).ok()?;
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(data)
    } else {
        None
    }
}

/// Scans up to 8 MB for embedded JPEG streams (useful for CR3, ORF maker previews, RW2).
fn extract_jpeg_stream_scan(file: &mut File, prefer_small: bool) -> Option<Vec<u8>> {
    const MAX_SCAN: u64 = 12 * 1024 * 1024;
    let file_len = file.metadata().ok()?.len();
    let read_len = file_len.min(MAX_SCAN) as usize;
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut buf = vec![0u8; read_len];
    let n = file.read(&mut buf).ok()?;
    let data = &buf[..n];

    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i + 4 < data.len() {
        if data[i] == 0xFF && data[i + 1] == 0xD8 && data[i + 2] == 0xFF {
            // Find matching EOI 0xFF 0xD9
            let mut j = i + 4;
            while j + 1 < data.len() {
                if data[j] == 0xFF && data[j + 1] == 0xD9 {
                    let end = j + 2;
                    let len = end - i;
                    if len >= 16_000 {
                        if prefer_small {
                            // First reasonably sized JPEG is fast and plenty sharp for a grid tile
                            return Some(data[i..end].to_vec());
                        }
                        if best.map(|b| len > b.1).unwrap_or(true) {
                            best = Some((i, len));
                        }
                    }
                    i = end;
                    break;
                }
                j += 1;
            }
        }
        i += 1;
    }

    best.map(|(start, len)| data[start..start + len].to_vec())
}

/// Uses macOS built-in `sips` (backed by Apple ImageIO) as a universal fallback for
/// HEIC and newer camera RAWs (including OM System OM-1 / OM-1 II / OM-3 / OM-5).
fn decode_via_sips(path: &Path, max_dim: u32) -> Option<DynamicImage> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let temp_name = format!(
        "lr_import_thumb_{}_{}.jpg",
        std::process::id(),
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("img")
            .replace(['/', '\\', ' '], "_")
    );
    let temp_path = std::env::temp_dir().join(temp_name);
    let output = Command::new("/usr/bin/sips")
        .arg("-s")
        .arg("format")
        .arg("jpeg")
        .arg("-Z")
        .arg(max_dim.to_string())
        .arg(path)
        .arg("--out")
        .arg(&temp_path)
        .output()
        .ok()?;

    if !output.status.success() {
        let _ = fs::remove_file(&temp_path);
        return None;
    }
    let bytes = fs::read(&temp_path).ok();
    let _ = fs::remove_file(&temp_path);
    image::load_from_memory(&bytes?).ok()
}

/// Uses macOS QuickLook (`qlmanage`) to generate a thumbnail frame for video files.
fn decode_video_thumbnail_via_qlmanage(path: &Path, max_dim: u32) -> Option<DynamicImage> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "lr_import_vid_{}_{}",
        std::process::id(),
        stamp
    ));
    fs::create_dir_all(&temp_dir).ok()?;

    let status = Command::new("/usr/bin/qlmanage")
        .arg("-t")
        .arg("-s")
        .arg(max_dim.to_string())
        .arg("-o")
        .arg(&temp_dir)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok();

    let mut result = None;
    if status.map(|s| s.success()).unwrap_or(false) {
        if let Ok(entries) = fs::read_dir(&temp_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("jpg"))
                    .unwrap_or(false)
                {
                    if let Ok(bytes) = fs::read(&p) {
                        result = image::load_from_memory(&bytes).ok();
                        if result.is_some() {
                            break;
                        }
                    }
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&temp_dir);
    result
}

pub fn to_color_image(decoded: &DecodedImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([decoded.width, decoded.height], &decoded.pixels)
}

/// Converts/exports a photo to a JPEG file at `tmp_jpg_path` (which must end in `.jpg`
/// for `sips`). For existing JPEGs, copies directly to preserve original data and EXIF.
/// For RAW and HEIF/TIFF/PNG, uses macOS `sips` (Apple ImageIO) first for accurate color
/// rendering and metadata preservation, with pure-Rust embedded JPEG / `image` fallback.
pub fn export_photo_to_jpg(
    src: &Path,
    kind: MediaKind,
    orientation: u32,
    tmp_jpg_path: &Path,
    quality: u8,
) -> Result<(), String> {
    if let Some(parent) = tmp_jpg_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create output folder: {}", e))?;
    }

    let q = quality.clamp(50, 100);

    // Existing JPEG: direct copy avoids unnecessary re-compression loss
    if kind == MediaKind::Jpg {
        fs::copy(src, tmp_jpg_path).map_err(|e| format!("Copy failed: {}", e))?;
        return Ok(());
    }
    if kind == MediaKind::Video {
        return Err("Cannot export video files to JPG".to_string());
    }

    // Primary macOS path: Apple ImageIO via `sips`
    if cfg!(target_os = "macos") {
        let output = Command::new("/usr/bin/sips")
            .arg("-s")
            .arg("format")
            .arg("jpeg")
            .arg("-s")
            .arg("formatOptions")
            .arg(q.to_string())
            .arg(src)
            .arg("--out")
            .arg(tmp_jpg_path)
            .output();

        if let Ok(out) = output {
            if out.status.success() && tmp_jpg_path.exists() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(tmp_jpg_path);
    }

    // Pure-Rust fallback: largest embedded JPEG for RAW, or direct decode for TIFF/PNG
    let dyn_img = match kind {
        MediaKind::Raw => {
            let jpeg_bytes = extract_raw_embedded_jpeg(src, false)
                .ok_or_else(|| "No embedded JPEG preview found and sips failed".to_string())?;
            image::load_from_memory(&jpeg_bytes)
                .map_err(|e| format!("Failed to decode embedded JPEG: {}", e))?
        }
        MediaKind::OtherImage => {
            image::open(src).map_err(|e| format!("Failed to open image: {}", e))?
        }
        MediaKind::Jpg | MediaKind::Video => unreachable!(),
    };

    let oriented = apply_orientation(dyn_img, orientation);
    let rgb = oriented.to_rgb8();
    let mut out_file =
        File::create(tmp_jpg_path).map_err(|e| format!("Failed to create JPEG file: {}", e))?;
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out_file, q);
    encoder
        .encode_image(&rgb)
        .map_err(|e| format!("JPEG encode failed: {}", e))?;
    Ok(())
}
