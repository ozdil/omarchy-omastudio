#pragma once

#include <cstdint>

#include <QtCore/QByteArray>
#include <QtCore/QString>
#include <QtCore/QVariant>
#include <QtQml/QQmlApplicationEngine>

/// Bitmask flags returned by `probe_vulkan_rhi_capabilities()`.
/// Plain integer constants keep this bridge header decoupled from `<vulkan/vulkan.h>`.
inline constexpr std::uint8_t kVulkanProbeHardwareDevice = 1u << 0;
inline constexpr std::uint8_t kVulkanProbeExtExternalMemory = 1u << 1;
inline constexpr std::uint8_t kVulkanProbeExtExternalMemoryFd = 1u << 2;
inline constexpr std::uint8_t kVulkanProbeExtExternalMemoryDmaBuf = 1u << 3;
inline constexpr std::uint8_t kVulkanProbeExtImageDrmFormatModifier = 1u << 4;
inline constexpr std::uint8_t kVulkanProbeExtExternalSemaphoreFd = 1u << 5;

/// Dynamically probes `libvulkan.so.1` via `dlopen`/`dlsym` (zero link-time Vulkan dependency)
/// to determine whether Qt's selected physical device is a non-CPU Vulkan GPU and which of the
/// 5 DMA-BUF / `SYNC_FD` device extensions it advertises.
std::uint8_t probe_vulkan_rhi_capabilities();

/// Requests Qt Quick's Vulkan RHI backend before `QGuiApplication` is constructed,
/// unless overridden by `QSG_RHI_BACKEND` or `QT_QUICK_BACKEND=software`.
void configure_vulkan_graphics_api(bool allow_vulkan);

/// Configures Qt's default `QSurfaceFormat` (10-bit wide-gamut or 16-bit floating-point
/// HDR buffer + matching `QColorSpace`) prior to `QGuiApplication` creation (`WP-16`).
void configure_surface_format(bool prefer_hdr_float, bool prefer_10bit, int color_space_code);

/// Applies per-window surface format and Vulkan external-memory / DMA-BUF / SYNC_FD
/// device extensions via `QQuickGraphicsConfiguration::setDeviceExtensions` on the root
/// `QQuickWindow` after `Main.qml` (created with `visible: false`) is loaded, then calls `show()`.
void configure_window_and_show(
    QQmlApplicationEngine &engine,
    bool enable_dmabuf_extensions,
    bool prefer_hdr_float,
    bool prefer_10bit,
    int color_space_code
);

/// Reads the system clipboard (Wayland or X11 via Qt) if its UTF-8 byte length does not
/// exceed `max_bytes`. Sets `exceeded` to true and returns an empty string when larger.
QString clipboard_text_bounded(int max_bytes, bool &exceeded);

/// Encodes a `QQuickItemGrabResult*` (or `QImage`) QVariant as PNG bytes in memory.
/// Returns an empty `QByteArray` if null, wrong type, or encoding fails.
QByteArray encode_grab_result_png(const QVariant &grab_or_image);
