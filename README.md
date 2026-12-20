<div align="center">

# 📸 SnapBlur

**Ultra-fast ~568 KB pure Rust Windows screenshot, multi-mode blur/redaction, and offline OCR utility.**

<p>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Language-Rust-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows" />
  <a href="https://github.com/yigitforapps-jpg/snapblur/releases"><img src="https://img.shields.io/badge/Portable%20EXE-~568%20KB-10B981?style=for-the-badge" alt="Size" /></a>
  <a href="https://github.com/yigitforapps-jpg/snapblur/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/yigitforapps-jpg/snapblur/ci.yml?style=for-the-badge&label=CI" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=for-the-badge" alt="MIT License" /></a>
  <a href="https://buymeacoffee.com/yegwt"><img src="https://img.shields.io/badge/Buy%20Me%20a%20Coffee-yegwt-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black" alt="Buy Me a Coffee" /></a>
</p>

*No Electron · No WebView · No .NET / external runtime · Single portable `.exe`*

</div>

---

## ✨ Why SnapBlur?

Windows' built-in Snipping Tool is slow to open and lacks proper multi-mode censorship, pixel magnifier, and instant workflow ergonomics. **SnapBlur** is written in 100% pure Rust directly on top of Win32 & WinRT APIs:

- ⚡ **Instant Freeze (<20 ms):** Intercepts `Win + Shift + S` via a low-level keyboard hook (`WH_KEYBOARD_LL`) so SnapBlur launches instead of Windows Snipping Tool (without popping up the Start Menu).
- 🪶 **~568 KB Single Portable File:** Zero installation required, sits quietly in the system tray using minimal RAM.
- 🖥️ **Multi-Monitor & Per-Monitor V2 DPI:** Pixel-accurate capture across mixed-DPI 4K/ultrawide monitor setups.

---

## 🚀 Features

### 1. System-Wide Hotkey Interception
- **`Win + Shift + S`**: Replaces Windows Snipping Tool with SnapBlur (toggleable from the system tray).
- **`Win + Shift + T`**: Launches **Instant Text Copy (OCR)** mode directly — drag over any text on screen and release to copy it to your clipboard.
- **`PrintScreen` (Optional)**: Toggle interception directly from the tray menu.
- **Start with Windows**: One-click `HKCU\...\Run` startup toggle in the tray menu.

### 2. 5 Real-Time Blur & Censorship Engines
All effects run natively on CPU in pure Rust and work with both **Rectangle Region** and **Freehand Brush** tools:

| Key | Mode | Algorithm |
| :---: | :--- | :--- |
| `1` | **Gaussian Blur** | Fast $O(W \times H)$ 3-pass separable box blur approximation |
| `2` | **Mosaic (Pixelate)** | Classic block-averaged censorship |
| `3` | **Frosted Glass** | Deterministic spatial jitter + smoothing pass |
| `4` | **Motion Blur** | Dual-pass directional horizontal motion blur |
| `5` | **Solid Redact** | Irreversible solid dark redaction (`#0F1117`) |

- **Live Intensity / Brush Radius:** Adjust effortlessly with the mouse wheel or `+` / `-`.
- **20-Step Undo / Redo:** `Ctrl + Z` / `Ctrl + Y`.

### 3. Precision Offline OCR (Text Copy) — Upgraded in v0.2.1
- Uses Windows' native offline `Windows.Media.Ocr` engine — zero cloud calls, zero extra model downloads.
- **Interactive Region Selection:** Clicking **`Yazı Kopyala`** (or pressing `O` / `T`) activates the green drag-to-OCR tool so you can highlight the **exact text region** you want inside (or anywhere on) the frozen screen and copy it immediately on mouse release.
- **3-Pass High-Accuracy Pipeline:** Automatically applies **Catmull-Rom bicubic upscaling (up to 4×)**, unsharp edge sharpening, 24 px uniform border padding, and runs **3 OCR passes** (Color Bicubic + Percentile Contrast-Normalized Dark-on-White Paper + Adaptive Otsu Binary), selecting the cleanest text with a built-in quality scorer and bounding-box line sorting!

### 4. 9× Magnifier Loupe & Color Picker (Eyedropper)
- Magnifies the 15×15 pixel area under your cursor by **9×** with an exact center crosshair.
- Displays live **`HEX`**, **`RGB`**, and pixel coordinates.
- Press **`C`** (or click with the `Renk` tool) to copy `#RRGGBB` directly to your clipboard.

### 5. Mini Capture History (Last 15 Captures)
- Stores your last **15 screenshots** in memory as compressed PNGs.
- From the tray right-click menu: copy the latest capture in one click, or reopen any past capture in the editor to add more blur, annotations, or OCR.

### 6. Fast Copy Ergonomics & Annotations
- **Smart Esc-to-Copy (`v0.2.1`):**
  - After selecting a screenshot region, pressing **`Esc`** copies the screenshot directly to your clipboard and closes.
  - **If you also copied text via OCR during the capture**, pressing **`Esc`** copies the **screenshot FIRST** (into Windows Clipboard History `Win+V` & SnapBlur history) and **then copies your OCR text SECOND** so `Ctrl+V` pastes your text while `Win+V` keeps your screenshot right underneath!
  - Use the red `✕` toolbar button to discard without copying (or press `Esc` before selecting an area).
- **Drawing Tools:** Arrow, Rectangle, Freehand Pen, 8 resize handles, and **`Alt + Drag`** to reposition the selection frame.

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Win + Shift + S` | Launch Screenshot & Blur overlay (system-wide) |
| `Win + Shift + T` | Launch **Instant Text Copy (OCR)** mode (system-wide) |
| `F` | Select entire screen |
| `1` – `5` | Switch blur mode (Gaussian / Mosaic / Frosted / Motion / Solid Redact) |
| `Mouse Wheel` / `+` / `-` | Adjust blur intensity (10%–100%) or brush diameter |
| `O` or `T` | Activate **Drag-to-Copy Text (OCR)** region tool |
| `C` | Copy `HEX` color under cursor |
| `L` | Toggle 9× Magnifier Loupe |
| `Alt + Drag` | Reposition the selection rectangle |
| `Ctrl + Z` / `Ctrl + Y` | Undo / Redo (up to 20 steps) |
| `Esc` *(with selection)* / `Enter` / `Ctrl + C` | Copy screenshot to clipboard and close |
| `Ctrl + S` | Save selection as PNG |
| `Right Click` | Reset selection / cancel if none selected |
| `Esc` *(before selection)* | Cancel capture |

---

## 📦 Installation & Usage

### Pre-Built Portable Binary (Recommended)
1. Download `snapblur.exe` from the [Releases](https://github.com/yigitforapps-jpg/snapblur/releases) page.
2. Double-click to run — SnapBlur starts quietly in your system tray.
3. Press **`Win + Shift + S`** to capture & blur, or **`Win + Shift + T`** to copy text straight from your screen.

### Build From Source
Requirements: **Windows 10/11** and **Rust** (`rustup` / `cargo`).

```powershell
git clone https://github.com/yigitforapps-jpg/snapblur.git
cd snapblur
cargo test
cargo build --release
```

The single portable binary is generated at `target\release\snapblur.exe`.

---

## 🏗️ Architecture

```mermaid
flowchart LR
    Hook["hook.rs\nWH_KEYBOARD_LL\nWin+Shift+S / T"] -->|PostMessageW| Main["main.rs\nSingle-Instance Loop"]
    Tray["tray.rs\nSystem Tray & Startup"] --> Main
    Main --> Capture["capture.rs\nBitBlt + PerMonitorV2"]
    Capture --> Overlay["overlay.rs\nDouble-Buffered Win32 UI\nLoupe & Toolbar"]
    Overlay --> Blur["blur.rs\n5 Blur Modes & Brush"]
    Overlay --> Draw["draw.rs\n2D Primitives & ClearType"]
    Overlay --> Ocr["ocr.rs\n3x Upscale + Dark-Mode\nDual-Pass WinRT OCR"]
    Overlay --> Clip["clipboard.rs\nCF_DIB & CF_UNICODETEXT"]
    Overlay --> Hist["history.rs\nLast 15 PNG History"]
```

| Module | Responsibility |
| :--- | :--- |
| `src/main.rs` | Per-Monitor V2 DPI setup, single-instance mutex, Win32 host message loop |
| `src/hook.rs` | `WH_KEYBOARD_LL` interception for `Win+Shift+S`, `Win+Shift+T`, and optional `PrintScreen` |
| `src/capture.rs` | Multi-monitor virtual desktop capture directly into a 32-bit BGRA DIB |
| `src/blur.rs` | Gaussian ($O(n)$ 3-pass), Mosaic, Frosted Glass, Motion Blur, Solid Redact + brush masking |
| `src/ocr.rs` | Up to 3× bilinear upscale, unsharp mask, dark-mode dual-pass inversion & WinRT `Windows.Media.Ocr` |
| `src/overlay.rs` | Double-buffered fullscreen capture/editor overlay, drag-to-OCR tool, 9× loupe, and toolbar |
| `src/draw.rs` | Alpha blending, rounded panels, anti-aliased arrows/lines, and GDI ClearType text |
| `src/clipboard.rs` | `CF_DIB` image and `CF_UNICODETEXT` clipboard output |
| `src/history.rs` | In-memory compressed PNG history (last 15 captures) and file export |
| `src/tray.rs` | Programmatically generated tray icon, history submenu, and startup registry toggle |

---

## ☕ Support

If SnapBlur improves your daily Windows workflow, you can support future open-source tools here:

<a href="https://buymeacoffee.com/yegwt">
  <img src="https://img.shields.io/badge/Buy%20Me%20a%20Coffee-Support%20yegwt-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black" alt="Buy Me a Coffee" />
</a>

---

## 📄 License

Licensed under the [MIT License](LICENSE).
