<div align="center">

<img src="assets/icon.svg" alt="OmaStudio" width="84" height="84">

# OmaStudio

**Medium-format RAW craft, native to Linux.**

*Non-destructive 16-bit RAW editor written in Rust and Qt 6 for Omarchy Linux (Wayland & Hyprland) — built for `x86_64` and `ARM64` with zero-copy Vulkan previews, 10-bit HDR, dedicated Fujifilm GFX/X & Hasselblad pipelines, local AI, and MCP.*

[Live Showcase](https://ozdil.github.io/omarchy-omastudio/) · [Download Latest](https://github.com/ozdil/omarchy-omastudio/releases/latest) · [User Guide (30 Languages)](docs/README.md) · [Technologies](docs/technology/en.md) · [Türkçe](README.tr.md)

[![CI](https://img.shields.io/github/actions/workflow/status/ozdil/omarchy-omastudio/ci.yml?branch=master&style=flat-square&label=CI)](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ozdil/omarchy-omastudio?sort=semver&style=flat-square&color=00c8b7)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![Arch](https://img.shields.io/badge/Arch-x86__64%20%7C%20aarch64-00756b?style=flat-square)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![Engine](https://img.shields.io/badge/Engine-Rust%202024%20%2B%20Vulkan-dea584?style=flat-square)](Cargo.toml)
[![UI](https://img.shields.io/badge/UI-Qt%206%20%7C%20Wayland-41cd52?style=flat-square)](app/)
[![Languages](https://img.shields.io/badge/Interface-50%20Languages%20(4%20RTL)-1793d1?style=flat-square)](docs/README.md)
[![License: MIT](https://img.shields.io/badge/License-MIT-4a5766?style=flat-square)](LICENSE)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/main-essentials.webp">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/theme-catppuccin-latte.webp">
  <img src="docs/images/main-essentials.webp" alt="OmaStudio developing a medium-format RAW photograph on Omarchy Linux">
</picture>

<sub>Adapts live to your Omarchy dark and light themes · Sample RAWs: Fujifilm GFX 50R &amp; Hasselblad CFV-50c from <a href="https://raw.pixls.us">raw.pixls.us</a> (CC0)</sub>

</div>

---

## Why OmaStudio

| | |
| :--- | :--- |
| **Own 16-bit Rust + Vulkan Engine** | Linear-light X-Trans and Bayer demosaicing, point operations, and halo-aware row-striped local filters up to **150 MP** on Vulkan compute (`wgpu`) with a bit-checked CPU fallback and automatic APU benchmarking. |
| **Zero-Copy FP16 & 10-bit HDR** | `DMA-BUF` + explicit `SYNC_FD` viewport transport straight into Qt 6 RHI, Wayland `wp-color-management-v1` wide-gamut / HDR swapchains, GPU 33³ Little CMS 2 soft proofing, and native **HDR10 PQ**, **HLG**, **ISO/IEC 21496-1 Gain Map** (AVIF & Ultra HDR JPEG), JPEG XL, HEIF, and OpenEXR export. |
| **Medium Format & Fujifilm Native** | Dedicated 16-bit handling for **Fujifilm GFX & X** (opens with the camera's exact film simulation, Color Chrome, tone, grain & D-Range recipe, `.FP1/.FP2/.FP3` X RAW Studio profiles, USB C1–C7, GFX Pixel Shift), **Hasselblad** 3FR/FFF, **Phase One** IIQ, **Leaf** MOS, **Mamiya** MEF, **Pentax 645** PEF, flat-field (LCC) and 4-shot multi-shot. |
| **Built for `x86_64` & `ARM64` Linux** | Native CI and provenance-attested releases for both `x86_64` and `aarch64` — NVIDIA RTX 20–50, AMD RDNA/Strix Halo, Intel Arc, **NVIDIA N1/N1X & GB10**, **Qualcomm Snapdragon X1/X2**, **Apple Silicon**, and Raspberry Pi — with a dynamic pre-flight `libvulkan.so.1` safety probe and automatic 8 GiB VRAM tuning (`96 MiB`). |
| **Private Local AI & MCP Automation** | Local ONNX Runtime subject & sky masks (CUDA, TensorRT, TensorRT-RTX, ROCm, OpenVINO, QNN, WebGPU, CPU), first-class **Omarchy Local Models** (`omarchy-local`) + **Tailscale** peer sharing, multi-account CLI agents, JSON CLI, Unix IPC socket, and stdio **MCP** server (`omastudio mcp`). |
| **First-Class Omarchy v4.6 Citizen** | Live-tracks Omarchy theme tokens, font scale, Hyprland corners, `Setup > Region > Formats`, and **50 interface languages** (including 4 RTL layouts). Ships with a symlink-free 50-language bar plugin, Folio/Omaview integration, and themed **Papercraft & Arcade** SVG icon templates. |

---

## Visual Tour

| Pro Color Grading | Before / After Split | Local & AI Masks |
| :---: | :---: | :---: |
| ![Pro color grading](docs/images/pro-grading.webp) | ![Before and after split](docs/images/split.webp) | ![Local and AI masks](docs/images/masks.webp) |
| **Hasselblad CFV-50c (3FR)** | **Soft Proofing & Gamut Warning** | **HDR & Studio Export** |
| ![Hasselblad CFV-50c](docs/images/hasselblad.webp) | ![Soft proof](docs/images/soft-proof.webp) | ![Export dialog](docs/images/export.webp) |

<details>
<summary><strong>More screenshots &amp; live Omarchy themes</strong> (Catppuccin Latte, Rosé Pine, Gruvbox, Tone Curve, Heal &amp; Clone, Focus Peaking, Compare)</summary>

| Catppuccin Latte | Rosé Pine Dawn | Gruvbox |
| :---: | :---: | :---: |
| ![Catppuccin Latte theme](docs/images/theme-catppuccin-latte.webp) | ![Rosé Pine theme](docs/images/theme-rose-pine.webp) | ![Gruvbox theme](docs/images/theme-gruvbox.webp) |
| **Tone Curve & Pro Tools** | **Heal & Clone Retouch** | **Focus Peaking & Compare** |
| ![Tone curve](docs/images/pro-curve.webp) | ![Heal and clone](docs/images/heal-clone.webp) | ![Focus peaking](docs/images/focus-peaking.webp) |

</details>

---

## Quick Start

> **Requirements:** Omarchy (Arch Linux) with Wayland & Hyprland, `libraw >= 0.22` (`0.22.4+` recommended for CVE-2026-135177), `lcms2`, `sqlite`, `qt6-{base,declarative,wayland,svg} >= 6.12`, and `xdg-desktop-portal`.

### 1. Arch / PKGBUILD, `[omastudio]` Pacman Repo, or AUR (recommended)

From a local checkout of this repository:

```bash
makepkg -si
```

You can also install `omastudio-bin` from the AUR (`yay -S omastudio-bin`) or enable the prebuilt `[omastudio]` GitHub `pacman` repository (see the `pacman-repo-x86_64` / `pacman-repo-aarch64` release notes) so `omarchy update` keeps OmaStudio current automatically.

Installs the app, Rust engine, ICC profiles, desktop entry, 50-language Omarchy bar plugin, Papercraft & Arcade SVG icon templates, shared agent skill, MIT licence, and Fujifilm USB PTP udev rule (`70-omastudio-cameras.rules`).

### 2. Prebuilt Release Archive (`x86_64` & `aarch64`)

Download `omastudio-<version>-x86_64-linux.tar.gz` or `omastudio-<version>-aarch64-linux.tar.gz` together with `checksums.txt` from [GitHub Releases](https://github.com/ozdil/omarchy-omastudio/releases/latest), verify the SHA-256 digest, and install into `~/.local`:

```bash
ARCH=$(uname -m)   # x86_64 or aarch64
VER=3.4.5
grep -Fq "  omastudio-${VER}-${ARCH}-linux.tar.gz" checksums.txt
sha256sum --ignore-missing -c checksums.txt
tar -xzf "omastudio-${VER}-${ARCH}-linux.tar.gz"
install -Dm755 "omastudio-${VER}-${ARCH}-linux/bin/"* -t ~/.local/bin/
mkdir -p ~/.local/share/omastudio
cp -r "omastudio-${VER}-${ARCH}-linux/share/omastudio/"* ~/.local/share/omastudio/
```

### 3. Build from Source

Needs Rust `1.100.0+` (pinned in `rust-toolchain.toml`), `clang`, `mold`, `pkgconf`, `vulkan-headers`, `sqlite`, `libraw>=0.22`, `lcms2`, `qt6-shadertools`, and `qt6-tools`:

```bash
cargo build --release --locked --workspace
install -Dm755 target/release/omastudio-engine target/release/omastudio-app omastudio -t ~/.local/bin/
install -d ~/.local/share/omastudio/icc
install -m644 assets/icc/*.icc ~/.local/share/omastudio/icc/
omastudio
```

Verify your platform, Vulkan compute stack, and AI accelerators at any time:

```bash
omastudio status && omastudio gpu && omastudio npu
```

---

## Linux GPU & ARM64 Hardware Support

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

> **ARM64 & unified-memory safety:** Before Qt 6 creates a Vulkan device, OmaStudio runs a dynamic `libvulkan.so.1` pre-flight probe verifying a hardware adapter and all five DMA-BUF/SYNC_FD extensions; when unavailable (e.g. N1X pre-release BIOS `0.x` `simpledrm`, Snapdragon before `qcom-firmware-extract`, or Raspberry Pi 4/5), it falls back cleanly to Vulkan + `memfd`, OpenGL ES, or CPU without crashing. On 8 GiB hosts (`<= 9216 MiB`), persistent VRAM caching tightens from `160 MiB` to `96 MiB` (4 s idle eviction) and accounts for `/proc/meminfo` `GPUReclaim`.
>
> Runtime overrides: `OMASTUDIO_GPU=off|software`, `OMASTUDIO_GPU_STAGES=on|off`, `OMASTUDIO_GPU_DEVICE=<index|name>`, `OMASTUDIO_GPU_TIMEOUT_MS=<ms>`, `OMASTUDIO_PREVIEW_MODE=auto|dmabuf|memfd|file`, `OMASTUDIO_NPU=<ep>`, `ORT_DYLIB_PATH=<path>`, `QSG_RHI_BACKEND=vulkan|opengl`.

---

## Omarchy v4.6 Integration

### Local Models, Tailscale Sharing & Multi-Account Agents

* **Omarchy Local (`omarchy-local`):** Automatically discovers running `kind == "text"` models from `~/.local/state/omarchy/agent-local/status.json` (`$XDG_STATE_HOME` first) and paired **Tailscale** peers from `network.json`, authenticating over stdin (`curl -K -`) with `~/.config/omarchy/agent-local/key` and per-host `remotes/<host>.key`.
* **Live agent routing:** Follows `~/.config/omarchy/defaults/local-model` and routes directly to `omarchy-local` when `defaults/agent` is `local`. Forwards Omarchy 4.6 multi-account `PATH` (`~/.local/share/omarchy/agent-accounts/bin`) and `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GROK_HOME` / `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME` pins.

### Managed Bar Plugin, Folio, Omaview & Theme-Adaptive Icons

```bash
# Install symlink-free 50-language bar widget (validated by omarchy-plugin-validate)
omastudio omarchy-plugin install

# Sync Papercraft & Arcade SVG icon templates into ~/.config/omarchy/icons and refresh via
# omarchy-theme-set-icons (runs automatically on first launch on Omarchy; use `remove` to opt out)
omastudio omarchy-icons install

# Install shared AI skill (~/.agents/skills/omastudio/SKILL.md + harness links) and register MCP
omastudio skill
claude mcp add omastudio -- omastudio mcp
```

* **Folio & `qtengine 0.2.4`:** Locks Qt Quick Controls to `Basic` (`QT_QUICK_CONTROLS_STYLE=Basic` + `QQuickStyle::setStyle("Basic")`) so `qtengine`'s `Fusion` style never alters custom QML controls while keeping `QT_QPA_PLATFORMTHEME` (`qtengine` → `xdgdesktopportal` → **Folio**) intact.
* **Omaview & Folio export notifications:** Background export cards (`omarchy-notification-send`) include **Open photo** (Omaview) and **Open folder** (Folio).

### Glassy Windows Colour-Accuracy Override

Omarchy 4.6's Glassy windows toggle (`default/hypr/toggles/window-glassy.lua`) applies `0.75` opacity and blur to all windows, which distorts RAW colour and contrast. To keep OmaStudio strictly opaque and unblurred when Glassy mode is active, append this rule at the **bottom of `~/.config/hypr/hyprland.lua` AFTER `require("default.hypr.toggles")`**:

```lua
o.window("^omastudio$", { opacity = "1.0 override 1.0 override 1.0 override", no_blur = true })
```

Reload Hyprland and check for errors:

```bash
hyprctl reload && hyprctl configerrors
```

> **Important:** Do **not** place this rule in `~/.config/hypr/looknfeel.lua` — `hyprland.lua` loads `require("hypr.looknfeel")` **before** `require("default.hypr.toggles")`, so `window-glassy.lua` runs afterwards and overrides it.

---

## Architecture

`omastudio-app` (Qt 6 / QML with a Rust host via `cxx-qt`) and `omastudio-engine` (Rust) run as **isolated processes** communicating over JSON lines and zero-copy FP16 `DMA-BUF` (or sealed `memfd`) rings. A crash or stall in decoding can never take down the UI, and the exact same engine serves the CLI, batch scripts, and MCP agents.

```mermaid
flowchart LR
    A["RAW sensor data<br/>(LibRaw 0.22)"] --> B["Black level &amp; WB<br/>(16-bit linear)"]
    B --> C["X-Trans / Bayer Demosaic<br/>(Vulkan or CPU)"]
    C --> D["Camera matrix<br/>(working space)"]
    D --> E["Tone, colour &amp; film sim<br/>(Vulkan or CPU)"]
    E --> F["Masks, detail, retouch &amp; lens<br/>(Vulkan or CPU)"]
    F --> G["DMA-BUF / LCMS2<br/>&amp; HDR Encoders"]
```

---

## Detailed Reference

<details>
<summary><strong>Complete Feature List (14 Areas)</strong></summary>

| Area | Capabilities |
| :--- | :--- |
| **RAW development** | Own linear-light X-Trans & Bayer demosaicing, camera colour matrix & black levels, Vulkan compute up to 150 MP, bit-checked CPU path, automatic APU benchmark, 8 GiB VRAM cap (`96 MiB`). |
| **Medium format** | 16-bit pipeline from sensor to export: Hasselblad 3FR/FFF default crop, Phase One & Leaf IIQ/MOS calibration, Mamiya MEF, Pentax 645 PEF, flat-field (LCC) correction, 4-shot multi-shot merge. |
| **Fujifilm** | Opens with shot recipe (film simulation, tone, colour, grain, Color Chrome, WB shift, D-Range Priority) matching camera JPEG brightness; XF/XC/GF lens corrections; `.FP1/.FP2/.FP3` & text recipe library; USB C1–C7 read/write; in-camera conversion; GFX Pixel Shift DNG merge. |
| **Editing** | White balance, tone, presence, point & RGB tone curves, colour mixer, three-way colour grading, channel mixer, 3D LUTs, detail & optics, perspective, film grain, crop & straighten. |
| **Local work** | Linear, radial, luminance, colour, brush, and AI subject/sky masks with add/subtract/intersect operations; heal & clone spots. |
| **Colour management** | Little CMS 2 (`sRGB`, `Display P3`, `Adobe RGB`, `ProPhoto RGB`, `Rec. 2020`, `ACEScg`, custom ICC), gamut compression, ACES tone curve, GPU 33³ 3D LUT soft proofing with gamut warning. |
| **Viewing** | True 1:1 100% zoom at any HiDPI scale, loupe, focus peaking, side-by-side compare, before/after split, histogram, waveform, RGB parade, and vectorscope with clipping warnings. |
| **History** | Named history steps, snapshots, A–D versions per photo, copy/paste edits, standard XMP sidecars for Lightroom, Capture One, darktable, and digiKam. |
| **Library** | Folders and SQLite (WAL) catalog with star ratings, pick/reject flags, and colour labels. Originals are never modified. |
| **Export** | JPEG, PNG, TIFF, WebP, AVIF, HEIF, JPEG XL, OpenEXR with embedded ICC profiles, HDR10 PQ / HLG / ISO Gain Map, resizing, output sharpening, watermarks, batch export, and cloud upload. |
| **Cloud** | Google Drive, OneDrive, Dropbox, Box, pCloud, Yandex Disk (`rclone`), and GitHub (`gh`); credentials stay in the system keyring. |
| **AI** | Edit assistant and chat via Omarchy Local Models (`omarchy-local` + Tailscale), multi-account Claude/Codex/Grok, Ollama, LM Studio, or cloud providers; local ONNX Runtime masks. |
| **Automation** | JSON CLI, authenticated Unix IPC control socket, and stdio MCP server (`omastudio mcp`). |
| **Omarchy** | Live theme, font, Hyprland corners, `Setup > Region > Formats`, 50 interface languages (4 RTL), symlink-free bar plugin, Folio/Omaview integration, Papercraft & Arcade SVG icon templates. |

</details>

<details>
<summary><strong>Keyboard Shortcuts &amp; Mouse Controls</strong></summary>

| Key | Action |
| :--- | :--- |
| `Ctrl+O` / `Ctrl+S` / `Ctrl+R` | Open photo / Save edit / Reset edit |
| `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` | Undo / Redo |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy / Paste edit |
| `Ctrl+←` / `Ctrl+→` | Previous / Next photo |
| `Ctrl+0` / `Ctrl+1` | Fit to window / 100% (1:1 pixels) |
| `1`–`5`, `0` · `P`, `X`, `U` | Star rating (clear `0`) · Pick, Reject, Clear flag |
| `C` · `Y` · `S` · `L` | Crop · Before/After · Soft proof · Loupe |
| `Shift+F` · `Shift+C` · `Alt+1`…`Alt+4` | Focus peaking · Compare · Versions A–D |
| `E` · `Tab` · `F6` / `Shift+F6` · `Esc` | Export · Toggle panels · Keyboard focus cycle · Close modal |

Mouse: wheel zooms at pointer, `Shift`+wheel pans sideways, `Alt`+wheel rotates, double-click toggles fit / 200%, `Ctrl`+click on a section header isolates that section.

</details>

<details>
<summary><strong>Command Line, Control Socket &amp; MCP Reference</strong></summary>

Every engine CLI command outputs a single JSON object:

```bash
omastudio inspect DSCF0001.RAF                     # camera, lens, exposure, histogram, scene
omastudio export DSCF0001.RAF --recipe '{"exposure":0.5}' --options '{"format":"jpeg"}'
omastudio fuji-recipe DSCF0001.RAF                 # camera's embedded Fujifilm recipe
omastudio fuji-camera info | presets               # USB PTP camera info & C1–C7 slots
omastudio fuji-pixel-shift DSCF*.RAF --out merged.dng
omastudio medium-format lcc-create white.IIQ       # flat-field (LCC) calibration
omastudio xmp export DSCF0001.RAF                  # Lightroom / Capture One / darktable sidecar
omastudio cameras GFX                              # supported camera list
omastudio status | gpu | npu | bench               # platform, VRAM cap, NPU hints & benchmark
omastudio --cli help                               # complete CLI reference
```

**Control socket** (`$XDG_RUNTIME_DIR/omastudio/ipc.sock`, same-user only): `omastudio ipc <method> [args]` supports `openPhoto`, `openFolder`, `applyRecipe`, `applyPreset`, `setExposure`, `setWarmth`, `setMode essentials|pro`, `setRightTab`, `showSection`, `setView peaking|compare|softProof|split`, `setZoom fit|<scale>`, `showExport`, `showCloud`, `showAbout`, `getStatus`, and `screenshot <file.png>`.

**MCP & shared skill:** `omastudio mcp` exposes a stdio Model Context Protocol server for Claude Code, Codex, opencode, Gemini CLI, Pi, Hermes, and other agents. `omastudio skill` installs canonically to `~/.agents/skills/omastudio/SKILL.md` and symlinks into existing harness directories (`~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes`, `~/.hermes/profiles/*`).

</details>

<details>
<summary><strong>Files &amp; Storage Paths</strong></summary>

| Path | Contents |
| :--- | :--- |
| `<photo>.omastudio` | Non-destructive photo edit sidecar (umask-respecting `0644`) |
| `~/.local/share/omastudio/catalog.db` | SQLite WAL catalog (ratings, flags, labels, metadata) |
| `~/.local/share/omastudio/fuji-recipes/` | Saved Fujifilm recipes |
| `~/.local/share/omastudio/icc/` | Custom ICC profiles |
| `~/.local/share/omastudio/models/` | Local ONNX models (`subject.onnx`, `sky.onnx`) |
| `~/.config/omastudio/` | Preferences, UI state, language, cloud accounts |
| `~/.cache/omastudio/` | Previews, Vulkan pipeline cache, cloud cache |
| `~/.agents/skills/omastudio/SKILL.md` | Shared AI agent skill |
| `~/.config/omarchy/plugins/ozdil.omastudio/` | Managed symlink-free Omarchy bar plugin |
| `~/.config/omarchy/icons/{papercraft,arcade}/omastudio.svg.tpl` | Managed theme-adaptive Papercraft & Arcade SVG icon templates |

</details>

<details>
<summary><strong>50 Interface Languages &amp; 30-Language Documentation</strong></summary>

The interface and bar plugin ship in **50 languages** matching Omarchy v4.6: Arabic, Bengali, Bulgarian, Catalan, Chinese (Simplified & Traditional), Croatian, Czech, Danish, Dutch, English, Estonian, Filipino, Finnish, French, German, Greek, Hebrew, Hindi, Hungarian, Icelandic, Indonesian, Irish, Italian, Japanese, Korean, Latvian, Lithuanian, Malay, Norwegian Bokmål, Persian, Polish, Portuguese (Brazil & Portugal), Romanian, Russian, Serbian (Cyrillic), Sinhala, Slovak, Slovenian, Spanish, Swahili, Swedish, Tamil, Thai, Turkish, Ukrainian, Urdu, Uzbek, and Vietnamese — including 4 right-to-left (RTL) layouts (Arabic, Hebrew, Persian, Urdu) and live `Setup > Region > Formats` (`51-omarchy-region`) date/time formatting.

Full user guides and architecture documentation live in [`docs/`](docs/README.md) in **30 languages**. CI enforces `tools/i18n/check.py` across all 50 interface catalogs on every pull request.

</details>

---

## Security, Contributing & Support

* **Security:** Read-only RAW opens, atomic `0644` sidecars (`0600` catalog, settings, and secrets), `O_NOFOLLOW` + `O_NONBLOCK` symlink/FIFO rejection, standalone `cargo-fuzz` targets, isolated timed process groups, keyring-stored secrets, and OpenSSF Scorecard + CodeQL CI scanning. See [SECURITY.md](SECURITY.md).
* **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md). Every PR runs full `x86_64` and native `aarch64` builds, Mesa Lavapipe Vulkan parity tests, `clippy -D warnings`, Qt 6.12 `qmllint`, `shellcheck`, `cargo audit`, and 50-language i18n checks.
* **Support:** OmaStudio is independent open source software — support development via [GitHub Sponsors](https://github.com/sponsors/ozdil) or [Buy Me a Coffee](https://buymeacoffee.com/ozdil).

<sub>Fujifilm, GFX, X-Trans, Hasselblad, Phase One, Leica, Pentax, Mamiya, and other camera names are trademarks of their respective owners and are used solely to describe compatibility.</sub>

**MIT License** © 2026 Ozan Özdil
