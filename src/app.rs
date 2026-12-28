use crate::copier::{
    destination_path_for, spawn_copy_worker, spawn_export_jpg_worker, CopyEvent, CopyJob,
    ExportJpgJob,
};
use crate::formats::{human_bytes, FolderTemplate, MediaKind, TypeFilter};
use crate::metadata::{load_preview_image, to_color_image, DecodedImage};
use crate::scanner::{
    detect_volumes, eject_volume, find_volume_for_path, load_settings, save_settings,
    scan_directory, AppSettings, PhotoItem, VolumeEntry,
};
use egui::{
    Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};
use std::time::{Duration, Instant};

const BG_DARK: Color32 = Color32::from_rgb(20, 21, 24);
const BG_PANEL: Color32 = Color32::from_rgb(27, 29, 34);
const BG_CARD: Color32 = Color32::from_rgb(34, 37, 43);
const BG_CARD_SELECTED: Color32 = Color32::from_rgb(44, 41, 36);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(50, 54, 62);
const ACCENT_AMBER: Color32 = Color32::from_rgb(232, 160, 62);
const ACCENT_AMBER_DIM: Color32 = Color32::from_rgb(165, 110, 42);
const BADGE_RAW: Color32 = Color32::from_rgb(214, 134, 46);
const BADGE_JPG: Color32 = Color32::from_rgb(76, 138, 204);
const BADGE_OTHER: Color32 = Color32::from_rgb(112, 128, 144);
const BADGE_VIDEO: Color32 = Color32::from_rgb(138, 108, 204);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 237, 242);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 154, 166);
const COLOR_OK: Color32 = Color32::from_rgb(92, 184, 124);
const COLOR_ERR: Color32 = Color32::from_rgb(220, 96, 96);

enum ThumbMsg {
    Loaded {
        id: usize,
        full: bool,
        image: Option<DecodedImage>,
    },
}

enum ScanMsg {
    Done(Vec<PhotoItem>),
}

enum EjectMsg {
    Done {
        volume: PathBuf,
        result: Result<(), String>,
        from_auto: bool,
    },
}

#[derive(Default)]
struct CopyProgressState {
    active: bool,
    is_export: bool,
    completed_files: usize,
    total_files: usize,
    copied_files: usize,
    skipped_files: usize,
    error_files: usize,
    bytes_done: u64,
    bytes_total: u64,
    current_file: String,
    elapsed_secs: f32,
    status_message: Option<String>,
    last_errors: Vec<String>,
}

pub struct ImporterApp {
    volumes: Vec<VolumeEntry>,
    source_dir: Option<PathBuf>,
    dest_dir: PathBuf,
    template: FolderTemplate,
    event_name: String,
    type_filter: TypeFilter,
    skip_duplicates: bool,
    copy_xmp_sidecars: bool,
    auto_eject: bool,
    thumb_size: f32,
    jpg_quality: u8,
    search_query: String,

    photos: Vec<PhotoItem>,
    scanning: bool,
    scan_rx: Option<Receiver<ScanMsg>>,

    ejecting: bool,
    eject_rx: Option<Receiver<EjectMsg>>,

    thumb_tx: Sender<ThumbMsg>,
    thumb_rx: Receiver<ThumbMsg>,
    thumbs: HashMap<usize, Option<TextureHandle>>,
    thumbs_in_flight: HashSet<usize>,

    lightbox_photo_id: Option<usize>,
    lightbox_tex: Option<(usize, TextureHandle)>,
    lightbox_loading: Option<usize>,

    copy_rx: Option<Receiver<CopyEvent>>,
    copy_cancel: Option<Arc<AtomicBool>>,
    copy_state: CopyProgressState,

    show_about: bool,
    about_icon_tex: Option<TextureHandle>,
    last_volume_poll: Instant,
}

impl ImporterApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_darkroom_theme(&cc.egui_ctx);

        let (thumb_tx, thumb_rx) = mpsc::channel();
        let volumes = detect_volumes();
        let auto_source = volumes
            .iter()
            .find(|v| v.has_dcim)
            .map(|v| v.path.clone());
        let saved = load_settings();

        let mut app = Self {
            volumes,
            source_dir: auto_source.clone(),
            dest_dir: saved.dest_dir,
            template: saved.template,
            event_name: String::new(),
            type_filter: saved.type_filter,
            skip_duplicates: saved.skip_duplicates,
            copy_xmp_sidecars: saved.copy_xmp_sidecars,
            auto_eject: saved.auto_eject,
            thumb_size: saved.thumb_size,
            jpg_quality: saved.jpg_quality,
            search_query: String::new(),
            photos: Vec::new(),
            scanning: false,
            scan_rx: None,
            ejecting: false,
            eject_rx: None,
            thumb_tx,
            thumb_rx,
            thumbs: HashMap::new(),
            thumbs_in_flight: HashSet::new(),
            lightbox_photo_id: None,
            lightbox_tex: None,
            lightbox_loading: None,
            copy_rx: None,
            copy_cancel: None,
            copy_state: CopyProgressState::default(),
            show_about: false,
            about_icon_tex: None,
            last_volume_poll: Instant::now(),
        };

        if let Some(src) = auto_source {
            app.start_scan(src, cc.egui_ctx.clone());
        }

        app
    }

    fn persist_settings(&self) {
        save_settings(&AppSettings {
            dest_dir: self.dest_dir.clone(),
            template: self.template,
            type_filter: self.type_filter,
            skip_duplicates: self.skip_duplicates,
            copy_xmp_sidecars: self.copy_xmp_sidecars,
            auto_eject: self.auto_eject,
            thumb_size: self.thumb_size,
            jpg_quality: self.jpg_quality,
        });
    }

    fn refresh_volumes(&mut self) {
        self.volumes = detect_volumes();
        self.last_volume_poll = Instant::now();
    }

    fn poll_volumes(&mut self, ctx: &egui::Context) {
        const POLL_INTERVAL: Duration = Duration::from_millis(1500);
        if self.last_volume_poll.elapsed() < POLL_INTERVAL {
            return;
        }
        self.last_volume_poll = Instant::now();

        let new_volumes = detect_volumes();
        let old_paths: HashSet<PathBuf> = self.volumes.iter().map(|v| v.path.clone()).collect();
        let new_paths: HashSet<PathBuf> = new_volumes.iter().map(|v| v.path.clone()).collect();

        if old_paths == new_paths {
            return;
        }

        let added_dcim = new_volumes
            .iter()
            .find(|v| v.has_dcim && !old_paths.contains(&v.path))
            .map(|v| v.path.clone());
        let added_any = new_volumes
            .iter()
            .find(|v| !old_paths.contains(&v.path))
            .map(|v| v.path.clone());

        self.volumes = new_volumes;

        // If the currently selected volume was unplugged/ejected while idle, clear the grid
        if !self.copy_state.active {
            if let Some(current_vol) = self.source_dir.as_deref().and_then(find_volume_for_path) {
                if !new_paths.contains(&current_vol) {
                    self.source_dir = None;
                    self.photos.clear();
                    self.thumbs.clear();
                    self.thumbs_in_flight.clear();
                    self.lightbox_photo_id = None;
                    self.lightbox_tex = None;
                }
            }
        }

        // Auto-select & scan when an SD card (DCIM) is plugged in, or any volume when nothing is selected
        if !self.copy_state.active && !self.scanning {
            if let Some(dcim_path) = added_dcim {
                self.start_scan(dcim_path, ctx.clone());
            } else if self.source_dir.is_none() {
                if let Some(vol_path) = added_any {
                    self.start_scan(vol_path, ctx.clone());
                }
            }
        }

        ctx.request_repaint();
    }

    fn start_eject(&mut self, volume: PathBuf, from_auto: bool, ctx: egui::Context) {
        if self.ejecting {
            return;
        }
        self.ejecting = true;
        if !from_auto {
            self.copy_state.status_message = Some(format!(
                "Ejecting {}…",
                volume
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("volume")
            ));
        }

        let (tx, rx) = mpsc::channel();
        self.eject_rx = Some(rx);
        std::thread::spawn(move || {
            let result = eject_volume(&volume);
            let _ = tx.send(EjectMsg::Done {
                volume,
                result,
                from_auto,
            });
            ctx.request_repaint();
        });
    }

    fn start_scan(&mut self, dir: PathBuf, ctx: egui::Context) {
        self.source_dir = Some(dir.clone());
        self.photos.clear();
        self.thumbs.clear();
        self.thumbs_in_flight.clear();
        self.lightbox_photo_id = None;
        self.lightbox_tex = None;
        self.lightbox_loading = None;
        self.scanning = true;
        self.copy_state.status_message = None;

        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        std::thread::spawn(move || {
            let items = scan_directory(&dir);
            let _ = tx.send(ScanMsg::Done(items));
            ctx.request_repaint();
        });
    }

    fn refresh_duplicates(&mut self) {
        for item in &mut self.photos {
            let dst = destination_path_for(item, &self.dest_dir, self.template, &self.event_name);
            item.is_duplicate = dst.exists()
                && std::fs::metadata(&dst)
                    .map(|m| m.len() == item.size_bytes)
                    .unwrap_or(false);
        }
    }

    fn request_thumbnail(&mut self, item: &PhotoItem, ctx: &egui::Context) {
        if self.thumbs.contains_key(&item.id) || self.thumbs_in_flight.contains(&item.id) {
            return;
        }
        // Cap simultaneous in-flight decodes so scrolling remains snappy
        if self.thumbs_in_flight.len() >= 10 {
            return;
        }
        self.thumbs_in_flight.insert(item.id);
        let id = item.id;
        let path = item.path.clone();
        let kind = item.kind;
        let orientation = item.orientation;
        let tx = self.thumb_tx.clone();
        let ctx_clone = ctx.clone();

        rayon::spawn(move || {
            let image = load_preview_image(&path, kind, 340, orientation);
            let _ = tx.send(ThumbMsg::Loaded {
                id,
                full: false,
                image,
            });
            ctx_clone.request_repaint();
        });
    }

    fn request_lightbox_image(&mut self, item: &PhotoItem, ctx: &egui::Context) {
        if self.lightbox_loading == Some(item.id) {
            return;
        }
        if self
            .lightbox_tex
            .as_ref()
            .map(|(id, _)| *id == item.id)
            .unwrap_or(false)
        {
            return;
        }
        self.lightbox_loading = Some(item.id);
        let id = item.id;
        let path = item.path.clone();
        let kind = item.kind;
        let orientation = item.orientation;
        let tx = self.thumb_tx.clone();
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let image = load_preview_image(&path, kind, 1400, orientation);
            let _ = tx.send(ThumbMsg::Loaded {
                id,
                full: true,
                image,
            });
            ctx_clone.request_repaint();
        });
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        // Scan completion
        if let Some(rx) = &self.scan_rx {
            if let Ok(ScanMsg::Done(items)) = rx.try_recv() {
                self.photos = items;
                self.scanning = false;
                self.scan_rx = None;
                self.refresh_duplicates();
                ctx.request_repaint();
            }
        }

        // Loaded thumbnails & lightbox previews
        while let Ok(msg) = self.thumb_rx.try_recv() {
            match msg {
                ThumbMsg::Loaded { id, full, image } => {
                    if full {
                        if self.lightbox_loading == Some(id) {
                            self.lightbox_loading = None;
                        }
                        if self.lightbox_photo_id == Some(id) {
                            if let Some(img) = image {
                                let tex = ctx.load_texture(
                                    format!("lightbox_{}", id),
                                    to_color_image(&img),
                                    TextureOptions::LINEAR,
                                );
                                self.lightbox_tex = Some((id, tex));
                            }
                        }
                    } else {
                        self.thumbs_in_flight.remove(&id);
                        let tex = image.map(|img| {
                            ctx.load_texture(
                                format!("thumb_{}", id),
                                to_color_image(&img),
                                TextureOptions::LINEAR,
                            )
                        });
                        self.thumbs.insert(id, tex);
                    }
                }
            }
        }

        // Copy progress events
        let mut copy_done = false;
        let mut should_auto_eject = false;
        if let Some(rx) = &self.copy_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    CopyEvent::Progress {
                        completed_files,
                        total_files,
                        copied_files,
                        skipped_files,
                        error_files,
                        bytes_done,
                        bytes_total,
                        current_file,
                        elapsed_secs,
                    } => {
                        self.copy_state.completed_files = completed_files;
                        self.copy_state.total_files = total_files;
                        self.copy_state.copied_files = copied_files;
                        self.copy_state.skipped_files = skipped_files;
                        self.copy_state.error_files = error_files;
                        self.copy_state.bytes_done = bytes_done;
                        self.copy_state.bytes_total = bytes_total;
                        self.copy_state.current_file = current_file;
                        self.copy_state.elapsed_secs = elapsed_secs;
                    }
                    CopyEvent::Finished {
                        copied_files,
                        skipped_files,
                        error_files,
                        cancelled,
                        elapsed_secs,
                        errors,
                    } => {
                        self.copy_state.active = false;
                        self.copy_state.copied_files = copied_files;
                        self.copy_state.skipped_files = skipped_files;
                        self.copy_state.error_files = error_files;
                        self.copy_state.elapsed_secs = elapsed_secs;
                        self.copy_state.last_errors = errors;
                        let is_export = self.copy_state.is_export;
                        self.copy_state.status_message = Some(if is_export {
                            if cancelled {
                                format!(
                                    "Export cancelled — exported {}, skipped {}, errors {}",
                                    copied_files, skipped_files, error_files
                                )
                            } else {
                                format!(
                                    "Exported {} JPG{} in {:.1}s — skipped {}, errors {}",
                                    copied_files,
                                    if copied_files == 1 { "" } else { "s" },
                                    elapsed_secs,
                                    skipped_files,
                                    error_files
                                )
                            }
                        } else if cancelled {
                            format!(
                                "Import cancelled — copied {}, skipped {}, errors {}",
                                copied_files, skipped_files, error_files
                            )
                        } else {
                            format!(
                                "Done in {:.1}s — copied {}, skipped {}, errors {}",
                                elapsed_secs, copied_files, skipped_files, error_files
                            )
                        });
                        if !is_export && !cancelled && error_files == 0 && self.auto_eject {
                            should_auto_eject = true;
                        }
                        copy_done = true;
                    }
                }
            }
        }
        if copy_done {
            self.copy_rx = None;
            self.copy_cancel = None;
            self.refresh_duplicates();
            if should_auto_eject {
                if let Some(vol) = self.source_dir.as_deref().and_then(find_volume_for_path) {
                    self.start_eject(vol, true, ctx.clone());
                }
            }
            ctx.request_repaint();
        }

        // Eject completion
        if let Some(rx) = &self.eject_rx {
            if let Ok(EjectMsg::Done {
                volume,
                result,
                from_auto,
            }) = rx.try_recv()
            {
                self.ejecting = false;
                self.eject_rx = None;
                let vol_name = volume
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("volume")
                    .to_string();
                match result {
                    Ok(()) => {
                        if self
                            .source_dir
                            .as_deref()
                            .and_then(find_volume_for_path)
                            .as_ref()
                            == Some(&volume)
                        {
                            self.source_dir = None;
                            self.photos.clear();
                            self.thumbs.clear();
                            self.thumbs_in_flight.clear();
                            self.lightbox_photo_id = None;
                            self.lightbox_tex = None;
                        }
                        self.refresh_volumes();
                        let note = format!("Ejected {}", vol_name);
                        self.copy_state.status_message = Some(if from_auto {
                            match self.copy_state.status_message.take() {
                                Some(prev) => format!("{} · {}", prev, note),
                                None => note,
                            }
                        } else {
                            note
                        });
                    }
                    Err(err) => {
                        let note = format!("Eject failed ({}): {}", vol_name, err);
                        self.copy_state.status_message = Some(if from_auto {
                            match self.copy_state.status_message.take() {
                                Some(prev) => format!("{} · {}", prev, note),
                                None => note,
                            }
                        } else {
                            note
                        });
                    }
                }
                ctx.request_repaint();
            }
        }

        self.poll_volumes(ctx);

        if self.copy_state.active
            || self.scanning
            || self.ejecting
            || !self.thumbs_in_flight.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(60));
        } else {
            ctx.request_repaint_after(Duration::from_millis(1500));
        }
    }

    fn visible_photo_indices(&self) -> Vec<usize> {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.photos
            .iter()
            .enumerate()
            .filter(|(_, p)| self.type_filter.matches(p.kind))
            .filter(|(_, p)| {
                if q.is_empty() {
                    true
                } else {
                    p.file_name.to_ascii_lowercase().contains(&q)
                        || p.ext_badge.to_ascii_lowercase().contains(&q)
                        || p.brand.to_ascii_lowercase().contains(&q)
                        || p.camera_model
                            .as_deref()
                            .map(|m| m.to_ascii_lowercase().contains(&q))
                            .unwrap_or(false)
                }
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    fn start_import(&mut self) {
        let selected_items: Vec<PhotoItem> = self
            .photos
            .iter()
            .filter(|p| p.selected && self.type_filter.matches(p.kind))
            .cloned()
            .collect();
        if selected_items.is_empty() || self.copy_state.active {
            return;
        }

        let total_files = selected_items.len();
        let bytes_total = selected_items.iter().map(|i| i.size_bytes).sum();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));

        self.copy_state = CopyProgressState {
            active: true,
            total_files,
            bytes_total,
            ..Default::default()
        };
        self.copy_rx = Some(rx);
        self.copy_cancel = Some(cancel.clone());

        spawn_copy_worker(
            CopyJob {
                items: selected_items,
                dest_root: self.dest_dir.clone(),
                template: self.template,
                event_name: self.event_name.clone(),
                skip_duplicates: self.skip_duplicates,
                copy_xmp_sidecars: self.copy_xmp_sidecars,
            },
            tx,
            cancel,
        );
    }

    fn start_export_jpgs(&mut self, output_dir: PathBuf) {
        let selected_items: Vec<PhotoItem> = self
            .photos
            .iter()
            .filter(|p| {
                p.selected && self.type_filter.matches(p.kind) && p.kind != MediaKind::Video
            })
            .cloned()
            .collect();
        if selected_items.is_empty() || self.copy_state.active {
            return;
        }

        let total_files = selected_items.len();
        let bytes_total = selected_items.iter().map(|i| i.size_bytes).sum();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));

        self.copy_state = CopyProgressState {
            active: true,
            is_export: true,
            total_files,
            bytes_total,
            ..Default::default()
        };
        self.copy_rx = Some(rx);
        self.copy_cancel = Some(cancel.clone());

        spawn_export_jpg_worker(
            ExportJpgJob {
                items: selected_items,
                output_dir,
                quality: self.jpg_quality,
                skip_existing: self.skip_duplicates,
            },
            tx,
            cancel,
        );
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.set_min_width(280.0);
        ui.set_max_width(296.0);

        // Pin attribution footer at the bottom before allocating the scrollable body
        let footer_h = 30.0;
        let header_h = 54.0;
        let body_h = (ui.available_height() - footer_h - header_h - 10.0).max(100.0);

        // Fixed header
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), header_h),
            Layout::top_down(Align::LEFT),
            |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Lightroom Import")
                            .font(FontId::proportional(20.0))
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("About")
                            .on_hover_text("About & Attribution")
                            .clicked()
                        {
                            self.show_about = true;
                        }
                    });
                });
                ui.label(
                    RichText::new("SD Card to Date Folder Importer")
                        .small()
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);
                ui.separator();
            },
        );

        // Scrollable middle content (strictly bounded so it never touches the footer)
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), body_h),
            Layout::top_down(Align::LEFT),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("sidebar_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(4.0);

                        // SOURCE SECTION
            ui.horizontal(|ui| {
                section_title(ui, "SOURCE (SD CARD / FOLDER)");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Refresh").on_hover_text("Refresh mounted volumes").clicked() {
                        self.refresh_volumes();
                    }
                });
            });
            ui.add_space(4.0);

            let mut clicked_vol: Option<PathBuf> = None;
            let mut eject_vol: Option<PathBuf> = None;
            let can_eject = !self.copy_state.active && !self.ejecting;
            if self.volumes.is_empty() {
                ui.label(
                    RichText::new("No external volumes detected")
                        .small()
                        .color(TEXT_MUTED),
                );
            } else {
                for vol in &self.volumes {
                    let is_active = self.source_dir.as_ref() == Some(&vol.path);
                    let badge = if vol.has_dcim { "DCIM" } else { "VOL" };
                    let label = format!("{}  [{}]", vol.name, badge);
                    let row_w = ui.available_width();
                    let eject_w = 28.0;
                    let gap = 4.0;
                    let main_w = (row_w - eject_w - gap).max(120.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .size(12.5)
                                .color(if is_active { BG_DARK } else { TEXT_PRIMARY }),
                        )
                        .fill(if is_active { ACCENT_AMBER } else { BG_CARD })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_active { ACCENT_AMBER } else { BORDER_SUBTLE },
                        ))
                        .min_size(Vec2::new(main_w, 28.0));
                        if ui.add(btn).clicked() {
                            clicked_vol = Some(vol.path.clone());
                        }

                        // Inline vector eject button (triangle + bar, avoids missing Unicode glyph)
                        let (rect, eject_resp) = ui.allocate_exact_size(
                            Vec2::new(eject_w, 28.0),
                            if can_eject {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            },
                        );
                        let bg = if !can_eject {
                            BG_CARD.gamma_multiply(0.5)
                        } else if eject_resp.hovered() {
                            Color32::from_rgb(56, 60, 68)
                        } else {
                            BG_CARD
                        };
                        let stroke_col = if can_eject && eject_resp.hovered() {
                            ACCENT_AMBER
                        } else {
                            BORDER_SUBTLE
                        };
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(6), bg);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0_f32, stroke_col),
                            egui::StrokeKind::Inside,
                        );

                        let icon_col = if !can_eject {
                            TEXT_MUTED.gamma_multiply(0.45)
                        } else if eject_resp.hovered() || is_active {
                            ACCENT_AMBER
                        } else {
                            TEXT_MUTED
                        };
                        let c = rect.center();
                        // Triangle pointing up
                        let tri = vec![
                            egui::pos2(c.x, c.y - 6.0),
                            egui::pos2(c.x - 5.5, c.y + 1.0),
                            egui::pos2(c.x + 5.5, c.y + 1.0),
                        ];
                        ui.painter()
                            .add(egui::Shape::convex_polygon(tri, icon_col, Stroke::NONE));
                        // Base bar underneath
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(c.x - 5.5, c.y + 3.5),
                            egui::pos2(c.x + 5.5, c.y + 5.5),
                        );
                        ui.painter()
                            .rect_filled(bar, CornerRadius::same(1), icon_col);

                        if eject_resp
                            .on_hover_text(format!("Eject \"{}\"", vol.name))
                            .clicked()
                            && can_eject
                        {
                            eject_vol = Some(vol.path.clone());
                        }
                    });
                    ui.add_space(2.0);
                }
            }

            if ui
                .add_sized(
                    [ui.available_width(), 28.0],
                    egui::Button::new("Browse Source Folder…"),
                )
                .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    clicked_vol = Some(dir);
                }
            }

            if let Some(src) = &self.source_dir {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(src.to_string_lossy().as_ref())
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            }

            if let Some(vol) = eject_vol {
                self.start_eject(vol, false, ctx.clone());
            } else if let Some(dir) = clicked_vol {
                self.start_scan(dir, ctx.clone());
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            // DESTINATION SECTION
            section_title(ui, "DESTINATION LIBRARY");
            ui.add_space(4.0);
            let dest_display = self.dest_dir.to_string_lossy().into_owned();
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(dest_display).size(11.5).color(TEXT_PRIMARY));
                });
            ui.add_space(4.0);
            if ui
                .add_sized(
                    [ui.available_width(), 28.0],
                    egui::Button::new("Choose Destination…"),
                )
                .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.dest_dir = dir;
                    self.persist_settings();
                    self.refresh_duplicates();
                }
            }

            ui.add_space(10.0);
            section_title(ui, "FOLDER STRUCTURE");
            ui.add_space(4.0);
            let mut template_changed = false;
            egui::ComboBox::from_id_salt("folder_template")
                .width(ui.available_width())
                .selected_text(self.template.label())
                .show_ui(ui, |ui| {
                    for &t in FolderTemplate::ALL {
                        if ui.selectable_value(&mut self.template, t, t.label()).changed() {
                            template_changed = true;
                        }
                    }
                });

            if self.template == FolderTemplate::YearDateWithEvent {
                ui.add_space(6.0);
                ui.label(RichText::new("Event / Shoot Name").small().color(TEXT_MUTED));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.event_name)
                            .hint_text("e.g. Highlands Trip")
                            .desired_width(ui.available_width()),
                    )
                    .changed()
                {
                    template_changed = true;
                }
            }
            if template_changed {
                self.persist_settings();
                self.refresh_duplicates();
            }

            ui.add_space(4.0);
            let preview_rel = if let Some(first) = self.photos.iter().find(|p| p.selected) {
                format!(
                    "{}/{}",
                    self.template
                        .relative_dir(first.capture_date, &self.event_name)
                        .to_string_lossy(),
                    first.file_name
                )
            } else {
                format!(
                    "{}/P1010001.ORF",
                    self.template.example(if self.event_name.trim().is_empty() {
                        "Shoot"
                    } else {
                        &self.event_name
                    })
                )
            };
            ui.label(
                RichText::new(format!("Example: {}", preview_rel))
                    .size(11.0)
                    .color(ACCENT_AMBER),
            );

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            // FILE TYPE FILTER
            section_title(ui, "FILE TYPES");
            ui.add_space(4.0);
            let mut options_changed = false;
            for filter in [
                TypeFilter::All,
                TypeFilter::RawAndJpg,
                TypeFilter::RawOnly,
                TypeFilter::JpgOnly,
                TypeFilter::VideoOnly,
            ] {
                if ui
                    .radio_value(&mut self.type_filter, filter, filter.label())
                    .changed()
                {
                    options_changed = true;
                }
            }

            ui.add_space(10.0);
            section_title(ui, "OPTIONS");
            ui.add_space(2.0);
            options_changed |= ui
                .checkbox(&mut self.skip_duplicates, "Skip existing duplicates")
                .changed();
            options_changed |= ui
                .checkbox(&mut self.copy_xmp_sidecars, "Copy matching .XMP sidecars")
                .changed();
            options_changed |= ui
                .checkbox(&mut self.auto_eject, "Auto-eject SD card after import")
                .changed();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("JPG quality: {}%", self.jpg_quality))
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                let mut q = self.jpg_quality as u32;
                if ui
                    .add(egui::Slider::new(&mut q, 50..=100).show_value(false))
                    .changed()
                {
                    self.jpg_quality = q as u8;
                    options_changed = true;
                }
            });
            if options_changed {
                self.persist_settings();
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new("RAW: OM System (.ORF/.ORI), Canon, Nikon, Sony, Fujifilm, Panasonic, Leica, DNG, Pentax, Hasselblad, Phase One, Sigma · Video: MP4, MOV, MTS/M2TS, AVI, MXF")
                    .size(10.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
                    });
            },
        );

        // Fixed footer attribution (never overlaps scrolled content)
        ui.separator();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("By Ben Bristow ·").size(11.0).color(TEXT_MUTED));
            ui.hyperlink_to(
                RichText::new("ben.bristow.me").size(11.0).color(ACCENT_AMBER),
                "https://ben.bristow.me",
            );
        });
    }

    fn render_toolbar(&mut self, ui: &mut egui::Ui) {
        let visible_indices = self.visible_photo_indices();
        let total_visible = visible_indices.len();
        let selected_visible = visible_indices
            .iter()
            .filter(|&&i| self.photos[i].selected)
            .count();
        let raw_count = visible_indices
            .iter()
            .filter(|&&i| self.photos[i].kind == MediaKind::Raw)
            .count();
        let jpg_count = visible_indices
            .iter()
            .filter(|&&i| self.photos[i].kind == MediaKind::Jpg)
            .count();
        let video_count = visible_indices
            .iter()
            .filter(|&&i| self.photos[i].kind == MediaKind::Video)
            .count();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if ui.button("Select All").clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = true;
                }
            }
            if ui.button("None").clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = false;
                }
            }
            if ui.button(format!("RAW ({})", raw_count)).clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = self.photos[i].kind == MediaKind::Raw;
                }
            }
            if ui.button(format!("JPG ({})", jpg_count)).clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = self.photos[i].kind == MediaKind::Jpg;
                }
            }
            if video_count > 0 && ui.button(format!("VID ({})", video_count)).clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = self.photos[i].kind == MediaKind::Video;
                }
            }
            if ui.button("Invert").clicked() {
                for &i in &visible_indices {
                    self.photos[i].selected = !self.photos[i].selected;
                }
            }

            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text("Filter filename / camera / ext…")
                    .desired_width(170.0),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Slider::new(&mut self.thumb_size, 115.0..=260.0).show_value(false))
                    .changed()
                {
                    self.persist_settings();
                }
                ui.label(RichText::new("Size").small().color(TEXT_MUTED));
                ui.separator();
                ui.label(
                    RichText::new(format!("{} / {} selected", selected_visible, total_visible))
                        .small()
                        .color(TEXT_MUTED),
                );
            });
        });
    }

    fn render_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.scanning {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Scanning folder for RAW & JPEG images…")
                            .size(15.0)
                            .color(TEXT_MUTED),
                    );
                });
            });
            return;
        }

        let visible_indices = self.visible_photo_indices();
        if visible_indices.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.0);
                    let msg = if self.source_dir.is_none() {
                        "Select an SD card or folder on the left to preview photos"
                    } else if self.photos.is_empty() {
                        "No supported photos found in this folder"
                    } else {
                        "No photos match the current filter"
                    };
                    ui.label(RichText::new(msg).size(15.0).color(TEXT_MUTED));
                });
            });
            return;
        }

        let card_w = self.thumb_size;
        let card_h = card_w * 0.80 + 48.0;
        let gap = 10.0;
        let avail_w = ui.available_width().max(card_w + gap);
        let cols = ((avail_w + gap) / (card_w + gap)).floor().max(1.0) as usize;

        let mut open_lightbox: Option<usize> = None;
        let mut to_request: Vec<PhotoItem> = Vec::new();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let rows = visible_indices.chunks(cols);
                for row in rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &idx in row {
                    let item = &mut self.photos[idx];
                    let id = item.id;
                    let is_selected = item.selected;

                    let frame_fill = if is_selected {
                        BG_CARD_SELECTED
                    } else {
                        BG_CARD
                    };
                    let frame_stroke = if is_selected {
                        Stroke::new(1.5_f32, ACCENT_AMBER)
                    } else {
                        Stroke::new(1.0_f32, BORDER_SUBTLE)
                    };

                    let inner_w = (card_w - 12.0).max(80.0);
                    let thumb_h = (inner_w * 0.68).round();

                    let resp = egui::Frame::NONE
                        .fill(frame_fill)
                        .stroke(frame_stroke)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.set_height(card_h - 12.0);
                                ui.spacing_mut().item_spacing.y = 4.0;

                                // Thumbnail area
                                let (rect, img_resp) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, thumb_h),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(5),
                                    Color32::from_rgb(16, 17, 20),
                                );

                                match self.thumbs.get(&id) {
                                    Some(Some(tex)) => {
                                        let img_size = tex.size_vec2();
                                        let scale = (rect.width() / img_size.x)
                                            .min(rect.height() / img_size.y);
                                        let draw_size = img_size * scale;
                                        let draw_rect =
                                            egui::Rect::from_center_size(rect.center(), draw_size);
                                        ui.painter().image(
                                            tex.id(),
                                            draw_rect,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }
                                    Some(None) => {
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            format!("{} preview\nunavailable", item.ext_badge),
                                            FontId::proportional(11.0),
                                            TEXT_MUTED,
                                        );
                                    }
                                    None => {
                                        to_request.push(item.clone());
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            &item.ext_badge,
                                            FontId::proportional(14.0),
                                            Color32::from_rgb(90, 96, 108),
                                        );
                                    }
                                }

                                // Format badge (top-right)
                                let badge_color = match item.kind {
                                    MediaKind::Raw => BADGE_RAW,
                                    MediaKind::Jpg => BADGE_JPG,
                                    MediaKind::OtherImage => BADGE_OTHER,
                                    MediaKind::Video => BADGE_VIDEO,
                                };
                                let badge_w = if item.ext_badge.len() >= 4 { 42.0 } else { 37.0 };
                                let badge_rect = egui::Rect::from_min_size(
                                    egui::pos2(rect.right() - badge_w - 5.0, rect.top() + 5.0),
                                    Vec2::new(badge_w, 17.0),
                                );
                                ui.painter().rect_filled(
                                    badge_rect,
                                    CornerRadius::same(4),
                                    badge_color.gamma_multiply(0.92),
                                );
                                ui.painter().text(
                                    badge_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    &item.ext_badge,
                                    FontId::proportional(9.5),
                                    Color32::WHITE,
                                );

                                // Duplicate badge (bottom-left)
                                if item.is_duplicate {
                                    let dup_rect = egui::Rect::from_min_size(
                                        egui::pos2(rect.left() + 5.0, rect.bottom() - 22.0),
                                        Vec2::new(62.0, 17.0),
                                    );
                                    ui.painter().rect_filled(
                                        dup_rect,
                                        CornerRadius::same(4),
                                        Color32::from_rgb(36, 98, 60).gamma_multiply(0.92),
                                    );
                                    ui.painter().text(
                                        dup_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "IMPORTED",
                                        FontId::proportional(8.8),
                                        Color32::WHITE,
                                    );
                                }

                                if img_resp.double_clicked() {
                                    open_lightbox = Some(id);
                                } else if img_resp.clicked() {
                                    item.selected = !item.selected;
                                }

                                // Bottom metadata row (strictly horizontal inside vertical card)
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.checkbox(&mut item.selected, "");
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&item.file_name)
                                                .size(11.0)
                                                .color(TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .small_button("View")
                                            .on_hover_text("Large Preview")
                                            .clicked()
                                        {
                                            open_lightbox = Some(id);
                                        }
                                    });
                                });

                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        item.capture_date.format("%Y-%m-%d"),
                                        human_bytes(item.size_bytes)
                                    ))
                                    .size(9.8)
                                    .color(TEXT_MUTED),
                                );
                            });
                        });

                    let _ = resp;
                }
            });
                    ui.add_space(gap);
                }
            });

        for req in to_request {
            self.request_thumbnail(&req, ctx);
        }

        if let Some(id) = open_lightbox {
            self.lightbox_photo_id = Some(id);
            if let Some(item) = self.photos.iter().find(|p| p.id == id).cloned() {
                self.request_lightbox_image(&item, ctx);
            }
        }
    }

    fn render_bottom_bar(&mut self, ui: &mut egui::Ui) {
        let selected_count = self
            .photos
            .iter()
            .filter(|p| p.selected && self.type_filter.matches(p.kind))
            .count();
        let selected_image_count = self
            .photos
            .iter()
            .filter(|p| {
                p.selected && self.type_filter.matches(p.kind) && p.kind != MediaKind::Video
            })
            .count();
        let selected_video_count = selected_count.saturating_sub(selected_image_count);
        let selected_bytes: u64 = self
            .photos
            .iter()
            .filter(|p| p.selected && self.type_filter.matches(p.kind))
            .map(|p| p.size_bytes)
            .sum();

        ui.horizontal(|ui| {
            // Left: progress bar or ready summary
            let right_reserve = if self.copy_state.active { 130.0 } else { 290.0 };
            let bar_width = (ui.available_width() - right_reserve).max(180.0);
            ui.vertical(|ui| {
                ui.set_width(bar_width);
                ui.set_max_width(bar_width);
                if self.copy_state.active {
                    let frac = if self.copy_state.bytes_total > 0 {
                        (self.copy_state.bytes_done as f32 / self.copy_state.bytes_total as f32)
                            .clamp(0.0, 1.0)
                    } else if self.copy_state.total_files > 0 {
                        self.copy_state.completed_files as f32 / self.copy_state.total_files as f32
                    } else {
                        0.0
                    };

                    let eta = if self.copy_state.bytes_done > 0 && self.copy_state.elapsed_secs > 0.5
                    {
                        let rate = self.copy_state.bytes_done as f32 / self.copy_state.elapsed_secs;
                        let rem = self
                            .copy_state
                            .bytes_total
                            .saturating_sub(self.copy_state.bytes_done) as f32;
                        let secs = (rem / rate.max(1.0)).ceil() as u32;
                        format!("ETA {}s", secs)
                    } else {
                        "Calculating…".to_string()
                    };

                    let bar = egui::ProgressBar::new(frac)
                        .show_percentage()
                        .fill(ACCENT_AMBER)
                        .animate(true);
                    ui.add(bar);
                    ui.label(
                        RichText::new(format!(
                            "{} {} ({}/{}) · {} / {} · {}",
                            if self.copy_state.is_export {
                                "Exporting"
                            } else {
                                "Copying"
                            },
                            self.copy_state.current_file,
                            self.copy_state.completed_files,
                            self.copy_state.total_files,
                            human_bytes(self.copy_state.bytes_done),
                            human_bytes(self.copy_state.bytes_total),
                            eta
                        ))
                        .size(11.0)
                        .color(TEXT_MUTED),
                    );
                } else if let Some(msg) = &self.copy_state.status_message {
                    let color = if self.copy_state.error_files > 0 {
                        COLOR_ERR
                    } else {
                        COLOR_OK
                    };
                    let frac = if self.copy_state.total_files > 0 {
                        1.0
                    } else {
                        0.0
                    };
                    ui.add(egui::ProgressBar::new(frac).fill(color));
                    ui.label(RichText::new(msg).size(11.5).color(color));
                } else {
                    let unit = if selected_video_count == 0 {
                        "photo"
                    } else if selected_image_count == 0 {
                        "video"
                    } else {
                        "item"
                    };
                    ui.label(
                        RichText::new(format!(
                            "Ready to import {} {}{} ({})",
                            selected_count,
                            unit,
                            if selected_count == 1 { "" } else { "s" },
                            human_bytes(selected_bytes)
                        ))
                        .size(12.5)
                        .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!("Destination: {}", self.dest_dir.to_string_lossy()))
                            .size(10.8)
                            .color(TEXT_MUTED),
                    );
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.copy_state.active {
                    let cancel_btn = egui::Button::new(
                        RichText::new("Cancel").color(Color32::WHITE).strong(),
                    )
                    .fill(COLOR_ERR)
                    .min_size(Vec2::new(110.0, 36.0));
                    if ui.add(cancel_btn).clicked() {
                        if let Some(flag) = &self.copy_cancel {
                            flag.store(true, Ordering::Relaxed);
                        }
                    }
                } else {
                    let enabled = selected_count > 0;
                    let import_btn = egui::Button::new(
                        RichText::new(format!("Import {}", selected_count))
                            .size(14.0)
                            .strong()
                            .color(if enabled { BG_DARK } else { TEXT_MUTED }),
                    )
                    .fill(if enabled {
                        ACCENT_AMBER
                    } else {
                        ACCENT_AMBER_DIM.gamma_multiply(0.35)
                    })
                    .min_size(Vec2::new(132.0, 38.0));
                    if ui.add_enabled(enabled, import_btn).clicked() {
                        self.start_import();
                    }

                    ui.add_space(6.0);

                    let export_enabled = selected_image_count > 0;
                    let export_btn = egui::Button::new(
                        RichText::new("Export JPGs")
                            .size(13.0)
                            .color(if export_enabled {
                                TEXT_PRIMARY
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .fill(BG_CARD)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if export_enabled {
                            ACCENT_AMBER
                        } else {
                            BORDER_SUBTLE
                        },
                    ))
                    .min_size(Vec2::new(124.0, 38.0));
                    if ui
                        .add_enabled(export_enabled, export_btn)
                        .on_hover_text("Export selected photos as JPG files into a chosen folder (videos skipped)")
                        .clicked()
                    {
                        if let Some(dir) = rfd::FileDialog::new()
                            .set_title("Choose folder for exported JPGs")
                            .pick_folder()
                        {
                            self.start_export_jpgs(dir);
                        }
                    }
                }
            });
        });
    }

    fn render_lightbox(&mut self, ctx: &egui::Context) {
        let Some(photo_id) = self.lightbox_photo_id else {
            return;
        };
        let visible = self.visible_photo_indices();
        let pos_in_vis = visible.iter().position(|&i| self.photos[i].id == photo_id);

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.lightbox_photo_id = None;
            return;
        }
        if let Some(pos) = pos_in_vis {
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && pos > 0 {
                let next_id = self.photos[visible[pos - 1]].id;
                self.lightbox_photo_id = Some(next_id);
                let item = self.photos[visible[pos - 1]].clone();
                self.request_lightbox_image(&item, ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) && pos + 1 < visible.len() {
                let next_id = self.photos[visible[pos + 1]].id;
                self.lightbox_photo_id = Some(next_id);
                let item = self.photos[visible[pos + 1]].clone();
                self.request_lightbox_image(&item, ctx);
                return;
            }
        }

        let Some(idx) = self.photos.iter().position(|p| p.id == photo_id) else {
            self.lightbox_photo_id = None;
            return;
        };
        let item_clone = self.photos[idx].clone();
        let dest_preview =
            destination_path_for(&item_clone, &self.dest_dir, self.template, &self.event_name);

        let mut close = false;
        let mut step: Option<isize> = None;

        egui::Window::new(format!("Preview — {}", item_clone.file_name))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size(Vec2::new(780.0, 560.0))
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    let preview_h = (ui.available_height() - 90.0).max(240.0);
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), preview_h),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(12, 13, 16));

                    let tex_opt = self
                        .lightbox_tex
                        .as_ref()
                        .filter(|(id, _)| *id == photo_id)
                        .map(|(_, t)| t)
                        .or_else(|| self.thumbs.get(&photo_id).and_then(|o| o.as_ref()));

                    if let Some(tex) = tex_opt {
                        let img_size = tex.size_vec2();
                        let scale = (rect.width() / img_size.x)
                            .min(rect.height() / img_size.y)
                            .min(1.0);
                        let draw_size = img_size * scale;
                        let draw_rect = egui::Rect::from_center_size(rect.center(), draw_size);
                        ui.painter().image(
                            tex.id(),
                            draw_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "Loading high-resolution preview…",
                            FontId::proportional(14.0),
                            TEXT_MUTED,
                        );
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.photos[idx].selected, "Selected for import");
                        ui.separator();
                        let cam = item_clone.camera_model.as_deref().unwrap_or(item_clone.brand);
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {} · {}",
                                item_clone.ext_badge,
                                cam,
                                item_clone.capture_date.format("%Y-%m-%d %H:%M"),
                                human_bytes(item_clone.size_bytes)
                            ))
                            .size(11.5)
                            .color(TEXT_MUTED),
                        );
                    });
                    ui.label(
                        RichText::new(format!("Dest: {}", dest_preview.to_string_lossy()))
                            .size(11.0)
                            .color(ACCENT_AMBER),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("< Previous").clicked() {
                            step = Some(-1);
                        }
                        if ui.button("Next >").clicked() {
                            step = Some(1);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Close (Esc)").clicked() {
                                close = true;
                            }
                        });
                    });
                });
            });

        if close {
            self.lightbox_photo_id = None;
        } else if let (Some(delta), Some(pos)) = (step, pos_in_vis) {
            let new_pos = pos as isize + delta;
            if new_pos >= 0 && (new_pos as usize) < visible.len() {
                let next_item = self.photos[visible[new_pos as usize]].clone();
                self.lightbox_photo_id = Some(next_item.id);
                self.request_lightbox_image(&next_item, ctx);
            }
        }
    }

    fn render_about(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        if self.about_icon_tex.is_none() {
            if let Ok(img) = image::load_from_memory(crate::APP_ICON_PNG) {
                let resized = img.resize(256, 256, image::imageops::FilterType::Lanczos3);
                let rgba = resized.to_rgba8();
                let color_img = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                self.about_icon_tex = Some(ctx.load_texture(
                    "about_app_icon",
                    color_img,
                    TextureOptions::LINEAR,
                ));
            }
        }
        let mut open = true;
        egui::Window::new("About Lightroom Import")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &self.about_icon_tex {
                        ui.add_space(6.0);
                        ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(96.0)));
                        ui.add_space(6.0);
                    }
                    ui.label(
                        RichText::new("Lightroom Import")
                            .size(18.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!("Version {} · Native Rust macOS App", env!("CARGO_PKG_VERSION")))
                            .small()
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    ui.label("Created by Ben Bristow");
                    ui.hyperlink_to(
                        RichText::new("https://ben.bristow.me").color(ACCENT_AMBER),
                        "https://ben.bristow.me",
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "Copies JPG, camera RAW photos (OM System .ORF/.ORI, Canon .CR2/.CR3, Nikon .NEF, Sony .ARW, Fujifilm .RAF, Panasonic .RW2, Leica, DNG, Pentax, Hasselblad, Phase One, Sigma), and camera video clips (.MP4, .MOV, .MTS/.M2TS, .AVI, .MXF) into a Lightroom Classic-style date folder structure.",
                        )
                        .size(11.5)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(8.0);
                });
            });
        if !open {
            self.show_about = false;
        }
    }
}

impl eframe::App for ImporterApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);

        egui::SidePanel::left("sidebar")
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .inner_margin(Margin::symmetric(14, 12))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                self.render_sidebar(ui, ctx);
            });

        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                self.render_bottom_bar(ui);
            });

        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .inner_margin(Margin::symmetric(14, 10))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                self.render_toolbar(ui);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_DARK)
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.render_grid(ui, ctx);
            });

        self.render_lightbox(ctx);
        self.render_about(ctx);
    }
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(10.5)
            .strong()
            .color(TEXT_MUTED),
    );
}

fn apply_darkroom_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_DARK;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = ACCENT_AMBER.gamma_multiply(0.32);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_AMBER);
    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(46, 50, 58);
    visuals.widgets.active.bg_fill = Color32::from_rgb(56, 61, 70);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);
}
