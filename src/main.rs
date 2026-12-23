mod app;
mod copier;
mod formats;
mod metadata;
mod scanner;

use app::ImporterApp;

pub(crate) const APP_ICON_PNG: &[u8] = include_bytes!("../assets/AppIcon_1024.png");

fn load_app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?;
    let resized = img.resize(256, 256, image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Lightroom Import")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([860.0, 560.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Lightroom Import",
        native_options,
        Box::new(|cc| Ok(Box::new(ImporterApp::new(cc)))),
    )
}
