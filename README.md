# NewPdf

Native macOS (Apple Silicon / Metal) Sioyek-style PDF viewer built with **Rust**, **GPUI** (`runtime_shaders`), and **PDFium** (`pdfium-render`).

## Installation

### 1. Homebrew (macOS Apple Silicon — Recommended)

```bash
brew tap Newtowned/newpdf https://github.com/Newtowned/NewPdf
brew install --cask --no-quarantine newpdf
```

To upgrade later:

```bash
brew upgrade --cask newpdf
```

*(If you ran `brew install --cask newpdf` without `--no-quarantine` and macOS blocks the first launch, run `xattr -cr /Applications/NewPdf.app`.)*

### 2. Prebuilt macOS App (GitHub Releases)

1. Download `NewPdf-0.1.1-macos-arm64.zip` from [GitHub Releases](https://github.com/Newtowned/NewPdf/releases/latest).
2. Unzip `NewPdf.app` into `/Applications/`.
3. Remove the quarantine attribute if prompted by Gatekeeper:

```bash
xattr -cr /Applications/NewPdf.app
```

### 3. Build from Source

Requires Rust (`rustc >= 1.88`) and macOS Apple Silicon:

```bash
git clone https://github.com/Newtowned/NewPdf.git
cd NewPdf
./scripts/fetch-pdfium.sh
cargo run
```

To build a standalone `.app` bundle (with native menu bar, icon, and embedded `libpdfium.dylib`):

```bash
./scripts/bundle-macos.sh
open dist/NewPdf.app
# Optional: install into /Applications
cp -R dist/NewPdf.app /Applications/
```

Verify PDFium loading and page rendering without opening a window:

```bash
cargo run -- --check samples/demo.pdf
```

## Keybindings

| Key | Action |
| --- | --- |
| `Shift+O` / `Cmd+O` | Open PDF via native macOS file picker |
| `o` | Open recent documents switcher (with live filter & `1`–`9` quick open) |
| `Tab` | Instantly switch to previous recent PDF at its saved position |
| `Click & drag` / `2x` / `3x` | Select text (drag, word, or line) |
| `Cmd+C` / `y` / `Esc` | Copy selected text / clear selection |
| `Cmd+P` | Print current PDF (native macOS print dialog) |
| `j` / `↓` | Scroll down continuously (`scroll_step_px`) |
| `k` / `↑` | Scroll up continuously (`scroll_step_px`) |
| `h` / `l` | Pan left / right when zoomed in |
| `d` / `Space` / `PageDown` | Scroll down by half viewport |
| `u` / `Shift+Space` / `PageUp` | Scroll up by half viewport |
| `n` / `→` | Jump to next page |
| `p` / `←` | Jump to previous page |
| `g` / `Home` | Jump to first page |
| `G` (`Shift+g`) / `End` | Jump to last page |
| `t` | Open searchable Table of Contents |
| `=` | Fit current page to full viewport width |
| `+` / `Cmd+=` | Zoom in |
| `-` / `Cmd+-` | Zoom out |
| `0` / `Cmd+0` | Reset zoom to `default_zoom` |
| `i` | Toggle dark mode |
| `r` | Reload configuration file |
| `Cmd+R` | Open configuration file in your editor |
| `:` | Open searchable Command Palette (shows all actions & keybinds) |
| `?` | Show all keyboard shortcuts |
| `Cmd+H` / `Cmd+Option+H` | Hide NewPdf / Hide other apps |
| `Cmd+M` / `Cmd+W` | Minimize / Close window |
| `q` / `Cmd+Q` | Save position and quit |
| Trackpad / `Cmd+Scroll` | Smooth pan / zoom |

## Configuration & History

- Preferences live in `~/.config/newpdf/config.toml` (override with `NEWPDF_CONFIG`). Edit any setting and press `r` to reload live:

```toml
default_zoom = 1.0
zoom_step = 1.15
scroll_step_px = 140.0
half_page_factor = 0.5
wheel_speed = 1.0
page_gap_px = 16.0
dark_mode = false
dark_bg_hex = "#18181b"
dark_fg_hex = "#e4e4e7"
window_width = 1100.0
window_height = 850.0
cache_pages = 24
lcd_text = false
# Optional custom editor command for Cmd+R (e.g. "zed", "code", "open")
# editor = "zed"
```

- Recent PDFs and exact reading positions (`scroll_x`, `scroll_y`, `zoom`, `page_index`) are saved automatically in `~/.config/newpdf/history.json` (override with `NEWPDF_HISTORY`).
- App icon assets live in `assets/icon.png` and `assets/NewPdf.icns` (applied live to the macOS Dock on launch).
