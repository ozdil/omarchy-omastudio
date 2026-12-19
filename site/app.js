(() => {
  "use strict";

  /* ------------------------------------------------------------------------
     1. Two-state Color-Scheme Toggle (follows dark-mode-toggle guide)
     ------------------------------------------------------------------------ */
  const metaScheme = document.querySelector('meta[name="color-scheme"]');
  const themeToggle = document.getElementById("theme-toggle");
  const systemDarkQuery = window.matchMedia("(prefers-color-scheme: dark)");

  const getStoredScheme = () => {
    try {
      const v = localStorage.getItem("color-scheme");
      return v === "light" || v === "dark" ? v : null;
    } catch {
      return null;
    }
  };

  const applyScheme = (scheme) => {
    if (metaScheme) {
      metaScheme.content = scheme === "light" || scheme === "dark" ? scheme : "light dark";
    }
  };

  if (themeToggle) {
    themeToggle.addEventListener("click", () => {
      const systemScheme = systemDarkQuery.matches ? "dark" : "light";
      const currentRendered = getStoredScheme() ?? systemScheme;
      const target = currentRendered === "dark" ? "light" : "dark";

      if (target === systemScheme) {
        try {
          localStorage.removeItem("color-scheme");
        } catch {}
        applyScheme(null);
      } else {
        try {
          localStorage.setItem("color-scheme", target);
        } catch {}
        applyScheme(target);
      }
    });
  }

  // Sync manual override across open tabs (never remove stored override on matchMedia change)
  window.addEventListener("storage", (event) => {
    if (event.key === "color-scheme") {
      applyScheme(event.newValue);
    }
  });

  /* ------------------------------------------------------------------------
     1b. Responsive Popover-to-Inline Navbar (follows navbar guide strictly)
     ------------------------------------------------------------------------ */
  const siteHeader = document.getElementById("site-header");
  const headerInner = document.getElementById("header-inner");
  const siteMenu = document.getElementById("site-menu");
  const menuButton = document.getElementById("menu-button");
  const supportsPopover = Object.hasOwn(HTMLElement.prototype, "popover");
  let lastHeaderWidth = 0;

  const isMenuOpen = () => {
    if (!siteMenu) return false;
    return supportsPopover ? siteMenu.matches(":popover-open") : siteMenu.classList.contains(":popover-open");
  };

  const closeMenu = () => {
    if (!siteMenu || !isMenuOpen()) return;
    if (supportsPopover && siteMenu.hasAttribute("popover")) {
      siteMenu.hidePopover();
    } else {
      siteMenu.classList.remove(":popover-open");
    }
  };

  const syncNavbarLayout = (force = false) => {
    if (!siteHeader || !headerInner || !siteMenu) return;
    const width = headerInner.clientWidth;
    const currentlyWide = siteHeader.classList.contains("is-wide");

    // While collapsed, only remeasure when width grows (or on explicit text/font changes) to avoid layout thrash
    if (!force && !currentlyWide && width <= lastHeaderWidth) {
      lastHeaderWidth = width;
      return;
    }
    lastHeaderWidth = width;

    const wasOpen = !currentlyWide && isMenuOpen();
    siteHeader.classList.add("is-measuring");
    siteHeader.classList.add("is-wide");
    siteMenu.removeAttribute("popover");

    const fitsInline = headerInner.scrollWidth <= headerInner.clientWidth + 1;

    if (fitsInline) {
      siteMenu.classList.remove(":popover-open");
    } else {
      siteHeader.classList.remove("is-wide");
      siteMenu.setAttribute("popover", "auto");
      if (wasOpen) {
        if (supportsPopover) {
          try {
            siteMenu.showPopover();
          } catch {}
        } else {
          siteMenu.classList.add(":popover-open");
        }
      }
    }

    // Flush final layout while transitions are suppressed so no stale display:flex -> none transition runs
    void siteMenu.offsetHeight;
    requestAnimationFrame(() => {
      siteHeader.classList.remove("is-measuring");
    });
  };

  if (siteHeader && headerInner && siteMenu) {
    // Fallback toggle for browsers without native Popover API
    if (!supportsPopover && menuButton) {
      menuButton.addEventListener("click", () => {
        siteMenu.classList.toggle(":popover-open");
      });
      document.addEventListener("click", (event) => {
        if (!siteMenu.classList.contains(":popover-open")) return;
        if (!siteMenu.contains(event.target) && !menuButton.contains(event.target)) {
          closeMenu();
        }
      });
      document.addEventListener("keydown", (event) => {
        if (event.key === "Escape") closeMenu();
      });
    }

    // Close mobile popover after selecting an in-page anchor link
    siteMenu.addEventListener("click", (event) => {
      if (event.target.closest("a") && !siteHeader.classList.contains("is-wide")) {
        closeMenu();
      }
    });

    const navObserver = new ResizeObserver(() => syncNavbarLayout(false));
    navObserver.observe(headerInner);
    if (document.fonts?.ready) {
      document.fonts.ready.then(() => syncNavbarLayout(true));
    }
    syncNavbarLayout(true);
  }

  /* ------------------------------------------------------------------------
     2. Gallery & Hero Showcase Data
     ------------------------------------------------------------------------ */
  const GALLERY = [
    {
      src: "images/main-essentials.webp",
      srcTr: "images/main-tr.webp",
      tag: "GFX 50R · RAF",
      title: { en: "Essentials Workspace · Omarchy Dark", tr: "Temel Çalışma Alanı · Omarchy Koyu" },
      caption: {
        en: "Essentials workspace · Tokyo Night / Omarchy live theme tokens",
        tr: "Temel çalışma alanı · Canlı Omarchy tema ve Türkçe arayüz"
      }
    },
    {
      src: "images/pro-grading.webp",
      tag: "PRO · 3-WAY GRADING",
      title: { en: "Pro Color Grading", tr: "Pro Renk Derecelendirme" },
      caption: {
        en: "Lift / Gamma / Gain / Offset wheels with real-time scopes",
        tr: "Gerçek zamanlı skoplarla Lift / Gamma / Gain / Offset tekerlekleri"
      }
    },
    {
      src: "images/split.webp",
      tag: "BEFORE / AFTER",
      title: { en: "Interactive Before / After Split", tr: "Önce / Sonra Bölünmüş Görünüm" },
      caption: {
        en: "Compare linear RAW baseline against developed Fujifilm recipe",
        tr: "Doğrusal RAW temelini işlenmiş Fujifilm reçetesiyle anında karşılaştırın"
      }
    },
    {
      src: "images/hasselblad.webp",
      tag: "CFV-50c · 3FR",
      title: { en: "Hasselblad CFV-50c Medium Format", tr: "Hasselblad CFV-50c Orta Format" },
      caption: {
        en: "16-bit 3FR sensor calibration, default crop and tonal accuracy",
        tr: "16-bit 3FR sensör kalibrasyonu, varsayılan kırpma ve ton doğruluğu"
      }
    },
    {
      src: "images/theme-catppuccin-latte.webp",
      tag: "THEME · CATPPUCCIN LATTE",
      title: { en: "Catppuccin Latte Theme", tr: "Catppuccin Latte Teması" },
      caption: {
        en: "Live light-theme sync straight from Omarchy shell.toml",
        tr: "Omarchy shell.toml üzerinden canlı açık tema uyumu"
      }
    },
    {
      src: "images/theme-rose-pine.webp",
      tag: "THEME · ROSÉ PINE DAWN",
      title: { en: "Rosé Pine Dawn Theme", tr: "Rosé Pine Dawn Teması" },
      caption: {
        en: "Warm light palette with Hasselblad 3FR medium-format controls",
        tr: "Hasselblad 3FR orta format kontrolleriyle sıcak açık palet"
      }
    },
    {
      src: "images/theme-gruvbox.webp",
      tag: "THEME · GRUVBOX",
      title: { en: "Gruvbox Theme", tr: "Gruvbox Teması" },
      caption: {
        en: "Instant theme switching with zero restart on Hyprland",
        tr: "Hyprland üzerinde yeniden başlatmadan anlık tema geçişi"
      }
    },
    {
      src: "images/masks.webp",
      tag: "MASKS · ONNX",
      title: { en: "Local & AI Masking", tr: "Yerel ve Yapay Zekâ Maskeleri" },
      caption: {
        en: "Linear, radial, luminance, color, brush & local ONNX subject/sky masks",
        tr: "Doğrusal, dairesel, parlaklık, renk, fırça ve yerel ONNX konu/gökyüzü maskeleri"
      }
    },
    {
      src: "images/soft-proof.webp",
      tag: "COLOR · LCMS2",
      title: { en: "Soft Proofing & Gamut Warning", tr: "Ekran Provası ve Gamut Uyarısı" },
      caption: {
        en: "GPU-accelerated 33³ Little CMS 2 3D LUT soft proofing",
        tr: "GPU hızlandırmalı 33³ Little CMS 2 3D LUT ekran provası"
      }
    },
    {
      src: "images/pro-curve.webp",
      tag: "PRO · TONE CURVE",
      title: { en: "RGB & Point Tone Curves", tr: "RGB ve Nokta Ton Eğrileri" },
      caption: {
        en: "Per-channel tone curves with live histogram backing",
        tr: "Canlı histogram üzerinde kanal bazlı ton eğrileri"
      }
    },
    {
      src: "images/heal-clone.webp",
      tag: "RETOUCH · HEAL/CLONE",
      title: { en: "Non-Destructive Heal & Clone", tr: "Bozmayan Onarma ve Klonlama" },
      caption: {
        en: "Spot removal stored cleanly in sidecar recipes",
        tr: "Yan dosyalarda saklanan tahribatsız leke temizliği"
      }
    },
    {
      src: "images/focus-peaking.webp",
      tag: "VIEW · PEAKING",
      title: { en: "Focus Peaking & 1:1 Loupe", tr: "Odak Vurgusu ve %100 Büyüteç" },
      caption: {
        en: "Pixel-exact sharpness inspection at any HiDPI Wayland scale",
        tr: "Her Wayland HiDPI ölçeğinde piksel keskinliğinde netlik kontrolü"
      }
    },
    {
      src: "images/compare.webp",
      tag: "COMPARE · A–D",
      title: { en: "Side-by-Side Compare", tr: "Yan Yana Karşılaştırma" },
      caption: {
        en: "Evaluate multiple edits or versions side by side",
        tr: "Farklı düzenlemeleri veya A–D sürümlerini yan yana değerlendirin"
      }
    },
    {
      src: "images/export.webp",
      tag: "EXPORT · HDR",
      title: { en: "Studio & HDR Export", tr: "Stüdyo ve HDR Dışa Aktarma" },
      caption: {
        en: "AVIF, JPEG XL, HEIF, OpenEXR, HDR10 PQ, HLG & ISO Gain Map",
        tr: "AVIF, JPEG XL, HEIF, OpenEXR, HDR10 PQ, HLG ve ISO Gain Map"
      }
    },
    {
      src: "images/ai-assistant.webp",
      tag: "AI · OMARCHY LOCAL",
      title: { en: "AI Edit Assistant", tr: "Yapay Zekâ Düzenleme Asistanı" },
      caption: {
        en: "Connected to Omarchy Local Models, Tailscale peers, Ollama or MCP agents",
        tr: "Omarchy Yerel Modelleri, Tailscale eşleri, Ollama veya MCP ajanlarıyla çalışır"
      }
    }
  ];

  let currentLang = "en";
  let currentStageIndex = 0;
  let currentLightboxIndex = 0;

  const heroImg = document.getElementById("hero-stage-img");
  const stageTag = document.getElementById("stage-tag");
  const stageCaption = document.getElementById("stage-caption");
  const stagePills = Array.from(document.querySelectorAll("[data-stage-index]"));

  const getItemSrc = (item) => (currentLang === "tr" && item.srcTr ? item.srcTr : item.src);

  const setStage = (index) => {
    const item = GALLERY[index];
    if (!item || !heroImg) return;
    currentStageIndex = index;
    heroImg.src = getItemSrc(item);
    heroImg.alt = item.title[currentLang];
    if (stageTag) stageTag.textContent = item.tag;
    if (stageCaption) stageCaption.textContent = item.caption[currentLang];
    for (const pill of stagePills) {
      pill.setAttribute("aria-pressed", String(Number(pill.dataset.stageIndex) === index));
    }
  };

  for (const pill of stagePills) {
    pill.addEventListener("click", () => setStage(Number(pill.dataset.stageIndex)));
  }

  /* ------------------------------------------------------------------------
     3. Native Modal Lightbox Dialog (light-dismiss-a-dialog guide + fallback)
     ------------------------------------------------------------------------ */
  const lightbox = document.getElementById("lightbox");
  const lightboxImg = document.getElementById("lightbox-img");
  const lightboxTitle = document.getElementById("lightbox-title");
  const lightboxDesc = document.getElementById("lightbox-desc");
  const lightboxCounter = document.getElementById("lightbox-counter");
  const lightboxPrev = document.getElementById("lightbox-prev");
  const lightboxNext = document.getElementById("lightbox-next");

  const renderLightbox = (index) => {
    const clamped = (index + GALLERY.length) % GALLERY.length;
    currentLightboxIndex = clamped;
    const item = GALLERY[clamped];
    if (lightboxImg) {
      lightboxImg.src = getItemSrc(item);
      lightboxImg.alt = item.title[currentLang];
    }
    if (lightboxTitle) lightboxTitle.textContent = item.title[currentLang];
    if (lightboxDesc) lightboxDesc.textContent = item.caption[currentLang];
    if (lightboxCounter) lightboxCounter.textContent = `${clamped + 1} / ${GALLERY.length}`;
  };

  const openLightbox = (index) => {
    if (!lightbox) return;
    renderLightbox(index);
    if (!lightbox.open) lightbox.showModal();
  };

  document.getElementById("stage-zoom-btn")?.addEventListener("click", () => openLightbox(currentStageIndex));
  const stageViewport = document.getElementById("stage-viewport");
  stageViewport?.addEventListener("click", () => openLightbox(currentStageIndex));

  for (const trigger of document.querySelectorAll("[data-gallery-open]")) {
    trigger.addEventListener("click", () => openLightbox(Number(trigger.dataset.galleryOpen)));
  }

  lightboxPrev?.addEventListener("click", () => renderLightbox(currentLightboxIndex - 1));
  lightboxNext?.addEventListener("click", () => renderLightbox(currentLightboxIndex + 1));

  lightbox?.addEventListener("keydown", (event) => {
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      renderLightbox(currentLightboxIndex - 1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      renderLightbox(currentLightboxIndex + 1);
    }
  });

  // MANDATORY fallback for browsers without <dialog closedby="any"> support (e.g., Safari)
  if (lightbox && !("closedBy" in HTMLDialogElement.prototype)) {
    lightbox.addEventListener("click", (event) => {
      if (event.target !== lightbox) return;
      const rect = lightbox.getBoundingClientRect();
      const inside =
        rect.top <= event.clientY &&
        event.clientY <= rect.top + rect.height &&
        rect.left <= event.clientX &&
        event.clientX <= rect.left + rect.width;
      if (!inside) lightbox.close();
    });
  }

  /* ------------------------------------------------------------------------
     4. Accessible Tabs (follows tabs guide strictly)
     ------------------------------------------------------------------------ */
  for (const shell of document.querySelectorAll("[data-tabs]")) {
    const tablist = shell.querySelector('[role="tablist"]');
    const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
    const panels = Array.from(shell.querySelectorAll('[role="tabpanel"]'));
    const hasNativeFocusGroup = Object.hasOwn(HTMLElement.prototype, "focusGroup");

    const selectTab = (selected, { focus = false } = {}) => {
      const idx = tabs.indexOf(selected);
      if (idx === -1) return;

      tabs.forEach((tab, i) => {
        const isCurrent = i === idx;
        tab.setAttribute("aria-selected", String(isCurrent));
        tab.toggleAttribute("focusgroupstart", isCurrent);
        if (!hasNativeFocusGroup) {
          tab.tabIndex = isCurrent ? 0 : -1;
        }
      });

      panels.forEach((panel, i) => {
        const isCurrent = i === idx;
        if (isCurrent) {
          panel.hidden = false;
          panel.tabIndex = 0;
        } else {
          panel.hidden = "until-found";
          panel.removeAttribute("tabindex");
        }
      });

      if (typeof tablist.scrollTo === "function") {
        const targetLeft =
          (selected.offsetLeft || 0) - ((tablist.clientWidth || 0) - (selected.offsetWidth || 0)) / 2;
        tablist.scrollTo({ left: Math.max(0, targetLeft), behavior: "auto" });
      }
      if (focus) selected.focus();
    };

    // Initialize roving tabindex fallback for browsers without native focusgroup
    if (!hasNativeFocusGroup) {
      tabs.forEach((tab, i) => {
        tab.tabIndex = i === 0 ? 0 : -1;
      });
    }

    tabs.forEach((tab) => {
      tab.addEventListener("click", () => selectTab(tab));
      tab.addEventListener("focus", () => {
        if (tab.getAttribute("aria-selected") !== "true") {
          selectTab(tab);
        }
      });
      tab.addEventListener("keydown", (event) => {
        if (hasNativeFocusGroup) return;
        const idx = tabs.indexOf(tab);
        let nextIdx = null;
        if (event.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
        else if (event.key === "ArrowLeft") nextIdx = (idx - 1 + tabs.length) % tabs.length;
        else if (event.key === "Home") nextIdx = 0;
        else if (event.key === "End") nextIdx = tabs.length - 1;
        if (nextIdx !== null) {
          event.preventDefault();
          selectTab(tabs[nextIdx], { focus: true });
        }
      });
    });

    // Keep tab selection in sync when browser Find-in-page matches inside a hidden="until-found" panel
    panels.forEach((panel, i) => {
      panel.addEventListener("beforematch", () => selectTab(tabs[i]));
    });

    // Scroll fade fallback when scroll-driven animations are unsupported
    if (!CSS.supports("animation-timeline", "scroll()")) {
      const first = tablist.firstElementChild;
      const last = tablist.lastElementChild;
      if (first && last) {
        const io = new IntersectionObserver(
          (entries) => {
            for (const { target, intersectionRatio } of entries) {
              tablist.classList.toggle(target === first ? "more-start" : "more-end", intersectionRatio < 1);
            }
          },
          { root: tablist, threshold: 1, rootMargin: "1px" }
        );
        io.observe(first);
        io.observe(last);
      }
    }
  }

  /* ------------------------------------------------------------------------
     5. Copy-to-Clipboard Buttons (WeakMap per-button timer & race guard)
     ------------------------------------------------------------------------ */
  const copyButtons = Array.from(document.querySelectorAll("[data-copy]"));
  const copyTimers = new WeakMap();
  const copySeq = new WeakMap();

  const copyLabel = (state) => {
    if (state === "copied") return currentLang === "tr" ? "Kopyalandı" : "Copied";
    if (state === "failed") return currentLang === "tr" ? "Hata" : "Failed";
    return currentLang === "tr" ? "Kopyala" : "Copy";
  };

  const clearCopyTimer = (btn) => {
    const id = copyTimers.get(btn);
    if (id !== undefined) {
      window.clearTimeout(id);
      copyTimers.delete(btn);
    }
  };

  const setCopyFeedback = (btn, state) => {
    clearCopyTimer(btn);
    btn.textContent = copyLabel(state);
    if (state === "copied") {
      btn.setAttribute("data-copied", "");
      btn.removeAttribute("data-failed");
    } else if (state === "failed") {
      btn.setAttribute("data-failed", "");
      btn.removeAttribute("data-copied");
    } else {
      btn.removeAttribute("data-copied");
      btn.removeAttribute("data-failed");
      return;
    }
    const timerId = window.setTimeout(() => {
      copyTimers.delete(btn);
      btn.removeAttribute("data-copied");
      btn.removeAttribute("data-failed");
      btn.textContent = copyLabel("idle");
    }, 1600);
    copyTimers.set(btn, timerId);
  };

  for (const btn of copyButtons) {
    btn.addEventListener("click", async () => {
      const text = btn.getAttribute("data-copy") || "";
      const seq = (copySeq.get(btn) || 0) + 1;
      copySeq.set(btn, seq);
      clearCopyTimer(btn);
      try {
        if (!navigator.clipboard?.writeText) {
          throw new Error("Clipboard API unavailable");
        }
        await navigator.clipboard.writeText(text);
        if (copySeq.get(btn) !== seq) return;
        setCopyFeedback(btn, "copied");
      } catch {
        if (copySeq.get(btn) !== seq) return;
        setCopyFeedback(btn, "failed");
      }
    });
  }

  /* ------------------------------------------------------------------------
     6. Instant EN / TR Bilingual Translation
     ------------------------------------------------------------------------ */
  const COPY = {
    en: {
      skip: "Skip to content",
      nav_menu: "Menu",
      nav_features: "Features",
      nav_showcase: "Showcase",
      nav_arch: "Engine",
      nav_hardware: "Hardware & ARM64",
      nav_omarchy: "Omarchy 4.6",
      nav_install: "Install",
      nav_download: "Install",
      hero_eyebrow: "OmaStudio 3.4 · Rust 2024 + Qt 6 · Wayland & Hyprland",
      hero_h1_pre: "Medium-format RAW craft,",
      hero_h1_em: "native",
      hero_h1_post: "to Linux.",
      hero_lead:
        "A non-destructive 16-bit RAW editor built from the ground up in Rust and Qt 6 for Omarchy Linux. Zero-copy Vulkan previews, dedicated Fujifilm GFX/X and Hasselblad pipelines, 10-bit HDR export, native x86_64 & ARM64 support, and local AI.",
      cta_install: "Install OmaStudio 3.4",
      cta_releases: "Download Release Archive",
      cta_docs: "User Guide (30 Languages)",
      spec_1: "Own Rust + Vulkan compute engine, up to 150 MP",
      spec_2: "FP16 DMA-BUF preview, 10-bit P3/BT.2020 & Gain Map",
      spec_3: "NVIDIA N1X/GB10, Snapdragon X1/X2, Apple Silicon",
      spec_4_val: "50 Languages",
      spec_4: "Live Omarchy v4.6 theme, region & 4 RTL layouts",
      btn_zoom: "Inspect full screen",
      pill_dark: "Omarchy Dark · GFX 50R",
      pill_grading: "Pro Color Grading",
      pill_split: "Before / After Split",
      pill_hasselblad: "Hasselblad CFV-50c",
      pill_latte: "Catppuccin Latte",
      pill_rose: "Rosé Pine Dawn",
      pill_gruvbox: "Gruvbox",
      feat_kicker: "Built for serious stills",
      feat_title: "Real medium-format depth without leaving Wayland",
      feat_sub:
        "Every adjustment runs on linear sensor light with strict color management, non-destructive sidecars, and instant GPU previews.",
      spot1_title: "16-bit Rust + Vulkan pipeline engineered for 50–150 MP files",
      spot1_body:
        "OmaStudio implements its own linear-light X-Trans and Bayer demosaicing, point operations, and halo-aware row-striped local filters on Vulkan compute — paired with a matching CPU fallback and automatic APU benchmarking.",
      spot1_li1: "Zero-copy FP16 DMA-BUF + explicit SYNC_FD viewport transport straight into Qt 6 RHI",
      spot1_li2: "10-bit wide-gamut (Display P3, Rec. 2020) and 16-bit HDR swapchains via Wayland color management",
      spot1_li3: "Native HDR10 PQ, HLG, ISO/IEC 21496-1 Gain Map (AVIF & Ultra HDR JPEG), JPEG XL, HEIF & OpenEXR",
      spot1_cap: "Pro Color Grading · Lift / Gamma / Gain / Offset",
      spot2_title: "First-class Fujifilm GFX/X, Hasselblad & Phase One support",
      spot2_body:
        "Instead of treating medium-format and Fujifilm sensors as generic Bayer files, OmaStudio honors camera calibration matrices, default crops, and in-camera creative intent right on open.",
      spot2_li1: "Fujifilm RAF opens with its exact film simulation, tone, Color Chrome, grain & D-Range recipe",
      spot2_li2: "Import X RAW Studio (.FP1/.FP2/.FP3) profiles, edit C1–C7 over USB PTP, and merge GFX Pixel Shift to DNG",
      spot2_li3: "Hasselblad 3FR/FFF, Phase One IIQ, Leaf MOS, Mamiya MEF, Pentax 645 PEF, LCC flat-field & 4-shot multi-shot",
      spot2_cap: "Hasselblad CFV-50c · 16-bit 3FR development",
      spot3_title: "Local AI masking, Omarchy Local Models & MCP automation",
      spot3_body:
        "Keep your photography completely private on your own machine — or connect your preferred CLI agent over a clean Model Context Protocol server and Unix control socket.",
      spot3_li1: "Local ONNX Runtime subject & sky masks on CUDA, TensorRT, TensorRT-RTX, ROCm, OpenVINO, QNN or CPU",
      spot3_li2: "First-class Omarchy Local Models (omarchy-local) + Tailscale peer sharing, Ollama, LM Studio & multi-account Claude/Codex/Grok",
      spot3_li3: "JSON CLI, authenticated IPC control socket, and stdio MCP server (omastudio mcp) with ~/.agents/skills support",
      spot3_cap: "Local Masks · Linear, Radial, Luminance, Color, Brush & AI",
      spot4_title: "Color accuracy, soft proofing & studio-grade export",
      spot4_body:
        "Work confidently across sRGB, Display P3, Adobe RGB, ProPhoto RGB, Rec. 2020, ACEScg, or custom printer ICC profiles with live GPU-accelerated 33³ 3D LUT soft proofing and gamut warnings.",
      spot4_li1: "Histogram, Waveform, RGB Parade & Vectorscope with real-time shadow and highlight clipping",
      spot4_li2: "Named history steps, snapshots, A–D recipe versions, SQLite WAL catalog & standard XMP sidecars",
      spot4_li3: "Batch export with embedded ICC profiles, watermarks, output sharpening & cloud upload via rclone or GitHub",
      spot4_cap: "Soft Proofing · Little CMS 2 & 33³ GPU 3D LUT",
      gal_kicker: "Interface & themes",
      gal_title: "Adapts live to your Omarchy desktop",
      gal_sub: "Every screenshot below is captured directly from OmaStudio on Wayland. Click any view to inspect it full screen.",
      gal_curve: "Tone Curve & Pro Tools",
      gal_heal: "Heal & Clone Retouch",
      gal_peaking: "Focus Peaking",
      gal_compare: "Side-by-Side Compare",
      gal_export: "HDR & Batch Export",
      gal_ai: "AI Edit Assistant",
      arch_kicker: "Process-isolated architecture",
      arch_title: "A crash in a RAW decoder can never take down your UI",
      arch_sub:
        "The desktop window (`omastudio-app`, Qt 6 / QML with Rust via cxx-qt) and the engine (`omastudio-engine`, Rust) run as separate processes communicating via JSON lines and zero-copy DMA-BUF or sealed `memfd` rings.",
      pipe_1_t: "LibRaw 0.22",
      pipe_1_p: "Read-only RAW sensor unpack, black levels, camera matrix & Fujifilm/Hasselblad metadata.",
      pipe_2_t: "X-Trans & Bayer",
      pipe_2_p: "Linear-light demosaicing on Vulkan compute (wgpu) with bit-checked CPU parity.",
      pipe_3_t: "16-bit Point & Local",
      pipe_3_p: "Exposure, film simulation, curves, 3D LUTs, halo-aware striped local masks up to 150 MP.",
      pipe_4_t: "FP16 DMA-BUF",
      pipe_4_p: "Explicit SYNC_FD zero-copy GPU import into Qt 6 RHI with automatic `memfd` fallback.",
      pipe_5_t: "LCMS2 & Encoders",
      pipe_5_p: "ICC gamut conversion, HDR10/HLG/Gain Map encoding to AVIF, JXL, HEIF, TIFF, EXR, JPEG.",
      arch_note_b: "Same engine everywhere:",
      arch_note_t:
        "The exact binary driving interactive previews also powers `omastudio` CLI batch scripts, the Unix IPC socket, and the `omastudio mcp` server for AI coding and photo-culling agents.",
      hw_kicker: "x86_64 & ARM64 Linux",
      hw_title: "Ready for modern desktops, Snapdragon laptops & NVIDIA N1X",
      hw_sub:
        "Before Qt 6 initializes a Vulkan device, OmaStudio runs a dynamic `libvulkan.so.1` pre-flight probe checking for hardware adapters and all five DMA-BUF/SYNC_FD extensions — guaranteeing crash-free startup and automatic 8 GiB VRAM tuning (`96 MiB` cap).",
      hw_caption:
        "Supported Linux GPU compute & local ONNX Runtime AI matrix (scroll horizontally or vertically if needed)",
      hw_col1: "Hardware platform",
      hw_col2: "Vulkan compute driver",
      hw_col3: "Local AI masks (ONNX Runtime)",
      oma_kicker: "Omarchy v4.6 integration",
      oma_title: "Designed like a built-in part of your desktop",
      oma_sub:
        "Follows Omarchy theme tokens, font scaling, Hyprland window corners, regional date/time formats, and all 50 interface languages live without restarting.",
      oma_1_t: "Symlink-free 50-language Bar Plugin",
      oma_1_p:
        "Installs as an atomic managed directory validated by `omarchy-plugin-validate` with live `Commons.Translations` across all 50 Omarchy languages and hot-reload.",
      oma_2_t: "Theme-Adaptive Papercraft & Arcade Icons",
      oma_2_p:
        "Papercraft and 16×16 Arcade SVG templates wired to Omarchy 4.6's `{{ icon_* }}` palette tokens sync automatically on launch so launcher, dock, and About icons follow your active theme.",
      oma_3_t: "Omarchy Local Models, Tailscale & Shared Skill",
      oma_3_p:
        "Discovers running `omarchy models` locally or across paired Tailscale nodes, honors multi-account Claude/Codex/Grok wrappers, and installs a single canonical skill into `~/.agents/skills/omastudio`.",
      oma_4_t: "Glassy Windows Color-Accuracy Override",
      oma_4_p:
        'Keep OmaStudio strictly opaque and unblurred when Glassy mode is active by appending this rule at the bottom of `~/.config/hypr/hyprland.lua` **after** `require("default.hypr.toggles")`.',
      inst_kicker: "Get started in seconds",
      inst_title: "Install OmaStudio 3.4",
      inst_sub:
        "Signed, provenance-attested release archives for both `x86_64` and `aarch64`, native Arch `PKGBUILD`, or reproducible source builds.",
      tab_pkg: "Arch / PKGBUILD",
      tab_archive: "Release Archive (x86_64 & ARM64)",
      tab_source: "Build from Source",
      panel_pkg_p:
        "Installs the desktop app, Rust engine, ICC profiles, 50-language bar plugin, Papercraft icon template, agent skill, and Fujifilm USB PTP udev rule.",
      panel_archive_p:
        "Download the prebuilt archive matching your CPU architecture from GitHub Releases and verify its SHA-256 checksum against `checksums.txt`.",
      panel_source_p:
        "Requires Rust 1.100+ (pinned in `rust-toolchain.toml`), `clang`, `mold`, `pkgconf`, `vulkan-headers`, `libraw>=0.22`, `lcms2`, `sqlite`, and `qt6-base/declarative/shadertools/wayland/svg/tools`.",
      faq_kicker: "Questions & details",
      faq_title: "Built with Linux discipline",
      faq_1_q: "Does OmaStudio ever modify my original RAW files?",
      faq_1_a:
        "Never. RAW files are always opened read-only. Every edit, mask, version (A–D), and snapshot is written atomically with umask-respecting mode `0644` (secrets stay `0600`) to a `<photo>.omastudio` sidecar, and you can import or export standard XMP sidecars for Lightroom, Capture One, darktable, and digiKam.",
      faq_2_q: "How does OmaStudio work with qtengine 0.2.4, Folio, and Omaview?",
      faq_2_a:
        "OmaStudio locks Qt Quick Controls to the `Basic` style at both environment and C++ startup so `qtengine`'s Fusion quick style never breaks custom QML controls — while keeping `QT_QPA_PLATFORMTHEME` intact so native file dialogs open through `xdgdesktopportal` into Folio, and background export notifications let you jump straight into Omaview or Folio.",
      faq_3_q: "Which languages and regional formats are supported?",
      faq_3_a:
        "The interface and bar plugin ship in all 50 Omarchy v4.6 languages — including Serbian Cyrillic, European and Brazilian Portuguese, and full right-to-left (RTL) layouts for Arabic, Hebrew, Persian, and Urdu — while live-following `Setup > Region > Formats` (`51-omarchy-region`). Full user guides and architecture docs are translated into 30 languages.",
      faq_4_q: "How is OmaStudio hardened against untrusted files and credentials?",
      faq_4_a:
        "Every parser enforces strict size caps and is covered by standalone `cargo-fuzz` targets; files reject symbolic links with `O_NOFOLLOW` and `O_NONBLOCK`; external encoders run in isolated process groups with bounded timeouts; and API keys stay in the system keyring or are passed over stdin — never on command lines.",
      footer_copy: "MIT License © 2026 Ozan Özdil · Independent open source software for Omarchy Linux.",
      foot_rel: "Releases",
      foot_docs: "Documentation (30 langs)",
      foot_sec: "Security"
    },
    tr: {
      skip: "İçeriğe geç",
      nav_menu: "Menü",
      nav_features: "Özellikler",
      nav_showcase: "Vitrin",
      nav_arch: "Motor",
      nav_hardware: "Donanım & ARM64",
      nav_omarchy: "Omarchy 4.6",
      nav_install: "Kurulum",
      nav_download: "Kur",
      hero_eyebrow: "OMASTUDIO 3.4 · Rust 2024 + Qt 6 · Wayland & Hyprland",
      hero_h1_pre: "Orta format RAW ustalığı,",
      hero_h1_em: "yerel",
      hero_h1_post: "Linux gücüyle.",
      hero_lead:
        "Omarchy Linux için Rust ve Qt 6 ile sıfırdan geliştirilen, orijinal dosyaya dokunmayan 16-bit RAW düzenleyici. Sıfır kopyalı Vulkan önizleme, özel Fujifilm GFX/X ve Hasselblad işlem hatları, 10-bit HDR dışa aktarma, yerel x86_64 & ARM64 desteği ve yerel yapay zekâ.",
      cta_install: "OmaStudio 3.4 Kur",
      cta_releases: "Sürüm Arşivini İndir",
      cta_docs: "Kullanım Kılavuzu (30 Dil)",
      spec_1: "150 MP'ye kadar kendi Rust + Vulkan hesaplama motoru",
      spec_2: "FP16 DMA-BUF önizleme, 10-bit P3/BT.2020 ve Gain Map",
      spec_3: "NVIDIA N1X/GB10, Snapdragon X1/X2, Apple Silicon",
      spec_4_val: "50 Dil",
      spec_4: "Canlı Omarchy v4.6 tema, bölge ve 4 RTL düzeni",
      btn_zoom: "Tam ekran incele",
      pill_dark: "Omarchy Koyu · GFX 50R",
      pill_grading: "Pro Renk Derecelendirme",
      pill_split: "Önce / Sonra Bölünmüş",
      pill_hasselblad: "Hasselblad CFV-50c",
      pill_latte: "Catppuccin Latte",
      pill_rose: "Rosé Pine Dawn",
      pill_gruvbox: "Gruvbox",
      feat_kicker: "Ciddi fotoğrafçılık için",
      feat_title: "Wayland'den ayrılmadan gerçek orta format derinliği",
      feat_sub:
        "Her ayar doğrusal sensör ışığında, sıkı renk yönetimi, tahribatsız yan dosyalar ve anlık GPU önizlemeleriyle çalışır.",
      spot1_title: "50–150 MP dosyalar için 16-bit Rust + Vulkan hattı",
      spot1_body:
        "OmaStudio kendi doğrusal X-Trans ve Bayer demosaik, nokta işlemleri ve hale-duyarlı satır-şeritli yerel filtrelerini Vulkan compute üzerinde çalıştırır; eşdeğer CPU yedeği ve otomatik APU kıyaslamasıyla gelir.",
      spot1_li1: "Qt 6 RHI içine doğrudan sıfır kopyalı FP16 DMA-BUF + açık SYNC_FD görüntü aktarımı",
      spot1_li2: "Wayland renk yönetimi ile 10-bit geniş gamut (Display P3, Rec. 2020) ve 16-bit HDR ekran çıkışı",
      spot1_li3: "Yerel HDR10 PQ, HLG, ISO/IEC 21496-1 Gain Map (AVIF & Ultra HDR JPEG), JPEG XL, HEIF ve OpenEXR",
      spot1_cap: "Pro Renk Derecelendirme · Lift / Gamma / Gain / Offset",
      spot2_title: "Birinci sınıf Fujifilm GFX/X, Hasselblad ve Phase One desteği",
      spot2_body:
        "Orta format ve Fujifilm sensörlerini sıradan Bayer dosyası gibi görmek yerine, açıldığı anda kamera kalibrasyon matrislerine, varsayılan kırpmalara ve çekim reçetesine sadık kalır.",
      spot2_li1: "Fujifilm RAF dosyaları çekildiği film simülasyonu, ton, Color Chrome, gren ve D-Range reçetesiyle açılır",
      spot2_li2: "X RAW Studio (.FP1/.FP2/.FP3) profil içe aktarma, USB PTP üzerinden C1–C7 ve GFX Pixel Shift DNG birleştirme",
      spot2_li3: "Hasselblad 3FR/FFF, Phase One IIQ, Leaf MOS, Mamiya MEF, Pentax 645 PEF, LCC düz alan ve 4 çekim multi-shot",
      spot2_cap: "Hasselblad CFV-50c · 16-bit 3FR geliştirme",
      spot3_title: "Yerel yapay zekâ maskeleme, Omarchy Yerel Modelleri ve MCP",
      spot3_body:
        "Fotoğraflarınızı tamamen kendi bilgisayarınızda gizli tutun ya da temiz bir Model Context Protocol sunucusu ve Unix kontrol soketi üzerinden favori CLI ajanınızı bağlayın.",
      spot3_li1: "CUDA, TensorRT, TensorRT-RTX, ROCm, OpenVINO, QNN veya CPU üzerinde yerel ONNX Runtime konu & gökyüzü maskeleri",
      spot3_li2: "Birinci sınıf Omarchy Yerel Modelleri (omarchy-local) + Tailscale paylaşımı, Ollama, LM Studio ve çoklu hesap Claude/Codex/Grok",
      spot3_li3: "JSON CLI, yetkilendirilmiş IPC kontrol soketi ve ~/.agents/skills destekli stdio MCP sunucusu (omastudio mcp)",
      spot3_cap: "Yerel Maskeler · Doğrusal, Dairesel, Parlaklık, Renk, Fırça ve YZ",
      spot4_title: "Renk doğruluğu, ekran provası ve stüdyo sınıfı dışa aktarma",
      spot4_body:
        "sRGB, Display P3, Adobe RGB, ProPhoto RGB, Rec. 2020, ACEScg veya özel yazıcı ICC profillerinde GPU hızlandırmalı 33³ 3D LUT ekran provası ve gamut uyarısıyla güvenle çalışın.",
      spot4_li1: "Gerçek zamanlı gölge ve parlak kırpılma uyarılı Histogram, Dalga Formu, RGB Parade ve Vektörskop",
      spot4_li2: "Adlandırılmış geçmiş adımları, anlık görüntüler, A–D sürümleri, SQLite WAL katalog ve standart XMP yan dosyaları",
      spot4_li3: "Gömülü ICC profili, filigran, çıktı keskinleştirme ve rclone / GitHub ile toplu dışa aktarma",
      spot4_cap: "Ekran Provası · Little CMS 2 ve 33³ GPU 3D LUT",
      gal_kicker: "Arayüz ve temalar",
      gal_title: "Omarchy masaüstünüze canlı olarak uyum sağlar",
      gal_sub: "Aşağıdaki tüm ekran görüntüleri Wayland üzerindeki gerçek OmaStudio'dan alınmıştır. Tam ekran incelemek için herhangi birine tıklayın.",
      gal_curve: "Ton Eğrisi ve Pro Araçlar",
      gal_heal: "Onarma ve Klonlama",
      gal_peaking: "Odak Vurgusu",
      gal_compare: "Yan Yana Karşılaştırma",
      gal_export: "HDR ve Toplu Dışa Aktarma",
      gal_ai: "Yapay Zekâ Asistanı",
      arch_kicker: "Süreç yalıtımlı mimari",
      arch_title: "RAW çözücüdeki bir hata arayüzü asla düşüremez",
      arch_sub:
        "Masaüstü penceresi (`omastudio-app`, cxx-qt ile Rust destekli Qt 6 / QML) ve motor (`omastudio-engine`, Rust) ayrı süreçler olarak çalışır; JSON satırları ve sıfır kopyalı DMA-BUF veya mühürlü `memfd` halkalarıyla haberleşir.",
      pipe_1_t: "LibRaw 0.22",
      pipe_1_p: "Salt-okunur RAW sensör açma, siyah seviyeler, kamera matrisi ve Fujifilm/Hasselblad üstverisi.",
      pipe_2_t: "X-Trans & Bayer",
      pipe_2_p: "Bit düzeyinde doğrulanmış CPU eşdeğeriyle Vulkan compute (wgpu) üzerinde doğrusal demosaik.",
      pipe_3_t: "16-bit Nokta & Yerel",
      pipe_3_p: "Pozlama, film simülasyonu, eğriler, 3D LUT ve 150 MP'ye kadar satır-şeritli yerel maskeler.",
      pipe_4_t: "FP16 DMA-BUF",
      pipe_4_p: "Otomatik `memfd` yedeğiyle Qt 6 RHI içine açık SYNC_FD sıfır kopyalı GPU aktarımı.",
      pipe_5_t: "LCMS2 & Kodlayıcılar",
      pipe_5_p: "ICC gamut dönüşümü, AVIF, JXL, HEIF, TIFF, EXR ve JPEG için HDR10/HLG/Gain Map kodlama.",
      arch_note_b: "Her yerde aynı motor:",
      arch_note_t:
        "Etkileşimli önizlemeleri üreten aynı ikili dosya, `omastudio` CLI betiklerine, Unix IPC soketine ve yapay zekâ ajanları için `omastudio mcp` sunucusuna da güç verir.",
      hw_kicker: "x86_64 ve ARM64 LINUX",
      hw_title: "Modern masaüstleri, Snapdragon dizüstüler ve NVIDIA N1X için hazır",
      hw_sub:
        "Qt 6 bir Vulkan aygıtı açmadan önce OmaStudio dinamik `libvulkan.so.1` ön-denetimiyle donanım bağdaştırıcısını ve 5 DMA-BUF/SYNC_FD uzantısını doğrular; çökmesiz açılış ve 8 GiB cihazlarda otomatik `96 MiB` VRAM sınırı sunar.",
      hw_caption:
        "Desteklenen Linux GPU hesaplama ve yerel ONNX Runtime yapay zekâ matrisi (gerekirse yatay veya dikey kaydırın)",
      hw_col1: "Donanım platformu",
      hw_col2: "Vulkan hesaplama sürücüsü",
      hw_col3: "Yerel yapay zekâ maskeleri (ONNX Runtime)",
      oma_kicker: "Omarchy v4.6 entegrasyonu",
      oma_title: "Masaüstünüzün yerleşik bir parçası gibi tasarlandı",
      oma_sub:
        "Omarchy tema belirteçlerini, yazı tipi ölçeğini, Hyprland pencere köşelerini, bölgesel tarih/saat biçimlerini ve 50 arayüz dilinin tamamını yeniden başlatmadan canlı izler.",
      oma_1_t: "Sembolik Bağlantısız 50 Dilli Çubuk Eklentisi",
      oma_1_p:
        "`omarchy-plugin-validate` ile doğrulanan atomik yönetilen dizin olarak kurulur; 50 Omarchy dilinde canlı `Commons.Translations` ve anında yeniden yükleme sunar.",
      oma_2_t: "Tema Uyumlu Papercraft ve Arcade İkonlar",
      oma_2_p:
        "Omarchy 4.6'nın `{{ icon_* }}` palet belirteçlerine bağlı Papercraft ve 16×16 Arcade SVG şablonları açılışta otomatik eşitlenir; başlatıcı, dock ve Hakkında ikonları aktif temanızı izler.",
      oma_3_t: "Omarchy Yerel Modelleri, Tailscale ve Ortak Beceri",
      oma_3_p:
        "Yerel veya eşleşmiş Tailscale cihazlardaki `omarchy models` servislerini algılar, çoklu hesap Claude/Codex/Grok sarmalayıcılarını destekler ve tek kanonik beceriyi `~/.agents/skills/omastudio` altına kurar.",
      oma_4_t: "Glassy Pencereler Renk Doğruluğu Kuralı",
      oma_4_p:
        'Glassy modu açıkken OmaStudio\'yu tamamen opak ve bulanıklıksız tutmak için bu kuralı `~/.config/hypr/hyprland.lua` dosyasının en altına, `require("default.hypr.toggles")` satırından **SONRA** ekleyin.',
      inst_kicker: "Saniyeler içinde kurun",
      inst_title: "OmaStudio 3.4 Kurulumu",
      inst_sub:
        "Hem `x86_64` hem `aarch64` için kaynak-kanıtlı (attested) sürüm arşivleri, yerel Arch `PKGBUILD` veya kaynaktan tekrarlanabilir derleme.",
      tab_pkg: "Arch / PKGBUILD",
      tab_archive: "Sürüm Arşivi (x86_64 & ARM64)",
      tab_source: "Kaynaktan Derle",
      panel_pkg_p:
        "Masaüstü uygulamasını, Rust motorunu, ICC profillerini, 50 dilli çubuk eklentisini, Papercraft ikon şablonunu, ajan becerisini ve Fujifilm USB PTP udev kuralını kurar.",
      panel_archive_p:
        "İşlemci mimarinize uygun hazır arşivi GitHub Releases sayfasından indirin ve SHA-256 özetini `checksums.txt` ile doğrulayın.",
      panel_source_p:
        "Rust 1.100+ (`rust-toolchain.toml`), `clang`, `mold`, `pkgconf`, `vulkan-headers`, `libraw>=0.22`, `lcms2`, `sqlite` ve `qt6-base/declarative/shadertools/wayland/svg/tools` paketleri gerekir.",
      faq_kicker: "Sorular ve ayrıntılar",
      faq_title: "Linux disipliniyle geliştirildi",
      faq_1_q: "OmaStudio orijinal RAW dosyalarımı hiç değiştirir mi?",
      faq_1_a:
        "Asla. RAW dosyaları her zaman salt-okunur açılır. Tüm düzenlemeler, maskeler, A–D sürümleri ve anlık görüntüler umask uyumlu `0644` izniyle (gizli bilgiler `0600` kalır) atomik olarak `<fotoğraf>.omastudio` yan dosyasına yazılır; Lightroom, Capture One, darktable ve digiKam için standart XMP içe/dışa aktarımı desteklenir.",
      faq_2_q: "OmaStudio, qtengine 0.2.4, Folio ve Omaview ile nasıl çalışır?",
      faq_2_a:
        "OmaStudio, Qt Quick Controls stilini hem ortam değişkeni hem de C++ açılışında `Basic` olarak kilitler; böylece `qtengine`'in Fusion stili özel QML kontrollerini bozmaz. Aynı anda `QT_QPA_PLATFORMTHEME` korunduğu için dosya iletişim kutuları `xdgdesktopportal` üzerinden Folio ile açılır ve dışa aktarma bildirimleri doğrudan Omaview veya Folio'ya götürür.",
      faq_3_q: "Hangi diller ve bölge biçimleri destekleniyor?",
      faq_3_a:
        "Arayüz ve çubuk eklentisi Omarchy v4.6'daki 50 dilin tamamıyla gelir (Sırpça Kiril, Avrupa ve Brezilya Portekizcesi ile Arapça, İbranice, Farsça ve Urduca için tam sağdan sola RTL düzeni dahil) ve `Setup > Region > Formats` (`51-omarchy-region`) ayarını canlı izler. Kapsamlı kullanım kılavuzları ve mimari belgeleri 30 dilde sunulur.",
      faq_4_q: "Güvenilmeyen dosyalara ve kimlik bilgilerine karşı nasıl korunuyor?",
      faq_4_a:
        "Her ayrıştırıcı katı boyut sınırları uygular ve bağımsız `cargo-fuzz` hedefleriyle test edilir; dosya okumaları `O_NOFOLLOW` ve `O_NONBLOCK` ile sembolik bağlantıları reddeder; harici kodlayıcılar zaman aşımı sınırlı ayrı süreç gruplarında çalışır; API anahtarları sistem anahtarlığında kalır ve asla komut satırından geçirilmez.",
      footer_copy: "MIT Lisansı © 2026 Ozan Özdil · Omarchy Linux için bağımsız açık kaynak yazılım.",
      foot_rel: "Sürümler",
      foot_docs: "Belgeler (30 dil)",
      foot_sec: "Güvenlik"
    }
  };

  const langToggle = document.getElementById("lang-toggle");
  const hwTable = document.getElementById("hw-table");

  const renderInlineRichText = (el, text) => {
    if (!text.includes("`") && !text.includes("**")) {
      el.textContent = text;
      return;
    }
    const nodes = [];
    let i = 0;
    let buf = "";
    const flushText = () => {
      if (buf) {
        nodes.push(document.createTextNode(buf));
        buf = "";
      }
    };
    while (i < text.length) {
      if (text[i] === "`") {
        const end = text.indexOf("`", i + 1);
        if (end > i + 1) {
          flushText();
          const code = document.createElement("code");
          code.textContent = text.slice(i + 1, end);
          nodes.push(code);
          i = end + 1;
          continue;
        }
      } else if (text[i] === "*" && text[i + 1] === "*") {
        const end = text.indexOf("**", i + 2);
        if (end > i + 2) {
          flushText();
          const strong = document.createElement("strong");
          strong.textContent = text.slice(i + 2, end);
          nodes.push(strong);
          i = end + 2;
          continue;
        }
      }
      buf += text[i];
      i += 1;
    }
    flushText();
    el.replaceChildren(...nodes);
  };

  const applyLang = (lang) => {
    currentLang = lang === "tr" ? "tr" : "en";
    const dict = COPY[currentLang];
    document.documentElement.lang = currentLang;

    for (const el of document.querySelectorAll("[data-i18n]")) {
      const key = el.getAttribute("data-i18n");
      if (key && Object.hasOwn(dict, key)) {
        renderInlineRichText(el, dict[key]);
      }
    }
    for (const btn of copyButtons) {
      copySeq.set(btn, (copySeq.get(btn) || 0) + 1);
      setCopyFeedback(btn, "idle");
    }

    if (hwTable) {
      hwTable.style.setProperty("--col-2", JSON.stringify(dict.hw_col2));
      hwTable.style.setProperty("--col-3", JSON.stringify(dict.hw_col3));
    }

    if (langToggle) {
      langToggle.textContent = currentLang === "tr" ? "EN" : "TR";
      langToggle.setAttribute(
        "aria-label",
        currentLang === "tr" ? "Dili İngilizceye çevir" : "Switch language to Turkish"
      );
    }

    const isTr = currentLang === "tr";
    document.title = isTr
      ? "OmaStudio — Omarchy Linux için Orta Format RAW Düzenleyici"
      : "OmaStudio — Medium-Format RAW Editor for Omarchy Linux";
    document.querySelector(".brand")?.setAttribute("aria-label", isTr ? "OmaStudio ana sayfa" : "OmaStudio home");
    document.querySelector(".site-nav")?.setAttribute("aria-label", isTr ? "Birincil" : "Primary");
    document.querySelector(".spec-strip")?.setAttribute(
      "aria-label",
      isTr ? "Temel teknik özellikler" : "Key technical specifications"
    );
    stageViewport?.setAttribute(
      "aria-label",
      isTr ? "Tam ekran ekran görüntüsü önizlemesini aç" : "Open full-screen screenshot preview"
    );
    document.querySelector(".stage-switcher")?.setAttribute(
      "aria-label",
      isTr ? "Önizleme ekran görüntüsünü değiştir" : "Switch preview screenshot"
    );
    document.querySelector('[role="tablist"]')?.setAttribute(
      "aria-label",
      isTr ? "Kurulum yöntemleri" : "Installation methods"
    );
    lightboxPrev?.setAttribute("aria-label", isTr ? "Önceki ekran görüntüsü" : "Previous screenshot");
    lightboxNext?.setAttribute("aria-label", isTr ? "Sonraki ekran görüntüsü" : "Next screenshot");
    document.getElementById("lightbox-close")?.setAttribute(
      "aria-label",
      isTr ? "Önizlemeyi kapat" : "Close preview"
    );
    const toLightLabel = document.querySelector(".option-to-light .sr-only");
    if (toLightLabel) toLightLabel.textContent = isTr ? "Açık temaya geç" : "Switch to light theme";
    const toDarkLabel = document.querySelector(".option-to-dark .sr-only");
    if (toDarkLabel) toDarkLabel.textContent = isTr ? "Koyu temaya geç" : "Switch to dark theme";
    for (const trigger of document.querySelectorAll("[data-gallery-open]")) {
      const idx = Number(trigger.dataset.galleryOpen);
      const item = GALLERY[idx];
      const img = trigger.querySelector("img");
      if (item && img) img.alt = item.title[currentLang];
    }

    setStage(currentStageIndex);
    if (lightbox?.open) renderLightbox(currentLightboxIndex);
    syncNavbarLayout(true);
  };

  langToggle?.addEventListener("click", () => {
    const next = currentLang === "en" ? "tr" : "en";
    try {
      localStorage.setItem("omastudio-site-lang", next);
    } catch {}
    applyLang(next);
  });

  // Restore explicit language choice or ?lang=tr query parameter
  const params = new URLSearchParams(window.location.search);
  let initialLang = params.get("lang");
  if (!initialLang) {
    try {
      initialLang = localStorage.getItem("omastudio-site-lang");
    } catch {}
  }
  if (initialLang === "tr") {
    applyLang("tr");
  }
})();
