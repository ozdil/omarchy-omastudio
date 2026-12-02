# OmaStudio

**OmaStudio: The Complete Medium Format RAW Editor for Omarchy**

*Omarchy için eksiksiz orta format RAW düzenleyicisi.*

OmaStudio, Omarchy Linux için orijinal dosyaya dokunmayan bir RAW düzenleyicisidir. RAW dosyalarını Rust ile yazılmış kendi motoruyla geliştirir ve Wayland ile Hyprland üzerinde yerel olarak çalışır. Fujifilm GFX ve X, Hasselblad, Phase One, Leaf, Mamiya ve Pentax 645 dosyalarına özel destek verir.

[English](README.md) • [Türkçe](README.tr.md) • [30 dilde kullanım kılavuzu ve teknolojiler](docs/README.md)

[![CI](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/ozdil/omarchy-omastudio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ozdil/omarchy-omastudio?sort=semver)](https://github.com/ozdil/omarchy-omastudio/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: Omarchy](https://img.shields.io/badge/Platform-Omarchy%20%7C%20Arch%20Linux-1793d1.svg)](https://omarchy.org)
[![Engine: Rust 2024](https://img.shields.io/badge/Engine-Rust%202024-dea584.svg)](Cargo.toml)
[![UI: Qt 6](https://img.shields.io/badge/UI-Qt%206%20%7C%20Wayland-41cd52.svg)](app/)

![Türkçe arayüzle OmaStudio ve bir Fujifilm GFX 50R fotoğrafı](docs/images/lang/main-tr.webp)

---

## Belgeler

| | |
| :--- | :--- |
| [Kullanım kılavuzu](docs/guide/tr.md) | Kurulum, pencere, her panel ve araç, dışa aktarma, bulut hesapları, yapay zekâ, kısayollar, komut satırı |
| [Teknolojiler](docs/technology/tr.md) | OmaStudio'nun neyle yapıldığı, her parçanın neden seçildiği, lisanslar, mimari şeması |
| [Tüm diller](docs/README.md) | Kullanım kılavuzu ve teknolojiler sayfası 30 dilde (uygulama arayüzü 50 dilde kullanılabilir) |
| [Değişiklik günlüğü](CHANGELOG.md) · [Güvenlik](SECURITY.md) · [Katkı](CONTRIBUTING.md) | |

---

## Özellikler

| Alan | OmaStudio'nun sundukları |
| :--- | :--- |
| **RAW geliştirme** | X-Trans ve Bayer sensörler için doğrusal ışıkta kendi demosaik işlemi; kameranın renk matrisi ve siyah seviyeleri dosyadan alınır. Demosaik, nokta işlemleri ve 150 MP'ye kadar satır-şeritli yerel filtreler GPU'da Vulkan (NVIDIA x86_64 ve N1/N1X/GB10, AMD, Intel, Apple Silicon Honeykrisp, Qualcomm Snapdragon X1/X2 Turnip) ya da OpenGL ES ile çalışır; ön-denetimli güvenli Vulkan yedek yolu, eşdeğer CPU yolu, otomatik APU kıyaslaması ve 8 GiB düşük bellek VRAM ayarı bulunur. Sensör verisini LibRaw 0.22 açar. |
| **Orta format** | Sensörden dışa aktarmaya kadar 16 bit işlem hattı. Hasselblad 3FR/FFF varsayılan kırpması, Phase One ve Leaf IIQ/MOS sensör kalibrasyonu, Mamiya MEF ve Pentax 645 PEF, düz alan (LCC) düzeltmesi ve 4 çekimlik multi-shot birleştirme. |
| **Fujifilm** | Fotoğraflar çekildikleri reçeteyle (film simülasyonu, ton, renk, gren, Color Chrome, beyaz dengesi kayması, D-Range Priority dahil dinamik aralık) ve kameranın JPEG parlaklığıyla açılır. XF, XC ve GF objektifler için kamera objektif düzeltmeleri. X RAW Studio profilleri (.FP1/.FP2/.FP3) ve metin reçetelerle reçete kitaplığı. USB üzerinden C1–C7 özel ayarlarını okuma ve yazma, kamera içinde RAW dönüştürme, GFX Pixel Shift'i DNG'ye birleştirme. |
| **Düzenleme** | Beyaz dengesi, ton, varlık, nokta ve RGB ton eğrileri, renk karıştırıcı, üç yollu renk derecelendirme, kanal karıştırıcı, 3D LUT, ayrıntı ve optik, perspektif, film greni, kırpma ve düzeltme. |
| **Yerel çalışma** | Doğrusal, dairesel, parlaklık, renk ve fırça maskeleri, yapay zekâ konu ve gökyüzü maskeleri, parça ekleme/çıkarma/kesiştirme; leke onarma ve klonlama. |
| **Renk yönetimi** | sRGB, Display P3, Adobe RGB, ProPhoto RGB, Rec. 2020, ACEScg ve kendi ICC profillerinizle Little CMS 2; gamut sıkıştırma, ACES ton eğrisi, gamut uyarılı ekran provası. |
| **Görüntüleme** | Her ekran ölçeğinde gerçek %100 yakınlaştırma, büyüteç, odak vurgusu, karşılaştırma, önce/sonra, kırpılma uyarılı histogram, dalga formu, RGB parade ve vektörskop. |
| **Geçmiş** | Adlandırılmış geçmiş adımları, anlık görüntüler, fotoğraf başına A–D sürümleri, düzenleme kopyala/yapıştır, Lightroom, Capture One, darktable ve digiKam için XMP dosyaları. |
| **Kitaplık** | Klasörler ve yıldız puanı, seç/reddet bayrağı ve renk etiketli dizinli SQLite (WAL) kataloğu. Düzenlemeler fotoğrafın yanındaki yan dosyada tutulur; orijinal dosya hiç değişmez. |
| **Dışa aktarma** | Gömülü ICC profiliyle JPEG, PNG, TIFF, WebP, AVIF, HEIF, JPEG XL ve OpenEXR; yeniden boyutlandırma, sosyal medya için çıktı keskinleştirme, filigran, toplu dışa aktarma ve bulut hesabına yükleme. |
| **Bulut** | rclone ile Google Drive, OneDrive, Dropbox, Box, pCloud ve Yandex Disk, GitHub CLI ile GitHub; gizli bilgiler anahtarlıkta kalır. |
| **Yapay zekâ** | Omarchy'nin varsayılan ajanı (`local`, çoklu hesap destekli Claude Code ya da Codex), Omarchy Yerel Modelleri (`omarchy-local`, Tailscale paylaşımlı modeller dahil), Ollama, LM Studio veya bir bulut sağlayıcısıyla düzenleme asistanı ve yapay zekâ sohbeti. Yapay zekâ maskeleri bilgisayarda ONNX Runtime ile (CUDA, TensorRT, TensorRT-RTX, ROCm, MIGraphX, OpenVINO, QNN, WebGPU ya da CPU) çalışır. |
| **Otomasyon** | JSON çıktılı komut satırı, açık pencere için kontrol soketi ve yapay zekâ ajanları için Model Context Protocol sunucusu. |
| **Omarchy** | Etkin Omarchy temasını, yazı tipini, Hyprland köşe yuvarlamasını, `Setup > Region > Formats` bölge biçimlerini ve sistem dilini canlı izler (Omarchy v4.6 ile uyumlu 50 dil; Sırpça Kiril dahil, Arapça, İbranice, Farsça ve Urduca sağdan sola). Sembolik bağlantısız çubuk eklentisi, Folio/Omaview entegrasyonu ve temalı Papercraft SVG ikon şablonu içerir. |

---

## Ekran görüntüleri

| Pro modu ve ton eğrisi | Renk derecelendirme | Maskeler |
| :---: | :---: | :---: |
| ![](docs/images/pro-curve.webp) | ![](docs/images/pro-grading.webp) | ![](docs/images/masks.webp) |
| **Onarma ve klonlama** | **Ekran provası** | **Dışa aktarma** |
| ![](docs/images/heal-clone.webp) | ![](docs/images/soft-proof.webp) | ![](docs/images/export.webp) |
| **Odak vurgusu** | **Karşılaştırma** | **Hasselblad CFV-50c** |
| ![](docs/images/focus-peaking.webp) | ![](docs/images/compare.webp) | ![](docs/images/hasselblad.webp) |
| **Catppuccin Latte** | **Gruvbox** | **Rosé Pine** |
| ![](docs/images/theme-catppuccin-latte.webp) | ![](docs/images/theme-gruvbox.webp) | ![](docs/images/theme-rose-pine.webp) |

Ekran görüntülerinde [raw.pixls.us](https://raw.pixls.us) sitesindeki Fujifilm GFX 50R ve Hasselblad CFV-50c örnek dosyaları (CC0) kullanılmıştır.

---

## Mimari

Pencere `omastudio-app` (cxx-qt ile Rust ana süreçli Qt 6 / QML) ve motor `omastudio-engine` (Rust) ayrı süreçlerdir; stdin/stdout üzerinden JSON satırlarıyla konuşur. Pencere hiçbir fotoğrafı kendisi çözmez; bu yüzden çözme sırasında bir çökme ya da takılma arayüzü düşürmez ve aynı motor komut satırına, betiklere ve yapay zekâ ajanlarına hizmet eder. Tam şema ve her seçimin gerekçesi [Teknolojiler](docs/technology/tr.md) sayfasındadır.

```mermaid
flowchart LR
    A["RAW sensör verisi (LibRaw)"] --> B["Siyah seviyesi ve beyaz dengesi (doğrusal)"]
    B --> C["Demosaik X-Trans / Bayer (GPU ya da CPU)"]
    C --> D["Kamera matrisinden çalışma uzayına"]
    D --> E["Pozlama, ton, renk, film simülasyonu (GPU ya da CPU)"]
    E --> F["Ayrıntı, maskeler, rötuş, gren, objektif (GPU ya da CPU)"]
    F --> G["Little CMS 2 ve kodlayıcılar"]
```

---

## Kurulum

Gereksinimler: Wayland ve Hyprland ile Omarchy (Arch Linux); `libraw` 0.22 veya üstü (CVE-2026-135177 için `0.22.4+` takip edin), `lcms2`, `sqlite`, `qt6-base`, `qt6-declarative`, `qt6-wayland` ve `qt6-svg` 6.12 veya üstü ve `xdg-desktop-portal`. İsteğe bağlı paketler ve GPU sürücüleri aşağıda ve [kullanım kılavuzunda](docs/guide/tr.md#1-kurulum) listelenir.

### Linux GPU ve yapay zekâ sürücü desteği

| Donanım | Vulkan hesaplama sürücüsü | Yerel yapay zekâ maskeleri (ONNX Runtime) |
| :--- | :--- | :--- |
| **NVIDIA RTX 20–50** (`x86_64`, Turing–Blackwell) | `nvidia-open` + `nvidia-utils` (R590–R615+) | `onnxruntime-cuda` / `onnxruntime-opt-cuda` (CUDA, TensorRT, TensorRT-RTX) |
| **NVIDIA GTX 900/10xx** (`x86_64`, Maxwell/Pascal) | AUR `nvidia-580xx-dkms` + `nvidia-580xx-utils` ya da Mesa NVK (`vulkan-nouveau`) | `onnxruntime` (CPU / WebGPU) |
| **AMD Radeon** (`x86_64`, RDNA 2–4 ve Strix Halo APU) | `vulkan-radeon` (Mesa RADV) | `onnxruntime-rocm` / `onnxruntime-opt-rocm` (ROCm / MIGraphX) |
| **Intel Arc ve Core Ultra** (`x86_64`, Xe / Xe2 / Xe3) | `vulkan-intel` (Mesa ANV, Linux `xe` KMD) | OpenVINO Runtime (Intel NPU / GPU / CPU) |
| **NVIDIA N1 / N1X ve GB10** (`aarch64`: Dell XPS 16 N1X, ASUS ProArt P14 N1X, Lenovo Pro 9 15N1X11, HP OmniBook X 14, DGX Spark) | BIOS ≥ 1.0 üzerinde `linux-omarchy-nvidia-open` + `nvidia-utils` (birleşik bellekli Blackwell GPU); BIOS `0.x` (`simpledrm`) üzerinde çökmeden otomatik güvenli yedek yol | BIOS ≥ 1.0 üzerinde `onnxruntime-cuda` (CUDA / TensorRT); BIOS `0.x` üzerinde güvenli CPU yedek yolu |
| **Qualcomm Snapdragon X1 (Hamoa/Purwa) ve X2 (Glymur/Mahua/Kalambo)** (`aarch64`) | `vulkan-freedreno` (Mesa Turnip) + `qcom-firmware-extract` (`linux-firmware-qcom`) | QNN (Hexagon NPU üzerinde `libQnnHtp.so`); eksikse WebGPU / XNNPACK / CPU (`onnxruntime`) yoluna güvenli otomatik geçiş |
| **Apple Silicon M1–M3 / Neo** (`aarch64-apple`, `omarchy-mac`) | `vulkan-asahi` (Mesa Honeykrisp) + geniş gamutlu EDID; DMA-BUF uzantıları yoksa güvenli yedek yol | `onnxruntime` (CPU / XNNPACK / WebGPU) |
| **Genel `aarch64`** (Raspberry Pi 4/5, ARM sanal makineleri ve sunucular) | Ön-denetimli Vulkan + DMA-BUF uzantı kontrolü ile güvenli otomatik yedek yol (`memfd` / OpenGL ES / yazılım); otomatik 8 GiB düşük bellek VRAM sınırı (`96 MiB`) | `onnxruntime` (CPU / XNNPACK) |

**ARM64 ve birleşik bellek güvenliği:** Qt 6 bir Vulkan aygıtı açmadan önce OmaStudio, dinamik `libvulkan.so.1` ön-denetimiyle donanım Vulkan bağdaştırıcısını ve beş DMA-BUF/SYNC_FD uzantısının tamamını doğrular; bunlardan biri eksikse (örneğin N1X ön-sürüm BIOS `0.x` `simpledrm`, `qcom-firmware-extract` öncesi Snapdragon, Raspberry Pi 4/5 ya da yazılım işleme oturumları), çökme olmadan Vulkan + `memfd`, OpenGL ES veya CPU yoluna geçer. 8 GiB bellekli makinelerde (`<= 9216 MiB`) kalıcı aşama başına VRAM havuzu sınırı otomatik olarak `160 MiB` → `96 MiB` düzeyine indirilir (4 sn boşta temizleme) ve birleşik bellek hesabı `/proc/meminfo` `GPUReclaim` alanını kapsar.

Yararlı çalışma zamanı kontrolleri: `OMASTUDIO_GPU=off|software`, `OMASTUDIO_GPU_STAGES=on|off`, `OMASTUDIO_GPU_DEVICE=<indis|ad>`, `OMASTUDIO_GPU_TIMEOUT_MS=<ms>`, `OMASTUDIO_PREVIEW_MODE=auto|dmabuf|memfd|file`, `OMASTUDIO_NPU=<ep>`, `ORT_DYLIB_PATH=<yol>`, `QSG_RHI_BACKEND=vulkan|opengl`. Platform algılamasını, sürücü yeteneklerini ve kurulum ipuçlarını doğrulamak için `omastudio status`, `omastudio gpu`, `omastudio npu` ve `omastudio bench` çalıştırın.

### Paket

```bash
makepkg -si
```

Bu komut uygulamayı, motoru, ICC profillerini, masaüstü girdisini, 50 dilli Omarchy çubuk eklentisini, Papercraft SVG ikon şablonunu, ajan becerisini, MIT lisansını ve oturum açan kullanıcıya PTP modundaki Fujifilm kameralara USB erişimi veren bir udev kuralını (`70-omastudio-cameras.rules`) kurar.

### Sürüm arşivi

[Sürümler sayfasından](https://github.com/ozdil/omarchy-omastudio/releases) `omastudio-<sürüm>-x86_64-linux.tar.gz` veya `omastudio-<sürüm>-aarch64-linux.tar.gz` dosyasını indirin, `checksums.txt` ile doğrulayın, sonra `bin/*` içeriğini `~/.local/bin` klasörüne, `share/omastudio` klasörünü `~/.local/share/omastudio` konumuna kopyalayın.

### Kaynaktan derleme

Derlemek için Rust 1.100.0 veya üstü (`rust-toolchain.toml` içinde sabitlenmiştir), `clang`, `mold`, `pkgconf`, `sqlite`, `libraw>=0.22`, `lcms2` ve `qt6-tools` gerekir.

```bash
cargo build --release --locked --workspace

install -Dm755 target/release/omastudio-engine ~/.local/bin/omastudio-engine
install -Dm755 target/release/omastudio-app ~/.local/bin/omastudio-app
install -Dm755 omastudio ~/.local/bin/omastudio
install -d ~/.local/share/omastudio/icc
install -m644 assets/icc/*.icc ~/.local/share/omastudio/icc/

omastudio
```

OmaStudio'yu Omarchy uygulama menüsünden başlatın ya da `omastudio [fotoğraf]` çalıştırın. Açık bir pencere varsa fotoğraf o pencerede açılır.

---

## Omarchy v4.6 entegrasyonu

### Yerel modeller, Tailscale paylaşımı ve çoklu hesaplı yapay zekâ

OmaStudio, `omarchy models` (`omarchy-local-ai`) ve Omarchy Ajanlar paneliyle doğrudan çalışan birinci sınıf bir `omarchy-local` (**Omarchy Local**) sağlayıcısı sunar:

* Yerel çalışan metin modellerini `~/.local/state/omarchy/agent-local/status.json` (önce `$XDG_STATE_HOME` denetlenir), Tailscale üzerinden eşlenmiş paylaşımlı modelleri ise `network.json` dosyasından okur ve yalnızca `kind == "text"` modellerini süzer.
* Kimlik doğrulamasını komut satırı argümanlarına yazmadan yalnızca stdin üzerinden (`curl -K -`) yapar: yerel modeller için `~/.config/omarchy/agent-local/key`, Tailscale paylaşımlı makineler (`<host>/<recipe>`) için makine bazlı `~/.config/omarchy/agent-local/remotes/<host>.key` anahtarını kullanır.
* `~/.config/omarchy/defaults/local-model` tercihini izler ve `~/.config/omarchy/defaults/agent` değeri `local` olarak ayarlandığında doğrudan `omarchy-local` uç noktasına yönlenir; Yapay Zekâ Asistanı paneli bu dosyaları canlı izler.
* Güvenli başlatıcı ve ajan ortamı, **Claude**, **Codex** ve **Grok** için Omarchy 4.6 çoklu hesap `PATH` dizinini (`~/.local/share/omarchy/agent-accounts/bin` en başta) ve ortam değişkenlerini (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME` ile boş dizeyle ana hesap sabitlemesi dahil `OMARCHY_AGENT_{CLAUDE,CODEX,GROK}_HOME`) aktarır; `omarchy` sağlayıcısı üzerinden başsız fotoğraf düzenleme yönlendirmesi ise `claude`, `codex` ya da `local` kullanır.

### Yönetilen çubuk eklentisi

```bash
omastudio omarchy-plugin install
```

`ozdil.omastudio` çubuk eklentisini `~/.config/omarchy/plugins/ozdil.omastudio` konumuna **sıfır sembolik bağlantı** içeren yönetilen gerçek dosya kopyası olarak kurar (eski sembolik bağlantıları otomatik taşır), `omarchy-plugin-validate` ile doğrular, canlı yeniden yükleme için `omarchy-shell -q shell rescanPlugins` çağırır ve eklentiyi etkinleştirir. Eklenti, 50 Omarchy dil dosyasının tamamıyla (`omarchy-plugin/i18n/*.json`) `Commons.Translations` kullanır. Durumu görmek veya kaldırmak için `omastudio omarchy-plugin status` ve `omastudio omarchy-plugin remove` komutlarını kullanabilirsiniz.

### Folio dosya seçici ve Omaview dışa aktarım bildirimleri

* **Folio dosya seçici:** OmaStudio, `qtengine`'in `Fusion` hızlı stilinin özel QML denetimlerini bozmaması için Qt Quick Controls stilini `Basic` olarak sabitler (`QT_QUICK_CONTROLS_STYLE=Basic` ve `QQuickStyle::setStyle("Basic")`), aynı zamanda `QT_QPA_PLATFORMTHEME` (`qtengine` → `xdgdesktopportal` → **Folio**) zincirini koruyarak yerel dosya ve klasör iletişim kutularını kullanır.
* **Çift eylemli dışa aktarım bildirimleri:** Arka planda tamamlanan dışa aktarım bildirimleri (`omarchy-notification-send`), tekli dışa aktarımlarda **Open photo** (dışa aktarılan fotoğrafı **Omaview** ile açar; bildirim kartına tıklamak da aynı işlemi yapar) ve **Open folder** (klasörü **Folio** ile açar) eylemlerini sunar.

### Papercraft temalı SVG ikonu

Omarchy 4.6'nın `{{ icon_* }}` palet belirteçlerini kullanan 512×512 Papercraft ikon şablonu `/usr/share/omastudio/icons/papercraft/omastudio.svg.tpl` konumunda (sürüm arşivlerinin içinde `share/omastudio/icons/papercraft/omastudio.svg.tpl`) paketlenir. `omarchy-theme-set-icons` aracı `~/.config/omarchy/icons/papercraft/` dizinini taradığı için ikonu şu komutla etkinleştirin:

```bash
install -Dm644 /usr/share/omastudio/icons/papercraft/omastudio.svg.tpl ~/.config/omarchy/icons/papercraft/omastudio.svg.tpl && omarchy-theme-set-icons
```

### Glassy pencereler için renk doğruluğu kuralı

Omarchy 4.6'nın Glassy pencere modu (`default/hypr/toggles/window-glassy.lua`) tüm pencerelere `0.75` opaklık ve bulanıklık uygular; bu da RAW fotoğraf düzenlerken renk doğruluğunu ve kontrast değerlendirmesini bozar. Glassy modu açıkken OmaStudio penceresini tamamen opak ve bulanıklıksız tutmak için şu kuralı **`~/.config/hypr/hyprland.lua` dosyasının en altına, `require("default.hypr.toggles")` satırından SONRA** ekleyin:

```lua
o.window("^omastudio$", { opacity = "1.0 override 1.0 override 1.0 override", no_blur = true })
```

Ardından Hyprland'ı yeniden yükleyin ve yapılandırma hatası olmadığını doğrulayın:

```bash
hyprctl reload && hyprctl configerrors
```

> **Önemli:** Bu kuralı `~/.config/hypr/looknfeel.lua` dosyasına **yazmayın**. `hyprland.lua`, `require("hypr.looknfeel")` dosyasını `require("default.hypr.toggles")` satırından **önce** yükler; bu yüzden `window-glassy.lua` daha sonra çalışarak `looknfeel.lua` içindeki opaklık kurallarını geçersiz kılar.

### Ortak ajan becerisi

```bash
omastudio skill
```

Beceriyi standart `~/.agents/skills/omastudio/SKILL.md` konumuna kurar ve kullanıcıya ait klasörleri ezmeden mevcut tüm ajan dizinlerine (`~/.claude/skills`, `~/.codex/skills`, `~/.pi/agent/skills`, `~/.gemini/config/skills`, `~/.hermes/skills` ve `~/.hermes/profiles/*/skills`) sembolik bağlantı oluşturur. Özel bir dizine kurmak için `omastudio skill <dizin>` kullanabilirsiniz.

---

## Klavye kısayolları

| Tuş | İşlem |
| :--- | :--- |
| `Ctrl+O` | Fotoğraf aç |
| `Ctrl+S` | Düzenlemeyi hemen kaydet |
| `Ctrl+Z` / `Ctrl+Shift+Z` ya da `Ctrl+Y` | Geri al / yinele |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Düzenlemeyi kopyala / yapıştır |
| `Ctrl+R` | Düzenlemeyi sıfırla |
| `Ctrl+←` / `Ctrl+→` | Önceki / sonraki fotoğraf |
| `Ctrl+0` / `Ctrl+1` | Sığdır / %100 |
| `1`–`5`, `0` | Yıldız puanı, puanı temizle |
| `P`, `X`, `U` | Seç, reddet, bayrağı temizle |
| `C` | Kırp |
| `Y` | Önce ve sonra |
| `S` | Ekran provası |
| `L` | Büyüteç |
| `Shift+F` | Odak vurgusu |
| `Shift+C` | Karşılaştır |
| `Alt+1` … `Alt+4` | A–D sürümleri |
| `E` | Dışa aktarma penceresi |
| `Tab` | Panelleri gizle ya da göster |
| `F6` / `Shift+F6` | Denetimler arasında gez (Boşluk veya Enter basar, Escape fotoğrafa döner) |
| `Esc` | Açık pencereyi kapat |

Fare: tekerlek imlecin olduğu yerde yakınlaştırır, `Shift`+tekerlek yana kaydırır, `Alt`+tekerlek döndürür, çift tıklama sığdır ile %200 arasında geçiş yapar, bir bölüm başlığına `Ctrl`+tıklama yalnızca o bölümü açık bırakır.

---

## Komut satırı, kontrol soketi ve MCP

Her motor komutu tek bir JSON nesnesi yazdırır.

```bash
omastudio inspect DSCF0001.RAF                     # kamera, objektif, pozlama, histogram, sahne
omastudio export DSCF0001.RAF --recipe '{"exposure":0.5}' --options '{"format":"jpeg"}'
omastudio fuji-recipe DSCF0001.RAF                 # kameranın reçetesi
omastudio fuji-camera info | presets               # USB'deki kamera, C1–C7 özel ayarları
omastudio fuji-pixel-shift DSCF*.RAF --out merged.dng
omastudio medium-format lcc-create white.IIQ       # düz alan düzeltmesi
omastudio xmp export DSCF0001.RAF                  # Lightroom / Capture One / darktable yan dosyası
omastudio cameras GFX                              # RAW çözücünün desteklediği kameralar
omastudio status                                   # donanım platformu, bellek ve motor durumu
omastudio gpu                                      # kullanılan GPU, platform, VRAM sınırı (yalnızca CPU için OMASTUDIO_GPU=off)
omastudio npu                                      # ONNX Runtime, hızlandırıcılar, yerel modeller, kurulum ipuçları
omastudio omarchy-plugin install                   # sembolik bağlantısız Omarchy çubuk eklentisini kurar
omastudio cloud status
omastudio --cli help                               # tüm komutlar
```

**Kontrol soketi.** Açık pencere `$XDG_RUNTIME_DIR/omastudio/ipc.sock` üzerinde dinler ve yalnızca aynı kullanıcıya yanıt verir. `omastudio ipc <yöntem> [argümanlar]` onu çağırır:

| Yöntem | Ne yapar |
| :--- | :--- |
| `openPhoto <dosya>`, `openFolder <klasör>` | Fotoğraf ya da klasör açar |
| `applyRecipe <json>`, `applyPreset <ad>` | Düzenleme ya da görünüm uygular |
| `setExposure <ev>`, `setWarmth <değer>` | Tek bir ayarı değiştirir |
| `setMode essentials\|pro` | Araç setini değiştirir |
| `setRightTab <sekme>`, `showSection <bölüm>` | Bir sekmeyi gösterir ya da tek bir panel bölümünü açar |
| `setView peaking\|compare\|softProof\|split [on\|off]` | Görüntüleme yardımcılarını açar/kapatır |
| `setZoom fit\|<ölçek>` | Sığdırır ya da piksel ölçeğine yakınlaştırır (1 = %100) |
| `showExport`, `showCloud`, `showAbout` | Bir pencere açar |
| `getStatus`, `screenshot <dosya.png>` | Durumu okur, pencerenin görüntüsünü alır |

**MCP.** `omastudio mcp` bir Model Context Protocol sunucusudur (stdio): ajanlar fotoğrafları inceleyebilir, işleyebilir, eleyebilir ve dışa aktarabilir, Fujifilm reçetelerini okuyup uygulayabilir, USB'deki kamerayı kullanabilir ve açık pencereyi yönetebilir.

```bash
claude mcp add omastudio -- omastudio mcp    # Claude Code
omastudio skill                              # ~/.agents/skills/omastudio içine kurar ve mevcut ajanlara bağlar
```

Diğer MCP istemcileri (opencode, Codex, Gemini CLI, Pi, Hermes ve başkaları) aynı MCP komutunu kullanır; `omastudio skill` komutu `~/.agents/skills/omastudio` becerisini mevcut `~/.claude`, `~/.codex`, `~/.pi/agent`, `~/.gemini/config`, `~/.hermes` ve `~/.hermes/profiles/*` ajan dizinlerine otomatik olarak bağlar.

---

## Dosyalar

| Yol | İçerik |
| :--- | :--- |
| `<fotoğraf>.omastudio` | Fotoğrafın düzenlemesi (yan dosya) |
| `~/.local/share/omastudio/catalog.db` | Katalog (SQLite WAL): puanlar, bayraklar, renk etiketleri |
| `~/.local/share/omastudio/fuji-recipes/` | Kaydedilmiş Fujifilm reçeteleri |
| `~/.local/share/omastudio/icc/` | Kendi ICC profilleriniz |
| `~/.local/share/omastudio/models/` | Yerel yapay zekâ modelleri (`subject.onnx`, `sky.onnx`) |
| `~/.config/omastudio/` | Ayarlar, arayüz durumu, dil, bulut hesapları |
| `~/.cache/omastudio/` | Küçük resimler, önizlemeler, buluttan indirilen fotoğraflar |
| `~/.agents/skills/omastudio/SKILL.md` | Ortak yapay zekâ ajan becerisi (`omastudio skill` ile mevcut ajanlara bağlanır) |
| `~/.config/omarchy/plugins/ozdil.omastudio/` | Yönetilen sembolik bağlantısız Omarchy çubuk eklentisi (`omastudio omarchy-plugin install`) |
| `~/.config/omarchy/icons/papercraft/omastudio.svg.tpl` | İsteğe bağlı kullanıcı etkinleştirmeli Papercraft temalı SVG ikon şablonu |

---

## Diller

Arayüz 50 dilde kullanılabilir (Omarchy v4.6 ile uyumlu): Almanca, Arapça, Bengalce, Bulgarca, Çekçe, Çince (Basitleştirilmiş ve Geleneksel), Danca, Endonezce, Estonca, Farsça, Felemenkçe, Filipince, Fince, Fransızca, Hırvatça, Hintçe, İbranice, İngilizce, İrlandaca, İspanyolca, İsveççe, İtalyanca, İzlandaca, Japonca, Katalanca, Korece, Lehçe, Letonca, Litvanca, Macarca, Malayca, Norveççe (Bokmål), Özbekçe, Portekizce (Brezilya ve Portekiz), Romence, Rusça, Seylanca, Sırpça (Kiril), Slovakça, Slovence, Svahili, Tamilce, Tayca, Türkçe, Ukraynaca, Urduca, Vietnamca ve Yunanca. Dört dil sağdan sola (RTL) yerleşim kullanır: Arapça, İbranice, Farsça ve Urduca.

OmaStudio, Omarchy'nin etkin dilini (`Setup > Language`) ve bölgesel biçimlerini (`Setup > Region > Formats`, `51-omarchy-region`) tarih ve saat biçimlendirmesi için canlı izler; üst çubuktaki dil menüsü dili hemen değiştirir. [`docs/`](docs/README.md) altındaki kullanım kılavuzu ve teknolojiler belgeleri 30 dilde sunulmaktadır.

Çeviriler `app/i18n/qml_<kod>.ts` (çubuk eklentisi için `omarchy-plugin/i18n/*.json`) dosyalarındadır. `tools/i18n/update.sh` bunları QML'den yeniler; CI'da çalışan `tools/i18n/check.py`, eksik, İngilizce bırakılmış, yanlış alfabeyle yazılmış ya da yer tutucuları uyuşmayan bir metin olduğunda derlemeyi durdurur. Motor iletileri hâlâ İngilizcedir.

---

## Güvenlik

* RAW dosyaları salt okunur açılır ve hiç değiştirilmez.
* Katalog, ayarlar ve yan dosyalar `0600` kipiyle atomik olarak yazılır; sembolik bağlantılar reddedilir.
* Motorun okuduğu her dosyanın bir boyut sınırı, çalıştırdığı her dış programın bir süre sınırı ve kendi süreç grubu vardır.
* API anahtarları ve bulut belirteçleri anahtarlıkta kalır, hiçbir zaman komut satırına konmaz.
* Arayüz tüm dinamik metinleri düz metin olarak gösterir.

Ayrıntılar [SECURITY.md](SECURITY.md) dosyasındadır.

---

## Katkı

[CONTRIBUTING.md](CONTRIBUTING.md) dosyasına bakın. CI her değişikliği hem `x86_64` (`archlinux`) hem de yerel `aarch64` (`archlinuxarm`) kapsayıcılarında derler ve test eder, `clippy -D warnings` ve 50 dilli çeviri denetimini çalıştırır.

## Destek

OmaStudio bağımsız bir açık kaynak yazılımdır. Geliştirilmesine [GitHub Sponsors](https://github.com/sponsors/ozdil) ya da [Buy Me a Coffee](https://buymeacoffee.com/ozdil) üzerinden destek olabilirsiniz.

## Ticari markalar

Fujifilm, GFX, X-Trans, Hasselblad, Phase One, Leica, Pentax, Mamiya ve diğer kamera adları sahiplerinin ticari markalarıdır ve yalnızca uyumluluğu belirtmek için kullanılır.

## Lisans

MIT Lisansı © 2026 Ozan Özdil
