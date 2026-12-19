---
name: omastudio
description: Edit, inspect, cull and export RAW photos with OmaStudio on Omarchy, including Fujifilm recipes, cameras on USB and GFX Pixel Shift. Use when the user asks about their photos, RAW development, film simulations or OmaStudio.
---

# OmaStudio

OmaStudio is the RAW photo editor of the user's Omarchy desktop. It has an engine
(`omastudio-engine`) that works on files and a window (`omastudio`) the user edits in.

## How to reach it

1. **MCP server (preferred).** If tools such as `inspect_photo`, `window_status` or
   `render_preview` are available, use them. The server is `omastudio mcp`
   (stdio). To add it to Claude Code: `claude mcp add omastudio -- omastudio mcp`.
2. **Command line.** Every engine command prints one JSON object
   `{"success": bool, "data": ..., "error": ...}`:
   - `omastudio status`: engine status, detected hardware platform (`platform`, `omarchy_platform`, `arch`), `/proc/meminfo` snapshot (`memory`: `total_mib`, `available_mib`, `gpu_reclaim_mib`, `low_memory`, `unified_memory`) and embedded `gpu` status
   - `omastudio inspect <photo>`: camera, lens, exposure, histogram, scene
   - `omastudio ai-auto <photo>`: suggested recipe
   - `omastudio render <photo> --recipe '<json>' --out /tmp/preview.ppm`
   - `omastudio export <photo> --recipe '<json>' --options '<json>'`
   - `omastudio scan <dir>`, `omastudio catalog query --rating 4`,
     `omastudio catalog cull <photo> --rating 5 --flag pick`
   - `omastudio fuji-recipe <raf|jpg|fp1|txt>`, `fuji-recipe list`, `fuji-recipe save <file> --label "Name"`
   - `omastudio fuji-camera info|presets`, `fuji-camera convert <raf> [--recipe F]`,
     `fuji-camera write-preset <1-7> <recipe-file>`
   - `omastudio fuji-pixel-shift <raf>... --out merged.dng`
   - `omastudio fuji-calibrate <raf>... [--any] [--dry-run]`, `omastudio fuji-compat <raf>... [--full]`
   - `omastudio medium-format info|lcc-create|multishot|tether ...`: Hasselblad/Phase One metadata, flat-field LCC calibration, 4-shot merge
   - `omastudio xmp export <photo>` / `xmp import <photo>`: XMP sidecars for Lightroom, Capture One, darktable
   - `omastudio cloud status|connect|list|fetch|upload|disconnect`: cloud accounts through rclone and `gh`
   - `omastudio ai providers|local|use <provider> [model]|key <provider>|edit <photo> --prompt "..." --recipe '<json|->'`: inspect/select AI providers (`omarchy`, `omarchy-local`, `ollama`, `lmstudio`, cloud APIs) or propose a recipe with the configured provider
   - `omastudio gpu`: GPU compute pipeline status (`platform`, `unified_memory`, `vram_cap_mib` [160 MiB default / 96 MiB on 8 GiB hosts], `dma_buf_export`, Vulkan / OpenGL ES, `OMASTUDIO_GPU=off|0|cpu|software`, `OMASTUDIO_GPU_STAGES`, `OMASTUDIO_GPU_DEVICE`, `OMASTUDIO_PREVIEW_MODE`)
   - `omastudio bench [photo] [--runs N]`: stage-by-stage preview benchmark (set `OMASTUDIO_PROFILE=1` for per-pass GPU timings)
   - `omastudio npu`: local model runtime (ONNX Runtime), `platform`, actionable setup `hints`, hardware-verified `providers`, `compiled_providers`, and installed `models` (verifies `libQnnHtp.so` + `/dev/fastrpc-*` on Snapdragon X1/X2 and CUDA/TensorRT or BIOS `0.x` on NVIDIA N1X/GB10)
   - `omastudio ai-mask <photo> --kind subject|sky`: mask image from a local model, usable as a
     `{"type": "bitmap", "path": ...}` layer shape
3. **The open window.** `omastudio ipc <method> [args]` answers with one line:
   `getStatus`, `openPhoto <path>`, `applyRecipe '<json>'`, `setExposure <ev>`,
   `setWarmth <kelvin>`, `applyPreset <name>`, `fujiRecipes`, `applyFujiRecipe <label>`,
   `applyCameraRecipe [photo]`, `aiEdit <request>`, `aiMask subject|sky`, `importXmp`, `writeXmp`,
   `setZoom <scale|fit>`, `screenshot <file.png>`, `openFolder <dir>`, `setMode essentials|pro`,
   `setRightTab <tab>`, `showSection <section>`, `setView peaking|compare|softProof|split [on|off]`,
   `showExport`, `showCloud`, `showAbout`.
   `applyPreset` takes a name from the Looks panel: Muted, Vivid, Warm portrait, Black and white,
   Teal and orange.

## Recipes

A recipe is a JSON object; omitted fields keep their defaults. The current one is
`recipe` in `getStatus` / `window_status`. Common fields:

| Field | Range | Default |
| :--- | :--- | :--- |
| `exposure` | -5 to +5 EV | 0 |
| `wb_temperature` | 2000 to 12000 K, relative to as shot | 5500 |
| `wb_tint`, `contrast`, `highlights`, `shadows`, `whites`, `blacks` | -100 to +100 | 0 |
| `texture`, `clarity`, `dehaze`, `vibrance`, `saturation` | -100 to +100 | 0 |
| `hsl_hue`, `hsl_sat`, `hsl_lum` | 8 values (red, orange, yellow, green, aqua, blue, purple, magenta) | 0 |
| `film_simulation` | for example `fuji_classic_chrome`, `fuji_acros_red`, `none` | `none` |
| `grain_amount`, `color_chrome`, `color_chrome_blue` | 0 to 100 | 0 |
| `sharpness`, `denoise_lum`, `denoise_col` | 0 to 100 | |
| `highlight_reconstruct`, `filmic_agx` | boolean | `false` |
| `rotate_angle` | -45 to +45 degrees (plus 90° steps) | 0 |
| `flip_h`, `flip_v` | boolean | `false` |
| `crop_x`, `crop_y`, `crop_w`, `crop_h` | 0 to 1 | whole frame |

To change one value in the window, read the recipe with `window_status`, change the
field and send it with `apply_recipe`, or use `adjust` for exposure and white balance.

## Export options

`format` (jxl, avif, heic, webp, tiff, png, jpeg, exr), `quality` (1-100), `bit_depth` (8 or 16),
`tiff_compression` (deflate, lzw, none), `scale_percent`, `max_dimension`,
`icc_profile` (sRGB, DisplayP3, AdobeRGB1998, ProPhotoRGB, Rec2020, ACEScg),
`rendering_intent` (perceptual, relative_colorimetric, saturation, absolute_colorimetric),
`hdr_mode` (sdr, pq, hlg, gainmap), `hdr_headroom` (1.0-4.0 EV for gainmap),
`output_dir` (default `~/Pictures/OmaStudio_Exports`), `name_tag`, `watermark`,
`artist_copyright`, `strip_gps`, `preserve_exif`.

## Omarchy 4.6 integration

- **Shared skill installation:** `omastudio skill` (launcher command, plain text) installs canonically into `~/.agents/skills/omastudio/SKILL.md` and symlinks `omastudio` into `skills/` inside each existing harness directory (`~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes`, `~/.hermes/profiles/*`) without overwriting user-managed files. Pass `omastudio skill <dir>` to install into a custom directory instead.
- **Omarchy Local AI & Tailscale sharing:** Provider `omarchy-local` (`Omarchy Local`) discovers running `kind == "text"` models from `omarchy/agent-local/status.json` (`unit == "active" && sub_state == "running"`) and paired Tailscale peers from `network.json` (`<host>/<recipe>`, ready when `paired && offline == "" && unit == "active"`, no `sub_state`; `$XDG_STATE_HOME` with `$HOME/.local/state` fallback). Auth keys are passed over stdin (`curl -K -`, never argv): local `omarchy/agent-local/key`, remote per-host `omarchy/agent-local/remotes/<host>.key`. Selection priority: explicit `--model` > saved `omastudio ai use omarchy-local <model>` choice (when running; not used when routed via `defaults/agent = local`) > `omarchy/defaults/local-model` > `status.json.last` > local > remote.
- **Default agent `"local"` & multi-account dispatch:** Setting `~/.config/omarchy/defaults/agent` to `local` routes the `omarchy` provider directly to `omarchy-local` without spawning a CLI or container. For multi-account `claude`, `codex`, and `grok`, `~/.local/share/omarchy/agent-accounts/bin` is prepended first on `PATH`, and `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME` plus empty-string-preserving `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME` pins are forwarded, while headless photo-edit dispatch via `omarchy` uses `claude`, `codex`, or `local`.
- **ARM64 & platform JSON fields:** `status` reports `platform` (`x86_64`, `aarch64`, `aarch64-apple`, `aarch64-qualcomm-x1`, `aarch64-qualcomm-x2`, `aarch64-qualcomm`, `aarch64-n1x`, `aarch64-gb10`), `omarchy_platform` (`x86`, `aarch64`, `aarch64-apple`, `aarch64-qualcomm`, `aarch64-n1x`, `aarch64-gb10`), `arch`, and `memory` (`total_mib`, `available_mib`, `gpu_reclaim_mib`, `low_memory`, `unified_memory`). `gpu` reports `platform`, `unified_memory`, and `vram_cap_mib`; `npu` reports `platform` and `hints`.
- **Managed bar plugin:** `omastudio omarchy-plugin install|remove|status` (launcher command, plain text) copies real files with zero symlinks (`manifest.json`, `Panel.qml`, 50-language `i18n/*.json` for `Commons.Translations`, `.omastudio-managed`) atomically into `~/.config/omarchy/plugins/ozdil.omastudio`, validates with `omarchy-plugin-validate`, triggers `omarchy-shell -q shell rescanPlugins`, and enables it.
- **Glassy windows color-accuracy override:** To keep OmaStudio opaque and unblurred when Omarchy's Glassy toggle is enabled, append this rule at the **bottom of `~/.config/hypr/hyprland.lua` AFTER `require("default.hypr.toggles")`** (do **not** put it in `~/.config/hypr/looknfeel.lua`, which loads before `default.hypr.toggles` and gets overridden by `window-glassy.lua`):
  ```lua
  o.window("^omastudio$", { opacity = "1.0 override 1.0 override 1.0 override", no_blur = true })
  ```
  Reload and verify with `hyprctl reload && hyprctl configerrors`.
- **Theme-adaptive Papercraft & Arcade SVG icons:** Synced automatically on first launch/upgrade via `omastudio omarchy-icons [install|remove|status]` into `~/.config/omarchy/icons/{papercraft,arcade}/omastudio.svg.tpl` and rendered with `omarchy-theme-set-icons`:
  ```bash
  omastudio omarchy-icons install
  ```

## Rules

- Original RAW files are never modified; adjustments live in `<photo>.omastudio` sidecars.
- Never delete or rewrite `$XDG_DATA_HOME/omastudio/catalog.db` (SQLite WAL), sidecars or the recipe
  library by hand; use the commands above.
- Writing a camera's custom setting slot (`fuji-camera write-preset`) replaces what is
  stored there: confirm the slot with the user first.
- Look at results: `render_preview` and `window_screenshot` return images.
