# AGENTS.md

Guidelines for AI coding agents working on **Lightroom Import** (native Rust macOS app by Ben Bristow — `ben.bristow.me`).

## Project Overview

A single-binary native Rust (`eframe` / `egui`) macOS desktop app that copies JPG and camera RAW photos (including OM System `.ORF`/`.ORI`) from SD cards into a Lightroom Classic-style date folder structure, packaged as a drag-to-Applications `.dmg`.

## Repository Layout

| Path | Purpose |
| --- | --- |
| `src/main.rs` | Entry point, window config, embedded Dock icon (`with_icon`) |
| `src/app.rs` | `eframe::App` UI: sidebar, volume rows, thumbnail grid, lightbox modal, bottom progress bar |
| `src/formats.rs` | RAW/image/video extension classifier, Lightroom folder templates, unit tests |
| `src/metadata.rs` | EXIF date/orientation parsing (`kamadak-exif`), embedded JPEG extraction, macOS `sips` fallback, QuickLook video thumbnails (`qlmanage`), JPG export helper |
| `src/scanner.rs` | `/Volumes` SD card detection (filtering system volumes), recursive scan, settings persistence, `diskutil eject` helpers |
| `src/copier.rs` | Background atomic copy worker (`.part` temp file + rename), parallel `rayon` JPG export worker, XMP sidecar copy, progress/cancel |
| `Casks/lightroom-import.rb` | Homebrew cask (auto-updated by `.github/workflows/release.yml`) |
| `scripts/generate_assets.swift` | Swift/CoreGraphics generator for `AppIcon_1024.png` and `dmg_background.png` |
| `scripts/package_dmg.sh` | Builds `.icns`, release binary, `.app` bundle, ad-hoc signature, and compressed `.dmg` |
| `.github/workflows/release.yml` | Auto-versioning release workflow on `main` (Conventional Commits → tag + DMG release) |
| `assets/AppIcon_1024.png` | Tracked in git so `README.md` renders it and `src/main.rs` embeds it via `include_bytes!` |
| `assets/screenshot.jpg` | Tracked screenshot embedded in `README.md` |

## Commands

```bash
# Run unit tests
cargo test

# Build release .app bundle and drag-to-Applications .dmg
./scripts/package_dmg.sh

# Validate shell & workflow scripts
bash -n scripts/package_dmg.sh
/usr/bin/ruby -ryaml -e 'YAML.load_file(".github/workflows/release.yml"); puts "YAML OK"'
```

## Important Gotchas

- **`egui::Frame::show()` inherits parent layout:** Inside `ui.horizontal(...)`, always wrap multi-element card bodies in an explicit `ui.vertical(|ui| { ... })` with fixed `set_width` / `set_max_width`, or widgets will lay out horizontally and wrap text one character per line.
- **Default `egui` font lacks many Unicode symbols:** Avoid glyphs like `→`, `←`, `↻`, `⤢`, `▸`, and `⏏` — they render as `□`. Use plain ASCII text or draw vector shapes with `ui.painter()` (as done for the eject icon).
- **Dock icon on macOS:** `eframe` overrides the bundle's `AppIcon.icns` with its default `e` icon unless `ViewportBuilder::with_icon(...)` is passed at startup (`src/main.rs`). Keep `assets/AppIcon_1024.png` tracked so `include_bytes!` always compiles.
- **Sidebar footer overlap:** Keep the sidebar's middle sections inside a strictly height-bounded `egui::ScrollArea::vertical()` so the pinned `By Ben Bristow · ben.bristow.me` footer never overlaps content when many volumes are mounted.
- **DMG hidden files:** `scripts/package_dmg.sh` hides `.background` and `.fseventsd` with both `chflags hidden` and `SetFile -a V`, disables/clears fsevents logging (`no_log`), and moves them off-screen (`{2000, 2000}`) in Finder layout.
- **Settings persistence:** Stored at `~/Library/Application Support/me.bristow.lightroomimport/settings.txt` (via `dirs::config_dir()`), with fallback migration from legacy `destination.txt`.
- **Eject behavior:** Uses `/usr/sbin/diskutil eject` on a background thread. Auto-eject only runs when an **import** (not JPG export) completes cleanly (`!cancelled && error_files == 0`).
- **Parallel JPG export:** Uses a bounded `rayon` pool (`2..=8` workers) with per-item temp filenames (`.<stem>_<id>.part.jpg`) and a mutex around the final duplicate check + `fs::rename`. Videos (`MediaKind::Video`) are skipped by JPG export.
- **Video thumbnails:** Uses macOS QuickLook (`/usr/bin/qlmanage -t -s <max_dim> -o <tmp_dir>`) with automatic temp-dir cleanup and falls back cleanly to a badge placeholder if unavailable.

## Versioning & Releases

- Do not hardcode versions in UI code — use `env!("CARGO_PKG_VERSION")`.
- `scripts/package_dmg.sh` reads `VERSION` from the environment or `Cargo.toml` and supports `DMG_NAME`.
- Pushing to `main` (non-Markdown changes) triggers `.github/workflows/release.yml`, which bumps semver from Conventional Commits since the last `vX.Y.Z` tag:
  - `BREAKING CHANGE:` or `type!:` → major
  - `feat:` → minor
  - everything else → patch

## Attribution & Style

- Credit **Ben Bristow (`ben.bristow.me`)** in `Cargo.toml`, `Info.plist`, sidebar footer, and About dialog — keep the window title clean as `"Lightroom Import"`.
- Keep changes minimal, avoid unnecessary dependencies, and run `cargo test` with zero warnings before finishing.
- **Always keep `README.md` and `AGENTS.md` updated** whenever adding, changing, or removing features, options, formats, or build/release behavior.
