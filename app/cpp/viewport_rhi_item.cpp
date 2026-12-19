#include "viewport_rhi_item.h"
#include "viewport_rhi_logic.h"
#include "omastudio-app/src/viewport_rhi.cxx.h"

#include <QtCore/QFile>
#include <QtCore/QIODevice>
#include <QtCore/QMetaObject>
#include <QtCore/QSize>
#include <QtCore/QString>
#include <QtCore/Qt>
#include <QtGui/QColor>
#include <QtGui/QImage>
#include <QtGui/QVulkanInstance>
#include <QtQuick/QQuickWindow>
#include <rhi/qrhi.h>
#include <rhi/qshader.h>

#include <vulkan/vulkan.h>

#include <unistd.h>

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <memory>
#include <utility>

namespace {

constexpr std::uint64_t kDrmFormatModInvalid = 0x00ffffffffffffffULL;

static_assert(
    static_cast<std::uint32_t>(VK_FORMAT_R16G16B16A16_SFLOAT)
        == omastudio_rhi::kVkFormatR16G16B16A16Sfloat,
    "VK_FORMAT_R16G16B16A16_SFLOAT must match omastudio_rhi::kVkFormatR16G16B16A16Sfloat (97)"
);

QShader load_qsb_shader(const QString &resource_path) {
    QFile f(resource_path);
    if (!f.open(QIODevice::ReadOnly)) {
        return QShader();
    }
    return QShader::fromSerialized(f.readAll());
}

struct VulkanFns {
    PFN_vkGetPhysicalDeviceProperties2 getPhysicalDeviceProperties2 = nullptr;
    PFN_vkGetPhysicalDeviceMemoryProperties getPhysicalDeviceMemoryProperties = nullptr;
    PFN_vkCreateImage createImage = nullptr;
    PFN_vkDestroyImage destroyImage = nullptr;
    PFN_vkGetImageMemoryRequirements getImageMemoryRequirements = nullptr;
    PFN_vkGetImageSubresourceLayout getImageSubresourceLayout = nullptr;
    PFN_vkAllocateMemory allocateMemory = nullptr;
    PFN_vkFreeMemory freeMemory = nullptr;
    PFN_vkBindImageMemory bindImageMemory = nullptr;
    PFN_vkGetMemoryFdPropertiesKHR getMemoryFdPropertiesKHR = nullptr;
    PFN_vkDeviceWaitIdle deviceWaitIdle = nullptr;

    bool resolve(QVulkanInstance *qvInst, VkDevice dev) {
        if (!qvInst || dev == VK_NULL_HANDLE) {
            return false;
        }
        auto getDevProc = reinterpret_cast<PFN_vkGetDeviceProcAddr>(
            qvInst->getInstanceProcAddr("vkGetDeviceProcAddr")
        );
        if (!getDevProc) {
            return false;
        }
        getPhysicalDeviceProperties2 = reinterpret_cast<PFN_vkGetPhysicalDeviceProperties2>(
            qvInst->getInstanceProcAddr("vkGetPhysicalDeviceProperties2")
        );
        getPhysicalDeviceMemoryProperties = reinterpret_cast<PFN_vkGetPhysicalDeviceMemoryProperties>(
            qvInst->getInstanceProcAddr("vkGetPhysicalDeviceMemoryProperties")
        );
        createImage = reinterpret_cast<PFN_vkCreateImage>(getDevProc(dev, "vkCreateImage"));
        destroyImage = reinterpret_cast<PFN_vkDestroyImage>(getDevProc(dev, "vkDestroyImage"));
        getImageMemoryRequirements = reinterpret_cast<PFN_vkGetImageMemoryRequirements>(
            getDevProc(dev, "vkGetImageMemoryRequirements")
        );
        getImageSubresourceLayout = reinterpret_cast<PFN_vkGetImageSubresourceLayout>(
            getDevProc(dev, "vkGetImageSubresourceLayout")
        );
        allocateMemory = reinterpret_cast<PFN_vkAllocateMemory>(getDevProc(dev, "vkAllocateMemory"));
        freeMemory = reinterpret_cast<PFN_vkFreeMemory>(getDevProc(dev, "vkFreeMemory"));
        bindImageMemory = reinterpret_cast<PFN_vkBindImageMemory>(getDevProc(dev, "vkBindImageMemory"));
        getMemoryFdPropertiesKHR = reinterpret_cast<PFN_vkGetMemoryFdPropertiesKHR>(
            getDevProc(dev, "vkGetMemoryFdPropertiesKHR")
        );
        deviceWaitIdle = reinterpret_cast<PFN_vkDeviceWaitIdle>(getDevProc(dev, "vkDeviceWaitIdle"));

        return getPhysicalDeviceProperties2 && getPhysicalDeviceMemoryProperties
            && createImage && destroyImage && getImageMemoryRequirements
            && getImageSubresourceLayout && allocateMemory && freeMemory && bindImageMemory
            && getMemoryFdPropertiesKHR && deviceWaitIdle;
    }
};

struct ImportedVkTexture {
    VkDevice dev = VK_NULL_HANDLE;
    VulkanFns fns {};
    VkImage image = VK_NULL_HANDLE;
    VkDeviceMemory memory = VK_NULL_HANDLE;
    std::unique_ptr<QRhiTexture> rhiTexture;
    std::unique_ptr<QRhiShaderResourceBindings> srb;
    int width = 0;
    int height = 0;
    int colorSpace = 0;

    ImportedVkTexture() = default;
    ImportedVkTexture(const ImportedVkTexture &) = delete;
    ImportedVkTexture &operator=(const ImportedVkTexture &) = delete;
    ImportedVkTexture(ImportedVkTexture &&) = delete;
    ImportedVkTexture &operator=(ImportedVkTexture &&) = delete;

    void destroyWithoutWait() noexcept {
        srb.reset();
        rhiTexture.reset();
        if (dev != VK_NULL_HANDLE) {
            if (image != VK_NULL_HANDLE && fns.destroyImage) {
                fns.destroyImage(dev, image, nullptr);
            }
            if (memory != VK_NULL_HANDLE && fns.freeMemory) {
                fns.freeMemory(dev, memory, nullptr);
            }
        }
        image = VK_NULL_HANDLE;
        memory = VK_NULL_HANDLE;
        width = 0;
        height = 0;
        colorSpace = 0;
    }

    ~ImportedVkTexture() {
        destroyWithoutWait();
    }
};

class OmaRhiViewportRenderer final : public QQuickRhiItemRenderer {
public:
    using Relay = omastudio_rhi::ResultRelay<OmaRhiViewport>;

    explicit OmaRhiViewportRenderer(const std::shared_ptr<Relay> &relay)
        : m_relay(relay) {}

    ~OmaRhiViewportRenderer() override {
        flushAllWithWait();
        m_pipeline.reset();
        m_srb.reset();
        m_sampler.reset();
        m_ubo.reset();
        m_fallbackTex.reset();
    }

    void initialize(QRhiCommandBuffer *cb) override {
        Q_UNUSED(cb);
        QRhi *r = rhi();
        if (!r) {
            return;
        }
        if (m_rhi != r) {
            flushAllWithWait();
            m_pipeline.reset();
            m_srb.reset();
            m_sampler.reset();
            m_ubo.reset();
            m_fallbackTex.reset();
            m_vkReady = false;
            m_vkDev = VK_NULL_HANDLE;
            m_vkPhys = VK_NULL_HANDLE;
            m_vk = {};
            m_rhi = r;
        }

        if (m_rhi->backend() == QRhi::Vulkan && !m_vkReady) {
            const auto *handles = static_cast<const QRhiVulkanNativeHandles *>(m_rhi->nativeHandles());
            QVulkanInstance *qvInst = (handles && handles->inst)
                ? handles->inst
                : m_qvInst;
            if (handles && handles->dev != VK_NULL_HANDLE && handles->physDev != VK_NULL_HANDLE
                && m_vk.resolve(qvInst, handles->dev)) {
                m_vkDev = handles->dev;
                m_vkPhys = handles->physDev;
                VkPhysicalDeviceIDProperties idProps {};
                idProps.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES;
                VkPhysicalDeviceProperties2 props2 {};
                props2.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2;
                props2.pNext = &idProps;
                m_vk.getPhysicalDeviceProperties2(m_vkPhys, &props2);
                std::memcpy(m_deviceUuid, idProps.deviceUUID, sizeof(m_deviceUuid));
                m_vkReady = true;
            }
        }

        if (!m_ubo) {
            m_ubo.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::UniformBuffer, 16));
            if (!m_ubo->create()) {
                m_ubo.reset();
                return;
            }
        }
        if (!m_sampler) {
            m_sampler.reset(m_rhi->newSampler(
                QRhiSampler::Linear,
                QRhiSampler::Linear,
                QRhiSampler::None,
                QRhiSampler::ClampToEdge,
                QRhiSampler::ClampToEdge
            ));
            if (!m_sampler->create()) {
                m_sampler.reset();
                return;
            }
        }
        if (!m_fallbackTex) {
            m_fallbackTex.reset(m_rhi->newTexture(QRhiTexture::RGBA8, QSize(1, 1), 1));
            if (!m_fallbackTex->create()) {
                m_fallbackTex.reset();
                return;
            }
            m_needClearFallback = true;
        }
        if (!m_srb) {
            QRhiTexture *tex = m_imported && m_imported->rhiTexture
                ? m_imported->rhiTexture.get()
                : m_fallbackTex.get();
            m_srb.reset(m_rhi->newShaderResourceBindings());
            m_srb->setBindings({
                QRhiShaderResourceBinding::uniformBuffer(0, QRhiShaderResourceBinding::VertexStage, m_ubo.get()),
                QRhiShaderResourceBinding::sampledTexture(1, QRhiShaderResourceBinding::FragmentStage, tex, m_sampler.get()),
            });
            if (!m_srb->create()) {
                m_srb.reset();
                return;
            }
        }
        if (!m_pipeline) {
            const QShader vsh = load_qsb_shader(QStringLiteral(":/omastudio/shaders/viewport_rhi.vert.qsb"));
            const QShader fsh = load_qsb_shader(QStringLiteral(":/omastudio/shaders/viewport_rhi.frag.qsb"));
            if (!vsh.isValid() || !fsh.isValid()) {
                return;
            }
            m_pipeline.reset(m_rhi->newGraphicsPipeline());
            m_pipeline->setShaderStages({
                { QRhiShaderStage::Vertex, vsh },
                { QRhiShaderStage::Fragment, fsh },
            });
            m_pipeline->setTopology(QRhiGraphicsPipeline::TriangleStrip);
            m_pipeline->setVertexInputLayout(QRhiVertexInputLayout());
            m_pipeline->setShaderResourceBindings(m_srb.get());
            m_pipeline->setRenderPassDescriptor(renderTarget()->renderPassDescriptor());
            if (!m_pipeline->create()) {
                m_pipeline.reset();
            }
        }
    }

    void synchronize(QQuickRhiItem *item) override {
        auto *vp = static_cast<OmaRhiViewport *>(item);
        m_qvInst = (vp && vp->window()) ? vp->window()->vulkanInstance() : nullptr;
        const qint64 req = vp ? vp->requestedGeneration() : 0;
        if (req <= 0) {
            m_clearRequested = true;
            m_resyncGen = 0;
            return;
        }
        m_clearRequested = false;
        if (req != m_lastConsumedGen) {
            m_pendingGen = req;
            m_resyncGen = 0;
        } else if (req != m_reportedToReqGen) {
            m_resyncGen = req;
            m_reportedToReqGen = req;
        }
    }

    void render(QRhiCommandBuffer *cb) override {
        ++m_frameCounter;
        m_retired.collect(m_frameCounter, [](std::unique_ptr<ImportedVkTexture> &tex) {
            if (tex) {
                tex->destroyWithoutWait();
            }
        });

        if (!m_rhi || !m_pipeline || !m_srb || !m_ubo) {
            if (m_pendingGen > 0) {
                const qint64 requestedGen = m_pendingGen;
                qint64 failedGen = requestedGen;
                const PendingDmaBufFrame pending = take_pending_dmabuf_frame();
                if (pending.ok) {
                    if (pending.sync_fd >= 0) {
                        ::close(pending.sync_fd);
                    }
                    if (pending.dmabuf_fd >= 0) {
                        ::close(pending.dmabuf_fd);
                    }
                    failedGen = static_cast<qint64>(pending.generation);
                    m_lastConsumedGen = failedGen;
                    m_lastImportOk = false;
                    m_reportedToReqGen = requestedGen;
                }
                m_pendingGen = 0;
                postImportResult(failedGen, false, 0, 0, 0);
            } else if (m_resyncGen > 0) {
                const qint64 resyncGen = m_resyncGen;
                m_resyncGen = 0;
                postImportResult(resyncGen, false, 0, 0, 0);
            }
            return;
        }

        if (m_clearRequested) {
            m_clearRequested = false;
            m_pendingGen = 0;
            m_lastConsumedGen = 0;
            m_reportedToReqGen = 0;
            m_resyncGen = 0;
            m_lastImportOk = false;
            if (m_imported) {
                auto old = std::move(m_imported);
                m_imported.reset();
                swapBinding(m_fallbackTex.get(), old.get());
                retireTexture(std::move(old));
            }
        }

        if (m_pendingGen > 0 && m_pendingGen != m_lastConsumedGen) {
            const qint64 requestedGen = m_pendingGen;
            const PendingDmaBufFrame pending = take_pending_dmabuf_frame();
            if (pending.ok) {
                const qint64 consumedGen = static_cast<qint64>(pending.generation);
                m_lastConsumedGen = consumedGen;
                m_pendingGen = 0;
                const bool imported_ok = importDmaBuf(pending);
                m_lastImportOk = imported_ok;
                m_reportedToReqGen = requestedGen;
                const int w = imported_ok ? static_cast<int>(pending.width) : 0;
                const int h = imported_ok ? static_cast<int>(pending.height) : 0;
                const int cs = imported_ok ? static_cast<int>(pending.color_space) : 0;
                postImportResult(consumedGen, imported_ok, w, h, cs);
            } else {
                m_lastConsumedGen = requestedGen;
                m_pendingGen = 0;
                m_reportedToReqGen = requestedGen;
                if (!m_lastImportOk || !m_imported) {
                    postImportResult(requestedGen, false, 0, 0, 0);
                }
            }
        } else if (m_resyncGen > 0) {
            const qint64 resyncGen = m_resyncGen;
            m_resyncGen = 0;
            if (m_lastImportOk && m_imported) {
                postImportResult(
                    resyncGen,
                    true,
                    m_imported->width,
                    m_imported->height,
                    m_imported->colorSpace
                );
            } else {
                postImportResult(resyncGen, false, 0, 0, 0);
            }
        }

        QRhiResourceUpdateBatch *updates = m_rhi->nextResourceUpdateBatch();
        if (m_needClearFallback && m_fallbackTex) {
            m_needClearFallback = false;
            QImage clearImg(1, 1, QImage::Format_RGBA8888);
            if (!clearImg.isNull()) {
                clearImg.fill(Qt::transparent);
                updates->uploadTexture(m_fallbackTex.get(), clearImg);
            }
        }

        const QSize outSize = renderTarget()->pixelSize();
        float sx = 1.0f;
        float sy = 1.0f;
        if (m_imported && m_imported->width > 0 && m_imported->height > 0
            && outSize.width() > 0 && outSize.height() > 0) {
            const float imgAspect = static_cast<float>(m_imported->width) / static_cast<float>(m_imported->height);
            const float dstAspect = static_cast<float>(outSize.width()) / static_cast<float>(outSize.height());
            if (dstAspect > imgAspect) {
                sx = imgAspect / dstAspect;
            } else {
                sy = dstAspect / imgAspect;
            }
        }
        const float yFlip = m_rhi->isYUpInNDC() ? 1.0f : 0.0f;
        const float uboData[4] = { sx, sy, yFlip, 0.0f };
        updates->updateDynamicBuffer(m_ubo.get(), 0, sizeof(uboData), uboData);

        cb->beginPass(renderTarget(), QColor(0, 0, 0, 0), { 1.0f, 0 }, updates);
        if (m_imported && m_imported->rhiTexture) {
            cb->setGraphicsPipeline(m_pipeline.get());
            cb->setViewport(QRhiViewport(0, 0, static_cast<float>(outSize.width()), static_cast<float>(outSize.height())));
            cb->setShaderResources(m_srb.get());
            cb->draw(4);
        }
        cb->endPass();
    }

private:
    void swapBinding(QRhiTexture *tex, ImportedVkTexture *retiringTarget) {
        if (!m_rhi || !tex || !m_ubo || !m_sampler) {
            return;
        }
        std::unique_ptr<QRhiShaderResourceBindings> nextSrb(m_rhi->newShaderResourceBindings());
        nextSrb->setBindings({
            QRhiShaderResourceBinding::uniformBuffer(0, QRhiShaderResourceBinding::VertexStage, m_ubo.get()),
            QRhiShaderResourceBinding::sampledTexture(1, QRhiShaderResourceBinding::FragmentStage, tex, m_sampler.get()),
        });
        if (!nextSrb->create()) {
            return;
        }
        if (retiringTarget) {
            retiringTarget->srb = std::move(m_srb);
        }
        m_srb = std::move(nextSrb);
    }

    void postImportResult(qint64 generation, bool ok, int w, int h, int cs) const {
        if (!m_relay) {
            return;
        }
        const auto relay = m_relay;
        relay->postIfAlive([relay, generation, ok, w, h, cs](OmaRhiViewport *vp) {
            QMetaObject::invokeMethod(
                vp,
                [relay, generation, ok, w, h, cs]() {
                    if (OmaRhiViewport *live = relay->peekOnOwnerThread()) {
                        live->reportImportResult(generation, ok, w, h, cs);
                    }
                },
                Qt::QueuedConnection
            );
        });
    }

    void retireTexture(std::unique_ptr<ImportedVkTexture> tex) {
        if (!tex) {
            return;
        }
        m_retired.retire(std::move(tex), m_frameCounter);
        if (m_retired.exceedsCap()) {
            flushRetiredWithWait();
        }
    }

    void flushRetiredWithWait() {
        if (m_retired.empty()) {
            return;
        }
        if (m_vkDev != VK_NULL_HANDLE && m_vk.deviceWaitIdle) {
            m_vk.deviceWaitIdle(m_vkDev);
        }
        m_retired.drainAll([](std::unique_ptr<ImportedVkTexture> &tex) {
            if (tex) {
                tex->destroyWithoutWait();
            }
        });
    }

    void flushAllWithWait() {
        if (!m_imported && m_retired.empty()) {
            return;
        }
        if (m_vkDev != VK_NULL_HANDLE && m_vk.deviceWaitIdle) {
            m_vk.deviceWaitIdle(m_vkDev);
        }
        if (m_imported) {
            m_imported->destroyWithoutWait();
            m_imported.reset();
        }
        m_retired.drainAll([](std::unique_ptr<ImportedVkTexture> &tex) {
            if (tex) {
                tex->destroyWithoutWait();
            }
        });
    }

    bool importDmaBuf(const PendingDmaBufFrame &frame) {
        const int dmabuf_fd = frame.dmabuf_fd;
        const int sync_fd = frame.sync_fd;

        auto close_dmabuf = [dmabuf_fd]() {
            if (dmabuf_fd >= 0) {
                ::close(dmabuf_fd);
            }
        };
        auto close_sync = [sync_fd]() {
            if (sync_fd >= 0) {
                ::close(sync_fd);
            }
        };

        if (!m_vkReady || dmabuf_fd < 0
            || !omastudio_rhi::is_supported_dmabuf_vk_format(frame.vk_format)
            || frame.width == 0 || frame.height == 0
            || frame.width > 16384 || frame.height > 16384
            || frame.device_uuid.size() != 16
            || std::memcmp(m_deviceUuid, frame.device_uuid.data(), 16) != 0) {
            close_sync();
            close_dmabuf();
            return false;
        }

        // Complete explicit synchronization before importing the image without stalling
        // the scene graph for seconds. Always closes sync_fd; fail the import on timeout/error.
        if (!omastudio_rhi::wait_and_close_sync_fd(sync_fd, 16)) {
            close_dmabuf();
            return false;
        }

        VkExternalMemoryImageCreateInfo extInfo {};
        extInfo.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO;
        extInfo.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;

        VkSubresourceLayout planeLayout {};
        planeLayout.offset = frame.offset;
        planeLayout.rowPitch = frame.stride;
        planeLayout.size = 0;

        VkImageDrmFormatModifierExplicitCreateInfoEXT modInfo {};
        modInfo.sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_EXPLICIT_CREATE_INFO_EXT;
        modInfo.drmFormatModifier = frame.drm_modifier;
        modInfo.drmFormatModifierPlaneCount = 1;
        modInfo.pPlaneLayouts = &planeLayout;

        const bool useModifier = (frame.drm_modifier != kDrmFormatModInvalid);
        if (useModifier) {
            extInfo.pNext = &modInfo;
        }

        VkImageCreateInfo imgInfo {};
        imgInfo.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO;
        imgInfo.pNext = &extInfo;
        imgInfo.imageType = VK_IMAGE_TYPE_2D;
        imgInfo.format = VK_FORMAT_R16G16B16A16_SFLOAT;
        imgInfo.extent = { frame.width, frame.height, 1 };
        imgInfo.mipLevels = 1;
        imgInfo.arrayLayers = 1;
        imgInfo.samples = VK_SAMPLE_COUNT_1_BIT;
        imgInfo.tiling = useModifier ? VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT : VK_IMAGE_TILING_LINEAR;
        imgInfo.usage = VK_IMAGE_USAGE_SAMPLED_BIT;
        imgInfo.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
        imgInfo.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;

        VkImage vkImage = VK_NULL_HANDLE;
        if (m_vk.createImage(m_vkDev, &imgInfo, nullptr, &vkImage) != VK_SUCCESS) {
            close_dmabuf();
            return false;
        }

        if (!useModifier) {
            VkImageSubresource sub {};
            sub.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
            sub.mipLevel = 0;
            sub.arrayLayer = 0;
            VkSubresourceLayout layout {};
            m_vk.getImageSubresourceLayout(m_vkDev, vkImage, &sub, &layout);
            if (frame.offset != 0 || layout.rowPitch != frame.stride) {
                m_vk.destroyImage(m_vkDev, vkImage, nullptr);
                close_dmabuf();
                return false;
            }
        }

        VkMemoryRequirements memReqs {};
        m_vk.getImageMemoryRequirements(m_vkDev, vkImage, &memReqs);

        VkMemoryFdPropertiesKHR fdProps {};
        fdProps.sType = VK_STRUCTURE_TYPE_MEMORY_FD_PROPERTIES_KHR;
        if (m_vk.getMemoryFdPropertiesKHR(
                m_vkDev,
                VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
                dmabuf_fd,
                &fdProps
            ) != VK_SUCCESS) {
            m_vk.destroyImage(m_vkDev, vkImage, nullptr);
            close_dmabuf();
            return false;
        }

        const std::uint32_t validTypes = memReqs.memoryTypeBits & fdProps.memoryTypeBits;
        VkPhysicalDeviceMemoryProperties devMemProps {};
        m_vk.getPhysicalDeviceMemoryProperties(m_vkPhys, &devMemProps);
        std::uint32_t chosenType = UINT32_MAX;
        for (std::uint32_t i = 0; i < devMemProps.memoryTypeCount; ++i) {
            if ((validTypes & (1u << i)) != 0) {
                chosenType = i;
                if ((devMemProps.memoryTypes[i].propertyFlags & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT) != 0) {
                    break;
                }
            }
        }
        if (chosenType == UINT32_MAX) {
            m_vk.destroyImage(m_vkDev, vkImage, nullptr);
            close_dmabuf();
            return false;
        }

        VkImportMemoryFdInfoKHR importInfo {};
        importInfo.sType = VK_STRUCTURE_TYPE_IMPORT_MEMORY_FD_INFO_KHR;
        importInfo.handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;
        importInfo.fd = dmabuf_fd;

        VkMemoryDedicatedAllocateInfo dedicatedInfo {};
        dedicatedInfo.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO;
        dedicatedInfo.image = vkImage;
        importInfo.pNext = &dedicatedInfo;

        VkMemoryAllocateInfo allocInfo {};
        allocInfo.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO;
        allocInfo.pNext = &importInfo;
        allocInfo.allocationSize = std::max<VkDeviceSize>(memReqs.size, static_cast<VkDeviceSize>(frame.alloc_size));
        allocInfo.memoryTypeIndex = chosenType;

        VkDeviceMemory vkMem = VK_NULL_HANDLE;
        if (m_vk.allocateMemory(m_vkDev, &allocInfo, nullptr, &vkMem) != VK_SUCCESS) {
            // Vulkan only takes ownership of dmabuf_fd on VK_SUCCESS.
            m_vk.destroyImage(m_vkDev, vkImage, nullptr);
            close_dmabuf();
            return false;
        }
        // dmabuf_fd is now owned by vkMem.

        if (m_vk.bindImageMemory(m_vkDev, vkImage, vkMem, 0) != VK_SUCCESS) {
            m_vk.destroyImage(m_vkDev, vkImage, nullptr);
            m_vk.freeMemory(m_vkDev, vkMem, nullptr);
            return false;
        }

        std::unique_ptr<QRhiTexture> rhiTex(
            m_rhi->newTexture(QRhiTexture::RGBA16F, QSize(static_cast<int>(frame.width), static_cast<int>(frame.height)), 1)
        );
        QRhiTexture::NativeTexture nativeTex {};
        nativeTex.object = static_cast<quint64>(reinterpret_cast<std::uintptr_t>(vkImage));
        // Producer compute pass (`wgpu::StorageTexture`) leaves the image in VK_IMAGE_LAYOUT_GENERAL.
        nativeTex.layout = VK_IMAGE_LAYOUT_GENERAL;
        if (!rhiTex || !rhiTex->createFrom(nativeTex)) {
            rhiTex.reset();
            m_vk.destroyImage(m_vkDev, vkImage, nullptr);
            m_vk.freeMemory(m_vkDev, vkMem, nullptr);
            return false;
        }

        auto next = std::make_unique<ImportedVkTexture>();
        next->dev = m_vkDev;
        next->fns = m_vk;
        next->image = vkImage;
        next->memory = vkMem;
        next->rhiTexture = std::move(rhiTex);
        next->width = static_cast<int>(frame.width);
        next->height = static_cast<int>(frame.height);
        next->colorSpace = static_cast<int>(frame.color_space);

        auto old = std::move(m_imported);
        m_imported = std::move(next);
        swapBinding(m_imported->rhiTexture.get(), old.get());
        if (old) {
            retireTexture(std::move(old));
        }
        return true;
    }

    const std::shared_ptr<Relay> m_relay;
    QVulkanInstance *m_qvInst = nullptr;
    QRhi *m_rhi = nullptr;
    bool m_vkReady = false;
    VkDevice m_vkDev = VK_NULL_HANDLE;
    VkPhysicalDevice m_vkPhys = VK_NULL_HANDLE;
    VulkanFns m_vk {};
    std::uint8_t m_deviceUuid[16] = {};

    std::unique_ptr<QRhiBuffer> m_ubo;
    std::unique_ptr<QRhiSampler> m_sampler;
    std::unique_ptr<QRhiTexture> m_fallbackTex;
    std::unique_ptr<QRhiShaderResourceBindings> m_srb;
    std::unique_ptr<QRhiGraphicsPipeline> m_pipeline;
    std::unique_ptr<ImportedVkTexture> m_imported;
    omastudio_rhi::DeferredRetireQueue<std::unique_ptr<ImportedVkTexture>> m_retired;

    std::uint64_t m_frameCounter = 0;
    bool m_needClearFallback = false;
    bool m_clearRequested = false;
    qint64 m_pendingGen = 0;
    qint64 m_lastConsumedGen = 0;
    qint64 m_reportedToReqGen = 0;
    qint64 m_resyncGen = 0;
    bool m_lastImportOk = false;
};

} // namespace

OmaRhiViewport::OmaRhiViewport(QQuickItem *parent)
    : QQuickRhiItem(parent) {
    setColorBufferFormat(QQuickRhiItem::TextureFormat::RGBA16F);
    setAlphaBlending(true);
}

OmaRhiViewport::~OmaRhiViewport() {
    if (m_relay) {
        m_relay->detach();
        m_relay.reset();
    }
}

void OmaRhiViewport::releaseResources() {
    if (m_relay) {
        m_relay->detach();
        m_relay.reset();
    }
    QQuickRhiItem::releaseResources();
}

QQuickRhiItemRenderer *OmaRhiViewport::createRenderer() {
    if (m_relay) {
        m_relay->detach();
    }
    m_relay = std::make_shared<omastudio_rhi::ResultRelay<OmaRhiViewport>>(this);
    return new OmaRhiViewportRenderer(m_relay);
}

void OmaRhiViewport::setZoomScale(qreal scale) {
    const qreal clamped = scale > 0.1 ? scale : 1.0;
    if (std::abs(m_zoomScale - clamped) < 0.001) {
        return;
    }
    m_zoomScale = clamped;
    emit zoomScaleChanged();
    updateColorBufferSize();
}

void OmaRhiViewport::updateColorBufferSize() {
    if (m_zoomScale > 1.01 && m_frameWidth > 0 && m_frameHeight > 0 && width() > 0 && height() > 0) {
        const int targetW = std::min({ m_frameWidth, 4096, std::max(1, static_cast<int>(width() * m_zoomScale)) });
        const int targetH = std::min({ m_frameHeight, 4096, std::max(1, static_cast<int>(height() * m_zoomScale)) });
        setFixedColorBufferWidth(targetW);
        setFixedColorBufferHeight(targetH);
    } else {
        setFixedColorBufferWidth(0);
        setFixedColorBufferHeight(0);
    }
}

void OmaRhiViewport::presentFrame(qint64 generation, int width, int height, int colorSpace) {
    m_requestedGen = generation;
    if (m_frameWidth != width || m_frameHeight != height || m_colorSpace != colorSpace) {
        m_frameWidth = width;
        m_frameHeight = height;
        m_colorSpace = colorSpace;
        emit frameMetricsChanged();
    }
    updateColorBufferSize();
    update();
}

void OmaRhiViewport::clearFrame() {
    m_requestedGen = 0;
    if (m_dmaBufActive) {
        m_dmaBufActive = false;
        emit dmaBufActiveChanged();
    }
    if (m_frameWidth != 0 || m_frameHeight != 0) {
        m_frameWidth = 0;
        m_frameHeight = 0;
        emit frameMetricsChanged();
    }
    updateColorBufferSize();
    update();
}

void OmaRhiViewport::reportImportResult(
    qint64 generation,
    bool ok,
    int width,
    int height,
    int colorSpace
) {
    if (!omastudio_rhi::should_accept_import_result(
            static_cast<std::int64_t>(m_requestedGen),
            static_cast<std::int64_t>(generation))) {
        return;
    }
    if (ok) {
        if (m_frameWidth != width || m_frameHeight != height || m_colorSpace != colorSpace) {
            m_frameWidth = width;
            m_frameHeight = height;
            m_colorSpace = colorSpace;
            emit frameMetricsChanged();
        }
        updateColorBufferSize();
        if (!m_dmaBufActive) {
            m_dmaBufActive = true;
            emit dmaBufActiveChanged();
        }
    } else {
        if (m_dmaBufActive) {
            m_dmaBufActive = false;
            emit dmaBufActiveChanged();
        }
        emit dmaBufFailed();
    }
}
