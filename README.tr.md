<div align="center">

<img src="assets/icon.svg" alt="OmaStudio" width="84" height="84">

# OmaStudio

**Orta format RAW ustalığı, Linux için yerel.**

*Omarchy Linux (Wayland & Hyprland) için Rust ve Qt 6 ile geliştirilen tahribatsız 16-bit RAW düzenleyici — `x86_64` ve `ARM64` için sıfır kopyalı Vulkan önizleme, 10-bit HDR, özel Fujifilm GFX/X & Hasselblad işlem hatları, yerel yapay zekâ ve MCP.*

[Canlı Vitrin](https://ozdil.github.io/omarchy-omastudio/?lang=tr) · [Son Sürümü İndir](https://github.com/ozdil/omarchy-omastudio/releases/latest) · [Kullanım Kılavuzu (30 Dil)](docs/README.md) · [Teknolojiler](docs/technology/tr.md) · [English](README.md)

[![CI](https://img.shields.io/github/actions/workflow/status/ozdil/omarchy-omastudio/ci.yml?branch=master&style=flat-square&label=CI)](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ozdil/omarchy-omastudio?sort=semver&style=flat-square&color=00c8b7)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![Arch](https://img.shields.io/badge/Mimari-x86__64%20%7C%20aarch64-00756b?style=flat-square)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![Engine](https://img.shields.io/badge/Motor-Rust%202024%20%2B%20Vulkan-dea584?style=flat-square)](Cargo.toml)
[![UI](https://img.shields.io/badge/Arayüz-Qt%206%20%7C%20Wayland-41cd52?style=flat-square)](app/)
[![Languages](https://img.shields.io/badge/Arayüz-50%20Dil%20(4%20RTL)-1793d1?style=flat-square)](docs/README.md)
[![License: MIT](https://img.shields.io/badge/Lisans-MIT-4a5766?style=flat-square)](LICENSE)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/lang/main-tr.webp">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/theme-catppuccin-latte.webp">
  <img src="docs/images/lang/main-tr.webp" alt="Türkçe arayüzle OmaStudio ve bir Fujifilm GFX 50R RAW fotoğrafı">
</picture>

<sub>Omarchy koyu ve açık temalarınıza canlı uyum sağlar · Örnek RAW dosyaları: <a href="https://raw.pixls.us">raw.pixls.us</a> (CC0) Fujifilm GFX 50R ve Hasselblad CFV-50c</sub>

</div>

---

## Neden OmaStudio

| | |
| :--- | :--- |
| **Kendi 16-bit Rust + Vulkan Motoru** | Doğrusal ışıkta X-Trans ve Bayer demosaik, nokta işlemleri ve **150 MP**'ye kadar satır-şeritli yerel filtreler Vulkan compute (`wgpu`) üzerinde çalışır; bit düzeyinde doğrulanmış CPU yedeği ve otomatik APU kıyaslaması içerir. |
| **Sıfır Kopyalı FP16 ve 10-bit HDR** | Qt 6 RHI'ya doğrudan `DMA-BUF` + açık `SYNC_FD` görüntü aktarımı, Wayland `wp-color-management-v1` geniş gamut / HDR desteği, GPU 33³ Little CMS 2 ekran provası ve yerel **HDR10 PQ**, **HLG**, **ISO/IEC 21496-1 Gain Map** (AVIF & Ultra HDR JPEG), JPEG XL, HEIF ve OpenEXR dışa aktarma. |
| **Orta Format ve Fujifilm Yerel Desteği** | **Fujifilm GFX & X** (çekildiği film simülasyonu, Color Chrome, ton, gren ve D-Range reçetesiyle açılır; `.FP1/.FP2/.FP3` X RAW Studio kitaplığı, USB C1–C7, GFX Pixel Shift), **Hasselblad** 3FR/FFF, **Phase One** IIQ, **Leaf** MOS, **Mamiya** MEF, **Pentax 645** PEF, düz alan (LCC) ve 4 çekim multi-shot. |
| **`x86_64` ve `ARM64` Linux İçin Hazır** | Hem `x86_64` hem `aarch64` için yerel CI ve kaynak-kanıtlı sürümler — NVIDIA RTX 20–50, AMD RDNA/Strix Halo, Intel Arc, **NVIDIA N1/N1X & GB10**, **Qualcomm Snapdragon X1/X2**, **Apple Silicon** ve Raspberry Pi; dinamik `libvulkan.so.1` ön-denetimi ve otomatik 8 GiB VRAM ayarı (`96 MiB`). |
| **Gizli Yerel Yapay Zekâ ve MCP** | Yerel ONNX Runtime konu & gökyüzü maskeleri (CUDA, TensorRT, TensorRT-RTX, ROCm, OpenVINO, QNN, WebGPU, CPU), birinci sınıf **Omarchy Yerel Modelleri** (`omarchy-local`) + **Tailscale** paylaşımı, çoklu hesap CLI ajanları, JSON CLI, Unix IPC soketi ve stdio **MCP** sunucusu (`omastudio mcp`). |
| **Birinci Sınıf Omarchy v4.6 Uyumu** | Omarchy tema belirteçlerini, yazı tipi ölçeğini, Hyprland köşelerini, `Setup > Region > Formats` biçimlerini ve **50 arayüz dilini** (4 RTL dahil) canlı izler. Sembolik bağlantısız 50 dilli çubuk eklentisi, Folio/Omaview entegrasyonu ve temalı **Papercraft ve Arcade** SVG ikon şablonları ile gelir. |

---

## Görsel Tur

| Pro Renk Derecelendirme | Önce / Sonra Bölünmüş | Yerel ve Yapay Zekâ Maskeleri |
| :---: | :---: | :---: |
| ![Pro renk derecelendirme](docs/images/pro-grading.webp) | ![Önce ve sonra bölünmüş görünüm](docs/images/split.webp) | ![Yerel ve yapay zekâ maskeleri](docs/images/masks.webp) |
| **Hasselblad CFV-50c (3FR)** | **Ekran Provası ve Gamut Uyarısı** | **HDR ve Stüdyo Dışa Aktarma** |
| ![Hasselblad CFV-50c](docs/images/hasselblad.webp) | ![Ekran provası](docs/images/soft-proof.webp) | ![Dışa aktarma penceresi](docs/images/export.webp) |

<details>
<summary><strong>Daha fazla ekran görüntüsü ve canlı Omarchy temaları</strong> (Catppuccin Latte, Rosé Pine, Gruvbox, Ton Eğrisi, Onarma &amp; Klonlama, Odak Vurgusu)</summary>

| Catppuccin Latte | Rosé Pine Dawn | Gruvbox |
| :---: | :---: | :---: |
| ![Catppuccin Latte teması](docs/images/theme-catppuccin-latte.webp) | ![Rosé Pine teması](docs/images/theme-rose-pine.webp) | ![Gruvbox teması](docs/images/theme-gruvbox.webp) |
| **Ton Eğrisi ve Pro Araçlar** | **Onarma ve Klonlama** | **Odak Vurgusu** |
| ![Ton eğrisi](docs/images/pro-curve.webp) | ![Onarma ve klonlama](docs/images/heal-clone.webp) | ![Odak vurgusu](docs/images/focus-peaking.webp) |

</details>

---

## Hızlı Kurulum

> **Gereksinimler:** Wayland ve Hyprland ile Omarchy (Arch Linux), `libraw >= 0.22` (CVE-2026-135177 için `0.22.4+` önerilir), `lcms2`, `sqlite`, `qt6-{base,declarative,wayland,svg} >= 6.12` ve `xdg-desktop-portal`.

### 1. Arch / PKGBUILD, `[omastudio]` Pacman Deposu veya AUR (önerilen)

Bu deponun yerel kopyasından:

```bash
makepkg -si
```

Dilerseniz AUR üzerinden `omastudio-bin` paketini kurabilir (`yay -S omastudio-bin`) veya hazır `[omastudio]` GitHub `pacman` deposunu (`pacman-repo-x86_64` / `pacman-repo-aarch64` sürüm notları) etkinleştirerek `omarchy update` ile otomatik güncelleme alabilirsiniz.

Uygulamayı, Rust motorunu, ICC profillerini, masaüstü girdisini, 50 dilli Omarchy çubuk eklentisini, Papercraft ve Arcade SVG ikon şablonlarını, ortak ajan becerisini, MIT lisansını ve Fujifilm USB PTP udev kuralını (`70-omastudio-cameras.rules`) kurar.

### 2. Hazır Sürüm Arşivi (`x86_64` & `aarch64`)

[GitHub Sürümler](https://github.com/ozdil/omarchy-omastudio/releases/latest) sayfasından `omastudio-<sürüm>-x86_64-linux.tar.gz` veya `omastudio-<sürüm>-aarch64-linux.tar.gz` arşivini `checksums.txt` ile birlikte indirin, SHA-256 özetini doğrulayın ve `~/.local` altına kurun:

```bash
ARCH=$(uname -m)   # x86_64 veya aarch64
VER=3.4.6
grep -Fq "  omastudio-${VER}-${ARCH}-linux.tar.gz" checksums.txt
sha256sum --ignore-missing -c checksums.txt
tar -xzf "omastudio-${VER}-${ARCH}-linux.tar.gz"
install -Dm755 "omastudio-${VER}-${ARCH}-linux/bin/"* -t ~/.local/bin/
mkdir -p ~/.local/share/omastudio
cp -r "omastudio-${VER}-${ARCH}-linux/share/omastudio/"* ~/.local/share/omastudio/
```

### 3. Kaynaktan Derleme

Derleme için Rust `1.100.0+` (`rust-toolchain.toml` ile sabitlenmiş), `clang`, `mold`, `pkgconf`, `vulkan-headers`, `sqlite`, `libraw>=0.22`, `lcms2`, `qt6-shadertools` ve `qt6-tools` gerekir:

```bash
cargo build --release --locked --workspace
install -Dm755 target/release/omastudio-engine target/release/omastudio-app omastudio -t ~/.local/bin/
install -d ~/.local/share/omastudio/icc
install -m644 assets/icc/*.icc ~/.local/share/omastudio/icc/
omastudio
```

Platform, Vulkan GPU ve yapay zekâ hızlandırıcılarını doğrulamak için:

```bash
omastudio status && omastudio gpu && omastudio npu
```

---

## Linux GPU ve ARM64 Donanım Desteği

| Donanım | Vulkan hesaplama sürücüsü | Yerel yapay zekâ maskeleri (ONNX Runtime) |
| :--- | :--- | :--- |
| **NVIDIA RTX 20–50** (`x86_64`, Turing–Blackwell) | `nvidia-open` + `nvidia-utils` (R590–R615+) | `onnxruntime-cuda` / `onnxruntime-opt-cuda` (CUDA, TensorRT, TensorRT-RTX) |
| **NVIDIA GTX 900/10xx** (`x86_64`, Maxwell/Pascal) | AUR `nvidia-580xx-dkms` + `nvidia-580xx-utils` ya da Mesa NVK (`vulkan-nouveau`) | `onnxruntime` (CPU / WebGPU) |
| **AMD Radeon** (`x86_64`, RDNA 2–4 ve Strix Halo APU) | `vulkan-radeon` (Mesa RADV) | `onnxruntime-rocm` / `onnxruntime-opt-rocm` (ROCm / MIGraphX) |
| **Intel Arc ve Core Ultra** (`x86_64`, Xe / Xe2 / Xe3) | `vulkan-intel` (Mesa ANV, Linux `xe` KMD) | OpenVINO Runtime (Intel NPU / GPU / CPU) |
| **NVIDIA N1 / N1X ve GB10** (`aarch64`: Dell XPS 16 N1X, ASUS ProArt P14 N1X, Lenovo Pro 9 15N1X11, HP OmniBook X 14, DGX Spark) | BIOS ≥ 1.0 üzerinde `linux-omarchy-nvidia-open` + `nvidia-utils` (birleşik bellekli Blackwell GPU); BIOS `0.x` (`simpledrm`) üzerinde çökmesiz otomatik geri dönüş | BIOS ≥ 1.0 üzerinde `onnxruntime-cuda` (CUDA / TensorRT); BIOS `0.x` üzerinde güvenli CPU geri dönüşü |
| **Qualcomm Snapdragon X1 (Hamoa/Purwa) ve X2 (Glymur/Mahua/Kalambo)** (`aarch64`) | `vulkan-freedreno` (Mesa Turnip) + `qcom-firmware-extract` (`linux-firmware-qcom`) | Hexagon NPU üzerinde QNN (`libQnnHtp.so`); otomatik güvenli WebGPU / XNNPACK / CPU geri dönüşü (`onnxruntime`) |
| **Apple Silicon M1–M3 / Neo** (`aarch64-apple`, `omarchy-mac`) | `vulkan-asahi` (Mesa Honeykrisp) + geniş gamut EDID; DMA-BUF uzantıları yoksa güvenli geri dönüş | `onnxruntime` (CPU / XNNPACK / WebGPU) |
| **Genel `aarch64`** (Raspberry Pi 4/5, ARM VM ve sunucular) | Ön-denetimli Vulkan + DMA-BUF uzantı kontrolü ile güvenli otomatik geri dönüş (`memfd` / OpenGL ES / yazılım); otomatik 8 GiB VRAM sınırı (`96 MiB`) | `onnxruntime` (CPU / XNNPACK) |

> **ARM64 ve birleşik bellek güvenliği:** Qt 6 Vulkan aygıtı oluşturmadan önce OmaStudio dinamik `libvulkan.so.1` ön-denetimiyle donanım bağdaştırıcısını ve 5 DMA-BUF/SYNC_FD uzantısını doğrular; mevcut değilse (N1X BIOS `0.x` `simpledrm`, `qcom-firmware-extract` öncesi Snapdragon veya Raspberry Pi 4/5) çökmeden Vulkan + `memfd`, OpenGL ES veya CPU'ya döner. 8 GiB cihazlarda (`<= 9216 MiB`) kalıcı VRAM önbelleği `160 MiB`'den `96 MiB`'e indirilir (4 sn boşta tahliye) ve `/proc/meminfo` `GPUReclaim` hesaba katılır.
>
> Çalışma zamanı kontrolleri: `OMASTUDIO_GPU=off|software`, `OMASTUDIO_GPU_STAGES=on|off`, `OMASTUDIO_GPU_DEVICE=<indeks|ad>`, `OMASTUDIO_GPU_TIMEOUT_MS=<ms>`, `OMASTUDIO_PREVIEW_MODE=auto|dmabuf|memfd|file`, `OMASTUDIO_NPU=<ep>`, `ORT_DYLIB_PATH=<yol>`, `QSG_RHI_BACKEND=vulkan|opengl`.

---

## Omarchy v4.6 Entegrasyonu

### Yerel Modeller, Tailscale Paylaşımı ve Çoklu Hesap Ajanları

* **Omarchy Local (`omarchy-local`):** Çalışan `kind == "text"` modellerini `~/.local/state/omarchy/agent-local/status.json` (`$XDG_STATE_HOME` öncelikli) ve eşleşmiş **Tailscale** cihazlarını `network.json` dosyasından okur; kimlik doğrulamayı `~/.config/omarchy/agent-local/key` ve cihaz bazlı `remotes/<host>.key` ile stdin üzerinden (`curl -K -`) yapar.
* **Canlı ajan yönlendirme:** `~/.config/omarchy/defaults/local-model` ayarını izler ve `defaults/agent` değeri `local` olduğunda doğrudan `omarchy-local`'a yönlendirir. Omarchy 4.6 çoklu hesap `PATH` (`~/.local/share/omarchy/agent-accounts/bin`) ve `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GROK_HOME` / `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME` değişkenlerini iletir.

### Yönetilen Çubuk Eklentisi, Folio, Omaview ve Tema Uyumlu İkonlar

```bash
# Sembolik bağlantısız 50 dilli çubuk eklentisini kur (omarchy-plugin-validate ile doğrulanır)
omastudio omarchy-plugin install

# Papercraft ve Arcade SVG ikon şablonlarını ~/.config/omarchy/icons altına kur ve
# omarchy-theme-set-icons ile yenile (Omarchy'de ilk açılışta otomatik çalışır; devre dışı bırakmak için `remove`)
omastudio omarchy-icons install

# Ortak ajan becerisini (~/.agents/skills/omastudio/SKILL.md) kur ve MCP sunucusunu kaydet
omastudio skill
claude mcp add omastudio -- omastudio mcp
```

* **Folio ve `qtengine 0.2.4`:** Qt Quick Controls stilini `Basic` olarak kilitler (`QT_QUICK_CONTROLS_STYLE=Basic` + `QQuickStyle::setStyle("Basic")`) ki `qtengine`'in `Fusion` stili özel QML kontrollerini bozmasın; aynı anda `QT_QPA_PLATFORMTHEME` (`qtengine` → `xdgdesktopportal` → **Folio**) korunur.
* **Omaview ve Folio dışa aktarma bildirimleri:** Arka plan dışa aktarma kartları (`omarchy-notification-send`) **Fotoğrafı aç** (Omaview) ve **Klasörü aç** (Folio) eylemlerini sunar.

### Glassy Pencereler Renk Doğruluğu Geçersiz Kılma

Omarchy 4.6'nın Glassy pencere anahtarı (`default/hypr/toggles/window-glassy.lua`) tüm pencerelere `0.75` opaklık ve bulanıklık uygular; bu da RAW renk doğruluğunu ve kontrastı bozar. Glassy modu açıkken OmaStudio'yu tamamen opak ve bulanıklıksız tutmak için şu kuralı **`~/.config/hypr/hyprland.lua` dosyasının en altına, `require("default.hypr.toggles")` satırından SONRA** ekleyin:

```lua
o.window("^omastudio$", { opacity = "1.0 override 1.0 override 1.0 override", no_blur = true })
```

Hyprland'ı yeniden yükleyip doğrulayın:

```bash
hyprctl reload && hyprctl configerrors
```

> **Önemli:** Bu kuralı `~/.config/hypr/looknfeel.lua` içine **koymayın** — `hyprland.lua`, `require("hypr.looknfeel")` dosyasını `require("default.hypr.toggles")` satırından **önce** yüklediği için `window-glassy.lua` sonradan çalışır ve onu ezer.

---

## Mimari

`omastudio-app` (`cxx-qt` ile Rust ana süreçli Qt 6 / QML) ve `omastudio-engine` (Rust) **yalıtılmış ayrı süreçler** olarak çalışır; JSON satırları ve sıfır kopyalı FP16 `DMA-BUF` (ya da mühürlü `memfd`) halkalarıyla haberleşir. RAW çözmedeki bir hata arayüzü düşüremez ve aynı motor CLI, betikler ve MCP ajanlarına da hizmet eder.

```mermaid
flowchart LR
    A["RAW sensör verisi<br/>(LibRaw 0.22)"] --> B["Siyah seviye &amp; WB<br/>(16-bit doğrusal)"]
    B --> C["X-Trans / Bayer Demosaik<br/>(Vulkan ya da CPU)"]
    C --> D["Kamera matrisi<br/>(çalışma uzayı)"]
    D --> E["Ton, renk &amp; film sim.<br/>(Vulkan ya da CPU)"]
    E --> F["Maske, ayrıntı, rötuş &amp; lens<br/>(Vulkan ya da CPU)"]
    F --> G["DMA-BUF / LCMS2<br/>ve HDR Kodlayıcılar"]
```

---

## Ayrıntılı Başvuru

<details>
<summary><strong>Tam Özellik Listesi (14 Alan)</strong></summary>

| Alan | Sundukları |
| :--- | :--- |
| **RAW geliştirme** | Kendi doğrusal X-Trans ve Bayer demosaik, kamera renk matrisi ve siyah seviyeleri, 150 MP'ye kadar Vulkan compute, eşdeğer CPU yolu, otomatik APU kıyaslaması, 8 GiB VRAM sınırı (`96 MiB`). |
| **Orta format** | Sensörden dışa aktarmaya 16-bit hat: Hasselblad 3FR/FFF varsayılan kırpma, Phase One ve Leaf IIQ/MOS kalibrasyonu, Mamiya MEF, Pentax 645 PEF, düz alan (LCC) ve 4 çekim multi-shot. |
| **Fujifilm** | Çekildiği reçeteyle (film simülasyonu, ton, renk, gren, Color Chrome, WB kayması, D-Range Priority) kamera JPEG parlaklığında açılır; XF/XC/GF objektif düzeltmeleri; `.FP1/.FP2/.FP3` ve metin reçete kitaplığı; USB C1–C7 okuma/yazma; kamera içi dönüştürme; GFX Pixel Shift DNG birleştirme. |
| **Düzenleme** | Beyaz dengesi, ton, varlık, nokta ve RGB ton eğrileri, renk karıştırıcı, üç yollu renk derecelendirme, kanal karıştırıcı, 3D LUT, ayrıntı ve optik, perspektif, film greni, kırpma ve düzeltme. |
| **Yerel çalışma** | Doğrusal, dairesel, parlaklık, renk, fırça ve YZ konu/gökyüzü maskeleri (ekle/çıkar/kesiştir); leke onarma ve klonlama. |
| **Renk yönetimi** | Little CMS 2 (`sRGB`, `Display P3`, `Adobe RGB`, `ProPhoto RGB`, `Rec. 2020`, `ACEScg`, özel ICC), gamut sıkıştırma, ACES ton eğrisi, gamut uyarılı 33³ GPU 3D LUT ekran provası. |
| **Görüntüleme** | Her HiDPI ölçeğinde gerçek %100 yakınlaştırma, büyüteç, odak vurgusu, yan yana karşılaştırma, önce/sonra, kırpılma uyarılı histogram, dalga formu, RGB parade ve vektörskop. |
| **Geçmiş** | Adlandırılmış geçmiş adımları, anlık görüntüler, fotoğraf başına A–D sürümleri, düzenleme kopyala/yapıştır, Lightroom, Capture One, darktable ve digiKam için standart XMP yan dosyaları. |
| **Kitaplık** | Klasörler ve yıldız puanı, seç/reddet bayrağı, renk etiketli SQLite (WAL) kataloğu. Orijinaller asla değişmez. |
| **Dışa aktarma** | Gömülü ICC profilli JPEG, PNG, TIFF, WebP, AVIF, HEIF, JPEG XL ve OpenEXR; HDR10 PQ / HLG / ISO Gain Map, yeniden boyutlandırma, çıktı keskinleştirme, filigran, toplu dışa aktarma ve bulut yükleme. |
| **Bulut** | Google Drive, OneDrive, Dropbox, Box, pCloud, Yandex Disk (`rclone`) ve GitHub (`gh`); gizli bilgiler sistem anahtarlığında kalır. |
| **Yapay zekâ** | Omarchy Yerel Modelleri (`omarchy-local` + Tailscale), çoklu hesap Claude/Codex/Grok, Ollama, LM Studio veya bulut sağlayıcılarla düzenleme asistanı; yerel ONNX Runtime maskeleri. |
| **Otomasyon** | JSON CLI, yetkilendirilmiş Unix IPC kontrol soketi ve stdio MCP sunucusu (`omastudio mcp`). |
| **Omarchy** | Canlı tema, yazı tipi, Hyprland köşeleri, `Setup > Region > Formats`, 50 arayüz dili (4 RTL), sembolik bağlantısız çubuk eklentisi, Folio/Omaview uyumu ve Papercraft & Arcade SVG ikon şablonları. |

</details>

<details>
<summary><strong>Klavye Kısayolları ve Fare Denetimleri</strong></summary>

| Tuş | İşlem |
| :--- | :--- |
| `Ctrl+O` / `Ctrl+S` / `Ctrl+R` | Fotoğraf aç / Düzenlemeyi kaydet / Sıfırla |
| `Ctrl+Z` / `Ctrl+Shift+Z` veya `Ctrl+Y` | Geri al / Yinele |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Düzenlemeyi kopyala / yapıştır |
| `Ctrl+←` / `Ctrl+→` | Önceki / Sonraki fotoğraf |
| `Ctrl+0` / `Ctrl+1` | Pencereye sığdır / %100 (1:1 piksel) |
| `1`–`5`, `0` · `P`, `X`, `U` | Yıldız puanı (`0` temizler) · Seç, Reddet, Temizle |
| `C` · `Y` · `S` · `L` | Kırpma · Önce/Sonra · Ekran provası · Büyüteç |
| `Shift+F` · `Shift+C` · `Alt+1`…`Alt+4` | Odak vurgusu · Karşılaştırma · A–D sürümleri |
| `E` · `Tab` · `F6` / `Shift+F6` · `Esc` | Dışa aktar · Panelleri gizle/göster · Odak gezintisi · Kapat |

Fare: tekerlek imleç noktasında yakınlaştırır, `Shift`+tekerlek yana kaydırır, `Alt`+tekerlek döndürür, çift tıklama sığdır / %200 arasında geçiş yapar, bölüm başlığına `Ctrl`+tıklama yalnızca o bölümü açık tutar.

</details>

<details>
<summary><strong>Komut Satırı, Kontrol Soketi ve MCP Başvurusu</strong></summary>

Her motor komutu tek bir JSON nesnesi yazdırır:

```bash
omastudio inspect DSCF0001.RAF                     # kamera, objektif, pozlama, histogram, sahne
omastudio export DSCF0001.RAF --recipe '{"exposure":0.5}' --options '{"format":"jpeg"}'
omastudio fuji-recipe DSCF0001.RAF                 # kameranın gömülü Fujifilm reçetesi
omastudio fuji-camera info | presets               # USB PTP kamera bilgisi ve C1–C7 yuvaları
omastudio fuji-pixel-shift DSCF*.RAF --out merged.dng
omastudio medium-format lcc-create white.IIQ       # düz alan (LCC) kalibrasyonu
omastudio xmp export DSCF0001.RAF                  # Lightroom / Capture One / darktable XMP
omastudio cameras GFX                              # desteklenen kameralar
omastudio status | gpu | npu | bench               # platform, VRAM sınırı, NPU ipuçları ve kıyaslama
omastudio --cli help                               # tüm komutlar
```

**Kontrol soketi** (`$XDG_RUNTIME_DIR/omastudio/ipc.sock`, yalnızca aynı kullanıcı): `omastudio ipc <yöntem> [argümanlar]` — `openPhoto`, `openFolder`, `applyRecipe`, `applyPreset`, `setExposure`, `setWarmth`, `setMode essentials|pro`, `setRightTab`, `showSection`, `setView peaking|compare|softProof|split`, `setZoom fit|<ölçek>`, `showExport`, `showCloud`, `showAbout`, `getStatus` ve `screenshot <dosya.png>`.

**MCP ve ortak beceri:** `omastudio mcp`, Claude Code, Codex, opencode, Gemini CLI, Pi, Hermes ve diğer ajanlar için stdio Model Context Protocol sunucusu sunar. `omastudio skill`, beceriyi kanonik olarak `~/.agents/skills/omastudio/SKILL.md` altına kurar ve mevcut `~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes`, `~/.hermes/profiles/*` dizinlerine bağlar.

</details>

<details>
<summary><strong>Dosyalar ve Depolama Yolları</strong></summary>

| Yol | İçerik |
| :--- | :--- |
| `<fotoğraf>.omastudio` | Tahribatsız fotoğraf düzenleme yan dosyası (umask uyumlu `0644`) |
| `~/.local/share/omastudio/catalog.db` | SQLite WAL kataloğu (puanlar, bayraklar, etiketler, üstveri) |
| `~/.local/share/omastudio/fuji-recipes/` | Kaydedilmiş Fujifilm reçeteleri |
| `~/.local/share/omastudio/icc/` | Özel ICC profilleri |
| `~/.local/share/omastudio/models/` | Yerel ONNX modelleri (`subject.onnx`, `sky.onnx`) |
| `~/.config/omastudio/` | Ayarlar, arayüz durumu, dil, bulut hesapları |
| `~/.cache/omastudio/` | Önizlemeler, Vulkan işlem hattı önbelleği, bulut önbelleği |
| `~/.agents/skills/omastudio/SKILL.md` | Ortak yapay zekâ ajan becerisi |
| `~/.config/omarchy/plugins/ozdil.omastudio/` | Yönetilen sembolik bağlantısız Omarchy çubuk eklentisi |
| `~/.config/omarchy/icons/{papercraft,arcade}/omastudio.svg.tpl` | Yönetilen tema uyumlu Papercraft ve Arcade SVG ikon şablonları |

</details>

<details>
<summary><strong>50 Arayüz Dili ve 30 Dilde Belgeler</strong></summary>

Arayüz ve çubuk eklentisi Omarchy v4.6 ile uyumlu **50 dilde** sunulur: Almanca, Arapça, Bengalce, Bulgarca, Çekçe, Çince (Basitleştirilmiş ve Geleneksel), Danca, Endonezce, Estonca, Farsça, Filipince, Fince, Fransızca, Hırvatça, Hintçe, Hollandaca, İbranice, İngilizce, İrlandaca, İspanyolca, İsveççe, İtalyanca, İzlandaca, Japonca, Katalanca, Korece, Lehçe, Letonca, Litvanca, Macarca, Malayca, Norveççe Bokmål, Özbekçe, Portekizce (Brezilya ve Portekiz), Rumence, Rusça, Sırpça (Kiril), Sinhalaca, Slovakça, Slovence, Svahili, Tamilce, Tayca, Türkçe, Ukraynaca, Urduca, Vietnamca ve Yunanca — Arapça, İbranice, Farsça ve Urduca için 4 sağdan sola (RTL) düzen ve canlı `Setup > Region > Formats` (`51-omarchy-region`) tarih/saat biçimlendirmesi dahildir.

Kapsamlı kullanım kılavuzu ve teknolojiler belgeleri [`docs/`](docs/README.md) altında **30 dilde** yer alır. CI her PR'da `tools/i18n/check.py` ile 50 arayüz kataloğunu doğrular.

</details>

---

## Güvenlik, Katkı ve Destek

* **Güvenlik:** Salt-okunur RAW açılışı, atomik `0644` yan dosyalar (`0600` katalog, ayarlar ve gizli bilgiler), `O_NOFOLLOW` + `O_NONBLOCK` sembolik bağlantı/FIFO koruması, bağımsız `cargo-fuzz` hedefleri, zaman aşımı sınırlı süreç grupları, anahtarlıkta saklanan gizli bilgiler ve OpenSSF Scorecard + CodeQL CI taraması. Ayrıntılar: [SECURITY.md](SECURITY.md).
* **Katkı:** [CONTRIBUTING.md](CONTRIBUTING.md) dosyasına bakın. Her PR'da `x86_64` ve yerel `aarch64` derlemeleri, Mesa Lavapipe Vulkan parity testleri, `clippy -D warnings`, Qt 6.12 `qmllint`, `shellcheck`, `cargo audit` ve 50 dil doğrulaması çalışır.
* **Destek:** OmaStudio bağımsız açık kaynak yazılımdır — geliştirmeyi [GitHub Sponsors](https://github.com/sponsors/ozdil) veya [Buy Me a Coffee](https://buymeacoffee.com/ozdil) üzerinden destekleyebilirsiniz.

<sub>Fujifilm, GFX, X-Trans, Hasselblad, Phase One, Leica, Pentax, Mamiya ve diğer kamera adları sahiplerinin ticari markalarıdır ve yalnızca uyumluluğu belirtmek için kullanılmıştır.</sub>

**MIT Lisansı** © 2026 Ozan Özdil
