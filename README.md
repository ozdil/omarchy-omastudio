# OmaStudio

**OmaStudio: The Complete Medium Format RAW Editor for Omarchy**

OmaStudio is a non-destructive RAW editor for Omarchy Linux. It develops RAW files with its own engine, written in Rust, and runs natively on Wayland and Hyprland. Fujifilm GFX and X, Hasselblad, Phase One, Leaf, Mamiya and Pentax 645 files get dedicated support.

[English](README.md) • [Türkçe](README.tr.md) • [User guide and technologies in 30 languages](docs/README.md)

[![CI](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ozdil/omarchy-omastudio?sort=semver)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: Omarchy](https://img.shields.io/badge/Platform-Omarchy%20%7C%20Arch%20Linux-1793d1.svg)](https://omarchy.org)
[![Engine: Rust 2024](https://img.shields.io/badge/Engine-Rust%202024-dea584.svg)](Cargo.toml)
[![UI: Qt 6](https://img.shields.io/badge/UI-Qt%206%20%7C%20Wayland-41cd52.svg)](app/)

![OmaStudio with a Fujifilm GFX 50R photo](docs/images/main-essentials.webp)

---

## Documentation

| | |
| :--- | :--- |
| [User guide](docs/guide/en.md) | Installation, the window, every panel and tool, export, cloud accounts, AI, shortcuts, command line |
| [Technologies](docs/technology/en.md) | What OmaStudio is built on, why each part was chosen, licences, architecture diagram |
| [All languages](docs/README.md) | The user guide and technologies page in 30 languages (the interface itself is available in 50 languages) |
| [Changelog](CHANGELOG.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) | |

---

## Features

| Area | What OmaStudio provides |
| :--- | :--- |
| **RAW development** | Own demosaicing for X-Trans and Bayer sensors on linear light, with the camera's colour matrix and black levels from the file. Demosaicing, point operations and halo-aware row-striped local filters (up to 150 MP) run on the GPU through Vulkan (NVIDIA x86_64 and N1/N1X/GB10, AMD, Intel, Apple Silicon Honeykrisp, Qualcomm Snapdragon X1/X2 Turnip) or OpenGL ES, with a pre-flight Vulkan safety probe, matching CPU path, automatic APU benchmarking and 8 GiB low-memory VRAM tuning. LibRaw 0.22 unpacks the sensor data. |
| **Medium format** | 16-bit pipeline from sensor to export. Hasselblad 3FR/FFF default crop, Phase One and Leaf IIQ/MOS sensor calibration, Mamiya MEF and Pentax 645 PEF, flat-field (LCC) correction and 4-shot multi-shot merge. |
| **Fujifilm** | Photos open with the recipe they were shot with (film simulation, tone, colour, grain, Color Chrome, white balance shift, dynamic range including D-Range Priority) and at the brightness of the camera's JPEG. Camera lens corrections for XF, XC and GF lenses. Recipe library with X RAW Studio profiles (.FP1/.FP2/.FP3) and text recipes. Custom settings C1–C7 read and written over USB, in-camera RAW conversion, GFX Pixel Shift merged to DNG. |
| **Editing** | White balance, tone, presence, point and RGB tone curves, colour mixer, three-way colour grading, channel mixer, 3D LUTs, detail and optics, perspective, film grain, crop and straighten. |
| **Local work** | Linear, radial, luminance, colour and brush masks, AI subject and sky masks, add/subtract/intersect parts; heal and clone spots. |
| **Colour management** | Little CMS 2 with sRGB, Display P3, Adobe RGB, ProPhoto RGB, Rec. 2020, ACEScg and your own ICC profiles; gamut compression, ACES tone curve, soft proofing with gamut warning. |
| **Viewing** | Zoom to 100% at any display scale, loupe, focus peaking, compare, before/after, histogram, waveform, RGB parade and vectorscope with clipping warnings. |
| **History** | Named history steps, snapshots, versions A–D per photo, copy/paste of edits, XMP sidecars for Lightroom, Capture One, darktable and digiKam. |
| **Library** | Folders and an indexed SQLite (WAL) catalog with star ratings, pick/reject flags and colour labels. Edits live in a sidecar next to the photo; the original is never modified. |
| **Export** | JPEG, PNG, TIFF, WebP, AVIF, HEIF, JPEG XL and OpenEXR with an embedded ICC profile, resizing, output sharpening for social media, watermarks, batch export and upload to a cloud account. |
| **Cloud** | Google Drive, OneDrive, Dropbox, Box, pCloud and Yandex Disk through rclone, GitHub through the GitHub CLI; secrets stay in the keyring. |
| **AI** | Edit assistant and AI chat through Omarchy's default agent (`local`, Claude Code or Codex with multi-account dispatch), Omarchy Local Models (`omarchy-local`, including Tailscale shared models), Ollama, LM Studio or a cloud provider. AI masks run on the computer with ONNX Runtime (CUDA, TensorRT, TensorRT-RTX, ROCm, MIGraphX, OpenVINO, QNN, WebGPU or CPU). |
| **Automation** | JSON command line, a control socket for the open window and a Model Context Protocol server for AI agents. |
| **Omarchy** | Follows the active Omarchy theme, font, Hyprland rounding, `Setup > Region > Formats` and system language live (50 languages matching Omarchy v4.6, including Serbian Cyrillic and right-to-left layout for Arabic, Hebrew, Persian and Urdu). Includes a symlink-free bar plugin, Folio/Omaview integration and a themed Papercraft SVG icon template. |

---

## Screenshots

| Pro mode and tone curve | Colour grading | Masks |
| :---: | :---: | :---: |
| ![](docs/images/pro-curve.webp) | ![](docs/images/pro-grading.webp) | ![](docs/images/masks.webp) |
| **Heal and clone** | **Soft proof** | **Export** |
| ![](docs/images/heal-clone.webp) | ![](docs/images/soft-proof.webp) | ![](docs/images/export.webp) |
| **Focus peaking** | **Compare** | **Hasselblad CFV-50c** |
| ![](docs/images/focus-peaking.webp) | ![](docs/images/compare.webp) | ![](docs/images/hasselblad.webp) |
| **Catppuccin Latte** | **Gruvbox** | **Rosé Pine** |
| ![](docs/images/theme-catppuccin-latte.webp) | ![](docs/images/theme-gruvbox.webp) | ![](docs/images/theme-rose-pine.webp) |

The screenshots use Fujifilm GFX 50R and Hasselblad CFV-50c sample files from [raw.pixls.us](https://raw.pixls.us) (CC0).

---

## Architecture

The window, `omastudio-app` (Qt 6 / QML with a Rust host through cxx-qt), and the engine, `omastudio-engine` (Rust), are separate processes that talk JSON lines over stdin/stdout. The window never decodes a photo itself, so a crash or hang in decoding cannot take the interface with it, and the same engine serves the command line, scripts and AI agents. See [Technologies](docs/technology/en.md) for the full diagram and the reasons behind each choice.

```mermaid
flowchart LR
    A["RAW sensor data (LibRaw)"] --> B["Black level and white balance (linear)"]
    B --> C["Demosaic X-Trans / Bayer (GPU or CPU)"]
    C --> D["Camera matrix to working space"]
    D --> E["Exposure, tone, colour, film simulation (GPU or CPU)"]
    E --> F["Detail, masks, retouch, grain, lens (GPU or CPU)"]
    F --> G["Little CMS 2 and encoders"]
```

---

## Installation

Requirements: Omarchy (Arch Linux) with Wayland and Hyprland; `libraw` 0.22 or newer (track `0.22.4+` for CVE-2026-135177), `lcms2`, `sqlite`, `qt6-base`, `qt6-declarative`, `qt6-wayland` and `qt6-svg` 6.12 or newer, and `xdg-desktop-portal`. Optional packages and GPU drivers are listed below and in the [user guide](docs/guide/en.md#1-installation).

### Linux GPU & AI driver support

| Hardware | Vulkan compute driver | Local AI masks (ONNX Runtime) |
| :--- | :--- | :--- |
| **NVIDIA RTX 20–50** (`x86_64`, Turing–Blackwell) | `nvidia-open` + `nvidia-utils` (R590–R615+) | `onnxruntime-cuda` / `onnxruntime-opt-cuda` (CUDA, TensorRT, TensorRT-RTX) |
| **NVIDIA GTX 900/10xx** (`x86_64`, Maxwell/Pascal) | AUR `nvidia-580xx-dkms` + `nvidia-580xx-utils`, or Mesa NVK (`vulkan-nouveau`) | `onnxruntime` (CPU / WebGPU) |
| **AMD Radeon** (`x86_64`, RDNA 2–4 & Strix Halo APU) | `vulkan-radeon` (Mesa RADV) | `onnxruntime-rocm` / `onnxruntime-opt-rocm` (ROCm / MIGraphX) |
| **Intel Arc & Core Ultra** (`x86_64`, Xe / Xe2 / Xe3) | `vulkan-intel` (Mesa ANV, Linux `xe` KMD) | OpenVINO Runtime (Intel NPU / GPU / CPU) |
| **NVIDIA N1 / N1X & GB10** (`aarch64`: Dell XPS 16 N1X, ASUS ProArt P14 N1X, Lenovo Pro 9 15N1X11, HP OmniBook X 14, DGX Spark) | `linux-omarchy-nvidia-open` + `nvidia-utils` on BIOS ≥ 1.0 (unified-memory Blackwell GPU); automatic crash-free fallback on BIOS `0.x` (`simpledrm`) | `onnxruntime-cuda` (CUDA / TensorRT on BIOS ≥ 1.0); safe CPU fallback on BIOS `0.x` |
| **Qualcomm Snapdragon X1 (Hamoa/Purwa) & X2 (Glymur/Mahua/Kalambo)** (`aarch64`) | `vulkan-freedreno` (Mesa Turnip) + `qcom-firmware-extract` (`linux-firmware-qcom`) | QNN (`libQnnHtp.so` on Hexagon NPU) with safe automatic fallback to WebGPU / XNNPACK / CPU (`onnxruntime`) |
| **Apple Silicon M1–M3 / Neo** (`aarch64-apple`, `omarchy-mac`) | `vulkan-asahi` (Mesa Honeykrisp) + wide-gamut EDID, with safe fallback when DMA-BUF extensions are unavailable | `onnxruntime` (CPU / XNNPACK / WebGPU) |
| **Generic `aarch64`** (Raspberry Pi 4/5, ARM VMs & servers) | Pre-flight Vulkan + DMA-BUF extension probe with safe automatic fallback (`memfd` / OpenGL ES / software); automatic 8 GiB low-memory VRAM cap (`96 MiB`) | `onnxruntime` (CPU / XNNPACK) |

**ARM64 & unified-memory safety:** Before Qt 6 creates a Vulkan device, OmaStudio runs a dynamic `libvulkan.so.1` pre-flight check for a hardware Vulkan adapter and all five DMA-BUF/SYNC_FD extensions; when any are unavailable (such as N1X pre-release BIOS `0.x` `simpledrm`, Snapdragon prior to `qcom-firmware-extract`, Raspberry Pi 4/5 or software-rendering sessions), it falls back cleanly to Vulkan + `memfd`, OpenGL ES or CPU without crashing. On 8 GiB hosts (`<= 9216 MiB`), persistent per-stage VRAM pool caching automatically tightens from `160 MiB` to `96 MiB` (with 4 s idle eviction), and unified-memory accounting includes `/proc/meminfo` `GPUReclaim`.

Useful runtime controls: `OMASTUDIO_GPU=off|software`, `OMASTUDIO_GPU_STAGES=on|off`, `OMASTUDIO_GPU_DEVICE=<index|name>`, `OMASTUDIO_GPU_TIMEOUT_MS=<ms>`, `OMASTUDIO_PREVIEW_MODE=auto|dmabuf|memfd|file`, `OMASTUDIO_NPU=<ep>`, `ORT_DYLIB_PATH=<path>`, `QSG_RHI_BACKEND=vulkan|opengl`. Run `omastudio status`, `omastudio gpu`, `omastudio npu` and `omastudio bench` to verify platform detection, driver capabilities and setup hints.

### Package

```bash
makepkg -si
```

This installs the application, the engine, the ICC profiles, the desktop entry, the 50-language Omarchy bar plugin, the Papercraft SVG icon template, the agent skill, the MIT licence and a udev rule (`70-omastudio-cameras.rules`) that gives the logged-in user USB access to Fujifilm cameras in PTP mode.

### Release archive

Download `omastudio-<version>-x86_64-linux.tar.gz` or `omastudio-<version>-aarch64-linux.tar.gz` from the [releases page](https://github.com/ozdil/omarchy-omastudio/releases), check it against `checksums.txt`, then copy `bin/*` to `~/.local/bin` and `share/omastudio` to `~/.local/share/omastudio`.

### Build from source

Building needs Rust 1.100.0 or newer (pinned in `rust-toolchain.toml`), `clang`, `mold`, `pkgconf`, `sqlite`, `libraw>=0.22`, `lcms2` and `qt6-tools`.

```bash
cargo build --release --locked --workspace

install -Dm755 target/release/omastudio-engine ~/.local/bin/omastudio-engine
install -Dm755 target/release/omastudio-app ~/.local/bin/omastudio-app
install -Dm755 omastudio ~/.local/bin/omastudio
install -d ~/.local/share/omastudio/icc
install -m644 assets/icc/*.icc ~/.local/share/omastudio/icc/

omastudio
```

Start OmaStudio from the Omarchy app menu or run `omastudio [photo]`. If a window is already open, the photo opens in it.

---

## Omarchy v4.6 integration

### Local Models, Tailscale sharing & multi-account AI

OmaStudio includes a first-class `omarchy-local` provider (**Omarchy Local**) that integrates with `omarchy models` (`omarchy-local-ai`) and Omarchy's Agents panel:

* Reads local running text models from `~/.local/state/omarchy/agent-local/status.json` (honouring `$XDG_STATE_HOME` first) and paired Tailscale shared models from `network.json`, filtering strictly to `kind == "text"` models.
* Authenticates over stdin (`curl -K -`, never via command-line arguments) with `~/.config/omarchy/agent-local/key` locally and per-host `~/.config/omarchy/agent-local/remotes/<host>.key` for paired Tailscale peers (`<host>/<recipe>`).
* Follows `~/.config/omarchy/defaults/local-model` and routes directly to `omarchy-local` whenever `~/.config/omarchy/defaults/agent` is set to `local`, watching these files live in the AI Assistant panel.
* The sanitised launcher and agent environment forwards Omarchy 4.6 multi-account `PATH` (`~/.local/share/omarchy/agent-accounts/bin` first) and environment variables for **Claude**, **Codex** and **Grok** (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME` and `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME`, including empty-string Main-account pins), while headless photo-edit dispatch via the `omarchy` provider uses `claude`, `codex` or `local`.

### Managed bar plugin

```bash
omastudio omarchy-plugin install
```

Installs the `ozdil.omastudio` bar widget into `~/.config/omarchy/plugins/ozdil.omastudio` as a managed directory of regular files with **zero symlinks** (automatically migrating legacy symlinks), validates it with `omarchy-plugin-validate`, triggers `omarchy-shell -q shell rescanPlugins` for hot-reload, and enables it. The widget uses `Commons.Translations` with all 50 Omarchy language catalogs (`omarchy-plugin/i18n/*.json`). Use `omastudio omarchy-plugin status` or `omastudio omarchy-plugin remove` to inspect or remove it.

### Folio file picker & Omaview export notifications

* **Folio file picker:** OmaStudio locks Qt Quick Controls to `Basic` (`QT_QUICK_CONTROLS_STYLE=Basic` and `QQuickStyle::setStyle("Basic")`) so `qtengine`'s `Fusion` quick style does not override custom QML controls, while preserving `QT_QPA_PLATFORMTHEME` (`qtengine` → `xdgdesktopportal` → **Folio**) for native file and folder dialogs.
* **Dual export notifications:** Background export notifications (`omarchy-notification-send`) offer **Open photo** for single exports (opens the exported image in **Omaview**, also triggered by clicking the notification card) and **Open folder** (opens the export directory in **Folio**).

### Papercraft themed SVG icon

A 512×512 Papercraft template using Omarchy 4.6's `{{ icon_* }}` palette tokens is packaged at `/usr/share/omastudio/icons/papercraft/omastudio.svg.tpl` (and `share/omastudio/icons/papercraft/omastudio.svg.tpl` inside release archives). Because `omarchy-theme-set-icons` scans `~/.config/omarchy/icons/papercraft/`, activate it with:

```bash
install -Dm644 /usr/share/omastudio/icons/papercraft/omastudio.svg.tpl ~/.config/omarchy/icons/papercraft/omastudio.svg.tpl && omarchy-theme-set-icons
```

### Glassy windows colour-accuracy override

Omarchy 4.6's Glassy windows toggle (`default/hypr/toggles/window-glassy.lua`) applies `0.75` opacity and blur to all windows, which distorts colour accuracy and tonal contrast when editing RAW photos. To keep OmaStudio strictly opaque and unblurred when Glassy mode is active, append this rule at the **bottom of `~/.config/hypr/hyprland.lua` AFTER `require("default.hypr.toggles")`**:

```lua
o.window("^omastudio$", { opacity = "1.0 override 1.0 override 1.0 override", no_blur = true })
```

Then reload Hyprland and verify there are no configuration errors:

```bash
hyprctl reload && hyprctl configerrors
```

> **Important:** Do **not** put this rule in `~/.config/hypr/looknfeel.lua`. `hyprland.lua` loads `require("hypr.looknfeel")` **before** `require("default.hypr.toggles")`, so `window-glassy.lua` runs afterwards and overrides opacity rules placed in `looknfeel.lua`.

### Shared agent skill

```bash
omastudio skill
```

Installs the skill canonically into `~/.agents/skills/omastudio/SKILL.md` and symlinks it into every existing agent harness directory (`~/.claude/skills`, `~/.codex/skills`, `~/.pi/agent/skills`, `~/.gemini/config/skills`, `~/.hermes/skills` and `~/.hermes/profiles/*/skills`) without overwriting user-managed entries. Pass a directory (`omastudio skill <dir>`) to install into a custom location instead.

---

## Keyboard shortcuts

| Key | Action |
| :--- | :--- |
| `Ctrl+O` | Open a photo |
| `Ctrl+S` | Save the edit now |
| `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` | Undo / redo |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy / paste the edit |
| `Ctrl+R` | Reset the edit |
| `Ctrl+←` / `Ctrl+→` | Previous / next photo |
| `Ctrl+0` / `Ctrl+1` | Fit / 100% |
| `1`–`5`, `0` | Star rating, clear rating |
| `P`, `X`, `U` | Pick, reject, clear flag |
| `C` | Crop |
| `Y` | Before and after |
| `S` | Soft proof |
| `L` | Loupe |
| `Shift+F` | Focus peaking |
| `Shift+C` | Compare |
| `Alt+1` … `Alt+4` | Versions A–D |
| `E` | Export window |
| `Tab` | Hide or show the panels |
| `F6` / `Shift+F6` | Move between controls (Space or Enter presses, Escape returns to the photo) |
| `Esc` | Close the open window |

Mouse: wheel zooms at the pointer, `Shift`+wheel pans sideways, `Alt`+wheel rotates, double-click toggles fit and 200%, `Ctrl`+click on a section header keeps only that section open.

---

## Command line, control socket and MCP

Every engine command prints one JSON object.

```bash
omastudio inspect DSCF0001.RAF                     # camera, lens, exposure, histogram, scene
omastudio export DSCF0001.RAF --recipe '{"exposure":0.5}' --options '{"format":"jpeg"}'
omastudio fuji-recipe DSCF0001.RAF                 # the camera's recipe
omastudio fuji-camera info | presets               # camera on USB, custom settings C1–C7
omastudio fuji-pixel-shift DSCF*.RAF --out merged.dng
omastudio medium-format lcc-create white.IIQ       # flat-field correction
omastudio xmp export DSCF0001.RAF                  # Lightroom / Capture One / darktable sidecar
omastudio cameras GFX                              # cameras the RAW decoder supports
omastudio status                                   # hardware platform, memory and engine readiness
omastudio gpu                                      # GPU in use, platform, VRAM cap (OMASTUDIO_GPU=off for CPU only)
omastudio npu                                      # ONNX Runtime, accelerators, local models, setup hints
omastudio omarchy-plugin install                   # install the symlink-free Omarchy bar widget
omastudio cloud status
omastudio --cli help                               # every command
```

**Control socket.** The open window listens on `$XDG_RUNTIME_DIR/omastudio/ipc.sock` and only answers the same user. `omastudio ipc <method> [arguments]` calls it:

| Method | Does |
| :--- | :--- |
| `openPhoto <file>`, `openFolder <dir>` | Open a photo or a folder |
| `applyRecipe <json>`, `applyPreset <name>` | Apply an edit or a look |
| `setExposure <ev>`, `setWarmth <value>` | Change single adjustments |
| `setMode essentials\|pro` | Switch the tool set |
| `setRightTab <tab>`, `showSection <section>` | Show a tab or open one panel section |
| `setView peaking\|compare\|softProof\|split [on\|off]` | Toggle viewing aids |
| `setZoom fit\|<scale>` | Fit, or zoom to a pixel scale (1 = 100%) |
| `showExport`, `showCloud`, `showAbout` | Open a window |
| `getStatus`, `screenshot <file.png>` | Read the state, capture the window |

**MCP.** `omastudio mcp` is a Model Context Protocol server (stdio): agents can inspect, render, cull and export photos, read and apply Fujifilm recipes, use a camera on USB and control the open window.

```bash
claude mcp add omastudio -- omastudio mcp    # Claude Code
omastudio skill                              # installs into ~/.agents/skills/omastudio and links to existing harnesses
```

Other MCP clients (opencode, Codex, Gemini CLI, Pi, Hermes and others) take the same MCP command; `omastudio skill` links `~/.agents/skills/omastudio` into any existing `~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes` and `~/.hermes/profiles/*` harness directories.

---

## Files

| Path | Contents |
| :--- | :--- |
| `<photo>.omastudio` | The edit of a photo (sidecar) |
| `~/.local/share/omastudio/catalog.db` | Catalog (SQLite WAL): ratings, flags, colour labels, metadata |
| `~/.local/share/omastudio/fuji-recipes/` | Saved Fujifilm recipes |
| `~/.local/share/omastudio/icc/` | Your own ICC profiles |
| `~/.local/share/omastudio/models/` | Local AI models (`subject.onnx`, `sky.onnx`) |
| `~/.config/omastudio/` | Settings, interface state, language, cloud accounts |
| `~/.cache/omastudio/` | Thumbnails, previews, downloaded cloud photos |
| `~/.agents/skills/omastudio/SKILL.md` | Shared AI agent skill (symlinked to existing harnesses by `omastudio skill`) |
| `~/.config/omarchy/plugins/ozdil.omastudio/` | Managed symlink-free Omarchy bar plugin (`omastudio omarchy-plugin install`) |
| `~/.config/omarchy/icons/papercraft/omastudio.svg.tpl` | Optional user-activated Papercraft themed SVG icon template |

---

## Languages

The interface is available in 50 languages (matching Omarchy v4.6): Arabic, Bengali, Bulgarian, Catalan, Chinese (Simplified and Traditional), Croatian, Czech, Danish, Dutch, English, Estonian, Filipino, Finnish, French, German, Greek, Hebrew, Hindi, Hungarian, Icelandic, Indonesian, Irish, Italian, Japanese, Korean, Latvian, Lithuanian, Malay, Norwegian Bokmål, Persian, Polish, Portuguese (Brazil and Portugal), Romanian, Russian, Serbian (Cyrillic), Sinhala, Slovak, Slovenian, Spanish, Swahili, Swedish, Tamil, Thai, Turkish, Ukrainian, Urdu, Uzbek and Vietnamese. Four languages use right-to-left (RTL) layout: Arabic, Hebrew, Persian and Urdu.

OmaStudio follows Omarchy's active language (`Setup > Language`) and regional formats (`Setup > Region > Formats`, `51-omarchy-region`) live for date and time formatting, and the language menu in the top bar switches at once. The user guide and technologies documentation in [`docs/`](docs/README.md) are provided in 30 languages.

Translations live in `app/i18n/qml_<code>.ts` (and `omarchy-plugin/i18n/*.json` for the bar widget). `tools/i18n/update.sh` refreshes them from the QML, and `tools/i18n/check.py`, run in CI, fails when a string is missing, left in English, in the wrong script or has mismatched placeholders. Engine messages are still in English.

---

## Security

* RAW files are opened read-only and never modified.
* Catalog, settings and sidecars are written atomically with mode `0600`; symbolic links are rejected.
* Every file the engine reads has a size limit, and every external program it runs has a time limit and its own process group.
* API keys and cloud tokens stay in the keyring and are never passed on a command line.
* The interface renders all dynamic text as plain text.

Details are in [SECURITY.md](SECURITY.md).

---

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). CI builds and tests every change in both `x86_64` (`archlinux`) and native `aarch64` (`archlinuxarm`) containers, runs `clippy -D warnings` and runs the 50-language translation check.

## Support

OmaStudio is independent open source software. You can support its development through [GitHub Sponsors](https://github.com/sponsors/ozdil) or [Buy Me a Coffee](https://buymeacoffee.com/ozdil).

## Trademarks

Fujifilm, GFX, X-Trans, Hasselblad, Phase One, Leica, Pentax, Mamiya and other camera names are trademarks of their owners and are used only to describe compatibility.

## License

MIT License © 2026 Ozan Özdil
