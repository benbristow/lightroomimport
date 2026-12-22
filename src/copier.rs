use crate::formats::FolderTemplate;
use crate::scanner::PhotoItem;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct CopyJob {
    pub items: Vec<PhotoItem>,
    pub dest_root: PathBuf,
    pub template: FolderTemplate,
    pub event_name: String,
    pub skip_duplicates: bool,
    pub copy_xmp_sidecars: bool,
}

#[derive(Debug, Clone)]
pub enum CopyEvent {
    Progress {
        completed_files: usize,
        total_files: usize,
        copied_files: usize,
        skipped_files: usize,
        error_files: usize,
        bytes_done: u64,
        bytes_total: u64,
        current_file: String,
        elapsed_secs: f32,
    },
    Finished {
        copied_files: usize,
        skipped_files: usize,
        error_files: usize,
        cancelled: bool,
        elapsed_secs: f32,
        errors: Vec<String>,
    },
}

pub fn destination_path_for(
    item: &PhotoItem,
    dest_root: &Path,
    template: FolderTemplate,
    event_name: &str,
) -> PathBuf {
    dest_root
        .join(template.relative_dir(item.capture_date, event_name))
        .join(&item.file_name)
}

pub fn spawn_copy_worker(job: CopyJob, tx: Sender<CopyEvent>, cancel: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let start = Instant::now();
        let total_files = job.items.len();
        let bytes_total: u64 = job.items.iter().map(|i| i.size_bytes).sum();

        let mut completed_files = 0usize;
        let mut copied_files = 0usize;
        let mut skipped_files = 0usize;
        let mut error_files = 0usize;
        let mut bytes_done = 0u64;
        let mut errors = Vec::new();
        let mut cancelled = false;

        let mut buf = vec![0u8; 1024 * 1024]; // 1 MiB streaming buffer

        for item in &job.items {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }

            let target = destination_path_for(item, &job.dest_root, job.template, &job.event_name);
            let _ = tx.send(CopyEvent::Progress {
                completed_files,
                total_files,
                copied_files,
                skipped_files,
                error_files,
                bytes_done,
                bytes_total,
                current_file: item.file_name.clone(),
                elapsed_secs: start.elapsed().as_secs_f32(),
            });

            if job.skip_duplicates && target.exists() {
                let same_size = fs::metadata(&target)
                    .map(|m| m.len() == item.size_bytes)
                    .unwrap_or(false);
                if same_size {
                    skipped_files += 1;
                    completed_files += 1;
                    bytes_done = bytes_done.saturating_add(item.size_bytes);
                    continue;
                }
            }

            let final_target = if target.exists() && !job.skip_duplicates {
                unique_dest_path(&target)
            } else {
                target
            };

            match copy_file_atomic(&item.path, &final_target, &mut buf, &cancel, |chunk_bytes| {
                bytes_done = bytes_done.saturating_add(chunk_bytes);
                let _ = tx.send(CopyEvent::Progress {
                    completed_files,
                    total_files,
                    copied_files,
                    skipped_files,
                    error_files,
                    bytes_done,
                    bytes_total,
                    current_file: item.file_name.clone(),
                    elapsed_secs: start.elapsed().as_secs_f32(),
                });
            }) {
                Ok(true) => {
                    copied_files += 1;
                    if job.copy_xmp_sidecars {
                        let src_xmp = item.path.with_extension("xmp");
                        let src_xmp_upper = item.path.with_extension("XMP");
                        let sidecar = if src_xmp.exists() {
                            Some(src_xmp)
                        } else if src_xmp_upper.exists() {
                            Some(src_xmp_upper)
                        } else {
                            None
                        };
                        if let Some(sc) = sidecar {
                            if let Some(ext) = sc.extension() {
                                let dst_sc = final_target.with_extension(ext);
                                if !dst_sc.exists() {
                                    let _ = fs::copy(&sc, &dst_sc);
                                }
                            }
                        }
                    }
                }
                Ok(false) => {
                    cancelled = true;
                    break;
                }
                Err(e) => {
                    error_files += 1;
                    errors.push(format!("{}: {}", item.file_name, e));
                }
            }

            completed_files += 1;
        }

        let _ = tx.send(CopyEvent::Finished {
            copied_files,
            skipped_files,
            error_files,
            cancelled,
            elapsed_secs: start.elapsed().as_secs_f32(),
            errors,
        });
    });
}

fn copy_file_atomic<F>(
    src: &Path,
    dst: &Path,
    buf: &mut [u8],
    cancel: &AtomicBool,
    mut on_chunk: F,
) -> std::io::Result<bool>
where
    F: FnMut(u64),
{
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp_name = format!(
        ".{}.part",
        dst.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import_tmp")
    );
    let tmp_path = dst.with_file_name(tmp_name);

    let mut reader = File::open(src)?;
    let mut writer = File::create(&tmp_path)?;

    let mut last_report = Instant::now();
    let mut pending_bytes = 0u64;

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            let _ = fs::remove_file(&tmp_path);
            return Ok(false);
        }
        let n = reader.read(buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        pending_bytes += n as u64;
        if last_report.elapsed().as_millis() >= 80 {
            on_chunk(pending_bytes);
            pending_bytes = 0;
            last_report = Instant::now();
        }
    }

    if pending_bytes > 0 {
        on_chunk(pending_bytes);
    }

    writer.flush()?;
    drop(writer);
    fs::rename(&tmp_path, dst)?;
    Ok(true)
}

fn unique_dest_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("photo");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    for i in 2..10_000 {
        let candidate = if ext.is_empty() {
            path.with_file_name(format!("{}-{}", stem, i))
        } else {
            path.with_file_name(format!("{}-{}.{}", stem, i, ext))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}
