# Maintainer: Ozan Özdil
pkgname=omastudio
pkgver=3.4.7
pkgrel=1
pkgdesc="The Complete Medium Format RAW Editor for Omarchy"
arch=('x86_64' 'aarch64')
url="https://github.com/ozdil/omarchy-omastudio"
license=('MIT')
# Arch Extra currently ships libraw 0.22.3-1; bump to 'libraw>=0.22.4' once Arch updates for CVE-2026-135177.
depends=('libraw>=0.22' 'lcms2' 'sqlite' 'diffutils' 'xdg-desktop-portal' 'qt6-base>=6.12' 'qt6-declarative>=6.12' 'qt6-wayland' 'qt6-svg' 'libjxl' 'libavif' 'libwebp-utils' 'libheif')
optdepends=(
    'quickshell: OmaStudio button in the Omarchy bar'
    'vulkan-icd-loader: GPU compute pipeline (demosaic, point ops, local filters)'
    'nvidia-utils: NVIDIA RTX 20–50 (nvidia-open) and aarch64 N1/N1X & GB10 (linux-omarchy-nvidia-open) Vulkan driver (legacy GTX 900/10xx: AUR nvidia-580xx-utils or vulkan-nouveau)'
    'vulkan-nouveau: open-source Mesa NVK Vulkan driver for NVIDIA GPUs (including legacy GTX 900/10xx)'
    'vulkan-radeon: AMD Radeon RDNA 2–4 & Strix Halo APU Vulkan driver (Mesa RADV)'
    'vulkan-intel: Intel Arc Alchemist/Battlemage & Core Ultra Xe2/Xe3 Vulkan driver (Mesa ANV)'
    'vulkan-asahi: Apple Silicon M1–M4 Vulkan driver on Linux (Mesa Honeykrisp)'
    'vulkan-freedreno: Qualcomm Snapdragon X1 (Hamoa/Purwa) & X2 (Glymur/Mahua/Kalambo) Adreno Vulkan driver (Mesa Turnip; pair with qcom-firmware-extract)'
    'qcom-firmware-extract: extract Qualcomm Adreno GPU and Hexagon NPU firmware on Snapdragon X1/X2 laptops'
    'lensfun: medium format lens correction profiles'
    'perl-image-exiftool: preserve EXIF metadata on export'
    'libultrahdr: ISO 21496-1 Ultra HDR JPEG gain-map export (ultrahdr_app)'
    'ffmpeg: AVIF export fallback'
    'curl: AI edit assistant'
    'libsecret: keep AI provider keys and cloud account keys in the keyring (secret-tool)'
    'omarchy-local-ai: Omarchy 4.6 local and Tailscale-shared AI models (omarchy models)'
    'ollama: local AI models'
    'onnxruntime: local AI masks on the NPU, GPU or CPU'
    'onnxruntime-cuda: NVIDIA CUDA / TensorRT / TensorRT-RTX acceleration for local AI masks'
    'onnxruntime-rocm: AMD ROCm / MIGraphX acceleration for local AI masks'
    'rclone: Google Drive, OneDrive, Dropbox, Box, pCloud and Yandex Disk accounts'
    'github-cli: GitHub account'
)
makedepends=('rust' 'cargo' 'pkgconf' 'clang' 'mold' 'qt6-shadertools' 'qt6-tools' 'vulkan-headers')
checkdepends=('vulkan-icd-loader' 'vulkan-swrast')
# Intentionally empty for in-tree `git clone && makepkg -si` builds from a local checkout
# (AUR / clean-chroot packaging should populate source/sha256sums with the tagged release tarball,
# which extracts into "$srcdir/omarchy-omastudio-$pkgver").
source=()
sha256sums=()

_enter_src() {
    if [[ -d "$srcdir/omarchy-omastudio-$pkgver" ]]; then
        cd "$srcdir/omarchy-omastudio-$pkgver" || return 1
    else
        cd "$startdir" || return 1
    fi
}

build() {
    _enter_src || return 1
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$srcdir/target}"
    cargo build --release --locked --workspace
}

check() {
    _enter_src || return 1
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$srcdir/target}"
    cargo test --release --locked --workspace
}

package() {
    _enter_src || return 1
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$srcdir/target}"
    install -Dm755 "$CARGO_TARGET_DIR/release/omastudio-engine" "$pkgdir/usr/bin/omastudio-engine"
    install -Dm755 "$CARGO_TARGET_DIR/release/omastudio-app" "$pkgdir/usr/bin/omastudio-app"
    install -Dm755 "omastudio" "$pkgdir/usr/bin/omastudio"
    install -Dm755 "omastudio-dashboard" "$pkgdir/usr/bin/omastudio-dashboard"
    install -Dm755 "omastudio-status" "$pkgdir/usr/bin/omastudio-status"
    ln -sf "omastudio-engine" "$pkgdir/usr/bin/omaraw-engine"
    ln -sf "omastudio" "$pkgdir/usr/bin/omaraw"

    install -d "$pkgdir/usr/share/omastudio"
    install -d "$pkgdir/usr/share/omastudio/icc"
    install -m644 assets/icc/*.icc "$pkgdir/usr/share/omastudio/icc/"
    install -Dm644 omastudio.desktop "$pkgdir/usr/share/applications/omastudio.desktop"
    install -Dm644 assets/icon.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/omastudio.svg"
    install -Dm644 assets/icon-mono.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/omastudio-mono.svg"
    install -Dm644 assets/icons/papercraft/omastudio.svg.tpl "$pkgdir/usr/share/omastudio/icons/papercraft/omastudio.svg.tpl"
    install -Dm644 assets/icons/arcade/omastudio.svg.tpl "$pkgdir/usr/share/omastudio/icons/arcade/omastudio.svg.tpl"
    # Omarchy bar widget; `omastudio omarchy-plugin install` copies it into ~/.config/omarchy/plugins
    install -Dm644 -t "$pkgdir/usr/share/omastudio/omarchy-plugin" omarchy-plugin/Panel.qml omarchy-plugin/manifest.json
    install -Dm644 -t "$pkgdir/usr/share/omastudio/omarchy-plugin/i18n" omarchy-plugin/i18n/*.json
    install -Dm644 skill/omastudio/SKILL.md "$pkgdir/usr/share/omastudio/skill/omastudio/SKILL.md"
    install -Dm644 README.md "$pkgdir/usr/share/doc/omastudio/README.md"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
    install -Dm644 packaging/udev/70-omastudio-cameras.rules "$pkgdir/usr/lib/udev/rules.d/70-omastudio-cameras.rules"
}
