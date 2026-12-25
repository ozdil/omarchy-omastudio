# Changelog

All notable changes to OmaStudio are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and OmaStudio follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html):
a MAJOR release can change saved recipes, the control socket or the command line
in ways that need action when upgrading, a MINOR release adds features that keep
working with what came before, and a PATCH release only fixes bugs.
New entries go under **Unreleased**, grouped as Added, Changed, Deprecated,
Removed, Fixed and Security. Releases up to 3.1.0 group their entries by area.

## [Unreleased]

## [3.4.7] - 2026-12-25

Preserves existing sidecar edit data during legacy catalog migration and updates XML parsing, build, and release workflow dependencies.

### Fixed
- **Catalog migration sidecar preservation (`src/recipe/mod.rs`, `src/security/mod.rs`):** Checks both `.omastudio` and `.omaraw` sidecar paths with `std::fs::symlink_metadata` (`Recipe::neither_sidecar_exists`) and creates migrated `.omastudio` sidecars exclusively via `security::atomic_write_user_if_absent` (atomic staging + `linkat`, with a cleanup-guarded `O_CREAT | O_EXCL | O_NOFOLLOW` fallback for non-hardlink filesystems such as FAT32/exFAT) so valid, corrupt, oversized, unreadable, legacy `.omaraw`, or symlinked sidecars are never silently overwritten during `catalog.json` migration. `Recipe::load_sidecar` now stops rather than falling back to `.omaraw` when an existing `.omastudio` sidecar cannot be read or parsed. Includes 8 regression unit tests (PR #108, addressing `omacom/omarchy-plugin-marketplace#18993`).

### Changed
- **Dependency & workflow maintenance:** Upgraded `quick-xml` from `0.42.0` to `0.43.0` (PR #107), updated `cc` (`1.14.0` → `1.15.0`) and `libc` (`0.2.191` → `0.2.192`) in `Cargo.lock` (PR #106), and bumped SHA-pinned GitHub Actions `actions/upload-pages-artifact` (`v5.0.0` → `v5.0.1`) and `softprops/action-gh-release` (`v3.0.6` → `v3.1.0`) (PR #105).

## [3.4.6] - 2026-12-19

Full-stack audit release: hardens security across the engine, IPC, CLI, launcher and release workflows, fixes color/HDR handling and GPU/CPU parity, repairs desktop Qt6/QML, RHI and translation issues, adds missing desktop editing controls and catalog filters, and tightens site accessibility, packaging and CI verification gates.

### Added
- **Desktop UI controls & catalog filtering:** Added `Highlight Reconstruction` and `Filmic / AgX Tone Map` switches in `AdjustTab.qml` (`Tone`), `-45°..+45°` `Straighten` slider plus `90° CCW`/`90° CW`/`Flip H`/`Flip V` controls in `AdjustTab.qml` and bounded horizontal `Flickable` crop toolbar in `Viewport.qml`, PNG `FileDialog` watermark picker (`WatermarkConfig.qml`), local-layer `tint_r/g/b` sliders (`LayersPanel.qml`, removing dead `"clarity"`), and debounced search / min star-rating / `Picked` filter bar in `Filmstrip.qml` (`50`-language translations updated to `732` strings).
- **Optional GPG signing for `[omastudio]` pacman repo:** `.github/workflows/pacman-repo.yml` now supports optional `PACMAN_GPG_PRIVATE_KEY` signing of `.pkg.tar.zst` archives and `repo-add` databases (declared on `workflow_call` and forwarded from `release.yml`).

### Changed
- **Documentation & packaging alignment:** Updated `.SRCINFO`/`PKGBUILD` for `omastudio-bin` `3.4.6-1` (matching root `PKGBUILD` `depends` including `diffutils` and all `22` `optdepends`), updated `docs/development/security-standards.md` §8.1 `.cube` 3D LUT ceiling to `12 MiB` (`65³` ASCII LUTs with strict rejection of `LUT_1D_SIZE`, duplicate headers, non-finite values, and malformed rows), refreshed `README.md`, `README.tr.md`, `CONTRIBUTING.md`, `skill/omastudio/SKILL.md`, `docs/technology/{en,tr}.md`, `docs/guide/*.md`, `docs/brand_identity*.json`, and `.github/FUNDING.yml`, and expanded `tools/release/check-version.py` to check `README*.md` `VER=` and AUR `pkgver=`.
- **CI/CD verification gates:** Added Arch keyring refreshes across `ci.yml`, `release.yml`, and `pacman-repo.yml`; added C++ RHI unit test, `cargo check --manifest-path fuzz/Cargo.toml --bins`, PKGBUILD `shellcheck`, `udevadm verify`, `ruff`, and M4/M5 audit test suites to `ci.yml`; added `i18n` and `cargo test --release` gates to `release.yml`; added static asset checks to `pages.yml`.

### Fixed
- **Engine, color, HDR & GPU/CPU parity:** Fixed linear/sRGB transfer handling, `.cube` LUT validation, and GPU/CPU parity across Vulkan (`wgpu 31.0.1`) and CPU fallback pipelines.
- **Desktop Qt6/QML, RHI & i18n fixes:** Fixed `AboutDialog.qml` scrolling, `#FFDD00` Buy Me a Coffee accent and keyboard focus, `Viewport.qml` `clearDmaBuf()`, `CustomSwitch.qml` RTL thumb mirroring, `MainWindow.qml` compare/preset/undo/crop/watchdog/shutdown handling, `tools/i18n/preview.py` `mypy` typing, and `qml_tr.ts` / `qml_ar.ts` (6-form CLDR plurals) translations.
- **Static site accessibility, UX & packaging:** Converted `#stage-viewport` to a native `<button type="button">` with inset focus outlines, added `aria-controls`/panel `id` links, replaced vertical-jumping `scrollIntoView` with horizontal `tablist.scrollTo`, translated document title / `aria-label`s / `.sr-only` labels / gallery `alt`s in `site/app.js`, improved `--ink-subtle-*` contrast and `prefers-reduced-motion` handling in `site/styles.css`, fixed `tools/release/render-aur-bin.py` bash-array parsing, added MIME types and Turkish metadata to `omastudio.desktop`, and refined `packaging/udev/70-omastudio-cameras.rules` (`IMPORT{builtin}="usb_id"`, `ATTR{...}`, DJI interface guard).

### Security
- **Phase 1 hardening & GitHub upload privacy:** Required private GitHub export repositories by default (`verify_repo_private`) with explicit `--allow-public` opt-in, hardened engine/IPC/CLI/path validation, and replaced fixed `/tmp/omaraw_test_*` paths in `tests/security_tests.rs` with unique temp directories.
- **Launcher, USB tool, site & workflow hardening:** Rejected relative `XDG_*` env vars in `omastudio`/`omastudio-status`, tightened icon state permissions to `0700`/`0600`, validated language codes in `tools/i18n/update.sh`, added `umask 077` and numeric checks to `tools/fuji-usb/capture.sh` plus `os.lstat` regular-file/`256 MiB` guards to `tools/fuji-usb/decode.py`, added `rel="noopener noreferrer"` and `grep -Fq` checksum entry checks in `site/index.html` (and docs), quoted `$ssh_dir` in `release.yml` `GIT_SSH_COMMAND`, and replaced unquoted `$old_assets` iteration in `pacman-repo.yml`.

## [3.4.5] - 2026-12-14

Upgrades the Vulkan/WebGPU graphics stack to `wgpu 31.0.1` with API adaptations across the GPU pipeline and updates core build and serialization crates (`serde` and `cc`) to resolve yanked lockfile entries.

### Changed
- **GPU stack upgraded to `wgpu 31.0.1`:** Updated `wgpu` from `30.0.2` to `31.0.1` and adapted the GPU pipeline (`src/gpu/{mod,dmabuf,demosaic,local,point_ops}.rs`) for `wgpu 31` API changes — handling fallible `Option<SubmissionIndex>` returns from `Queue::submit`, setting `DeviceDescriptor::default_queue` and `TextureDescriptor::texture_binding_view_dimension`, and relying on `wgpu 31`'s automatic enablement of Vulkan external memory extensions (`VK_KHR_external_memory_fd`, `VK_EXT_external_memory_dma_buf`).
- **Dependency maintenance:** Updated `cc` from `1.12.0` to `1.13.0` and replaced yanked `serde` `1.0.229` crates (`serde`, `serde_core`, `serde_derive`) with `1.0.230` to keep `cargo audit` clean.

## [3.4.4] - 2026-12-07

Adapts OmaStudio's launcher, dock, and About dialog icons (Papercraft and Arcade) plus every QML control, scrollbar, tooltip, scope, and live theme switch to Omarchy 4.6 themes.

### Added
- **Theme-adaptive Omarchy icons (Papercraft & Arcade) with automatic sync:** Added a 16×16 pixel-art `assets/icons/arcade/omastudio.svg.tpl` alongside `assets/icons/papercraft/omastudio.svg.tpl` across `PKGBUILD`, `release.yml`, `render-aur-bin.py`, and `pacman-repo.yml`. Added `omastudio omarchy-icons [install|remove|status]` and safe first-launch / post-upgrade sync in the `omastudio` launcher (skipping `.git` icon repos, preserving user-customized templates via SHA-256 state tracking, defaulting `OMARCHY_PATH` to `~/.local/share/omarchy` and verifying `$OMARCHY_PATH/icons` + active theme `colors.toml` before calling `omarchy-theme-set-icons` so the launcher, dock, and About dialog automatically follow the active Omarchy theme and icon set).

### Fixed
- **Full Omarchy 4.6 theme adaptation across QML controls & live theme switches:**
  - `Theme.qml` now watches `~/.local/state/omarchy/current/icons.revision`, reloads `shell.toml`, `icons.revision`, and Hyprland corner/motion settings on live theme switches, supports Omarchy 4.6 short/legacy `colors.toml` aliases (`dark_bg`, `darker_bg`, `lighter_bg`, `bright_fg`, `light_fg`, `dark_fg`), auto-infers dark/light mode from background luminance when `mode` is omitted, and derives `accentHover` from the theme's accent rather than jumping to `bright_cyan`.
  - `AboutDialog.qml` displays the live rendered Omarchy app icon (reloading automatically on theme or icon-set switches) with a theme-reactive camera emblem fallback instead of the hardcoded teal `icon.svg`.
  - Styled the shared global `ToolTip` in `MainWindow.qml` with `Theme.tooltipBg`, `Theme.tooltipBorder`, `Theme.radiusSm`, and `Theme.fontFamily` while keeping `Text.PlainText` locking intact; introduced `OmaScrollBar.qml` across all 7 scroll views/lists (`LeftInspector`, `RightInspector`, `LanguageMenu`, `FilmSimulationPanel`, `CloudDialog`, `ExportDialog`, `AiChatPanel`); added theme-aware text selection highlights (`BoundedTextInput`, `AiAssistPanel`, `CloudDialog`) and input focus borders (`AiAssistPanel`); and fixed light/dark WCAG contrast & live canvas repaints across `CustomSwitch`, `ColorWheel`, `CurveEditor`, `ScopesView`, `LayersPanel`, `TopBar`, `RightInspector`, `Filmstrip`, `ToastBanner`, `ExportDialog`, `FujiPanel`, and `Viewport`.

## [3.4.3] - 2026-12-07

Binds the confirmed AI destination directly to each edit request and aborts fail-closed if Omarchy's default agent changes between confirmation and edit or switches to a different cloud agent after an earlier confirmation.

### Security
- **Bind confirmed AI destination & abort on mid-flight or post-confirmation switch:** `app/qml/AiAssistPanel.qml` now passes `--provider` and `--model <confirmed_agent>` directly to `omastudio-engine ai edit` when resuming a confirmed edit or following `omarchy`, and requires re-confirmation whenever Omarchy's default switches to a different cloud agent (including `claude` ↔ `codex` after a prior confirmation). `src/ai/provider.rs` (`resolve_with`) aborts immediately if the bound `--model` agent does not match the live default agent or if a saved `omarchy` baseline changed to another cloud agent without confirmation.

## [3.4.2] - 2026-12-07

Preserves explicit local AI provider choices when Omarchy's default agent changes, adds explicit confirmation before sending a photo when a followed default switches from local to cloud, and ships native `[omastudio]` Arch Linux `pacman` repository auto-updates for `omarchy update`.

### Added
- **GitHub-hosted Arch Linux `pacman` repository (`[omastudio]`, `x86_64` & `aarch64`):** Added `.github/workflows/pacman-repo.yml` (called automatically from `.github/workflows/release.yml` on every `v*` tag and runnable via `workflow_dispatch`) to package native `.pkg.tar.zst` archives and `repo-add` databases (`pacman-repo-x86_64` / `pacman-repo-aarch64`, `--latest=false`) and verify live `pacman -Syyu --noconfirm omastudio` installation on both architectures, enabling zero-AUR native automatic updates via `omarchy update` (`pacman -Syu`).
- **AUR `omastudio-bin` packaging & `omarchy update` auto-update automation:** Added `packaging/aur/omastudio-bin/{PKGBUILD,.SRCINFO}`, deterministic generator `tools/release/render-aur-bin.py` (syncing runtime `depends`/`optdepends` directly from root `PKGBUILD`), and a hardened `publish-aur` job in `.github/workflows/release.yml` (pinned `aur.archlinux.org` Ed25519 host key, graceful skip when `AUR_SSH_PRIVATE_KEY` is unset) so users who install `omastudio-bin` from the AUR receive automatic SHA-256-verified upgrades whenever `omarchy update` runs `yay -Sua`.
- **Automatic managed bar plugin sync after upgrades:** `omastudio` now detects when an existing managed `~/.config/omarchy/plugins/ozdil.omastudio` copy is behind the newly upgraded packaged `manifest.json`/`Panel.qml` and refreshes it locally and atomically on launch without touching unmanaged plugin installations.

### Security
- **Preserve explicit AI provider choices & confirm local-to-cloud default switches:** Changing Omarchy's default agent (`~/.config/omarchy/defaults/agent`) no longer overwrites an explicitly selected local or API provider (`omarchy-local`, `ollama`, `lmstudio`, etc.) in `app/qml/AiAssistPanel.qml`. When following Omarchy's default (`omarchy` or automatic mode) and the agent transitions from local to cloud (`claude` or `codex`), both the Edit assistant (`AiAssistPanel.qml`) and AI Chat (`AiChatPanel.qml`) now prompt for explicit confirmation (`ModalHost.qml`, translated across all 50 languages) before sending the developed photo and prompt; `src/ai/provider.rs`, `src/cli/ai.rs`, and `src/ai/agent.rs` also enforce the local-to-cloud baseline check and pin headless agent execution to the resolved agent to prevent TOCTOU swaps.

## [3.4.1] - 2026-12-07

Comprehensive 56-finding security and quality remediation across the Rust engine, Vulkan DMA-BUF/C++ RHI viewport, Qt/QML desktop app, shell launchers, Arch packaging, CI/CodeQL workflows, and mobile-responsive GitHub Pages showcase, plus GitHub default export repository privacy verification and `serde_json` security patch (`RUSTSEC-2026-0649`).

### Changed
- Redesigned the GitHub repository landing pages (`README.md`, `README.tr.md`, `docs/README.md`) with theme-adaptive dark/light screenshots, scannable feature highlights, and collapsible reference sections, and added a bilingual (EN/TR) GitHub Pages showcase site (`site/`, `.github/workflows/pages.yml`) with a 1280×640 OpenGraph social preview.
- Refreshed the root `preview.png` (`1600×1000` Omarchy 4.6 Wayland bar + OmaStudio viewport) and `omarchy-plugin/manifest.json` metadata (`v3.4.1`) for the Omarchy Plugin Marketplace (`plugins.omarchy.org`) and Omarchy Store listings.

### Fixed
- Fixed mobile responsiveness and accessibility issues on the GitHub Pages showcase site (`site/`): eliminated horizontal viewport overflow down to `320px` via `minmax(0, 1fr)` grid tracks and `min-inline-size: 0` wrapping rules, replaced the hidden mobile navigation with a single-tree native Popover-to-Inline responsive navbar (`popover="auto"`, `ResizeObserver` fit detection, CSS Anchor Positioning with static fallback, and `forced-colors` support), raised touch targets to `>= 44×44px` on coarse pointers and mobile widths, added `viewport-fit=cover`, safe-area padding, `scroll-padding-top`, `<meta name="text-scale" content="scale">`, `dvh`/`dvw` units, and zoom-safe `clamp()` typography, and fixed stacked mobile hardware table caption rendering and scroll trapping.
- **GPU, Vulkan DMA-BUF & C++ RHI stability:** Fixed Vulkan `ExportableSlot` `vkDestroyImage` double-free and `Gpu` drop-order `VkDevice` use-after-free, binary `VkSemaphore` reuse and pre-HAL queue cleanup, C++ `OmaRhiViewport` `zero_px` stack use-after-scope and cross-thread `QPointer` UAF (replaced with owned `QImage` and mutex-guarded `ResultRelay`), `wait_and_close_sync_fd` timeout/error handling, `VK_FORMAT_R16G16B16A16_SFLOAT` validation, generation-checked `reportImportResult`, 3-frame deferred Vulkan texture retirement, soft-proof LUT cache poisoning on transient GPU errors, and lazy DMA-BUF display staging/idle eviction; added `MAX_WORDS` pre-allocation checks in `gpu::layers::pack`.
- **Engine, CLI, AI, Fujifilm & desktop app reliability:** Prevented `run_bounded_command*` stdin inheritance and added `ffmpeg -nostdin` to stop daemon IPC corruption; replaced global `args.iter().position()`/`any()` scans with a single-pass sequential CLI parser with `--` terminator support and strict unknown-flag/numeric validation; fixed `provider::resolve` local-first priority, HTTP 200 `"error": null` handling, Fujifilm text/MakerNote/`white_balance` range and `NaN` clamping, ACEScg 3×3 color matrices, `ai_auto_enhance` percentile sentinels, `ml::segment` zero-output guards, `RawImage::open_from_file` format probing, `ptp` duplicate `DATA` rejection, `Catalog::upsert_indexed_at` migration error propagation, `raster` atomic temp dirs, non-UTF-8 path & `NAME_MAX` handling, and public library dimension/channel guards; fixed Qt/QML `listProc`/`cloudDisconnectProc` race conditions, folder drop leaving cloud/catalog mode, `Viewport` `Host.localPath`, `Host.localFileUrl` percent-encoding, `WatermarkOverlay` async/bounded loading, Wayland HDR `u64` math, `QT_QUICK_BACKEND=software` priority, `CurveEditor`/`applyLut` edge cases, and `tools/i18n/preview.py` QML type parity.
- **Launchers, showcase site, packaging & release tooling:** Aligned `omastudio-status` environment forwarding and offline JSON error output with `omastudio`; fixed `omastudio-dashboard` forwarding of non-empty arguments while running, `omastudio` plugin-install signal rollback and `theme reload|get` binary check, `site/app.js` zero-`innerHTML` inline `<code>`/`<strong>` preservation across language switches and copy-button timeout races, `.github/workflows/release.yml` safe version derivation on slash-containing `workflow_dispatch` branches, and `PKGBUILD` `SC2164` `cd` checks, duplicate `omaraw.desktop` removal, and `CARGO_TARGET_DIR` isolation; extended `tools/release/check-version.py` to verify all 12 `site/` version strings, cleared the unused `.cargo/audit.toml` ignore entry, and added `/fuzz` to `.github/dependabot.yml`.

### Security
- **GitHub default export repository privacy verification:** `src/cloud/github.rs` and `src/cloud/mod.rs` now verify via `GET /repos/{owner}/{repo}` that the default `<user>/OmaStudio` export repository is strictly private (and matches the expected `owner/repo` `full_name`) both during `connect` and again at `upload` time before issuing any Contents API `PUT`, failing closed if the repository already exists as public or changes visibility.
- **Dependency security updates:** Updated `serde_json` to `1.0.157` (`RUSTSEC-2026-0649`), `pin-project-lite` to `0.2.19`, `cc` to `1.12.0`, and `softprops/action-gh-release` to `v3.0.5`.
- **Memory safety, IPC & filesystem hardening:** Fixed misaligned Rust `libc::cmsghdr` control buffers in `SCM_RIGHTS` IPC (`src/preview_shm.rs`, `app/src/wayland_color.rs`); enforced root/ancestor symlink, UID, and mode validation plus zero-TOCTOU atomic `0600` PNG writes for IPC screenshots; validated `XDG_RUNTIME_DIR` in `app/src/ipc.rs` and absolute `PATH` entries in `agent`/`cloud` lookups; tightened `agent-local` key ownership/symlink checks, `0600` atomic writes for `ai-provider.json`, and `tools/fuji-usb/capture.sh` symlink/PID/`sudo chown -h --` guards; required reentrant `libraw_r` by default and warned on LibRaw `< 0.22.4` (`CVE-2026-135177`) in `build.rs`.
- **Subprocess, UI, parser & launcher isolation:** Added `curl -q` (`--disable`) and explicit `--proto` restrictions in AI/Jev HTTP clients; isolated headless AI agent environments per agent with Claude `--no-session-persistence` and Codex `-c mcp_servers={}`; placed `rclone` global flags before subcommands with `--` and `./` local path guards; isolated ExifTool `-TagsFromFile` `%` escaping, fixed non-UTF-8 `-`/`@` prefix checks, and removed unconditional `chmod 0644`; enforced dual-layer Qt `ToolTip` plain-text/HTML-escape defenses; bounded brush/retouch/XMP/DNG/`.cube` inputs and stripped untrusted XMP `lut_path`; hardened `omastudio`/`omastudio-status`/`omastudio-dashboard` against `LD_AUDIT`/`LD_DYNAMIC_WEAK`/`GCONV_PATH` and `OMASTUDIO_SECURE_ENV=1` environment-isolation bypasses.
- **Supply chain, CI SAST & GitHub Pages hardening:** Digest-pinned all `archlinux:base-devel` container images across `.github/workflows/{ci,release,codeql}.yml`; expanded `.github/workflows/codeql.yml` to scan `javascript-typescript` (`site/*.js`) and all 6 C/C++ translation units (`src/raw/libraw_shim.c` + `app/cpp/*.cpp`); wrapped the `site/index.html` archive install snippet in `( set -euo pipefail; ... )` with `curl -fsSLO` so checksum failures abort before extraction; moved inline theme initialization to `site/theme-init.js` with strict Content-Security-Policy and `Referrer-Policy` headers.

## [3.4.0] - 2026-12-02

Full Omarchy 4.6 adaptation, expanded ARM64 hardware support (Snapdragon X1/X2, NVIDIA N1/N1X & GB10, Apple Silicon, Raspberry Pi / generic `aarch64`), Omarchy Local Models & Tailscale remote AI sharing, multi-account CLI agents, symlink-free 50-language bar plugin, `qtengine 0.2.4` protection, themed Papercraft icon, Folio/Omaview export actions, 50 interface languages with `Setup > Region > Formats`, and CI/fuzzing security hardening.

### Added
- **ARM64 hardware platform & memory detection (WP-20):** Added zero-dependency, zero-`lspci` sysfs/device-tree/ACPI/PCI/DMI/`/proc/meminfo` detection (`src/hw.rs`) matching Omarchy v4.6.0-rc2 `bin/omarchy-hw-platform`: detects `x86_64`, generic `aarch64` (Raspberry Pi 4/5 & ARM servers/VMs), `aarch64-apple` (Apple Silicon M1–M3/Neo), `aarch64-qualcomm-x1` (Snapdragon X1 Hamoa `qcom,x1e80100`/`qcom,x1e78100` & Purwa `qcom,x1p42100`), `aarch64-qualcomm-x2` (Snapdragon X2 Glymur/Mahua/Kalambo), `aarch64-qualcomm` (UEFI `/sys/firmware/efi` gated), `aarch64-n1x` (NVIDIA N1/N1X via ACPI `NVDA0200:*` or PCI `10de:2e06` plus DMI `bios_version` `^0\.` pre-release check), and `aarch64-gb10` (NVIDIA GB10 / DGX Spark via PCI `10de:2e12`), alongside exact 6-value `omarchy_platform` IDs (`x86`, `aarch64`, `aarch64-apple`, `aarch64-qualcomm`, `aarch64-n1x`, `aarch64-gb10`), fail-closed contradiction detection, `/proc/meminfo` `GPUReclaim` accounting, and 8 GiB low-memory detection (`MemTotal <= 9_437_184 KiB`).
- **Additive platform diagnostics & ARM64 ML/NPU hints (WP-20):** Added `platform`, `omarchy_platform`, `arch`, and `memory` (`total_mib`, `available_mib`, `gpu_reclaim_mib`, `low_memory`, `unified_memory`) to `omastudio status`; `platform`, `unified_memory`, and `vram_cap_mib` to `omastudio gpu` (and `platform` keying in `gpu-bench-v1.json`); `platform` and actionable `hints` to `omastudio npu`; `Platform` display + **Copy system info** reporting in `AboutDialog.qml`; extended `src/ml.rs` `SYSTEM_LIB_DIRS` (`+4` CUDA/QNN directories: `/usr/local/lib64`, `/opt/cuda/lib64`, `/usr/lib/qnn`, `/opt/qcom/aistack/qairt/lib/aarch64-linux-gnu`) and verified `libQnnHtp.so` alongside `/dev/fastrpc-*` before advertising or building the Qualcomm QNN provider.
- **Omarchy 4.6 Local Models (`omarchy-local`), Tailscale sharing & multi-account agents (WP-21):** Added the `omarchy-local` (`Omarchy Local`) AI provider discovering running `kind == "text"` models from `omarchy/agent-local/status.json` and paired Tailscale `network.json` (`<host>/<recipe>`, per-host `remotes/<host>.key`, `$XDG_*` with `$HOME` fallback, `defaults/local-model` priority, `connect_local()` ordering `saved -> omarchy -> omarchy-local -> ollama -> lmstudio`); direct routing when `defaults/agent` is `local`; live `WatchedFile` updates in `AiAssistPanel.qml` and `"Omarchy Local"` / `"OL"` badges in `TopBar.qml`; and multi-account `claude`/`codex`/`grok` support via `~/.local/share/omarchy/agent-accounts/bin` and `CLAUDE_CONFIG_DIR`/`CODEX_HOME`/`GROK_HOME` + empty-string-preserving `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME` pins.
- **Omarchy 4.6 desktop & shell integration (WP-22):** Added `Host.xdgStateDir` and `Host.xdgConfigDir` properties (migrating `Theme.qml` and `AiAssistPanel.qml`), 50-language `omarchy-plugin/i18n/*.json` catalogs with live `Commons.Translations` in `omarchy-plugin/Panel.qml`, dual background export notification actions (**Open photo** in Omaview + **Open folder** in Folio via `omarchy-notification-send`), and a 512×512 themed Papercraft SVG icon template (`assets/icons/papercraft/omastudio.svg.tpl`) using Omarchy 4.6 `{{ icon_* }}` palette tokens.
- **50 interface languages & `Setup > Region > Formats` (WP-23):** Added 20 new complete QML `.ts` interface translations (`bg`, `bn`, `ca`, `et`, `fil`, `ga`, `hr`, `is`, `lt`, `lv`, `ms`, `pt` European Portuguese distinct from `pt_BR`, `si`, `sk`, `sl`, `sr` Serbian Cyrillic `Српски`, `sw`, `ta`, `ur` Urdu RTL, and `uz`) matching Omarchy v4.6.0-rc2's 50-language registry (4 RTL languages: Arabic, Hebrew, Persian, Urdu; script validation in `tools/i18n/check.py`; user guides in `docs/` remain at 30 languages), plus live `Setup > Region > Formats` date/time formatting via `$XDG_CONFIG_HOME/uwsm/env.d/51-omarchy-region` and `OMASTUDIO_FORMAT_LOCALE`.
- **ARM64 packaging, CI & Omarchy 4.6 documentation (WP-24):** Updated `PKGBUILD` and `.github/workflows/release.yml` (`x86_64` and portable `aarch64` baseline) to install all 50 `omarchy-plugin/i18n/*.json` files and `assets/icons/papercraft/omastudio.svg.tpl` and expanded `PKGBUILD` `optdepends` for NVIDIA N1/N1X & GB10 (`linux-omarchy-nvidia-open`), Snapdragon X1/X2 (`vulkan-freedreno`, `qcom-firmware-extract`), and `omarchy-local-ai`; expanded `ci.yml` `build-aarch64` with `cargo clippy --locked --workspace --all-targets -- -D warnings` and live `omastudio-engine status`/`gpu`/`npu` JSON checks; updated `README.md`, `README.tr.md`, and `skill/omastudio/SKILL.md` (including ARM64 hardware matrix, Local Models + Tailscale, Papercraft icon activation, `~/.agents/skills`, and the Glassy windows `~/.config/hypr/hyprland.lua` override after `require("default.hypr.toggles")`).

### Changed
- **8 GiB low-memory VRAM cap & unified-memory DMA-BUF hardening (WP-20):** Reduced persistent per-stage preview VRAM cache cap from 160 MiB to 96 MiB and oversized-allocation idle eviction from 10 s to 4 s on `low_memory` (8 GiB) systems; hardened `src/gpu/dmabuf.rs` for ARM64 unified-memory GPUs (checking `VK_EXT_image_drm_format_modifier`, preferring `DEVICE_LOCAL | HOST_VISIBLE` memory, rejecting `DRM_FORMAT_MOD_INVALID`, RAII slot cleanup, and latching permanent export errors for silent `memfd` fallback).
- **Symlink-free managed bar plugin & shared agent skill installation (WP-21/WP-22):** `omastudio omarchy-plugin install` now installs a symlink-free atomic managed copy (`manifest.json`, `Panel.qml`, 50 `i18n/*.json` files, `.omastudio-managed`) validated with `omarchy-plugin-validate`, migrates legacy symlinks, refuses unmanaged directories, rescans via `omarchy-shell -q shell rescanPlugins`, and enables `ozdil.omastudio`; `omastudio skill` now installs to `~/.agents/skills/omastudio/SKILL.md` and symlinks into existing harness directories (`~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes`, `~/.hermes/profiles/*`) without overwriting user files while preserving explicit `[dir]` compatibility.
- **Desktop icon alignment & launcher environment passthrough (WP-21/WP-22/WP-23):** Updated `omastudio.desktop` to `Icon=omastudio` so Papercraft icons theme the launcher, dock, and titlebars while falling back to `omastudio.svg` under `Original` (`omastudio-mono.svg` kept for compatibility); extended `omastudio`'s `/usr/bin/env -i` whitelist with `XDG_STATE_HOME`, 4 GiB shader caches (`MESA_SHADER_CACHE_MAX_SIZE`, `__GL_SHADER_DISK_CACHE_SIZE`), multi-account variables (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME`, plus empty-string-preserving `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME`), cursor/Qt/renderer variables (`HYPRCURSOR_THEME`, `HYPRCURSOR_SIZE`, `QT_WAYLAND_DISABLE_WINDOWDECORATION`, `GSK_RENDERER`, `GBM_BACKEND`), and `OMASTUDIO_FORMAT_LOCALE`.

### Fixed
- **Pre-flight Vulkan & DMA-BUF extension probe (WP-20):** Added a single-shot dynamic `dlopen("libvulkan.so.1")` pre-flight probe (`app/cpp/viewport_rhi_common.cpp`, zero `DT_NEEDED` on `libvulkan.so.1`, zero new crates) verifying a non-CPU physical device and all 5 DMA-BUF/SYNC_FD extensions before Qt Quick initializes, preventing `vkCreateDevice` startup crashes on NVIDIA N1X BIOS `0.x` (`simpledrm`), firmware-less Snapdragon, Raspberry Pi 4, or drivers missing external-memory/semaphore extensions by falling back cleanly to Vulkan+`memfd` or OpenGL/GLES/software rendering; unified case-insensitive/trimmed `OMASTUDIO_GPU=off|0|cpu|software` and `OMASTUDIO_NPU=off` parsing.
- **Qt Quick Controls style protection against `qtengine 0.2.4` (WP-22):** Enforced two-stage `"Basic"` style locking (`QT_QUICK_CONTROLS_STYLE=Basic` pre-init plus `QQuickStyle::setStyle("Basic")` via `Qt6QuickControls2` after `QGuiApplication::new()`), preventing Omarchy 4.6's `qtengine 0.2.4` (`"quickStyle": "Fusion"`) from breaking OmaStudio's custom QML controls while preserving `QT_QPA_PLATFORMTHEME` so `qtengine -> xdgdesktopportal -> Folio` file dialogs keep working.
- **Export notification argument safety (WP-22):** Guarded dash-leading filenames/titles against option-flag parsing in `omarchy-notification-send` actions and added `--` argument termination in the `notify-send` fallback.

### Security
- Hardened all GitHub Actions workflows (`ci.yml`, `codeql.yml`, `release.yml`) with top-level `permissions: {}`, least-privilege job-scoped tokens, `persist-credentials: false` on every `actions/checkout`, explicit `timeout-minutes` bounds, non-`master` `concurrency` cancellation, `$RUNNER_TEMP` object output in `codeql.yml`, and updated SHA-pinned `github/codeql-action` (`v4.39.5`) and `softprops/action-gh-release` (`v3.0.4`).
- Added `.github/CODEOWNERS`, weekly `github-actions` Dependabot updates, and automated OpenSSF Scorecard supply-chain analysis (`.github/workflows/scorecard.yml`, uploading SARIF results to GitHub Code Scanning).
- Added standalone `cargo-fuzz` (`libfuzzer-sys`) fuzzing targets under `fuzz/` covering XMP sidecars, Fujifilm JPEG/MakerNote/`.FP1`/text parsers, Hasselblad HBLM/Lensfun parsers, and untrusted `Recipe` JSON deserialization.
- Hardened `omarchy-local` and Tailscale remote model I/O and authentication (`src/ai/provider.rs`, `src/security/mod.rs`, `app/src/host.rs`): enforced `O_NOFOLLOW` + `O_NONBLOCK` + regular-file verification (preventing symlink traversal and FIFO hangs) with strict size caps (256 KiB state JSON, 512 B keys), strict DNS-label validation (`^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$`) for per-host `remotes/<host>.key` lookups (no cross-host key reuse), unconditional Bearer key stripping when a saved endpoint override differs from the discovered model endpoint, `curl -g` (`--globoff`) + strict HTTPS authority checks on stdin `-K -` requests, and `Component::ParentDir` (`..`) rejection in XDG path normalization.

## [3.3.0] - 2026-11-28

Fullstack modernization, modern Linux GPU/AI driver support, zero-copy Vulkan/DMA-BUF & 10-bit/HDR display and export pipeline, multi-architecture `aarch64` Linux support, and Omarchy 4.5 integration: OmaStudio now follows the Omarchy shell's own theme tokens, language, corners and animations live, draws its controls the way the shell does, and fits a tiled window at any Omarchy font size.

### Added
- The interface follows the language picked in Omarchy (Setup > Language, `omarchy language <code>`), and switches at once when it changes, as the desktop does. A language picked in OmaStudio still wins; "System default" means Omarchy's language, then the locale.
- `omastudio omarchy-plugin install|remove|status` puts the OmaStudio button into the Omarchy bar: it links the packaged widget into `~/.config/omarchy/plugins`, validates and enables it. The widget is now a real Omarchy 4.5 bar plugin (`BarWidget` and the shell's own `BarIconButton`), so its size, colours, tooltip and press feedback match the built-in widgets.
- A desktop notification when an export or batch export finishes while OmaStudio is in the background, as an Omarchy notification card with an "Open folder" button (`notify-send` elsewhere).
- `omastudio ipc resize <w> <h>` sets the window size, to check layouts at tiled sizes.
- `OMASTUDIO_GPU_DEVICE` selects a specific GPU adapter by 0-based ranked index or case-insensitive name/vendor substring, and `OMASTUDIO_GPU_TIMEOUT_MS` configures bounded GPU submission poll timeouts (100–300,000 ms; defaults to 5 s interactive and 30 s batch/demosaic).
- The engine daemon protocol now echoes optional `request_id` and `photo_path` fields on every response (including `full_ready` and errors), runs `export` and `batch_export` on a serialized bounded background worker so interactive commands never block, and supports clipping overlays and strict region validation on `detail` renders.
- Halo-aware row-striped execution in the GPU local stage (`local.rs` / `local.wgsl`) with tight per-recipe halo calculation (`required_halo`) and dynamic strip sizing capped at 256 MiB per binding, enabling 50–150 MP medium-format frames (including grain, vignette, geometry resampling, adjustment layers, and full-frame histogram/scope accumulation) to run on GPU even on 128 MiB storage-binding adapters while keeping 4K previews on a single-band fast path on `>= 256 MiB` adapters.
- GPU-resident preview source caching (uploading 16-bit preview pixels once per photo load instead of per slider tick), cached one-time integrated/unified-memory APU auto-benchmarking (`gpu-bench-v1.json`), persistent Vulkan `PipelineCache` (`$XDG_CACHE_HOME/omastudio/pipeline-cache`), opportunistic optional feature detection (`PIPELINE_CACHE`, `SHADER_F16`, `SUBGROUP`, `TIMESTAMP_QUERY` with `gpu_pass_ms` in `omastudio-engine bench`), priority-fair GPU job scheduling so interactive previews preempt background demosaic bands, hardware 3D-texture `Rgba16Float` LUT sampling, shared-memory tiled box blur & demosaic homogeneity passes, 6 B/px packed demosaic readback, uniform `luma_terms` with optional single-pass `hist_all`, and a parallel 65,536-entry LUT for daemon `u16 -> u8` preview conversion.
- ONNX Runtime (`api-23`) now enables `rocm`, `tensorrt` (FP16 with persistent `$XDG_CACHE_HOME/omastudio/trt-cache` engine cache), and `nvrtx` (NVIDIA TensorRT-RTX with `$XDG_CACHE_HOME/omastudio/nvrtx-cache`) alongside Linux-realistic EP ordering, zero-dependency `/dev` + `/sys` hardware presence probing (reporting both hardware-verified `providers` and `compiled_providers` in `omastudio-engine npu`), version-sorted multi-library `.so` fallback (including `/opt/rocm/lib` and `/opt/intel/openvino/runtime/lib`), and a thread-safe 3-entry LRU `Session` cache keyed by canonical path, mtime, length, and forced EP.
- Zero-copy Vulkan `QQuickRhiItem` (`OmaRhiViewport`) + Linux `DMA-BUF` + explicit `SYNC_FD` FP16 (`VK_FORMAT_R16G16B16A16_SFLOAT`) preview transport between `omastudio-engine daemon` (`wgpu-hal` Vulkan external-memory export + `VK_KHR_external_semaphore_fd`) and `omastudio-app` (Qt 6.7+ Vulkan RHI with `deviceUUID` verification, `poll()`-fenced import, and automatic runtime fallback to the Stage 4A `memfd` ring when unavailable or overridden via `OMASTUDIO_PREVIEW_MODE=auto|dmabuf|memfd|file`); `omastudio-engine gpu` now reports `dma_buf_export` capability.
- Wayland `wp-color-management-v1` display colour-space and HDR probing (`app/src/wayland_color.rs`, with `QSG_RHI_HDR` override support) configuring 10-bit wide-gamut (`10/10/10/2` `DisplayP3`/`Bt2020`) or 16-bit HDR (`16/16/16/16`) Qt `QSurfaceFormat` + `QColorSpace` swapchains, exposing active display HDR/luminance metadata on `Host` and `omastudio ipc getStatus`; GPU-accelerated 33³ Little CMS 3D LUT soft-proofing and display gamut conversion (`Rgba16Float` hardware-trilinear `texture_3d<f32>` with a 16-entry LRU cache) running directly on GPU in both zero-copy FP16 DMA-BUF and `memfd` preview modes; and IEC 61966-2.1 sRGB transfer-curve alignment (`1/2.4, 12.92`) across LibRaw sRGB decode, `Transfer::default()`, Oklab colour grading, adjustment layers, and OpenEXR linearisation so shadow/midtone tones match the embedded sRGB ICC profile without drift.
- Unclipped scene-linear float (`BufferStorage::OwnedF32(Vec<f32>)`) import and rendering for OpenEXR, Radiance HDR, and float TIFF sources (preserving `> 1.0` highlight headroom across previews, 1:1 detail views, SDR highlight recovery, and OpenEXR round-trip exports), raised matched CPU/GPU HDR headroom ceiling (`1.5 -> 6.0`), and native HDR export modes in `ExportOptions::hdr_mode` & `ExportDialog.qml` (`SDR`, `HDR10 PQ` SMPTE ST 2084 and `HLG` BT.2100 CICP for AVIF/JPEG XL/HEIF, plus ISO/IEC 21496-1 Gain Map with configurable `1.0–4.0 EV` headroom via `avifgainmaputil` for AVIF and `ultrahdr_app` for Ultra HDR JPEG) with full 30-language UI translations.
- Multi-architecture `aarch64` Linux support for Omarchy 4.5 Mac (Apple Silicon / Mesa Honeykrisp) and Snapdragon X/X2 (Mesa Turnip): `PKGBUILD` (`arch=('x86_64' 'aarch64')` and `libultrahdr` optdepend), `omastore.toml` (`[linux.aarch64]`), native `ubuntu-24.04-arm` CI job (`build-aarch64`) using digest-pinned `lfdevs/archlinuxarm:base-devel` with full CPU tests and Mesa `lavapipe` `gpu::` parity verification, and a multi-arch (`x86_64` + `aarch64`) release packaging matrix in `.github/workflows/release.yml` with `qt6-shadertools`, `vulkan-headers`, and `sqlite`.

### Changed
- Buttons, chips and toggles are drawn with the theme's `[controls]` tokens (normal, hover, focus, selected, pressed) from `shell.toml`, like the Omarchy shell: a faint fill and border, the accent in the selected label instead of a solid accent block. Menus, popups, tooltips, dialog frames and the backdrop behind dialogs use the `[menu]`, `[popups]`, `[tooltip]`, `[polkit]` tokens; Qt's own controls (scroll bars, sliders, tooltips) get the theme's palette.
- Text size, spacing and control heights follow `[font] base-size` and `[spacing]` of the theme with `~/.config/omarchy/shell.toml` on top (it overrides the theme key by key and survives theme switches); OmaStudio read only the theme's file, so a base size set there was ignored.
- Window corners and animations follow Hyprland live: OmaStudio listens for Hyprland's `configreloaded` event, so Appearance > Window Corners and `omarchy toggle animations` apply without a restart. With animations off every transition takes no time and spinners stop.
- Destructive actions use the theme's urgent colour (its red).
- File and folder choosers are the desktop's own, through xdg-desktop-portal, in its theme and with its bookmarks; `zenity` is no longer needed. A Qt platform theme the session sets (such as Omarchy's coming qtengine) is kept.
- The window fits narrow tiles: the top bar and the view toolbar fall back to icons when their labels don't fit, the left panel steps aside below about 780 px (at the base font size) and the inspector narrows, and the window can be made as small as 720 × 520.
- Modularized `MainWindow.qml` into 10 dedicated QML modules (`ShortcutRouter`, `LeftInspector`, `CenterWorkspace`, `RightInspector`, `AdjustTab`, `MasksTab`, `LooksTab`, `AiTab`, `ToastBanner`, `ModalHost`), moved undo/redo history into a bounded 100-entry Rust `cxx-qt` `HistoryController`, unified supported RAW/raster extension lists (`src/raw/supported_extensions.inc`) and the 5 built-in look presets (`src/recipe/look_presets.inc`) across engine and Qt `Host`, converted all 10 child editor panels to pure controlled components (removing `syncPanels()` and `rebindWheels()`), deleted dead `HistogramView.qml`, and added `KeyFocus` keyboard/screen-reader accessibility across switches, tabs, pills, presets, scopes, grading wheels, masks, and watermark controls.
- Modularized `src/main.rs` into `src/cli/`, `src/daemon/` (adding interactive `adjust` request coalescing), and `src/theme.rs`; unified the duplicated 8-stage `PointOps` chain and removed the dead prototype `src/dag/` module; migrated the persistent catalog to SQLite (WAL mode) in `$XDG_DATA_HOME/omastudio/catalog.db` with automatic one-time migration from `catalog.json` (preserving `catalog.json.migrated.bak`) and centralized XDG path resolution in `src/paths.rs`; replaced per-instance 750 ms polling threads in `WatchedFile` with a single shared Linux `inotify` hub; migrated Fujifilm `.FP1` and Lensfun XML parsing to `quick-xml`; consolidated temporary files and base64 encoding into `security::TempFileGuard` / `TempDirGuard` and `util::base64`; rewrote `presence::fast_separable_blur` in 100% safe Rust and achieved 100% `// SAFETY:` documentation across all remaining `unsafe` code.
- Upgraded the pinned Rust toolchain and MSRV to `1.100.0` (with `wgpu` / `naga` `30.0.2` and `nusb` `0.2.9`), enabled `clang` + `mold` linking in `.cargo/config.toml` (x86_64 and aarch64), raised `build.rs`'s default `libraw` floor to `>= 0.22` (tracking `0.22.4+` for CVE-2026-135177), updated `PKGBUILD` with `mold`, `checkdepends` (`vulkan-swrast`), MIT licence installation, and full cross-vendor GPU/AI driver `optdepends` (NVIDIA Open / legacy `580xx` / NVK, AMD RADV / ROCm, Intel ANV / OpenVINO, Apple Honeykrisp, Qualcomm Turnip), and synchronized `README`, `CONTRIBUTING`, `docs/`, `brand_identity.json`, and `skill/omastudio/SKILL.md`.
- Replaced `/dev/shm` PPM preview ping-pong between `omastudio-engine daemon` and `omastudio-app` with a zero-disk, `F_SEAL_SHRINK`-sealed `memfd` ring passed once over Unix `SOCK_SEQPACKET` `SCM_RIGHTS` and served directly through a thread-safe Qt `QQuickImageProvider` (`image://omastudio/<kind>/<slot>/<gen>`) with `QColorSpace` tagging (`sRGB`, `Display P3`, `BT.2020`, `BT.2100 PQ/HLG`), isolating interactive previews from Qt image format plugins; updated `Navigator.qml` to mirror the viewport via a 256×256 `ShaderEffectSource` (with automatic fallback under `QT_QUICK_BACKEND=software`).

### Fixed
- Buttons and chips with text no longer clip it at Omarchy's default font size and above: fixed control heights now grow with the font.
- The language menu's text no longer stays at a fixed size when the font size changes.
- The `omastudio` launcher now preserves engine, preview, proxy/TLS, and GPU/Qt6/ML driver environment variables (`OMASTUDIO_GPU_STAGES`, `OMASTUDIO_GPU_DEVICE`, `OMASTUDIO_GPU_TIMEOUT_MS`, `OMASTUDIO_PREVIEW_MODE`, `OMASTUDIO_NPU`, `ORT_DYLIB_PATH`, `WGPU_*`, `QSG_RHI_*`, `AMD_VULKAN_ICD`, `RADV_PERFTEST`, `CUDA_VISIBLE_DEVICES`, `HIP_VISIBLE_DEVICES`, `ROCR_VISIBLE_DEVICES`, `ONEAPI_DEVICE_SELECTOR`, and others), routes `omastudio bench` to the engine CLI, and finds `SKILL.md` and `omarchy-plugin` in tarball (`../share/omastudio`) layouts.
- `omastudio-status` now finds `omastudio-engine` in packaged (`/usr/bin`) and sibling tarball layouts instead of reporting `OFFLINE`, and `omastudio-dashboard` routes IPC toggle through the sanitized `omastudio` launcher.
- Closing the window now flushes pending UI state and lets the engine daemon finish pending sidecar writes via graceful shutdown (and isolated process-group reaping) instead of terminating it immediately with `SIGKILL`.
- Pressing **F6** / **Shift+F6** or **Escape** no longer throws a focus-chain error on `MainWindow`.
- Solid-accent primary buttons in the AI Assistant, Cloud and Fujifilm panels (and the red Confirm button) now use contrasting text instead of drawing the accent colour on itself.
- Typing in text fields no longer triggers single-key or edit shortcuts (`C`, `S`, `L`, `Y`, `0–5`, `X`, `P`, `U`, `E`, `Tab`, `Ctrl+Z`/`Y`/`S`/`R`).
- Subprocess execution (`run_bounded_command_with_stdin`, `run_bounded_command_stream_to_file`, and cloud streaming) now multiplexes non-blocking stdin, stdout, and stderr in a single `poll()` loop under an immediate `ProcessGroupGuard`, eliminating >64 KiB stdin deadlocks, >1 MiB stderr stalls, and PID-reuse kill races.
- `SecureDir` resolves trusted existing system/XDG base prefixes (supporting immutable Linux `/home -> /var/home` and symlinked XDG roots) while preserving strict `O_NOFOLLOW` and ownership verification inside application subtrees.
- Recipe sidecar read/write limits are aligned at 16 MiB (matching the catalog) with explicit error reporting instead of silent resets on >1 MiB brush-mask recipes.
- Recipes for `render`, `xmp export`, `ai edit`, and MCP engine tools are passed via `--recipe -` over stdin to avoid Linux's 128 KiB single-argument limit.
- GPU compute recovers transparently from driver resets and suspend/resume `DeviceLost` events (generation-tracked `RwLock<GpuSlot>` with `set_device_lost_callback` and exponential backoff) instead of staying permanently broken for the process lifetime; initial adapter storage-buffer gating is relaxed to `>= 4` (with per-stage checks for `local` and `demosaic`) and PCI vendor reporting adds VirtIO, Microsoft, Google, Imagination, and Moore Threads.
- GPU demosaic, point-ops, and local compute stages now use bounded `PollType::Wait` timeouts, RAII `StagingGuard` unmapping, explicit LIFO error-scope draining, unconditional buffer-cache invalidation on failure, and a per-frame `gpu_failed` circuit breaker so a GPU timeout/OOM falls back to CPU cleanly without hanging, leaking mapped buffers, or triggering cascading retry storms.
- Local GPU buffer caching splits `ComputeBuffers` (48 B/px with lazy F32 staging) from `DisplayBuffers` (47 B/px with 4 B/px display staging instead of 12 B/px) and evicts oversized allocations above 160 MiB after use.
- Fixed 1-pixel right/bottom border blackness across CPU and GPU bilinear samplers (`remap_16_cpu`, `render_region_8`, `apply_geometry`, `local.wgsl`), applied `baseline_exposure` via LUT on split-comparison Before frames, bounded the bitmap mask cache to a 128 MiB / 256-entry LRU with `Weak` TLS references, and removed the dead `AdjustmentLayer::clarity` field.
- Hardened photo exports and watermarks: atomic staging for external encoders (`cjxl`, `avifenc`, `ffmpeg`, `heif-enc`, `cwebp`) and multishot TIFFs, fixed `ffmpeg` AVIF encoding (no `--`, 10-bit `yuv420p10le`, lossless `-crf 0`), guarded `exiftool` paths and failure logging, overflow-checked scaling and TIFF dimensions, full 16-bit watermark white blending (`* 257`), expanded 5×9 glyph coverage (including `©`, `®`, Turkish and Latin diacritics), and empty-shutter guards.
- Rewrote XMP sidecar parsing with `quick-xml` (supporting XML comments, character/entity references, CData, control-char stripping, finite/clamped recipe sanitization, external `xmp:Rating` sync, and refusing to overwrite foreign XMP files without `--force`), and added `XDG_DATA_HOME` support and advisory `flock` locking for `Catalog`.
- Fixed AI/Jev integrations (`XDG_CONFIG_HOME` config lookup, OpenRouter `/api/v1/chat/completions` endpoint, `< 3`-channel and exact percentile guards, OpenAI-compatible HTTP 400/422 `json_object` fallback, PID/sequence-unique temp files, and safe environment passthrough for agent CLIs).
- Fixed Fujifilm, Medium Format, PTP, Cloud cache, and i18n preview edge cases: zero-dimension guards, aspect-matched baseline thumbnail fallback and LUT-suspended calibration exposure, handle-snapshot isolation and error-safe preset slot restore + `"As Shot"` WB preservation in `fuji/ptp`, atomic/validated `FlatField` I/O, bounded HBLM/PTP framing with monotonic deadlines and exact write verification, metadata-validated atomic cloud cache downloads, and up-to-date Qt Host/Hyprland mocks in `tools/i18n/preview.py`.
- Moved `Process::write()` off the Qt GUI thread onto a bounded async stdin writer thread (preserving clean EOF flushing on `gracefulStop`), and bounded Hyprland `.socket2.sock` event reads to 64 KiB with oversized-line draining.
- Fixed viewport editing and navigation: added all 4 corner + 4 edge oscillation-free aspect-locked crop handles and a 7-quarter Fibonacci Golden Spiral, live `flipH`/`flipV` preview scaling, `Tab` filmstrip visibility binding, crop undo/autosave triggering, true 1:1 pixel zoom on `Ctrl+1`, declarative `splitLine`/`viewFinder` dragging, shared `maxZoom` on pinch gestures, and tool-mode guards on left-drag/double-tap while keeping middle-button panning active.
- Fixed color grading, scopes, theme tokens, and UI bindings: corrected `ColorWheel` polar inverse sign/radius and synced both tabbed and 4-wheel grid views, made `CustomSwitch` and `ScopesView` clipping toggles purely controlled, batched Waveform/Parade/Vectorscope Canvas fills into quantized alpha buckets, converted 8-digit `#RRGGBBAA` shell tokens to Qt `#AARRGGBB`, updated `accentRed`/`accentBlue` dynamically in `loadColors()`, and fixed 7 light-theme text contrast points.
- Eliminated hidden Compare 3× preview decodes (`compareActive` gating), enabled asynchronous Loupe image decoding, bounded `Navigator` and `Filmstrip` decode sizes (`sourceSize`), split `replaceRecipe` vs `patchRecipe` to prevent cross-photo leaks or partial-update wipes, and wired monotonic `request_id` + `photo_path` freshness checks across daemon responses and one-shot `Process` workers (`xmpProc`, `LayersPanel`, `AiAssistPanel`, `FujiPanel`).
- Improved desktop UX and process diagnostics: `Process` now pipes and drains child stderr with a 4 KiB per-line bound and `stderrLine` signal, `MainWindow`/`AiAssistPanel` check `Process.write()` return values with daemon auto-recovery, `BoundedTextInput` reads the clipboard natively via Qt `QClipboard` (`Host.clipboardTextBounded`) across Wayland and X11 without spawning `wl-paste`, `ExportDialog` exposes custom ICC profiles and preserves folder/tag bindings via `Binding`, `TopBar`/`MainWindow` guard Export when no photo is open, `ShortcutRouter` unifies `Escape` across modals/AI chat/crop/loupe/compare/retouch/mask picking, `MainWindow.loadStudioCatalog` passes `--search` to `catalog query`, passive `Filmstrip` cards show catalog rating/flag badges with Nerd Font stars, `Viewport` drag-and-drop uses single-source `Host` extensions + `Host.isDirectory()`, and fixed `omarchy-plugin/Panel.qml`, `WatermarkConfig`/`WatermarkOverlay`, `LayersPanel` binding loop, `FujiPanel` icon font, and `MaskOverlay` zero-size guards.
- Hardened Fujifilm, medium-format, and developer tools: added `AutoWhitePriority`/`AutoAmbiencePriority`/`Custom1..3` WB modes and finite/clamped bounds in `fuji/fp1`, zero-dimension/empty-fit/title-sanitization guards in `fuji/calibrate`, single-pass 4-frame cached sign probing in `fuji/pixel_shift`, `O_NOFOLLOW` + pre-allocation length checks in `fuji/makernote`, `fuji/lens`, and `medium_format/tiff`, exclusive `O_CREAT|O_EXCL` atomic saves in `fuji/library`, bare-sign/`" to "`/negative-DR guards in `fuji/text`, Lensfun `version_2` search paths in `medium_format/lens`, offset/overflow checks in `medium_format/multishot`, coalesced PTP container + malformed marker handling in `tools/fuji-usb/decode.py`, `0700` dir & quoting in `capture.sh`/`tools/i18n/update.sh`, guide version checking in `tools/release/check-version.py`, and tightened `.qmllint.ini` (`MaxWarnings=0`) and CI ShellCheck (`shellcheck -x`).

### Security
- Updated `rustix` from `1.1.5` to `1.1.6` to address `RUSTSEC-2026-0486` (`GHSA-jh2m-fhpj-3vr7`), and updated yanked `lcms2` (`6.2.0` → `6.3.0`) and `lcms2-sys` (`4.0.7` → `4.2.0`).
- Hardened the LibRaw C shim and FFI boundary against integer overflow and signed truncation (`size_t` output sizes, `uint64_t` margin/pitch/black-pattern checks, Rust `checked_mul`/`try_from`, RAII buffer cleanup, and memory-backed atomic thumbnail writes instead of `fopen("wb")`); `build.rs` now links LibRaw dynamically from `pkg-config`.
- Removed OAuth `client_secret` from command-line arguments: `cloud connect` requires `--client-secret-stdin`, `CloudDialog` masks and clears the secret input, and `rclone` receives `client_secret` via `RCLONE_RESULT` instead of argv.
- Escaped backslashes and quotes and rejected CR/LF/NUL in curl `-K -` header configs (`JevClient` and AI providers) and tightened API key validation.
- Bounded MCP engine child processes with isolated process groups, monotonic timeouts, and output caps; hardened PTP USB transfers (single deadline, 1 MiB reserve cap, ZLP loop guards), medium-format crop math (`checked_add`), and ONNX segmentation tensor/config dimension validation.
- Hardened desktop IPC and config storage: advisory `flock` single-owner lock on `ipc.lock`, socket write timeouts, ownership-gated `ipc::cleanup()`, allowlisted `.png` validation for IPC `screenshot`, removal of unused `Host::env()`, and `O_NOFOLLOW` + atomic `0600` writes for UI state and language settings.
- Separated umask-respecting `0644` atomic staging (`atomic_write_user`) for user-facing exports/sidecars from strict `0600` (`atomic_write_secure`) for private credentials/state, and replaced TOCTOU reads of `.cube` LUTs, watermark logos, and `rclone.conf` with bounded `O_NOFOLLOW` `read_secure_file`.

## [3.2.1] - 2026-11-04

The 3.2.0 changes, published. The v3.2.0 tag exists, but its release workflow file was invalid, so no 3.2.0 archive was built or released.

### Fixed
- The release workflow is valid YAML again, so tagged releases build and publish, and Dependabot can read it.

## [3.2.0] - 2026-11-04

Previews, exports and full-quality renders run on a discrete GPU, 16-bit TIFF exports are about three times faster, and the AI assistant is confined to the photo it is shown.

### Added
- `omastudio-engine bench [photo] [--runs N]` times the preview pipeline as one module group after another is turned on, and `OMASTUDIO_PROFILE=1` prints the time of each pass of every render on stderr. They show where GPU work pays off.
- The top bar, the A–D version strip and the panel section headers can be used from the keyboard: **F6** and **Shift+F6** move between them (Tab still hides the panels), a ring shows the focused control, Space or Enter presses it and Escape gives the focus back to the photo. Screen readers get their names and on/off states.

### Changed
- TIFF and JPEG exports of Fujifilm RAF files carry the camera's EXIF, GPS and MakerNote without exiftool: the engine writes them with the image instead of exiftool rewriting the finished file afterwards (about 0.5 s per medium format TIFF). Other sources and formats still use exiftool.
- TIFF exports compress on every core: a 16-bit deflate TIFF (the default) of a GFX 50R photo exports in 3.1 instead of 9.9 s, a GFX 100 one in 5.8 instead of 19.9 s (22 threads), with the same pixels and 250–450 MB less memory. Uncompressed TIFFs are written straight from the image instead of a copy. LZW still compresses on one core.
- An export decodes the RAW once: the baseline exposure is measured on the full development instead of a second half-size one (unless the app already measured it), and the decode's rotation runs on every core. `OMASTUDIO_PROFILE=1` times every export step, from opening the file to exiftool.
- Full-resolution exports are faster: the histogram, which an export never shows, is no longer counted (0.7 s on a GFX 50R photo, 1.4 s on a GFX 100 one), the 16-bit histogram the API still returns is counted on all cores. `OMASTUDIO_PROFILE=1` also times the export's passes.
- Local adjustment layers (linear, radial, tone range, colour range, brush and AI/bitmap masks with their added, subtracted and intersected parts) run on a discrete GPU for previews and exports, and lens distortion and perspective correction for previews, so photos that use them no longer fall back to the CPU for the whole preview. They match the CPU to within one level on a few pixels (compared by tests with every mask kind and both corrections).
- Previews run entirely on a discrete GPU: grain, vignette, the 8-bit conversion and the histogram, waveform, parade and vectorscope counts are computed there too, and only the 8-bit frame comes back (a quarter of the data). The result matches the CPU to within one level on the occasional pixel that sits on a rounding step.
- Without local masks, the point stage hands its result to presence and detail on the GPU instead of reading it back and uploading it again, so interactive previews also run both stages there and only the finished frame is copied back.
- Texture, clarity, dehaze, midtone detail, sharpening, luminance and colour noise reduction and defringe run on a discrete GPU too, for previews and exports, with the same result as the CPU (largest difference about 1e-6, compared by a test on every module and on scaled neighbourhoods). `OMASTUDIO_GPU_STAGES` controls this stage as well.
- Exports and full-quality renders run tone, point curves, RGB mixer, skin tone, colour wheels, HSL, look LUT, film simulations, Color Chrome and gamut compression on a discrete GPU (NVIDIA, AMD through Vulkan): about 6x faster for that stage on an RTX 4060 laptop (27 instead of 167 ms for a 3840 × 2560 frame, 35 instead of 206 ms for a GFX 50R photo), with the same result as the CPU (largest difference 5e-6, compared by a test on every module and film simulation). Integrated GPUs stay on the CPU, which is faster there; `OMASTUDIO_GPU_STAGES=on` uses any GPU, `=off` none. The engine compiles the shader while the first photo loads, so the first export doesn't wait for it.
- The histogram and video scopes under the photo are counted on every core: about 70 ms instead of 370 ms for a 3840 px preview on four cores, with the same counts. Every edit redraws them, so the preview of a plain edit comes back about 40% sooner.
- Secondary text is legible in every theme: muted text has at least 4.5:1 contrast and dim text (hints, placeholders, inactive icons) at least 3:1 against the panels. The default dim colour was 2.4:1.
- GitHub Actions moved to their Node 24 releases: checkout v7, upload-artifact v7, download-artifact v8, attest-build-provenance v4, action-gh-release v3 and CodeQL v4.
- Every GitHub Action in the workflows is pinned to a full commit SHA, with its release as a comment (`actions/checkout@3d3c42e… # v7.0.1`), so a moved tag cannot change what CI and the release build run.
- The engine binary is built on the engine library instead of compiling every module a second time; its unit tests run once.
- The changelog follows Keep a Changelog and the version numbers Semantic Versioning. CI checks that `Cargo.toml`, `app/Cargo.toml`, `Cargo.lock`, `PKGBUILD` and `manifest.json` state the same version (`tools/release/check-version.py`), and the release workflow refuses a tag that doesn't match it or has no CHANGELOG section.
- `CONTRIBUTING.md` now describes building, testing, branch and commit naming, pull requests and the release steps; the security rules it held moved to `docs/development/security-standards.md`. Bug reports and feature requests use issue forms, and security reports go to private vulnerability reporting.

### Fixed
- Right-to-left languages (Arabic, Hebrew, Persian): the edit panel no longer runs past its left edge. The profile filter buttons and the AI mask buttons wrap instead of widening the panel, the right panel's tabs share the width by label length and shrink a label that still doesn't fit, buttons elide a translation longer than they are, and Latin titles (Fujifilm, film names) sit on the right like the rest of the text.
- Notices (such as the one shown when switching to Pro) appear over the photo below the version strip, centred on it, instead of covering the A–D version buttons.
- GPU demosaic: on NVIDIA and Intel GPUs about one Bayer pixel in a hundred took another interpolation direction than on the CPU, leaving wrong colours in patches along hard edges (GFX, Hasselblad and other Bayer files). The direction choice no longer depends on exact ties that GPU rounding breaks; CPU and GPU now agree (RTX 4060: 26 instead of 1262 differing values in the test scene, Intel Arc: 18).
- Editing a large file no longer queues renders: when the engine is slow (the first decode of a 100 MP file), the window waits for the answer to its last render instead of sending another every five seconds.
- If the engine stops (a crash, out of memory) while a photo is open, the next edit starts a new engine that loads the photo again, keeping the edits made in the window. Before, every edit failed until the photo was opened again.
- `omastudio-engine render --recipe` refuses a broken recipe instead of rendering without the edits, as `export` does.
- The MCP server drops a request line longer than 4 MB and answers with an error, instead of reading its rest as further messages.
- The control socket answers each connection on its own thread, so a slow call (a screenshot of a hidden workspace) no longer holds up the others.
- `omastudio ipc screenshot` answers once the PNG is written. When the window is not being drawn (its Hyprland workspace is hidden) it answers with an error after three seconds instead of OK without a file. The MCP `window_screenshot` tool reports that error.
- The launcher passes on the GPU selection variables (`__NV_PRIME_RENDER_OFFLOAD`, `__GLX_VENDOR_LIBRARY_NAME`, `DRI_PRIME`, `MESA_VK_DEVICE_SELECT`, `VK_ICD_FILENAMES`, `VK_DRIVER_FILES`, `LIBVA_DRIVER_NAME`, `NVD_BACKEND`), `OMASTUDIO_GPU`, `TZ` and the AI providers' `*_API_KEY` variables when they are set. Its clean environment dropped them, so `OMASTUDIO_GPU=off omastudio` had no effect and hybrid-graphics settings didn't reach the engine.

### Security
- The AI assistant, when it uses Omarchy's default agent Claude Code, may read only the photo it is shown: Claude Code runs with its Read tool alone, limited to that file, and without the user's settings, permission rules, hooks or MCP servers. Before, it was allowed to read any file, so an instruction hidden in a photo could have made it read another one.

## [3.1.0] - 2026-10-27

### Documentation
- A user guide covering installation, the window, every panel and tool, viewing aids, history, Fujifilm, medium format, export, cloud accounts, AI, keyboard and mouse, the command line, files and troubleshooting, with screenshots of the application.
- A technologies page: what OmaStudio is built on, the role of each part, why it was chosen, its licence, and an architecture diagram.
- Both are available in all 30 interface languages, indexed in `docs/README.md`. The README (English and Turkish) links to them and lists every shortcut and control-socket method.

### Control socket
- New methods: `openFolder <dir>`, `setMode essentials|pro`, `showSection <section>` (opens one section of the right panel and scrolls to it), `setView peaking|compare|softProof|split [on|off]` and `showAbout`.
- Ctrl+click on the Transform and Heal and clone headers keeps only that section open, as with the other sections.

### Cloud accounts
- **Connect** in the filmstrip bar adds Google Drive, OneDrive, Dropbox, Box, pCloud, Yandex Disk and GitHub accounts. Signing in happens on the service's own page in the browser.
- Each connected account has a tab next to Folders and Catalog. Its folders can be browsed; a photo is downloaded once into `~/.cache/omastudio/cloud` when it is opened, and photos selected for a batch export are downloaded first.
- Export can also upload the exported files into the account (**Upload to**).
- A folder named `OmaStudio` is created in each account on connecting (on GitHub: a private repository `OmaStudio`) and receives the uploads.
- Storage services use `rclone` with OmaStudio's own config, encrypted with a random key kept in the keyring through `secret-tool`; tokens are never stored in plain text. GitHub uses the GitHub CLI, which keeps its token in the keyring.
- Google Drive accepts a client ID of your own, as rclone's shared Google client is being retired.
- New engine commands: `cloud status|connect|list|fetch|upload|disconnect`. New control-socket calls: `showCloud`, `cloudAccounts`, `openCloud <account> [folder]`.

### Fixes
- The engine process behind the window is no longer stopped after a long editing session. The window counted everything the engine had printed since it started against a 64 MB limit meant for one reply; after some thousands of previews it closed the engine, and the next edit had to load the photo again. The limit now applies to each line.
- Stepping quickly through large photos no longer starts one full-resolution decode per photo passed. Decodes run one at a time and skip photos that are no longer open, so a folder of 100 MP GFX files no longer runs out of memory.
- Batch export runs beside the editor instead of blocking it: previews keep updating while the batch works. Photos are exported one after another, each using every core, instead of side by side; side by side needed about 1.7 GB per 100 MP photo at once.
- Exporting a photo with long brush strokes no longer fails: the recipe reaches the engine on stdin (`export <photo> --recipe -`) instead of as one command-line argument, which Linux limits to 128 KiB.
- `export` stops with an error when the recipe or the options cannot be read. Before, it exported the photo without its edits.
- The Export window shows export errors in red and no longer puts "[OK]" and "[ERR]" in front of the message.
- `omastudio cameras` and `omastudio medium-format ...` reach the engine instead of opening the window.
- The launcher keeps Omarchy's own commands (`~/.local/share/omarchy/bin`) and mise-installed tools such as `gh` and `codex` on the path, so the GitHub account and the Codex agent are found when OmaStudio is started from the app menu.
- Release archives include the desktop entry, both icons, the udev rule, `omastudio-dashboard`, `omastudio-status` and the documentation, and the release build installs `qt6-tools`, which the translations need.
- CodeQL also checks the Rust code.
- Focus peaking follows the photo and looks at it at about the size the window shows it: high-ISO noise and fine fabric prints no longer outshine the eyes of a portrait, a soft portrait or a fitted view still shows its sharpest edges, and the marks stay visible when the photo is scaled down. Detailed photos look as before.
- The About window's icon is built into the program, so it shows for local installs too (it only looked in /usr/share). The package now depends on `qt6-svg`.
- `omastudio ipc applyPreset` (and the MCP `apply_preset` tool) take the names the Looks panel shows (Muted, Vivid, Warm portrait, Black and white, Teal and orange) and report an unknown name as an error instead of answering OK.
- The Grain section resets from its header like the other sections, without a second Reset box; the AI mask buttons are no longer in capitals; Qt warnings at start-up are gone.
- The Omarchy app menu shows OmaStudio with a black-and-white icon in the same HighContrast style as Omarchy's own apps (for example Omasnap), readable on light and dark themes, instead of the fixed teal one. The colour icon stays for the About window.
- Photos shot with D-Range Priority (GFX 100 and newer bodies) now get the matching highlight protection when their camera recipe is read: Weak develops like DR200 and Strong like DR400. The picked level is also read when the camera only stores it in the "fixed" tag, so the recipe shows "Auto (weak)" instead of just "Auto".

### Languages
- The interface is translated into 30 languages, each one complete: Arabic, Chinese (Simplified and Traditional), Czech, Danish, Dutch, English, Finnish, French, German, Greek, Hebrew, Hindi, Hungarian, Indonesian, Italian, Japanese, Korean, Norwegian Bokmål, Persian, Polish, Portuguese (Brazil), Romanian, Russian, Spanish, Swedish, Thai, Turkish, Ukrainian and Vietnamese.
- OmaStudio follows the system language; the language menu in the top bar picks another one and applies it without a restart (stored in `~/.config/omastudio/language`).
- Arabic, Hebrew and Persian are laid out right to left.
- `tools/i18n/check.py` (run in CI) rejects missing translations, English left in a translation, wrong scripts and mismatched placeholders, so no language shows a mixed interface.
- The `omastudio` launcher passes the user's language through to the application.
- Building needs `qt6-tools` for `lrelease`.

### Omarchy integration
- The interface follows Omarchy live, without a restart: every colour comes from the active theme (scopes, the area around the photo and text on accent buttons included); the font is Omarchy's (`omarchy-font-set`, read from fontconfig); text sizes scale from the Omarchy shell's base size; corners follow Hyprland's rounding, so they are square on a default Omarchy setup.
- Clipping warnings stay red (highlights) and blue (shadows) in every theme.
- OmaStudio has its own icon instead of the generic camera icon.
- The top bar no longer repeats "STUDIO" next to the name.
- New About window: application icon, version, capabilities, graphics and appearance details, a privacy note, third-party licences, project links, and **Copy system info** for bug reports. Esc closes it.

### Editing screen
- The right panel has tabs: **Adjust** (profile, white balance, tone, presence; in Pro also curves, HSL, colour grading, detail, grain and colour management), **Masks** (Pro), **Looks** (presets and 3D LUTs) and **AI** (the edit assistant). Each section folds open and closed from its header; Ctrl+click keeps only that section open. The tab, the open sections and which panels are shown are remembered between sessions (`~/.config/omastudio/ui-state.json`).
- Tab hides and shows both side panels and the filmstrip together.
- Plain names everywhere: section titles are short and in sentence case, and names of other products are gone from the interface. Messages no longer carry tags such as "[OK]".
- Profiles are a compact list instead of large cards; the description is in the tooltip.
- 3D LUTs: **Load .cube file…** opens your own LUT. The four built-in named looks are no longer offered; edits that use them still render.
- Auto is a single action (the separate "Jev" auto was not reachable from the interface and has been folded in).
- The gesture hint over the photo and the "DaVinci Color Engine" line are gone.
- Each control has one place: zoom (with the current percentage) and rotate are on the bar under the photo; undo, redo, before/after and crop are in the top bar. Copy, paste, reset and XMP are a fixed row under the panel, the same in every tab.
- Fujifilm has its own section: Color Chrome for Fujifilm photos, and recipes, the camera over USB and Pixel Shift. It is also shown with no photo open, so a camera can be connected.
- With no photo open, editing sections and buttons are dimmed and inactive.
- The area around the photo is neutral dark grey by default. The button under the photo switches to middle grey or the theme colour; the choice is remembered.
- Rating and flags use star, flag and reject icons with tooltips. Nothing is drawn smaller than 10 px at the base font size.
- Section reset buttons sit in the section header only. Disabled buttons look disabled.
- "Temperature" and "Tint" instead of "Temp (Kelvin)" and "Tint (Green / Magenta)".
- The scene guess is shown only when it is at least 90 % sure, labelled as a suggestion.

### Curves
- The Tone curve section has a point curve editor over the histogram: an RGB curve and one each for red, green and blue. Click adds a point, dragging moves it, double-click removes it; the other channels' curves show faintly behind the one being edited. The curve is a monotone cubic through the points, so it never overshoots them; values above white keep their headroom.
- Point curves are stored in the recipe (`curve_points`, `curve_points_red`, `curve_points_green`, `curve_points_blue`) and written to XMP sidecars as Camera Raw's `ToneCurvePV2012` curves, which OmaStudio also reads from Lightroom and Camera Raw sidecars.
- The four region sliders stay below the editor.

### Masks
- New mask kinds: **Brush** (painted on the photo, with size, feather, flow and an erase mode) and **Colour** (colours close to one picked from the photo, with range and feather; compared in Oklab).
- A layer's mask can be built from several parts: under **Combine with**, brush, colour, luminance, linear and radial parts are added to, subtracted from or intersected with the layer's own mask. Each part can be inverted.
- Masks are edited on the photo: the brush paints with an outline of its size and shows what is painted; the colour picker takes the colour under the pointer; linear and radial masks have handles to drag.
- The luminance mask has its range and falloff controls, and the radial mask its feather, in the panel.
- Layers also adjust highlights, shadows, whites and blacks.

### Heal and clone
- New **Heal and clone** section in the Masks tab. With **Edit spots** on, a click on the photo removes what is under it: the spot is replaced from a source beside it. Drag the solid circle to move the spot and the dashed circle to pick another source; size, feather and opacity apply to the selected spot and to new ones.
- **Heal** matches the copied area to the light and colour around the spot (the edge difference is spread over the spot with the Poisson kernel, so shading carries through); **Clone** copies it as it is.
- Spots are applied to the linear photo before every other step, in the preview, the 1:1 detail view and export alike, and stored in the recipe as `retouch`.

### Transform
- New **Transform** section (Pro mode) with **Vertical**, **Horizontal** and **Scale**. Vertical straightens converging lines, such as a building photographed from below; Horizontal does the same sideways. The photo is turned as a plane about its centre (up to 30°), so the result has the right proportions rather than a stretched keystone.
- Applied with lens distortion in one resampling step, in the preview, the 1:1 detail view and export alike. Masks and heal spots stay where they were placed on the photo; their overlays follow the correction.
- Stored in the recipe as `perspective_vertical`, `perspective_horizontal` and `perspective_scale`. Not yet written to XMP sidecars.

### History and snapshots
- New **History** list in the left panel: every step of the edit, oldest first, named for what changed ("Exposure +0.70", "Tone curve", "Heal and clone"). A click goes back or forward to that step; a new edit from there replaces the later steps, as with Ctrl+Z.
- **Snapshots** keep the current edit under a name you can change, and **Restore** brings one back as a new step that Ctrl+Z can undo. They are saved in the photo's sidecar (`snapshots`), so they are still there the next time the photo opens; undo, copy and paste leave them alone.

### Soft proofing
- New **Soft proof** in Colour management (Pro mode), toggled with **S**: the preview and the 1:1 detail view show the photo as it will come out with an output profile, such as a printer and paper profile. Pick the profile (built-in spaces and every ICC file in the ICC folders, CMYK print profiles included) and the rendering intent; the edit and the export are not changed. A badge above the photo says the view is simulated, and a click on it turns proofing off.
- **Gamut warning** paints the colours the profile cannot reproduce magenta. The preview is sRGB, so it only finds colours outside profiles that are smaller than sRGB somewhere, which is what printers and papers are.
- The profile, intent and warning setting are remembered; soft proofing itself starts off.

### Loupe, focus peaking and compare
- **Loupe** (L, or the Loupe button under the photo): a square under the pointer shows the full-resolution photo at 1:1, at any zoom, rendered with the current edit.
- **Focus peaking** (Shift+F): the sharpest edges are painted green in the preview, the 1:1 detail view and the loupe, so the plane of focus shows at a glance. It is a view aid; exports are not affected.
- **Compare** (Shift+C): the current edit beside another state of the same photo, both fitted: **Before** (no edits), a grade version or any snapshot.

### Colour management
- **Gamut compression** is now a switch of its own and follows the ACES 1.3 reference gamut compression: colours pushed outside the gamut by grading come back in smoothly, colours inside it are left alone. The previous version clipped negative values outright and desaturated every strongly saturated colour.
- The working colour space list (sRGB, Display P3, Rec. 2020, ACEScg) is gone: the choice did not change the rendering (ACEScg only switched gamut compression on), and its coverage figures were wrong. The output colour space is chosen in the Export window, which converts with ICC profiles. Edits saved with ACEScg open with gamut compression on.
- **ACES tone curve** (formerly "ACES 1.3 RRT/ODT Tonemapper") is applied in linear light with the fit's own scaling. It was applied to display-encoded values, which flattened the image and capped white at 80 %. It no longer switches on gamut compression by itself, and it is named for what it is: a fitted approximation of the ACES tone scale.
- The `AcesColorManagement` processing node converts back from ACEScg after its work instead of leaving the buffer in ACEScg primaries.

### Sensors
- Monochrome sensors and linear (already demosaiced) DNG files, such as pixel-shift composites, are developed by OmaStudio's own pipeline: black level, white balance and colour matrix are applied as for Bayer and X-Trans files, instead of handing the file to LibRaw's rendering.
- Previews use the largest embedded JPEG when a file carries several.
- `omastudio-engine cameras [FILTER]` lists the cameras the RAW decoder supports; `status` reports their number.

### Opening photos
- Every RAW format LibRaw reads opens from the dialog, by drag and drop and from the folder view (Fujifilm, Hasselblad, Phase One, Leica, Pentax, Mamiya/Leaf, Canon, Nikon, Sony, Panasonic, Olympus, Sigma, DNG and others), plus JPEG, PNG, WebP, TIFF (8/16-bit and float), HEIF/HEIC, AVIF, JPEG XL, OpenEXR, Radiance HDR and PNM.
- Images with a wide-gamut ICC profile (Display P3, Adobe RGB, ProPhoto) are converted correctly instead of being read as sRGB; scene-linear EXR and HDR files are shown with the sRGB curve.
- The open dialog filters by Photos, RAW or Images, and OmaStudio is offered as an app for these file types.

### Export
- New Export window. Left: format, quality, bit depth, TIFF compression, size, colour profile, rendering intent and metadata. Right: platform presets (crop and output sharpening for Instagram, Stories, X, Facebook, YouTube) and the watermark, which moved here from the side panel, plus the output folder. Enter exports, Esc closes.
- Formats: JPEG, PNG (8/16-bit), TIFF (8/16-bit; none, LZW or ZIP compression), WebP (lossy with `cwebp` from libwebp-utils, lossless at 100; a missing `cwebp` is reported instead of silently writing a lossless file), AVIF (8/10/12-bit; lossless at 100), HEIF (8/10/12-bit with `heif-enc`), JPEG XL (8/16-bit; lossless at 100; written in the container format so camera EXIF is kept) and OpenEXR (half or full float, scene-linear, with the colour space's chromaticities). Every format except EXR carries the ICC profile.
- Exported files are readable by other users (`rw-r--r--`) whichever encoder wrote them.
- ACEScg is a working export profile (it needed an ICC file on disk before).
- Exported JPEG and TIFF files use the `.jpg` and `.tif` extensions.
- Export window: **Choose…** picks the folder; **File name** adds a tag to the name, with a preview of the result. Format tiles show the bit depth, with the use in the tooltip. Clicking an active platform preset again clears it.
- `omastudio ipc showExport` opens the Export window; `setRightTab <adjust|masks|looks|ai>` switches the panel tab.

### AI
- **Connect local AI** in the top bar uses the AI set up on this computer: Omarchy's default agent (`omarchy-default-agent`; Claude Code or Codex, with their own sign-in), else Ollama, else LM Studio. The edit assistant can use it like any other provider (`omastudio-engine ai local`, provider `omarchy`). With Claude Code or Codex the photo preview is sent to that service.
- The "Basit (AI)" mode is now called "Essentials".

## [3.0.0] - 2026-10-22

OmaStudio 3 is a new RAW engine and a standalone Qt 6 application: its own Bayer and X-Trans development on linear light, GPU demosaicing, colour management with Little CMS 2, full Fujifilm support (recipes, film simulations, lens corrections, Pixel Shift, cameras over USB), Hasselblad and other medium-format cameras, AI agents over MCP, and local AI masks.

### Upgrading from 2.x
- OmaStudio now runs as its own window, `omastudio-app`, instead of inside Quickshell. `omastudio ipc <method>` replaces `quickshell ipc call ozdil.omastudio ...`; `~/.local/share/omastudio/qml` is no longer used and can be removed. Quickshell is only needed for the bar button.
- Exposure and white balance now act on linear light. Saved recipes at 0 EV and 5500 K look the same; recipes that change exposure or temperature render somewhat differently.
- Fujifilm RAFs open at the brightness of the camera's own JPEG (baseline exposure), so they look brighter than in 2.x at the same slider values.
- The thumbnail cache is rebuilt once. Ratings, flags and colour labels in `catalog.json` are kept.
- Requires LibRaw 0.22, Qt 6.12 and Little CMS 2; release archives are built on Arch Linux for x86_64.

### Application
- OmaStudio is now a standalone Qt 6 application, `omastudio-app`, built in Rust with cxx-qt. It no longer runs inside Quickshell: the window is a regular Wayland client (app id `omastudio`, so Hyprland window rules can match it) and uses Qt's fractional scaling, so the interface is drawn at the monitor's real pixel density. The QML interface is compiled into the binary; `~/.local/share/omastudio/qml` is no longer used.
- The window listens on a control socket in `$XDG_RUNTIME_DIR/omastudio/` that only the same user can reach. `omastudio ipc <method> [args]` replaces `quickshell ipc call ozdil.omastudio ...` with the same methods (openPhoto, applyRecipe, applyPreset, setExposure, getStatus, getTheme, ...), plus `show` and `screenshot <file.png>`. Opening a photo while a window is running hands it to that window.
- The theme follows Omarchy theme changes without the extra polling timer, and the About dialog shows the application's own version.
- Pixel-exact viewport. Zoom percentages now refer to the photo's own pixels on the screen's physical pixels: 100% shows one photo pixel per screen pixel at any scale factor (1.25, 1.5, 2). As soon as the photo is shown larger than the preview, the engine renders the visible area from the full-resolution frame (decoded in the background after a photo opens) at the screen's physical resolution, with the current adjustments, and the viewport draws it unscaled. Local masks, grain, vignetting and lens distortion are positioned in whole-photo coordinates, so the detail matches the export. The 100% and 200% buttons were relative to the fitted size before.
- Fujifilm panel (Pro mode, next to the film simulations). The recipe library lists saved X RAW Studio profiles and recipe text; a recipe applies with one click, and the recipe a Fujifilm RAF or JPEG was shot with can be applied or saved to the library. A camera connected over USB (USB RAW CONV./BACKUP RESTORE) shows its custom settings C1-C7, which can be applied to the open photo, and a library recipe can be written to any slot. Supported cameras convert the open RAF in camera, optionally with the selected recipe. Selecting the RAF frames of a GFX Pixel Shift sequence in the filmstrip merges them into a DNG and opens it. New control socket methods: `fujiRecipes`, `applyFujiRecipe <label|path>` and `applyCameraRecipe [photo]`.
- The export dialog has a rendering intent selector (perceptual, relative colorimetric, saturation, absolute colorimetric) for the conversion to the output ICC profile. Relative colorimetric stays the default.
- Quickshell is now only needed for the OmaStudio button in the Omarchy bar (`Panel.qml`), which no longer depends on the application's files.

### Interchange
- XMP sidecars. "Write XMP" (and `omastudio xmp export <photo>`) writes `DSCF0001.xmp` with the Camera Raw settings that have an OmaStudio equivalent (exposure, tone, presence, parametric curve, HSL, sharpening, noise reduction, vignette, grain, crop and angle), the star rating, reject flag and colour label, plus the complete OmaStudio recipe in its own namespace, so Lightroom, Capture One, darktable and digiKam see the edit and a round trip loses nothing. "Import XMP" (and `xmp import`) reads `DSCF0001.xmp` or darktable's `DSCF0001.RAF.xmp`. An XMP written by another application is never replaced without `--force`. White balance is only exchanged as "As Shot", because OmaStudio's temperature is relative to the camera's. The MCP server has `read_xmp` and `write_xmp`.

### AI agents
- `omastudio mcp`: a Model Context Protocol server on stdin/stdout with 28 tools. Engine tools inspect, render (the preview comes back as an image), export, scan and cull photos, read and save Fujifilm recipes, merge Pixel Shift sequences and use a Fujifilm camera on USB. Window tools read the window's state, take a screenshot, open photos and apply recipes, presets, exposure, white balance and zoom through the control socket.
- AI edit assistant (panel under Film Looks). Describe the edit in plain words ("warmer, recover the sky") or leave it empty; a vision model sees the photo as currently developed with its camera data and sets exposure, white balance, tone, presence, vignette, grain and film simulation. The answer is constrained to a JSON schema and clamped to each control's range, and it can be undone like any edit. Providers: Anthropic Claude (Claude Opus 5.5 by default), OpenAI, OpenRouter, Google Gemini, and local Ollama or LM Studio servers, which need no key and keep the photo on the machine. API keys are stored in the desktop keyring through `secret-tool` (or read from `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `GEMINI_API_KEY`) and reach curl on stdin, never on a command line. Command line: `omastudio ai providers`, `ai key <provider>`, `ai use <provider> [model]`, `ai edit <photo> --prompt "..."`; control socket: `aiEdit <request>`.
- Local AI masks. "+ AI SUBJECT" and "+ AI SKY" in the local adjustment layers panel run a segmentation model on the machine and add a layer masked by its result (a new `bitmap` mask type: a grayscale image in `~/.local/share/omastudio/masks`, sampled over the whole frame, so it also lines up at 100%). Models run through ONNX Runtime, which is loaded at run time and is optional: on an NPU first (Intel Core Ultra through OpenVINO, Snapdragon X through QNN, AMD Ryzen AI through Vitis AI), then a GPU (CUDA, MIGraphX, OpenVINO, WebGPU), then the CPU, using whichever execution providers the installed ONNX Runtime includes. Nothing is downloaded: models are ONNX files the user places in `~/.local/share/omastudio/models` as `subject.onnx` and `sky.onnx` (input `[1, 3, H, W]`, output a mask; optional `<model>.json` with `mean`, `std` and `size`). `omastudio npu` shows the runtime, accelerators and models; `omastudio ai-mask <photo> --kind subject|sky` makes a mask from the command line. `OMASTUDIO_NPU=off` disables local models and `OMASTUDIO_NPU=<provider>` forces one. New control socket method `aiMask subject|sky`; new MCP tools `npu_status` and `ai_mask`.
- An agent skill (`skill/omastudio/SKILL.md`) documents the tools, command line and recipe format; `omastudio skill` installs it into `~/.claude/skills`.

### Toolchain
- Rust 1.99.1 (pinned in `rust-toolchain.toml`) and the Rust 2024 edition. Nested `if let` blocks became let-chains and the new clippy lints are fixed; behaviour is unchanged.
- The Arch package now requires LibRaw 0.22 and Qt 6.12 (`qt6-declarative`), the versions current Omarchy ships, and Little CMS 2 (`lcms2`).
- CI builds, tests and lints in an Arch Linux container, so it uses the same LibRaw, Qt and Rust packages as Omarchy instead of Ubuntu's older ones.

### Engine
- Exposure and white balance now work on linear light. LibRaw and 16-bit TIFF/PNG decodes stay linear until white balance and exposure are applied, and are display-encoded once (with the curve of the output colour space) before the tone and colour modules. Exposure is a true photographic EV step (+1 EV doubles the light) and the white balance multipliers act on light the way the camera's own do. A recipe at 0 EV and 5500 K renders as before; recipes that change exposure or temperature will look somewhat different.
- Faster previews while editing. The colour and tone stage runs from per-channel input tables and, in the editor, from a 65x65x65 table of the creative adjustments rebuilt for each change (exact computation above 90% and for exports); a 6.5 MP preview updates in about 0.5 s instead of 0.65-0.8 s on 4 cores. The editing preview of large files is limited to 3840 pixels on the long side (a 100 MP GFX file was 25 MP before); zoomed views still render from the full-resolution frame. The window sends one render at a time and skips the slider positions passed while the engine was busy, so the image follows the slider instead of replaying a queue.
- Thumbnails are always re-encoded by the engine. A JPEG, PNG or WebP that fails to decode is no longer copied into the thumbnail cache unchanged or shown from its original file; the filmstrip shows a placeholder instead, so a crafted image cannot reach Qt's image decoders without the engine's limits. *(The thumbnail cache is rebuilt once.)*

### RAW development
- OmaStudio develops Bayer and X-Trans RAW files itself. LibRaw now only unpacks the sensor data; black level (including Fujifilm's 6x6 black pattern), white balance, demosaicing and the camera colour matrix run in the engine, straight into the export's colour space.
- New demosaic for X-Trans and Bayer: four directional candidates per pixel, keeping the most homogeneous ones (Markesteijn-style), plus a median on the colour differences against false colour. On a 26 MP X-T30 RAF it matches LibRaw's 3-pass Markesteijn within 45-50 dB PSNR at the same brightness, and a full-resolution export is about 25% faster (8.3 s vs 11.0 s on 4 cores).
- Previews of X-Trans files still use LibRaw's half-size decode (larger than a 3x3 binned preview, same colours). Fixed: these previews failed once the own engine had looked at the file, because LibRaw unpacked the sensor data a second time. Sensors the new path doesn't handle (Foveon, linear DNG, Fuji SuperCCD, 4-colour CFAs) fall back to LibRaw automatically. `OMASTUDIO_DEMOSAIC=libraw` switches back to LibRaw's processing entirely.
- Demosaicing runs on the GPU. A new wgpu compute path (Vulkan on NVIDIA, AMD/RADV, Intel/ANV and Qualcomm Adreno/Turnip; OpenGL ES 3.1 where Vulkan is missing) mirrors the CPU demosaic stage by stage and gives the same result (at most 1 level in 65535 apart). Large frames are processed in bands sized to the GPU's buffer limits, so a 100 MP GFX file also works on integrated graphics. Without a usable GPU, or if a GPU job fails, the CPU path is used. Software renderers (llvmpipe) are skipped since the CPU is faster than them. `omastudio-engine gpu` shows the GPU in use and `OMASTUDIO_GPU=off` turns it off; `status` now reports the real device instead of a guess from installed files. The Arch package lists `vulkan-icd-loader` as an optional dependency.
- Large files need much less memory. The demosaic converts each tile straight to 16-bit output (no full-frame float copy), and the master export processes the photo in bands of rows with enough context for every neighbourhood filter, so the result is unchanged. A full-resolution export of a 26 MP X-T30 RAF peaks at 440 MB instead of 1.2 GB; a 100 MP GFX file needs about 1.7 GB instead of about 4.7 GB.

### Fujifilm
- Photos from Fujifilm cameras open with the recipe they were shot with. The engine reads the MakerNote of RAF and Fujifilm JPEG files itself: film simulation (including Acros/monochrome filters and Reala Ace, Bleach Bypass and Nostalgic Neg ids), highlight and shadow tone, colour, sharpness, noise reduction, clarity, grain, Color Chrome, white balance shift and dynamic range (DR200/DR400). A saved sidecar still wins.
- X RAW Studio profiles (.FP1, .FP2, .FP3) and recipes shared as text ("Film Simulation: Classic Chrome / Grain Effect: Strong, Small / White Balance: Daylight, +3 Red & -5 Blue ...") can be imported, and any recipe can be written back as an .FP1 for X RAW Studio.
- Recipe library in `~/.local/share/omastudio/fuji-recipes`. New commands: `fuji-recipe <raf|jpg|fp1|txt>`, `fuji-recipe list`, `fuji-recipe save <file> [--label]` and `fuji-recipe export <file> <out.fp1> [--device]`; the daemon gains `fuji_recipes` and `fuji_import`. Saving never overwrites a recipe with the same name.
- New Color Chrome Effect and Color Chrome FX Blue sliders (Weak = 50, Strong = 100): saturated colours, and blues for FX Blue, get deeper while keeping their hue.
- New film simulations: Reala Ace, PRO Neg. Std, Eterna Bleach Bypass, Monochrome (plain and with yellow, red and green filters) and Sepia. Nostalgic Neg. and PRO Neg. Hi are now in the film simulation panel as well.
- Film simulation calibration: `fuji-calibrate <raf>... [--any] [--dry-run]` compares the engine's neutral development of each RAF with the JPEG the camera embedded in it and fits a 33x33x33 LUT per film simulation (`~/.local/share/omastudio/film-luts/<simulation>.cube`). Calibrated LUTs replace the built-in approximation automatically; `OMASTUDIO_FILM_LUTS=off` turns them off. On an X-T30 Classic Chrome sample the held-out error falls from 28.2 to 4.0 (8-bit RGB distance). The LUTs are made from your own photos; no Fujifilm data is shipped.
- Lens corrections from the camera. Fujifilm cameras record distortion, lateral chromatic aberration and vignetting data for the mounted lens in every RAF; OmaStudio now reads it and applies it to every decode, as the camera does for its JPEGs (XF, XC and GF lenses alike). On an X-T30 sample the developed image now lines up with the camera's JPEG to within half a pixel (2.8 px before). `OMASTUDIO_LENS_CORRECTION=off` turns this off; the manual distortion slider still works on top.
- GFX Pixel Shift Multi-Shot: `fuji-pixel-shift <raf>... [--out <file.dng>]` merges a sequence into a linear DNG, like Fujifilm's Pixel Shift Combiner. Each RAF's recorded sensor offset places its photosites on a common grid: four frames give measured red, green and blue at every pixel (no demosaicing), 16 frames with half-photosite steps double the resolution (400 MP from a GFX100-series sensor). The direction of the offsets is checked against the images themselves. The DNG holds linear Rec. 2020 with the as-shot white balance, and the camera's lens corrections as standard DNG opcodes (WarpRectilinear, FixVignetteRadial). Moving subjects are not compensated.
- DNG files with lens-correction opcodes (OpcodeList3 WarpRectilinear and FixVignetteRadial, centred) are now corrected when opened.
- Fujifilm RAFs open at the brightness the camera intended. Fujifilm cameras expose the sensor to protect highlights and brighten the image while rendering it, by an amount that depends on the model, the dynamic range setting and the scene, so developments came out about a stop darker than the camera's JPEG. When a photo opens, the engine now develops a small copy with the camera's recipe and finds the exposure at which its median brightness matches the JPEG stored in the same RAF (about 0.1 s), and applies it as a baseline before the recipe's own exposure. The exposure slider still starts at 0, and the preview, zoomed views and export use the same value. `OMASTUDIO_BASELINE_EXPOSURE=off` turns it off.
- Fixed: the film simulation curves lifted black to about 20% and held white at about 75% before rescaling, which made deep shadows turn strongly coloured (a near-black blue became saturated blue in Classic Chrome). Every curve now keeps black at 0 and white at 1.
- Compatibility check: `fuji-compat <raf>... [--full]` reports for each file how the sensor is read (X-Trans or Bayer, own development or LibRaw, colour matrix, lens data), which recorded settings are only approximated, and how close the development with the camera's recipe comes to the JPEG embedded in the RAF (mean difference, brightness ratio, per-channel bias; vertical shots are compared in both rotations). A file that fails is reported and the others continue.

### Cameras over USB
- New PTP/USB layer (`ptp` module, pure Rust via nusb, no libusb or gphoto2): sessions, device info, storage and object transfer, capture, device properties and events. It is the base for tethering and in-camera RAW conversion.
- Fujifilm in-camera RAW conversion, the protocol X RAW Studio uses: `fuji-camera convert <raf> [--recipe <fp1|txt|raf>]` uploads the RAF, applies the recipe to the camera's conversion profile and saves the camera's own JPEG. `fuji-camera presets` reads custom settings C1-C7 and `fuji-camera write-preset <slot> <recipe>` stores a recipe in one. `fuji-camera list` and `info` show connected cameras.
- `tools/fuji-usb`: a capture script and decoder for documenting the USB protocol of more Fujifilm cameras by black-box observation (usbmon while X RAW Studio runs in a VM), with timestamped notes and per-setting data dumps. Not installed by the package.
- The package installs a udev rule (`70-omastudio-cameras.rules`) that gives the logged-in user access to Fujifilm cameras in PTP mode.

### Medium format
- Raws from Hasselblad (3FR, FFF), Phase One and Leaf (IIQ, MOS), Mamiya (MEF) and Pentax 645 (PEF) open in the browser, the file dialog and the engine. Hasselblad files are cropped to the camera's DefaultCrop, so the dark border photosites no longer show; Phase One files get the back's own sensor calibration (column black levels, defect map, split-sensor gains), which fixes the magenta cast on IQ4 files.
- `omastudio-engine medium-format info <raw>` reads what Phocus and Capture One read next to the sensor data: Hasselblad MakerNote (model, crop) and the Phase One directory (back, firmware, body, lens, sensor temperature).
- Lens corrections for medium format: a flat field (LCC) from a shot of an evenly lit white target corrects light falloff and colour cast per channel (`medium-format lcc-create <raw>`, written as `lcc.json` for the folder or `<raw>.lcc.json` for one file); clipped or underexposed calibration shots are refused. `--lensfun` also writes a Lensfun profile for the lens. Lensfun profiles from the system, `~/.local/share/lensfun` and `~/.local/share/omastudio/lenses` are applied to medium format files. `OMASTUDIO_LENS_CORRECTION=off` turns this off.
- 4-shot multi-shot merge for pixel-shift backs: `medium-format multishot f1 f2 f3 f4 --out merged.tif` gives full RGB at every pixel without demosaicing.
- Experimental Hasselblad tethering over Phocus's vendor USB interface (`medium-format tether list|info|iso|capture --experimental`) and a udev rule for Hasselblad and DJI USB ids. It is untested on hardware.
- `docs/medium-format.md` documents the file formats and protocols, worked out clean-room from sample files and from how Phocus, Capture One and Pentax Digital Camera Utility behave. No vendor code, colour tables or lens data are included.

### Colour & Export
- Colour management with Little CMS 2. The engine builds sRGB, Display P3, Adobe RGB (1998), ProPhoto RGB and Rec. 2020 profiles itself and embeds the profile directly in PNG, JPEG, TIFF, WebP, JXL and AVIF files. Wide-gamut export no longer needs exiftool, and Display P3 and Rec. 2020 are new export options.
- Custom RGB ICC profiles (printer, lab or display profiles in `~/.local/share/omastudio/icc`) are real conversions now: the photo is rendered in ProPhoto RGB and converted with lcms2, with black point compensation and a choice of rendering intent (`rendering_intent`, relative colorimetric by default). Non-RGB profiles are refused with a clear error.
- JPEG, PNG and other raster sources exported to a wide-gamut profile are converted from sRGB instead of falling back to sRGB.
- Profiles such as scRGB Linear and e-sRGB are no longer mistaken for sRGB.

### Removed
- OmaSend code that had been copied into this repository: the `rendezvous`, `oma-id-qr` and `force-scan` engine commands, the matching daemon commands (`rendezvous_derive`, `rendezvous_verify`, `pin_verify`), the OmaSend web pages (`assets/web/omasend`, `docs/index.html`) and the `qrcode` dependency. OmaSend lives in [omarchy-omasend](https://github.com/ozdil/omarchy-omasend) and [omasend-web](https://github.com/ozdil/omasend-web). The OmaStudio UI never used these commands.

## [2.4.0] - 2026-10-16

A large stability and correctness release covering the engine, the UI, colour handling, export and CI.

### Engine
- OmaID QR code is now a real, scannable QR code, rendered in-process when `qrencode` is not installed.
- The engine only applies `0700` permissions to directories it creates or owns, never `$HOME` or your export folders.
- Daemon hardening: bounded reads; invalid UTF-8 input no longer stops the daemon.
- Fixed crashes on monochrome (1-channel) RAW files and black/NaN highlights in HNCS film simulations.
- Thumbnails are keyed by full path, so RAW+JPEG pairs and same-named files from different cards no longer share a thumbnail. *(The old thumbnail cache is rebuilt automatically.)*
- Folder scan lists subfolders first and accepts `~`.
- Auto white balance tint sign corrected; AVIF export falls back to `ffmpeg` and reports failures.
- `inspect` keeps existing star rating, flag and colour label in the catalog.

### Colour & Export
- Wide-gamut export really works now: Adobe RGB, ProPhoto, Display P3 and Rec.2020 are rendered in the requested space and get the matching ICC profile. If the profile or `exiftool` is missing, the export falls back to sRGB and is tagged sRGB.
- The Before/After split view now uses the same tone mapping on both halves.
- Export to symlinked folders and external drives owned by another user works.
- Batch export no longer overwrites files that share a name (e.g. `DSC_0001.NEF` and `DSC_0001.JPG`).
- Bundled ICC profiles are installed with the package.

### UI
- Panels stay in sync after loading, undo, paste, AI Jev and reset.
- Slider edits are grouped into undo steps; undo no longer reverts star ratings and flags.
- Layer edits no longer corrupt undo history; deleting a layer keeps the right selection.
- Filmstrip: proper Shift range selection, Ctrl selection includes the open photo, the highlight follows the open photo.
- Export dialog: the watermark switch works, the spinner clears on error, clicks inside dialogs no longer close them.
- Recipe values of `0` are no longer replaced by defaults; theme colours load correctly.
- New shortcuts: `Ctrl+O`, `Ctrl+0` / `Ctrl+1`, `Ctrl+←` / `Ctrl+→`. Also new: an empty-viewport hint, filename eliding, and undo/redo tooltips.

### Launcher & Packaging
- The desktop entry now has `Exec=`, so the app opens from the app menu and opens a photo passed on first launch.
- The launcher passes desktop session variables (D-Bus, Hyprland, cursor theme, Qt scaling) through, fixing wrong cursor and HiDPI scale.
- Packaged installs (`/usr/bin`) find the engine correctly.
- PKGBUILD installs `omastudio-dashboard` / `omastudio-status` and lists optional dependencies (`exiftool`, `ffmpeg`, `qrencode`).

### OmaSend web
- The copy button no longer breaks on quotes; `Esc` closes modals.

### CI
- Build, test and `clippy -D warnings` run on every pull request on a pinned toolchain; the workflow token is read-only.

[Unreleased]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.6...HEAD
[3.4.6]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.5...v3.4.6
[3.4.5]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.4...v3.4.5
[3.4.4]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.3...v3.4.4
[3.4.3]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.2...v3.4.3
[3.4.2]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.1...v3.4.2
[3.4.1]: https://github.com/ozdil/omarchy-omastudio/compare/v3.4.0...v3.4.1
[3.4.0]: https://github.com/ozdil/omarchy-omastudio/compare/v3.3.0...v3.4.0
[3.3.0]: https://github.com/ozdil/omarchy-omastudio/compare/v3.2.1...v3.3.0
[3.2.1]: https://github.com/ozdil/omarchy-omastudio/compare/v3.2.0...v3.2.1
[3.2.0]: https://github.com/ozdil/omarchy-omastudio/compare/v3.1.0...v3.2.0
[3.1.0]: https://github.com/ozdil/omarchy-omastudio/compare/v3.0.0...v3.1.0
[3.0.0]: https://github.com/ozdil/omarchy-omastudio/compare/v2.4.0...v3.0.0
[2.4.0]: https://github.com/ozdil/omarchy-omastudio/compare/v2.2.0...v2.4.0
