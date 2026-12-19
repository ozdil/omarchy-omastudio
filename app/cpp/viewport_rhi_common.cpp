#ifndef VK_NO_PROTOTYPES
#define VK_NO_PROTOTYPES
#endif

#include "viewport_rhi_bridge.h"

#include <QtCore/QBuffer>
#include <QtCore/QByteArray>
#include <QtCore/QByteArrayList>
#include <QtCore/QIODevice>
#include <QtCore/QMetaType>
#include <QtCore/QObject>
#include <QtCore/QPointF>
#include <QtCore/QVariant>
#include <QtCore/QtGlobal>
#include <QtGui/QClipboard>
#include <QtGui/QColorSpace>
#include <QtGui/QGuiApplication>
#include <QtGui/QImage>
#include <QtGui/QSurfaceFormat>
#include <QtQuick/QQuickGraphicsConfiguration>
#include <QtQuick/QQuickItemGrabResult>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>

#include <dlfcn.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <vector>

#ifndef OMASTUDIO_HAVE_VULKAN_H
#  if defined(__has_include)
#    if __has_include(<vulkan/vulkan.h>)
#      define OMASTUDIO_HAVE_VULKAN_H 1
#    else
#      define OMASTUDIO_HAVE_VULKAN_H 0
#    endif
#  else
#    define OMASTUDIO_HAVE_VULKAN_H 0
#  endif
#endif

#if OMASTUDIO_HAVE_VULKAN_H
#  include <vulkan/vulkan.h>
#endif

namespace {

constexpr const char *kExtExternalMemory = "VK_KHR_external_memory";
constexpr const char *kExtExternalMemoryFd = "VK_KHR_external_memory_fd";
constexpr const char *kExtExternalMemoryDmaBuf = "VK_EXT_external_memory_dma_buf";
constexpr const char *kExtImageDrmFormatModifier = "VK_EXT_image_drm_format_modifier";
constexpr const char *kExtExternalSemaphoreFd = "VK_KHR_external_semaphore_fd";

namespace vk_abi {
#if OMASTUDIO_HAVE_VULKAN_H
using Instance = VkInstance;
using PhysicalDevice = VkPhysicalDevice;
using Result = VkResult;
using ApplicationInfo = VkApplicationInfo;
using InstanceCreateInfo = VkInstanceCreateInfo;
using PhysicalDeviceProperties = VkPhysicalDeviceProperties;
using ExtensionProperties = VkExtensionProperties;
using PfnVoidFunction = PFN_vkVoidFunction;
using PfnGetInstanceProcAddr = PFN_vkGetInstanceProcAddr;
using PfnCreateInstance = PFN_vkCreateInstance;
using PfnDestroyInstance = PFN_vkDestroyInstance;
using PfnEnumeratePhysicalDevices = PFN_vkEnumeratePhysicalDevices;
using PfnGetPhysicalDeviceProperties = PFN_vkGetPhysicalDeviceProperties;
using PfnEnumerateDeviceExtensionProperties = PFN_vkEnumerateDeviceExtensionProperties;

inline constexpr std::uint32_t kApiVersion10 = VK_API_VERSION_1_0;
inline constexpr Result kSuccess = VK_SUCCESS;
inline constexpr Result kIncomplete = VK_INCOMPLETE;
inline constexpr VkStructureType kStructureTypeApplicationInfo = VK_STRUCTURE_TYPE_APPLICATION_INFO;
inline constexpr VkStructureType kStructureTypeInstanceCreateInfo = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
inline constexpr VkPhysicalDeviceType kDeviceTypeOther = VK_PHYSICAL_DEVICE_TYPE_OTHER;
inline constexpr VkPhysicalDeviceType kDeviceTypeIntegratedGpu = VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU;
inline constexpr VkPhysicalDeviceType kDeviceTypeDiscreteGpu = VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU;
inline constexpr VkPhysicalDeviceType kDeviceTypeVirtualGpu = VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU;
inline constexpr std::size_t kMaxExtensionNameSize = VK_MAX_EXTENSION_NAME_SIZE;
#else
struct InstanceT;
struct PhysicalDeviceT;
using Instance = InstanceT *;
using PhysicalDevice = PhysicalDeviceT *;
using Result = std::int32_t;
using StructureType = std::uint32_t;
using PhysicalDeviceType = std::uint32_t;

struct ApplicationInfo {
    StructureType sType;
    const void *pNext;
    const char *pApplicationName;
    std::uint32_t applicationVersion;
    const char *pEngineName;
    std::uint32_t engineVersion;
    std::uint32_t apiVersion;
};
static_assert(sizeof(ApplicationInfo) == 48);
static_assert(offsetof(ApplicationInfo, apiVersion) == 44);

struct InstanceCreateInfo {
    StructureType sType;
    const void *pNext;
    std::uint32_t flags;
    const ApplicationInfo *pApplicationInfo;
    std::uint32_t enabledLayerCount;
    const char *const *ppEnabledLayerNames;
    std::uint32_t enabledExtensionCount;
    const char *const *ppEnabledExtensionNames;
};
static_assert(sizeof(InstanceCreateInfo) == 64);
static_assert(offsetof(InstanceCreateInfo, ppEnabledExtensionNames) == 56);

struct alignas(8) PhysicalDeviceProperties {
    std::uint32_t apiVersion;
    std::uint32_t driverVersion;
    std::uint32_t vendorID;
    std::uint32_t deviceID;
    PhysicalDeviceType deviceType;
    char deviceName[256];
    std::uint8_t pipelineCacheUUID[16];
    // Official LP64 VkPhysicalDeviceProperties is 824 bytes; 1024 bytes provides headroom.
    std::uint8_t rest[732];
};
static_assert(alignof(PhysicalDeviceProperties) == 8);
static_assert(offsetof(PhysicalDeviceProperties, deviceType) == 16);
static_assert(sizeof(PhysicalDeviceProperties) == 1024);

struct ExtensionProperties {
    char extensionName[256];
    std::uint32_t specVersion;
};
static_assert(sizeof(ExtensionProperties) == 260);
static_assert(offsetof(ExtensionProperties, specVersion) == 256);

using PfnVoidFunction = void (*)();
using PfnGetInstanceProcAddr = PfnVoidFunction (*)(Instance, const char *);
using PfnCreateInstance = Result (*)(const InstanceCreateInfo *, const void *, Instance *);
using PfnDestroyInstance = void (*)(Instance, const void *);
using PfnEnumeratePhysicalDevices = Result (*)(Instance, std::uint32_t *, PhysicalDevice *);
using PfnGetPhysicalDeviceProperties = void (*)(PhysicalDevice, PhysicalDeviceProperties *);
using PfnEnumerateDeviceExtensionProperties =
    Result (*)(PhysicalDevice, const char *, std::uint32_t *, ExtensionProperties *);

inline constexpr std::uint32_t kApiVersion10 = 1u << 22;
inline constexpr Result kSuccess = 0;
inline constexpr Result kIncomplete = 5;
inline constexpr StructureType kStructureTypeApplicationInfo = 0;
inline constexpr StructureType kStructureTypeInstanceCreateInfo = 1;
inline constexpr PhysicalDeviceType kDeviceTypeOther = 0;
inline constexpr PhysicalDeviceType kDeviceTypeIntegratedGpu = 1;
inline constexpr PhysicalDeviceType kDeviceTypeDiscreteGpu = 2;
inline constexpr PhysicalDeviceType kDeviceTypeVirtualGpu = 3;
inline constexpr std::size_t kMaxExtensionNameSize = 256;
#endif
} // namespace vk_abi

template <typename Fn>
Fn load_vk_proc(
    vk_abi::PfnGetInstanceProcAddr get_inst_proc,
    vk_abi::Instance inst,
    const char *name
) noexcept {
    vk_abi::PfnVoidFunction raw = get_inst_proc(inst, name);
    Fn fn = nullptr;
    static_assert(sizeof(fn) == sizeof(raw));
    std::memcpy(&fn, &raw, sizeof(fn));
    return fn;
}

struct DlGuard {
    void *handle = nullptr;

    explicit DlGuard(const char *path) noexcept : handle(::dlopen(path, RTLD_LAZY | RTLD_LOCAL)) {}
    ~DlGuard() noexcept {
        if (handle) {
            ::dlclose(handle);
        }
    }

    DlGuard(const DlGuard &) = delete;
    DlGuard &operator=(const DlGuard &) = delete;
};

struct VkInstanceGuard {
    vk_abi::Instance instance = nullptr;
    vk_abi::PfnDestroyInstance destroy = nullptr;

    VkInstanceGuard() noexcept = default;
    ~VkInstanceGuard() noexcept {
        if (instance && destroy) {
            destroy(instance, nullptr);
        }
    }

    VkInstanceGuard(const VkInstanceGuard &) = delete;
    VkInstanceGuard &operator=(const VkInstanceGuard &) = delete;
};

std::uint32_t qt_selected_physical_device_index(std::uint32_t dev_count) noexcept {
    const char *env = std::getenv("QT_VK_PHYSICAL_DEVICE_INDEX");
    if (!env || *env == '\0') {
        return 0;
    }
    errno = 0;
    char *end = nullptr;
    const long parsed = std::strtol(env, &end, 10);
    if (errno != 0 || end == env) {
        return 0;
    }
    while (*end == ' ' || *end == '\t') {
        ++end;
    }
    if (*end != '\0' || parsed < 0) {
        return 0;
    }
    if (static_cast<unsigned long>(parsed) >= static_cast<unsigned long>(dev_count)) {
        return 0;
    }
    return static_cast<std::uint32_t>(parsed);
}

QColorSpace surface_color_space(int code) {
    switch (code) {
    case 1:
        return QColorSpace(QColorSpace::DisplayP3);
    case 2:
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
        return QColorSpace(QColorSpace::Bt2020);
#else
        return QColorSpace(
            QPointF(0.3127, 0.3290),
            QPointF(0.7080, 0.2920),
            QPointF(0.1700, 0.7970),
            QPointF(0.1310, 0.0460),
            QColorSpace::TransferFunction::Gamma,
            2.4f
        );
#endif
    case 3:
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
        return QColorSpace(QColorSpace::Bt2100Pq);
#else
        return QColorSpace(
            QPointF(0.3127, 0.3290),
            QPointF(0.7080, 0.2920),
            QPointF(0.1700, 0.7970),
            QPointF(0.1310, 0.0460),
            QColorSpace::TransferFunction::Gamma,
            2.4f
        );
#endif
    case 4:
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
        return QColorSpace(QColorSpace::Bt2100Hlg);
#else
        return QColorSpace(
            QPointF(0.3127, 0.3290),
            QPointF(0.7080, 0.2920),
            QPointF(0.1700, 0.7970),
            QPointF(0.1310, 0.0460),
            QColorSpace::TransferFunction::Gamma,
            2.4f
        );
#endif
    default:
        return QColorSpace(QColorSpace::SRgb);
    }
}

void apply_color_format(QSurfaceFormat &fmt, bool prefer_hdr_float, bool prefer_10bit, int color_space_code) {
    if (prefer_hdr_float) {
        fmt.setRedBufferSize(16);
        fmt.setGreenBufferSize(16);
        fmt.setBlueBufferSize(16);
        fmt.setAlphaBufferSize(16);
    } else if (prefer_10bit) {
        fmt.setRedBufferSize(10);
        fmt.setGreenBufferSize(10);
        fmt.setBlueBufferSize(10);
        fmt.setAlphaBufferSize(2);
    }
    if (color_space_code != 0 || prefer_hdr_float || prefer_10bit) {
        fmt.setColorSpace(surface_color_space(color_space_code));
    }
}

} // namespace

std::uint8_t probe_vulkan_rhi_capabilities() {
    try {
        // LIFO teardown order: `inst_guard` destroys the VkInstance strictly before `dl` calls dlclose.
        DlGuard dl("libvulkan.so.1");
        if (!dl.handle) {
            return 0;
        }
        VkInstanceGuard inst_guard;

        void *raw_sym = ::dlsym(dl.handle, "vkGetInstanceProcAddr");
        if (!raw_sym) {
            return 0;
        }
        vk_abi::PfnGetInstanceProcAddr get_inst_proc = nullptr;
        static_assert(sizeof(get_inst_proc) == sizeof(raw_sym));
        std::memcpy(&get_inst_proc, &raw_sym, sizeof(get_inst_proc));
        if (!get_inst_proc) {
            return 0;
        }

        const auto create_instance =
            load_vk_proc<vk_abi::PfnCreateInstance>(get_inst_proc, nullptr, "vkCreateInstance");
        if (!create_instance) {
            return 0;
        }

        vk_abi::ApplicationInfo app_info {};
        app_info.sType = vk_abi::kStructureTypeApplicationInfo;
        app_info.pApplicationName = "omastudio-rhi-probe";
        app_info.apiVersion = vk_abi::kApiVersion10;

        vk_abi::InstanceCreateInfo create_info {};
        create_info.sType = vk_abi::kStructureTypeInstanceCreateInfo;
        create_info.pApplicationInfo = &app_info;

        vk_abi::Instance instance = nullptr;
        if (create_instance(&create_info, nullptr, &instance) != vk_abi::kSuccess || !instance) {
            return 0;
        }
        inst_guard.instance = instance;
        inst_guard.destroy =
            load_vk_proc<vk_abi::PfnDestroyInstance>(get_inst_proc, instance, "vkDestroyInstance");

        const auto enum_devs = load_vk_proc<vk_abi::PfnEnumeratePhysicalDevices>(
            get_inst_proc, instance, "vkEnumeratePhysicalDevices"
        );
        const auto get_props = load_vk_proc<vk_abi::PfnGetPhysicalDeviceProperties>(
            get_inst_proc, instance, "vkGetPhysicalDeviceProperties"
        );
        const auto enum_exts = load_vk_proc<vk_abi::PfnEnumerateDeviceExtensionProperties>(
            get_inst_proc, instance, "vkEnumerateDeviceExtensionProperties"
        );
        if (!enum_devs || !get_props || !enum_exts) {
            return 0;
        }

        std::uint32_t dev_count = 0;
        const vk_abi::Result count_res = enum_devs(instance, &dev_count, nullptr);
        if ((count_res != vk_abi::kSuccess && count_res != vk_abi::kIncomplete) || dev_count == 0) {
            return 0;
        }
        constexpr std::uint32_t kMaxDevices = 64;
        if (dev_count > kMaxDevices) {
            dev_count = kMaxDevices;
        }

        std::vector<vk_abi::PhysicalDevice> devs(dev_count, nullptr);
        const vk_abi::Result list_res = enum_devs(instance, &dev_count, devs.data());
        if ((list_res != vk_abi::kSuccess && list_res != vk_abi::kIncomplete) || dev_count == 0) {
            return 0;
        }
        if (dev_count > devs.size()) {
            dev_count = static_cast<std::uint32_t>(devs.size());
        }
        devs.resize(dev_count);

        const std::uint32_t target_idx = qt_selected_physical_device_index(dev_count);
        vk_abi::PhysicalDevice target_dev = devs[target_idx];
        if (!target_dev) {
            return 0;
        }

        vk_abi::PhysicalDeviceProperties props {};
        get_props(target_dev, &props);
        const bool is_hw = props.deviceType == vk_abi::kDeviceTypeOther
            || props.deviceType == vk_abi::kDeviceTypeIntegratedGpu
            || props.deviceType == vk_abi::kDeviceTypeDiscreteGpu
            || props.deviceType == vk_abi::kDeviceTypeVirtualGpu;
        if (!is_hw) {
            return 0;
        }

        std::uint8_t flags = kVulkanProbeHardwareDevice;

        std::uint32_t ext_count = 0;
        const vk_abi::Result ext_count_res = enum_exts(target_dev, nullptr, &ext_count, nullptr);
        if ((ext_count_res != vk_abi::kSuccess && ext_count_res != vk_abi::kIncomplete)
            || ext_count == 0) {
            return flags;
        }
        constexpr std::uint32_t kMaxExtensions = 4096;
        if (ext_count > kMaxExtensions) {
            ext_count = kMaxExtensions;
        }

        std::vector<vk_abi::ExtensionProperties> exts(ext_count);
        const vk_abi::Result ext_list_res = enum_exts(target_dev, nullptr, &ext_count, exts.data());
        if ((ext_list_res != vk_abi::kSuccess && ext_list_res != vk_abi::kIncomplete)
            || ext_count == 0) {
            return flags;
        }
        if (ext_count > exts.size()) {
            ext_count = static_cast<std::uint32_t>(exts.size());
        }
        exts.resize(ext_count);

        for (const vk_abi::ExtensionProperties &ext : exts) {
            if (std::strncmp(ext.extensionName, kExtExternalMemory, vk_abi::kMaxExtensionNameSize) == 0) {
                flags |= kVulkanProbeExtExternalMemory;
            } else if (std::strncmp(ext.extensionName, kExtExternalMemoryFd, vk_abi::kMaxExtensionNameSize) == 0) {
                flags |= kVulkanProbeExtExternalMemoryFd;
            } else if (std::strncmp(ext.extensionName, kExtExternalMemoryDmaBuf, vk_abi::kMaxExtensionNameSize) == 0) {
                flags |= kVulkanProbeExtExternalMemoryDmaBuf;
            } else if (std::strncmp(ext.extensionName, kExtImageDrmFormatModifier, vk_abi::kMaxExtensionNameSize) == 0) {
                flags |= kVulkanProbeExtImageDrmFormatModifier;
            } else if (std::strncmp(ext.extensionName, kExtExternalSemaphoreFd, vk_abi::kMaxExtensionNameSize) == 0) {
                flags |= kVulkanProbeExtExternalSemaphoreFd;
            }
        }
        return flags;
    } catch (...) {
        return 0;
    }
}

void configure_vulkan_graphics_api(bool allow_vulkan) {
    if (!allow_vulkan) {
        return;
    }
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Vulkan);
}

void configure_surface_format(bool prefer_hdr_float, bool prefer_10bit, int color_space_code) {
    if (!prefer_hdr_float && !prefer_10bit && color_space_code == 0) {
        return;
    }
    QSurfaceFormat fmt = QSurfaceFormat::defaultFormat();
    apply_color_format(fmt, prefer_hdr_float, prefer_10bit, color_space_code);
    QSurfaceFormat::setDefaultFormat(fmt);
}

void configure_window_and_show(
    QQmlApplicationEngine &engine,
    bool enable_dmabuf_extensions,
    bool prefer_hdr_float,
    bool prefer_10bit,
    int color_space_code
) {
    const auto roots = engine.rootObjects();
    for (QObject *obj : roots) {
        auto *window = qobject_cast<QQuickWindow *>(obj);
        if (!window) {
            continue;
        }
        if (prefer_hdr_float || prefer_10bit || color_space_code != 0) {
            QSurfaceFormat fmt = window->format();
            apply_color_format(fmt, prefer_hdr_float, prefer_10bit, color_space_code);
            window->setFormat(fmt);
        }
        if (enable_dmabuf_extensions
            && QQuickWindow::graphicsApi() == QSGRendererInterface::Vulkan) {
            QQuickGraphicsConfiguration cfg = window->graphicsConfiguration();
            QByteArrayList exts = cfg.deviceExtensions();
            const QByteArrayList needed = {
                QByteArray(kExtExternalMemory),
                QByteArray(kExtExternalMemoryFd),
                QByteArray(kExtExternalMemoryDmaBuf),
                QByteArray(kExtImageDrmFormatModifier),
                QByteArray(kExtExternalSemaphoreFd),
            };
            for (const QByteArray &ext : needed) {
                if (!exts.contains(ext)) {
                    exts.append(ext);
                }
            }
            cfg.setDeviceExtensions(exts);
            window->setGraphicsConfiguration(cfg);
        }
        window->show();
    }
}

QString clipboard_text_bounded(int max_bytes, bool &exceeded) {
    exceeded = false;
    if (max_bytes <= 0) {
        return QString();
    }
    const qsizetype cap = max_bytes > 65536 ? 65536 : max_bytes;
    QClipboard *cb = QGuiApplication::clipboard();
    if (!cb) {
        return QString();
    }
    const QString text = cb->text(QClipboard::Clipboard);
    if (text.isEmpty()) {
        return QString();
    }
    // Every UTF-16 code unit encodes to at least 1 UTF-8 byte; reject oversized payloads
    // before allocating a UTF-8 copy so massive clipboards cannot stall the UI thread.
    if (text.size() > cap) {
        exceeded = true;
        return QString();
    }
    if (text.toUtf8().size() > cap) {
        exceeded = true;
        return QString();
    }
    return text;
}

QByteArray encode_grab_result_png(const QVariant &grab_or_image) {
    QImage img;
    if (grab_or_image.metaType().id() == QMetaType::QImage) {
        img = grab_or_image.value<QImage>();
    } else if (const QObject *obj = grab_or_image.value<QObject *>()) {
        if (const auto *grab = qobject_cast<const QQuickItemGrabResult *>(obj)) {
            img = grab->image();
        }
    }
    if (img.isNull()) {
        return QByteArray();
    }
    QByteArray png;
    QBuffer buf(&png);
    if (!buf.open(QIODevice::WriteOnly) || !img.save(&buf, "PNG")) {
        return QByteArray();
    }
    return png;
}
