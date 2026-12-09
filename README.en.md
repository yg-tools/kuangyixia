<div align="center">

<img src="public/app-icon.png" alt="Kuangyixia KYX" width="88" />

# Kuangyixia · 框一下 (KYX)

**A lightweight, fast, 100% offline Windows screenshot tool.**  
Region capture, in-place annotation, pixel magnifier & color picker, scrolling long screenshots, multi-pin overlays, and local OCR — all in a ~1.6 MB native app.

[简体中文](README.md) | **English**

[![Latest Release](https://img.shields.io/github/v/release/yg-tools/kuangyixia?label=Release&color=2563eb)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0078d4)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Installer](https://img.shields.io/badge/Installer-~1.6%20MB-16a34a)](https://github.com/yg-tools/kuangyixia/releases/latest)
[![Privacy](https://img.shields.io/badge/Network-100%25%20Offline-0f766e)](#-privacy--security)
[![License](https://img.shields.io/badge/License-Source--Available%20%C2%B7%20Free%20to%20Use-475569)](LICENSE)

[**Download Windows Installer**](https://github.com/yg-tools/kuangyixia/releases/latest) · [Features](#-key-features) · [Shortcuts](#%EF%B8%8F-default-shortcuts) · [Build from Source](#%EF%B8%8F-build-from-source)

</div>

---

## 📸 Screenshots

### Region Capture · In-Place Annotation · Pixel Magnifier & Color Picker (`F1`)

![Region capture, annotation, and pixel color picker](docs/images/capture-annotate.png)

### Scrolling Long Screenshot with Live Seam Preview (`F2`)

![Scrolling long screenshot and live preview](docs/images/scroll-capture.png)

### Multi-Pin Desktop Overlays · Context Menu · Local Offline OCR (`F3`)

![Multi-pin desktop overlays and offline OCR](docs/images/pin-and-ocr.png)

---

## ✨ Why Kuangyixia?

Many screenshot apps are either bloated with ads and account prompts, or split everyday region capture, scrolling screenshots, pinning, and OCR across multiple tools.

Built with **Rust + Tauri**, **Kuangyixia (KYX)** focuses on speed, clarity, and zero friction:
- **Tiny footprint**: The Windows NSIS installer is only **~1.6 MB**. Runs quietly in the system tray.
- **100% offline & ad-free**: No accounts, no telemetry, no cloud uploads. Official installers are built transparently from public source via GitHub Actions.
- **All-in-one workflow**: Capture, annotate, pick colors, stitch scrolling pages, pin multiple references, and extract text offline in one cohesive flow.

> Note: The in-app UI labels are currently in Simplified Chinese, while shortcuts and visual icons are intuitive to use out of the box.

---

## 🚀 Key Features

### 1. Region Capture & In-Place Annotation (`F1`)
- **Smart window snapping & pixel precision**: Automatic window detection, sharp high-DPI rendering, 8-way resize handles, and 1-physical-pixel arrow-key nudging.
- **9 annotation tools**: Rectangle, ellipse, arrow, freehand pen, multiline text, mosaic blur, numbered step badges, highlighter, and eyedropper — each remembers its own color and stroke width.
- **Instant paste**: Press `Enter` or `Ctrl+C` to copy directly into chat apps, docs, or editors.

### 2. Pixel Crosshair Magnifier & One-Key Color Picker
- Pressing `F1` immediately shows a live pixel grid magnifier following your cursor.
- Press `C` anytime on hover to copy the exact color under the crosshair; press `Shift` to toggle between **HEX** and **RGB**.

### 3. Self-Developed Scrolling Long Screenshot (`F2`)
- **Auto & Manual modes**: Drag over any scrollable area and release to auto-scroll and stitch, or switch to manual wheel scrolling with one click.
- **Live seam preview & undo**: Inspect stitched seams in real time in the side preview window and undo/re-stitch if needed.
- **Direct annotation & OCR on long images**: Annotate or run offline OCR directly on the full stitched image; extra-tall captures can be split into segments for crisp sharing.

### 4. Multiple Floating Pin Windows (`F3`)
- Pin multiple reference images simultaneously on top of other windows.
- Drag to move, scroll to zoom, **`Ctrl + Scroll` to adjust opacity**, and double-click to close.
- **Right-click menu**: Offline OCR, copy, save to folder, **click-through mode** (restore from tray menu), and close all pins.

### 5. 100% Offline Local OCR
- Trigger OCR from the capture toolbar, scrolling capture bar, or any pinned image's context menu. Results open in an editable popup window.
- Includes preprocessing for dark backgrounds, small fonts, and long images. Powered by Windows' built-in `Windows.Media.Ocr` — **zero network requests**.

### 6. Thoughtful Extras
- Customizable global shortcuts with conflict detection.
- Customizable image save folder (defaults to `Pictures\KYX`).
- Silent tray startup and optional launch-at-login.

---

## ⌨️ Default Shortcuts

All shortcuts can be customized via **Tray Icon Right-Click → Settings**:

| Shortcut | Action |
| --- | --- |
| `F1` | Region capture & pixel magnifier (`C` copies color, `Shift` toggles HEX/RGB) |
| `F2` | Scrolling long screenshot (release to auto-scroll; press again to finish & copy) |
| `F3` | Pin clipboard image to desktop (supports multiple pins; `Ctrl+Scroll` changes opacity) |
| `Enter` / `Ctrl+C` | Copy current capture or annotated image to clipboard |
| `Esc` | Cancel current capture |
| `Ctrl+Alt+Q` | Quit application |

---

## 📦 Installation

1. Download the latest Windows x64 installer (e.g. `KYX_0.2.4_x64-setup.exe`) from [**Releases**](https://github.com/yg-tools/kuangyixia/releases/latest).
2. Run the installer and launch **KYX**. It stays in the Windows system tray.
3. Requirements: **Windows 10 / 11 (x64)** with Microsoft Edge WebView2 Runtime (preinstalled on modern Windows).

### FAQ

- **Why does Windows SmartScreen show a warning on first run?**  
  The installer is currently unsigned (no commercial EV code-signing certificate yet). Every release binary is compiled directly from this public repository via GitHub Actions — click **More info → Run anyway**, or build it yourself from source.
- **A shortcut doesn't respond?**  
  Another app may already own that hotkey. Open Settings from the tray icon to rebind it.
- **Seams look off during a scrolling screenshot?**  
  Avoid including sticky headers or fixed footers inside the selection box, or switch to **Manual** mode and scroll in slightly smaller steps so consecutive frames overlap cleanly.

---

## 🔒 Privacy & Security

- **Strictly local**: Capture, stitching, pinning, and OCR run entirely on your machine with zero telemetry or network calls.
- **Clipboard temp files**: When copying images for apps that expect file drops, temporary PNGs are written to `%LOCALAPPDATA%\KYX\clip` and cleaned up automatically when the process exits.
- **Reproducible CI builds**: Official Windows installers are built publicly by [.github/workflows/build.yml](.github/workflows/build.yml).

---

## 🛠️ Build from Source

Prerequisites: Windows x64, Visual Studio C++ Build Tools, Windows SDK, Rust MSVC toolchain (`>= 1.90`), Node.js, and pnpm 12.

```powershell
pnpm install --frozen-lockfile
.\node_modules\.bin\tauri.cmd build --bundles nsis -- --locked
```

The NSIS installer is written to `src-tauri/target/release/bundle/nsis/`. For development, run `pnpm tauri:dev`.

### Run Tests

```powershell
pnpm test:frontend
pnpm build
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
python -m pip install -r algo/requirements.txt
python -m unittest discover -s algo -p test_regressions.py
python algo/stitch_demo.py
```

---

## 📄 License

**Kuangyixia** is **source-available and free to use** for personal use, internal business workflows, and commercial content creation. You may modify the software and freely redistribute the original or modified versions (with the license text and copyright notice intact).

Commercial resale, paid distribution, or bundling as part of a paid product/service requires separate written authorization. See [LICENSE](LICENSE) (Chinese authoritative text) and [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) for details.
