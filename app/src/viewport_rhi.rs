//! Rust <-> Qt 6 Vulkan RHI (`QQuickRhiItem`) bridge and DMA-BUF / `SYNC_FD` inbox (`WP-15`).

use std::os::fd::IntoRawFd;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};

use cxx_qt_lib::QQmlApplicationEngine;

use crate::preview_shm::{ReceivedDmaBufFrame, dmabuf_enabled_for_env};

#[cxx_qt::bridge]
pub mod ffi {
    pub struct PendingDmaBufFrame {
        pub ok: bool,
        pub generation: u64,
        pub width: u32,
        pub height: u32,
        pub stride: u32,
        pub offset: u32,
        pub vk_format: u32,
        pub drm_format: u32,
        pub drm_modifier: u64,
        pub alloc_size: u64,
        pub color_space: u8,
        pub dmabuf_fd: i32,
        pub sync_fd: i32,
        pub device_uuid: Vec<u8>,
    }

    // SAFETY: Qt C++ headers and helper functions in `viewport_rhi_bridge.h` match our C++
    // implementation for the lifetime of the Qt application and `QQmlApplicationEngine`.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qqmlapplicationengine.h");
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;

        include!("viewport_rhi_bridge.h");
        fn probe_vulkan_rhi_capabilities() -> u8;
        fn configure_vulkan_graphics_api(allow_vulkan: bool);
        fn configure_surface_format(prefer_hdr_float: bool, prefer_10bit: bool, color_space_code: i32);
        fn configure_window_and_show(
            engine: Pin<&mut QQmlApplicationEngine>,
            enable_dmabuf_extensions: bool,
            prefer_hdr_float: bool,
            prefer_10bit: bool,
            color_space_code: i32,
        );
    }

    extern "Rust" {
        fn take_pending_dmabuf_frame() -> PendingDmaBufFrame;
    }
}

struct ParkedFrame {
    process_generation: u64,
    frame: ReceivedDmaBufFrame,
}

fn inbox() -> &'static Mutex<Option<ParkedFrame>> {
    static INBOX: OnceLock<Mutex<Option<ParkedFrame>>> = OnceLock::new();
    INBOX.get_or_init(|| Mutex::new(None))
}

const VULKAN_PROBE_HW_DEVICE: u8 = 1 << 0;
const VULKAN_PROBE_EXT_EXTERNAL_MEMORY: u8 = 1 << 1;
const VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD: u8 = 1 << 2;
const VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF: u8 = 1 << 3;
const VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER: u8 = 1 << 4;
const VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD: u8 = 1 << 5;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct VulkanProbe {
    hardware_vulkan: bool,
    ext_external_memory: bool,
    ext_external_memory_fd: bool,
    ext_external_memory_dma_buf: bool,
    ext_image_drm_format_modifier: bool,
    ext_external_semaphore_fd: bool,
}

impl VulkanProbe {
    const fn from_mask(mask: u8) -> Self {
        Self {
            hardware_vulkan: (mask & VULKAN_PROBE_HW_DEVICE) != 0,
            ext_external_memory: (mask & VULKAN_PROBE_EXT_EXTERNAL_MEMORY) != 0,
            ext_external_memory_fd: (mask & VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD) != 0,
            ext_external_memory_dma_buf: (mask & VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF) != 0,
            ext_image_drm_format_modifier: (mask & VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER) != 0,
            ext_external_semaphore_fd: (mask & VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD) != 0,
        }
    }

    const fn supports_dmabuf_extensions(self) -> bool {
        self.hardware_vulkan
            && self.ext_external_memory
            && self.ext_external_memory_fd
            && self.ext_external_memory_dma_buf
            && self.ext_image_drm_format_modifier
            && self.ext_external_semaphore_fd
    }
}

fn vulkan_probe() -> VulkanProbe {
    static PROBE: OnceLock<VulkanProbe> = OnceLock::new();
    *PROBE.get_or_init(|| VulkanProbe::from_mask(ffi::probe_vulkan_rhi_capabilities()))
}

#[derive(Debug, Default, Clone, Copy)]
struct RhiEnv<'a> {
    qt_quick_backend: Option<&'a str>,
    qsg_rhi_backend: Option<&'a str>,
    omastudio_gpu: Option<&'a str>,
    preview_mode: Option<&'a str>,
}

impl RhiEnv<'_> {
    fn is_software(&self) -> bool {
        self.qt_quick_backend
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("software"))
    }

    fn has_explicit_backend(&self) -> bool {
        self.qsg_rhi_backend.is_some_and(|v| !v.trim().is_empty())
    }

    fn dmabuf_allowed_by_env(&self) -> bool {
        dmabuf_enabled_for_env(
            self.qt_quick_backend,
            self.qsg_rhi_backend,
            self.omastudio_gpu,
            self.preview_mode,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RhiStartupDecision {
    request_vulkan_api: bool,
    enable_dmabuf_extensions: bool,
}

fn decide_rhi_startup(env: RhiEnv<'_>, probe: VulkanProbe) -> RhiStartupDecision {
    RhiStartupDecision {
        request_vulkan_api: !env.has_explicit_backend() && !env.is_software() && probe.hardware_vulkan,
        enable_dmabuf_extensions: env.dmabuf_allowed_by_env() && probe.supports_dmabuf_extensions(),
    }
}

/// Returns `(prefer_hdr_float, prefer_10bit, color_space_code)` for `QSurfaceFormat`
/// configuration, forcing standard 8-bit sRGB `(false, false, 0)` when `QT_QUICK_BACKEND=software`.
fn window_surface_params(
    env: RhiEnv<'_>,
    info: &crate::wayland_color::DisplayColorInfo,
) -> (bool, bool, i32) {
    if env.is_software() {
        (false, false, 0)
    } else {
        (info.prefer_hdr_float, info.prefer_10bit, info.color_space_code)
    }
}

/// Configures Qt Quick to use the Vulkan RHI backend and 10-bit/FP16 `QSurfaceFormat`
/// prior to `QGuiApplication::new()` unless overridden by `QSG_RHI_BACKEND`, software mode,
/// or absence of a non-CPU hardware Vulkan physical device.
pub fn configure_graphics_api() {
    let qt_quick = std::env::var("QT_QUICK_BACKEND").ok();
    let qsg_rhi = std::env::var("QSG_RHI_BACKEND").ok();
    let gpu = std::env::var("OMASTUDIO_GPU").ok();
    let mode = std::env::var("OMASTUDIO_PREVIEW_MODE").ok();
    let env = RhiEnv {
        qt_quick_backend: qt_quick.as_deref(),
        qsg_rhi_backend: qsg_rhi.as_deref(),
        omastudio_gpu: gpu.as_deref(),
        preview_mode: mode.as_deref(),
    };
    let probe = if !env.has_explicit_backend() && !env.is_software() {
        vulkan_probe()
    } else {
        VulkanProbe::default()
    };
    let decision = decide_rhi_startup(env, probe);
    ffi::configure_vulkan_graphics_api(decision.request_vulkan_api);
    if !env.is_software() {
        let (prefer_hdr_float, prefer_10bit, color_space_code) =
            window_surface_params(env, crate::wayland_color::detected());
        ffi::configure_surface_format(prefer_hdr_float, prefer_10bit, color_space_code);
    }
}

/// Applies per-window surface format and Vulkan DMA-BUF/SYNC_FD extensions on the root
/// `QQuickWindow` before showing the window (`Main.qml` starts with `visible: false`).
/// Extensions are only requested when both environment overrides and the cached pre-flight
/// Vulkan probe confirm all 5 required extensions are advertised by Qt's target GPU.
pub fn configure_window_and_show(engine: Pin<&mut QQmlApplicationEngine>) {
    let qt_quick = std::env::var("QT_QUICK_BACKEND").ok();
    let qsg_rhi = std::env::var("QSG_RHI_BACKEND").ok();
    let gpu = std::env::var("OMASTUDIO_GPU").ok();
    let mode = std::env::var("OMASTUDIO_PREVIEW_MODE").ok();
    let env = RhiEnv {
        qt_quick_backend: qt_quick.as_deref(),
        qsg_rhi_backend: qsg_rhi.as_deref(),
        omastudio_gpu: gpu.as_deref(),
        preview_mode: mode.as_deref(),
    };
    let probe = if env.dmabuf_allowed_by_env() {
        vulkan_probe()
    } else {
        VulkanProbe::default()
    };
    let decision = decide_rhi_startup(env, probe);
    let (prefer_hdr_float, prefer_10bit, color_space_code) =
        window_surface_params(env, crate::wayland_color::detected());
    ffi::configure_window_and_show(
        engine,
        decision.enable_dmabuf_extensions,
        prefer_hdr_float,
        prefer_10bit,
        color_space_code,
    );
}

/// Parks a newly received DMA-BUF + `SYNC_FD` frame for `OmaRhiViewportRenderer` to consume,
/// cleanly dropping (closing) any superseded unconsumed frame's file descriptors.
pub fn park_frame(process_generation: u64, frame: ReceivedDmaBufFrame) {
    let mut guard = inbox().lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|cur| cur.process_generation > process_generation) {
        return;
    }
    *guard = Some(ParkedFrame { process_generation, frame });
}

/// Drops any parked DMA-BUF descriptors belonging to `process_generation` when the daemon exits.
pub fn clear_frames(process_generation: u64) {
    let mut guard = inbox().lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|cur| cur.process_generation == process_generation) {
        *guard = None;
    }
}

fn empty_pending() -> ffi::PendingDmaBufFrame {
    ffi::PendingDmaBufFrame {
        ok: false,
        generation: 0,
        width: 0,
        height: 0,
        stride: 0,
        offset: 0,
        vk_format: 0,
        drm_format: 0,
        drm_modifier: 0,
        alloc_size: 0,
        color_space: 0,
        dmabuf_fd: -1,
        sync_fd: -1,
        device_uuid: Vec::new(),
    }
}

/// Transfers ownership of the latest parked DMA-BUF + `SYNC_FD` file descriptors into C++
/// (`OmaRhiViewportRenderer::render`).
#[allow(dead_code)]
fn take_pending_dmabuf_frame() -> ffi::PendingDmaBufFrame {
    let taken = inbox().lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(ParkedFrame { frame, .. }) = taken else {
        return empty_pending();
    };
    let d = frame.desc;
    ffi::PendingDmaBufFrame {
        ok: true,
        generation: d.generation,
        width: d.width,
        height: d.height,
        stride: d.stride,
        offset: d.offset,
        vk_format: d.vk_format,
        drm_format: d.drm_format,
        drm_modifier: d.drm_modifier,
        alloc_size: d.alloc_size,
        color_space: d.color_space as u8,
        dmabuf_fd: frame.dmabuf_fd.into_raw_fd(),
        sync_fd: frame.sync_fd.map_or(-1, IntoRawFd::into_raw_fd),
        device_uuid: d.device_uuid.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{FromRawFd, OwnedFd};
    use crate::preview_shm::{
        ColorSpaceTag, DRM_FORMAT_ABGR16161616F, DmaBufFrameDesc, VK_FORMAT_R16G16B16A16_SFLOAT,
    };

    #[test]
    fn dmabuf_inbox_parks_supersedes_and_transfers_fds_cleanly() {
        // SAFETY: standalone `eventfd` descriptors used strictly to verify FD handoff/drop lifecycle.
        let fd1 = unsafe { OwnedFd::from_raw_fd(libc::eventfd(0, libc::EFD_CLOEXEC)) };
        // SAFETY: standalone `eventfd` descriptor.
        let fd2 = unsafe { OwnedFd::from_raw_fd(libc::eventfd(0, libc::EFD_CLOEXEC)) };
        // SAFETY: standalone `eventfd` descriptor.
        let sync2 = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };

        let desc1 = DmaBufFrameDesc {
            generation: 1,
            width: 640,
            height: 480,
            stride: 640 * 8,
            offset: 0,
            vk_format: VK_FORMAT_R16G16B16A16_SFLOAT,
            drm_format: DRM_FORMAT_ABGR16161616F,
            drm_modifier: 0,
            alloc_size: 640 * 480 * 8,
            color_space: ColorSpaceTag::Srgb,
            has_sync_fd: false,
            device_uuid: [0x22; 16],
        };
        let desc2 = DmaBufFrameDesc { generation: 2, has_sync_fd: true, ..desc1 };

        park_frame(77, ReceivedDmaBufFrame { desc: desc1, dmabuf_fd: fd1, sync_fd: None });
        park_frame(77, ReceivedDmaBufFrame { desc: desc2, dmabuf_fd: fd2, sync_fd: Some(sync2) });

        let taken = take_pending_dmabuf_frame();
        assert!(taken.ok);
        assert_eq!(taken.generation, 2);
        assert!(taken.dmabuf_fd >= 0);
        assert!(taken.sync_fd >= 0);
        assert_eq!(taken.device_uuid, vec![0x22; 16]);
        // Close the raw FDs returned to caller
        // SAFETY: `take_pending_dmabuf_frame` transferred ownership of both valid FDs.
        unsafe {
            drop(OwnedFd::from_raw_fd(taken.dmabuf_fd));
            drop(OwnedFd::from_raw_fd(taken.sync_fd));
        }
        assert!(!take_pending_dmabuf_frame().ok);
    }

    #[test]
    fn vulkan_probe_mask_requires_hw_and_all_five_extensions() {
        const ALL_EXTS: u8 = VULKAN_PROBE_EXT_EXTERNAL_MEMORY
            | VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD
            | VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF
            | VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER
            | VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD;
        const FULL_MASK: u8 = VULKAN_PROBE_HW_DEVICE | ALL_EXTS;

        let empty = VulkanProbe::from_mask(0);
        assert!(!empty.hardware_vulkan);
        assert!(!empty.supports_dmabuf_extensions());

        // Extension bits without hardware device bit must never enable DMA-BUF extensions.
        let exts_without_hw = VulkanProbe::from_mask(ALL_EXTS);
        assert!(!exts_without_hw.hardware_vulkan);
        assert!(!exts_without_hw.supports_dmabuf_extensions());

        // Hardware GPU with 0 extensions: Vulkan RHI OK, DMA-BUF extensions disabled.
        let hw_only = VulkanProbe::from_mask(VULKAN_PROBE_HW_DEVICE);
        assert!(hw_only.hardware_vulkan);
        assert!(!hw_only.supports_dmabuf_extensions());

        // All 6 bits set: both HW Vulkan and DMA-BUF extensions supported.
        let full = VulkanProbe::from_mask(FULL_MASK);
        assert!(full.hardware_vulkan);
        assert!(full.supports_dmabuf_extensions());

        // Missing any single one of the 5 DMA-BUF/SYNC_FD extensions must disable extension requests.
        for bit in [
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY,
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD,
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF,
            VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER,
            VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD,
        ] {
            let missing_one = VulkanProbe::from_mask(FULL_MASK & !bit);
            assert!(missing_one.hardware_vulkan);
            assert!(
                !missing_one.supports_dmabuf_extensions(),
                "missing extension bit 0x{bit:02x} must disable DMA-BUF extensions"
            );
        }
    }

    #[test]
    fn rhi_startup_decision_matrix() {
        const FULL_MASK: u8 = VULKAN_PROBE_HW_DEVICE
            | VULKAN_PROBE_EXT_EXTERNAL_MEMORY
            | VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD
            | VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF
            | VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER
            | VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD;
        let full_probe = VulkanProbe::from_mask(FULL_MASK);
        let no_hw_probe = VulkanProbe::from_mask(0);

        // 1. No hardware Vulkan (e.g. llvmpipe, N1X BIOS 0.x simpledrm): neither Vulkan API nor DMA-BUF.
        assert_eq!(
            decide_rhi_startup(RhiEnv::default(), no_hw_probe),
            RhiStartupDecision {
                request_vulkan_api: false,
                enable_dmabuf_extensions: false,
            }
        );

        // 2. Hardware Vulkan with all 5 extensions and clean env: both enabled.
        assert_eq!(
            decide_rhi_startup(RhiEnv::default(), full_probe),
            RhiStartupDecision {
                request_vulkan_api: true,
                enable_dmabuf_extensions: true,
            }
        );

        // 3. Hardware Vulkan missing each of the 5 extensions individually: Vulkan RHI + memfd fallback.
        for bit in [
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY,
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY_FD,
            VULKAN_PROBE_EXT_EXTERNAL_MEMORY_DMA_BUF,
            VULKAN_PROBE_EXT_IMAGE_DRM_FORMAT_MODIFIER,
            VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD,
        ] {
            assert_eq!(
                decide_rhi_startup(RhiEnv::default(), VulkanProbe::from_mask(FULL_MASK & !bit)),
                RhiStartupDecision {
                    request_vulkan_api: true,
                    enable_dmabuf_extensions: false,
                }
            );
        }

        // 4. OMASTUDIO_PREVIEW_MODE=shm / memfd: Vulkan RHI allowed, DMA-BUF extensions off.
        for mode in ["shm", "memfd", "file"] {
            assert_eq!(
                decide_rhi_startup(
                    RhiEnv {
                        preview_mode: Some(mode),
                        ..RhiEnv::default()
                    },
                    full_probe,
                ),
                RhiStartupDecision {
                    request_vulkan_api: true,
                    enable_dmabuf_extensions: false,
                }
            );
        }

        // 5. OMASTUDIO_GPU=off|0|cpu: DMA-BUF extensions never requested.
        for gpu in ["off", "OFF", "0", "cpu", "CPU"] {
            assert_eq!(
                decide_rhi_startup(
                    RhiEnv {
                        omastudio_gpu: Some(gpu),
                        ..RhiEnv::default()
                    },
                    full_probe,
                ),
                RhiStartupDecision {
                    request_vulkan_api: true,
                    enable_dmabuf_extensions: false,
                }
            );
        }

        // 6. Explicit QSG_RHI_BACKEND=opengl: do not override graphics API, no DMA-BUF extensions.
        assert_eq!(
            decide_rhi_startup(
                RhiEnv {
                    qsg_rhi_backend: Some("opengl"),
                    ..RhiEnv::default()
                },
                full_probe,
            ),
            RhiStartupDecision {
                request_vulkan_api: false,
                enable_dmabuf_extensions: false,
            }
        );

        // 7. Explicit QSG_RHI_BACKEND=vulkan: do not call setGraphicsApi override, still guard DMA-BUF by probe.
        assert_eq!(
            decide_rhi_startup(
                RhiEnv {
                    qsg_rhi_backend: Some("vulkan"),
                    ..RhiEnv::default()
                },
                full_probe,
            ),
            RhiStartupDecision {
                request_vulkan_api: false,
                enable_dmabuf_extensions: true,
            }
        );
        assert_eq!(
            decide_rhi_startup(
                RhiEnv {
                    qsg_rhi_backend: Some("vulkan"),
                    ..RhiEnv::default()
                },
                VulkanProbe::from_mask(FULL_MASK & !VULKAN_PROBE_EXT_EXTERNAL_SEMAPHORE_FD),
            ),
            RhiStartupDecision {
                request_vulkan_api: false,
                enable_dmabuf_extensions: false,
            }
        );

        // 8. Whitespace-only QSG_RHI_BACKEND is treated as unset.
        assert_eq!(
            decide_rhi_startup(
                RhiEnv {
                    qsg_rhi_backend: Some("   "),
                    ..RhiEnv::default()
                },
                full_probe,
            ),
            RhiStartupDecision {
                request_vulkan_api: true,
                enable_dmabuf_extensions: true,
            }
        );

        // 9. QT_QUICK_BACKEND=software: neither Vulkan API nor DMA-BUF extensions.
        assert_eq!(
            decide_rhi_startup(
                RhiEnv {
                    qt_quick_backend: Some("software"),
                    ..RhiEnv::default()
                },
                full_probe,
            ),
            RhiStartupDecision {
                request_vulkan_api: false,
                enable_dmabuf_extensions: false,
            }
        );
    }

    #[test]
    fn live_vulkan_probe_ffi_returns_valid_mask_and_caches() {
        let raw = ffi::probe_vulkan_rhi_capabilities();
        // Only the 6 defined capability bits may ever be set.
        assert_eq!(raw & !0x3F, 0, "unexpected high bits in Vulkan probe mask: 0x{raw:02x}");
        // Extension bits must never be set when no non-CPU hardware Vulkan device is selected.
        if (raw & VULKAN_PROBE_HW_DEVICE) == 0 {
            assert_eq!(raw, 0, "extension bits set without hardware Vulkan device: 0x{raw:02x}");
        }
        // Cached OnceLock probe must be idempotent.
        assert_eq!(vulkan_probe(), vulkan_probe());
    }

    #[test]
    fn window_surface_params_forces_sdr_for_software_backend() {
        let hdr_info = crate::wayland_color::DisplayColorInfo {
            prefer_hdr_float: true,
            prefer_10bit: true,
            color_space_code: 2,
            hdr_active: true,
            ..Default::default()
        };

        assert_eq!(
            window_surface_params(
                RhiEnv {
                    qt_quick_backend: Some("software"),
                    ..RhiEnv::default()
                },
                &hdr_info,
            ),
            (false, false, 0)
        );
        assert_eq!(
            window_surface_params(
                RhiEnv {
                    qt_quick_backend: Some("  SOFTWARE "),
                    ..RhiEnv::default()
                },
                &hdr_info,
            ),
            (false, false, 0)
        );
        assert_eq!(window_surface_params(RhiEnv::default(), &hdr_info), (true, true, 2));
        assert_eq!(
            window_surface_params(
                RhiEnv {
                    qsg_rhi_backend: Some("vulkan"),
                    ..RhiEnv::default()
                },
                &hdr_info,
            ),
            (true, true, 2)
        );
    }
}
