# convy

A local desktop image resizer and format converter built with Rust, [gpui-ce](https://crates.io/crates/gpui-ce), and ImageMagick.

## Features

- Drag and drop images or folders, or pick multiple files via the file dialog
- Supports PNG, JPG, WebP, AVIF, GIF, BMP, TIFF, HEIC, SVG, ICO, and JXL inputs
- Aspect-ratio-preserving resolution presets (Original, 4K, 1440p, 1080p, 720p, 800x600, 1080x1080) plus custom width/height
- Convert output to PNG, JPG, WebP, AVIF, or keep the original format
- Batch queue with editable per-file output names and configurable output directory

## Requirements

- Rust (edition 2024)
- ImageMagick (`magick` or `convert` available in `PATH`)

On Ubuntu/Debian:

```bash
sudo apt install imagemagick
```

## Build & Run

```bash
cargo run
```

Release build:

```bash
cargo build --release
```

Run tests:

```bash
cargo test
```

## Linux Taskbar Icon (GNOME Wayland)

GNOME Wayland resolves window icons via a `.desktop` entry matching the app's `app_id` (`convy`). To show `media/icon.png` in the dock, create `~/.local/share/applications/convy.desktop`:

```ini
[Desktop Entry]
Type=Application
Name=convy
Comment=local image resizer and converter
Exec=/path/to/convy
Icon=/path/to/convy/media/icon.png
Terminal=false
Categories=Graphics;Utility;
StartupWMClass=convy
```
