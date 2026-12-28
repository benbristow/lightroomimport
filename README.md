<p align="center">
  <img src="assets/AppIcon_1024.png" width="128" height="128" alt="Lightroom Import icon" />
</p>

<h1 align="center">Lightroom Import</h1>

<p align="center">
  <a href="https://github.com/benbristow/lightroomimport/actions/workflows/release.yml">
    <img src="https://github.com/benbristow/lightroomimport/actions/workflows/release.yml/badge.svg" alt="Release" />
  </a>
</p>

> **⚠️ WARNING: THIS IS AI SLOP.**
>
> This entire app was vibe-coded by an AI with minimal human supervision. It compiles, it passes two whole unit tests, and it looks surprisingly nice—which should make you *more* suspicious, not less. Back up your SD card before trusting this with photos you care about. Use entirely at your own risk.

A native Rust macOS desktop app that copies JPG and RAW photos from an SD card into a Lightroom Classic-style date folder structure, packaged as a drag-to-Applications `.dmg` with a custom icon.

<p align="center">
  <img src="assets/screenshot.jpg" width="880" alt="Lightroom Import screenshot showing OM System ORF thumbnails" />
</p>

---

## Features (allegedly)

- **SD Card Auto-Detection & Eject:** Scans `/Volumes` (hiding macOS system volumes like `Recovery`), highlights volumes with a `DCIM` folder, auto-refreshes when cards are plugged in or removed, and includes inline manual eject plus optional **Auto-eject SD card after import**.
- **RAW + JPG Support:** Recognizes most camera RAW formats, including:
  - **OM System / Olympus:** `.ORF`, `.ORI`
  - **Canon:** `.CR2`, `.CR3`, `.CRW`
  - **Nikon:** `.NEF`, `.NRW`
  - **Sony:** `.ARW`, `.SR2`, `.SRF`
  - **Fujifilm:** `.RAF`
  - **Panasonic / Lumix:** `.RW2`, `.RAW`
  - **Leica / DNG:** `.RWL`, `.DNG`
  - **Pentax:** `.PEF`, `.PTX`
  - **Hasselblad:** `.3FR`, `.FFF`
  - **Phase One:** `.IIQ`, `.MOS`
  - **Sigma:** `.X3F`
  - **Epson / Minolta / Samsung:** `.ERF`, `.MRW`, `.SRW`
  - Plus `.JPG`/`.JPEG`, `.HEIC`/`.HEIF`, `.TIF`/`.TIFF`, and `.PNG`
- **Video Import Support:** Recognizes common camera video clips (`.MP4`, `.M4V`, `.MOV`, `.MTS`, `.M2TS`, `.AVI`, `.MXF`, `.MPG`, `.MPEG`, `.3GP`, `.MKV`) with macOS QuickLook (`qlmanage`) thumbnails, a `Video Only` filter, `VID (N)` quick-select button, and purple format badges. Videos are automatically skipped by **Export JPGs**.
- **Lightroom Classic-Style Folder Templates:**
  - `YYYY/YYYY-MM-DD` *(default)*
  - `YYYY/MM/YYYY-MM-DD`
  - `YYYY/YYYY-MM/YYYY-MM-DD`
  - `YYYY/YYYY-MM-DD_Event`
  - `YYYY/MM`
- **Image Previews & Selection:** Thumbnail grid with parallel embedded-JPEG extraction (plus macOS `sips` fallback) and QuickLook video previews, adjustable thumbnail size, format filters (`All Media`, `RAW + JPG`, `RAW Only`, `JPG Only`, `Video Only`), search, Select All/None/RAW/JPG/VID/Invert, duplicate (`IMPORTED`) badges, and a lightbox preview modal with arrow-key navigation.
- **Copy Engine & Progress Bar:** Streams files to temporary `.part` files and atomically renames them on completion, optional `.XMP` sidecar copy, duplicate skipping, progress bar with ETA, and a cancel button.
- **Parallel JPG Export:** Export selected photos (RAW, HEIC, TIFF, PNG, or JPG) directly into a chosen folder as `.jpg` files using a bounded `rayon` worker pool (up to 8 threads), macOS `sips` / ImageIO conversion with pure-Rust fallback, configurable **JPG quality (50–100%)**, duplicate skipping, and live progress/cancel.
- **Saved Preferences:** Automatically remembers your destination folder, folder template, file type filter, checkboxes, thumbnail size, and JPG export quality across launches.

## Install

### Homebrew (recommended)

```bash
brew tap benbristow/lightroomimport https://github.com/benbristow/lightroomimport
brew trust benbristow/lightroomimport
brew install --cask lightroom-import
```

Since the app is ad-hoc signed, clear macOS Gatekeeper quarantine after installing (or right-click → **Open** on first launch):

```bash
xattr -dr com.apple.quarantine /Applications/LightroomImport.app
```

### Manual DMG download

1. Download the latest `LightroomImport-<version>.dmg` from [GitHub Releases](../../releases).
2. Open the `.dmg` and drag **Lightroom Import** into **Applications**.
3. Since the app is ad-hoc signed (because AI slop doesn't pay for an Apple Developer certificate), macOS Gatekeeper may complain on first launch—right-click the app and choose **Open** (or run `xattr -dr com.apple.quarantine /Applications/LightroomImport.app`).

## Build Locally (macOS)

Requires Rust (`cargo`), Xcode Command Line Tools (`swift`, `iconutil`, `sips`, `SetFile`), and macOS.

```bash
# Run unit tests
cargo test

# Build release app bundle and drag-to-Applications DMG
./scripts/package_dmg.sh
```

Output lands at `dist/LightroomImport.dmg` (and `dist/LightroomImport.app`).

## Releases & Automatic Versioning

Pushing to `main` triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which:

1. Computes the next semantic version from Conventional Commits since the last `vX.Y.Z` tag (`BREAKING CHANGE:` / `!:` → major, `feat:` → minor, everything else → patch).
2. Runs `cargo test`.
3. Builds `LightroomImport-<version>.dmg` on `macos-latest` and verifies its signature.
4. Tags the commit and publishes a GitHub Release with `SHA256SUMS.txt`.

You can also trigger a release manually from the **Actions** tab and pick `auto`, `patch`, `minor`, or `major`.

## Trademark & Affiliation Disclaimer

This project is an independent, unofficial utility and is **not affiliated with, endorsed by, sponsored by, or connected to Adobe Inc.** in any way. **Adobe** and **Lightroom** (including **Lightroom Classic**) are registered trademarks of Adobe Inc. References to "Lightroom Classic-style" describe only the common date-based folder naming convention (`YYYY/YYYY-MM-DD`).

All other camera manufacturer names and trademarks mentioned above (OM System, Olympus, Canon, Nikon, Sony, Fujifilm, Panasonic, Lumix, Leica, Pentax, Hasselblad, Phase One, Sigma, Epson, Minolta, Samsung) belong to their respective owners and are used solely to describe supported file formats.

## Attribution

By **Ben Bristow** — [https://ben.bristow.me](https://ben.bristow.me)

---

*Once again: this is certified AI slop. Keep your original SD card until you have verified your copies.*
