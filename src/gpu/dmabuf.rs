//! Zero-copy Vulkan DMA-BUF + explicit `SYNC_FD` export for `QQuickRhiItem` (`WP-15`).
//!
//! Creates double-buffered `Rgba16Float` (`VK_FORMAT_R16G16B16A16_SFLOAT`) Vulkan images
//! backed by dedicated `VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT` memory, wraps them
//! into `wgpu::Texture` via `wgpu::Device::create_texture_from_hal`, and exports binary
//! `VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT` semaphores signaled via
//! `wgpu::hal::vulkan::Queue::add_signal_semaphore`.

use std::mem::ManuallyDrop;
use std::os::fd::{FromRawFd, OwnedFd};

use ash::vk;

use crate::preview_shm::{
    ColorSpaceTag, DRM_FORMAT_ABGR16161616F, DRM_FORMAT_MOD_INVALID, DmaBufFrameDesc,
    VK_FORMAT_R16G16B16A16_SFLOAT,
};

use super::Gpu;

/// Vulkan capabilities probed once during `gpu::init()` to gate zero-copy DMA-BUF export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmaBufCaps {
    pub device_uuid: [u8; 16],
    pub external_memory_dma_buf: bool,
    pub image_drm_format_modifier: bool,
    pub external_semaphore_fd: bool,
}

impl DmaBufCaps {
    pub fn is_supported(self) -> bool {
        self.external_memory_dma_buf
            && self.image_drm_format_modifier
            && self.external_semaphore_fd
    }
}

/// Queries the physical device's 16-byte Vulkan `deviceUUID` (for matching producer/consumer GPUs).
pub(super) fn query_device_uuid(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> [u8; 16] {
    let mut id_props = vk::PhysicalDeviceIDProperties::default();
    let mut props2 = vk::PhysicalDeviceProperties2::default().push_next(&mut id_props);
    // SAFETY: `instance` and `physical_device` are valid Vulkan handles; `props2` and `id_props`
    // live for the duration of `get_physical_device_properties2`.
    unsafe {
        instance.get_physical_device_properties2(physical_device, &mut props2);
    }
    id_props.device_uuid
}

/// Exported GPU preview frame ready for `SCM_RIGHTS` delivery to `omastudio-app`.
pub struct ExportedDmaBufFrame {
    pub desc: DmaBufFrameDesc,
    pub dmabuf_fd: OwnedFd,
    pub sync_fd: Option<OwnedFd>,
    pub histogram: crate::pipeline::histogram::HistogramData,
}

const PACK_RGBA16F_WGSL: &str = r#"
struct BlitParams {
    w: u32,
    h: u32,
    proof_size: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<uniform> bp: BlitParams;
@group(0) @binding(1) var<storage, read> rgb: array<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var proof_lut: texture_3d<f32>;
@group(0) @binding(4) var proof_sampler: sampler;

@compute @workgroup_size(16, 16)
fn pack_rgba16f(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= bp.w || id.y >= bp.h {
        return;
    }
    let idx = (id.y * bp.w + id.x) * 3u;
    var c = vec3<f32>(max(rgb[idx], 0.0), max(rgb[idx + 1u], 0.0), max(rgb[idx + 2u], 0.0));
    if bp.proof_size > 1u {
        let n = f32(bp.proof_size);
        let uvw = (clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * (n - 1.0) + vec3<f32>(0.5)) / n;
        let s = textureSampleLevel(proof_lut, proof_sampler, uvw, 0.0);
        c = select(s.rgb, vec3<f32>(1.0, 0.0, 0.7529412), s.a < 0.5);
    }
    textureStore(out_tex, vec2<i32>(i32(id.x), i32(id.y)), vec4<f32>(c, 1.0));
}
"#;

/// One exportable `Rgba16Float` Vulkan image + dedicated DMA-BUF memory + `SYNC_FD` semaphore.
struct ExportableSlot {
    /// Wrapped `wgpu::Texture` (`TextureMemory::External` + `Some(drop_callback)`:
    /// wgpu skips both `vkDestroyImage` and `vkFreeMemory`).
    texture: ManuallyDrop<wgpu::Texture>,
    view: ManuallyDrop<wgpu::TextureView>,
    /// Strong handle keeping `wgpu_core::Device` / `VkDevice` alive until AFTER raw
    /// Vulkan handles (`raw_semaphore`, `raw_image`, `raw_memory`) are destroyed (`K-01`).
    wgpu_device: ManuallyDrop<wgpu::Device>,
    raw_device: ash::Device,
    raw_image: vk::Image,
    raw_memory: vk::DeviceMemory,
    raw_semaphore: vk::Semaphore,
    width: u32,
    height: u32,
    stride: u32,
    offset: u32,
    drm_modifier: u64,
    alloc_size: u64,
}

impl Drop for ExportableSlot {
    fn drop(&mut self) {
        // SAFETY:
        // (i) Wait for all Vulkan device work to finish BEFORE destroying any view/image/semaphore.
        // (ii-iii) Drop wgpu TextureView and Texture wrappers (`drop_callback` is `Some` and
        //          `TextureMemory::External` is set, so wgpu-hal skips `vkDestroyImage`/`vkFreeMemory`).
        // (iv) Poll `wgpu_device` to drain wgpu-core's `life_tracker` and `deferred_destroy`
        //      so `vkDestroyImageView` and `destroy_texture` run BEFORE `vkDestroyImage`.
        // (v-vii) Destroy raw Vulkan semaphore, image, and memory while `wgpu_device` keeps
        //         `VkDevice` alive.
        // (viii) Finally drop `wgpu_device`.
        unsafe {
            let _ = self.raw_device.device_wait_idle();
            ManuallyDrop::drop(&mut self.view);
            ManuallyDrop::drop(&mut self.texture);
            let _ = self.wgpu_device.poll(wgpu::PollType::Poll);
            self.raw_device.destroy_semaphore(self.raw_semaphore, None);
            self.raw_device.destroy_image(self.raw_image, None);
            self.raw_device.free_memory(self.raw_memory, None);
            ManuallyDrop::drop(&mut self.wgpu_device);
        }
    }
}

enum SlotCreateError {
    Permanent(String),
    Transient(String),
}

struct RawSlotGuard<'a> {
    device: &'a ash::Device,
    image: vk::Image,
    memory: Option<vk::DeviceMemory>,
    semaphore: Option<vk::Semaphore>,
    armed: bool,
}

impl RawSlotGuard<'_> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for RawSlotGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // SAFETY: Handles were created on `self.device` and have not been transferred to
        // `ExportableSlot` or submitted to a queue; destroy semaphore -> image -> memory.
        unsafe {
            if let Some(sem) = self.semaphore.take() {
                self.device.destroy_semaphore(sem, None);
            }
            self.device.destroy_image(self.image, None);
            if let Some(mem) = self.memory.take() {
                self.device.free_memory(mem, None);
            }
        }
    }
}

impl ExportableSlot {
    fn create(gpu: &Gpu, width: u32, height: u32) -> Result<Self, SlotCreateError> {
        // SAFETY: `gpu.device` is a live Vulkan device; `as_hal` yields the active Vulkan HAL device guard.
        let hal_dev = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| SlotCreateError::Permanent("GPU backend is not Vulkan".to_string()))?;
        Self::create_with_hal(gpu, &hal_dev, width, height)
    }

    fn create_with_hal(
        gpu: &Gpu,
        hal_dev: &wgpu::hal::vulkan::Device,
        width: u32,
        height: u32,
    ) -> Result<Self, SlotCreateError> {
        let raw_device = hal_dev.raw_device().clone();
        let instance = hal_dev.shared_instance().raw_instance();
        let phys = hal_dev.raw_physical_device();

        let format = vk::Format::R16G16B16A16_SFLOAT;
        let needed_features =
            vk::FormatFeatureFlags::STORAGE_IMAGE | vk::FormatFeatureFlags::SAMPLED_IMAGE;
        let modifiers = query_usable_drm_modifiers(instance, phys, format, needed_features);
        if modifiers.is_empty() {
            return Err(SlotCreateError::Permanent(
                "no DRM format modifiers support Rgba16Float storage+sampled".to_string(),
            ));
        }

        let mut ext_image_info = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut mod_list_info = vk::ImageDrmFormatModifierListCreateInfoEXT::default()
            .drm_format_modifiers(&modifiers);

        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width, height, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut ext_image_info)
            .push_next(&mut mod_list_info);

        // SAFETY: `image_info` and its chained pNext structs are valid for the duration of `create_image`.
        let raw_image = unsafe { raw_device.create_image(&image_info, None) }.map_err(|e| {
            let msg = format!("vkCreateImage (DMA-BUF): {e:?}");
            if matches!(
                e,
                vk::Result::ERROR_FORMAT_NOT_SUPPORTED | vk::Result::ERROR_FEATURE_NOT_PRESENT
            ) {
                SlotCreateError::Permanent(msg)
            } else {
                SlotCreateError::Transient(msg)
            }
        })?;
        let mut guard = RawSlotGuard {
            device: &raw_device,
            image: raw_image,
            memory: None,
            semaphore: None,
            armed: true,
        };

        // SAFETY: `raw_image` was just created on `raw_device`; `instance` and `phys` are valid.
        let mem_reqs = unsafe { raw_device.get_image_memory_requirements(raw_image) };
        let mem_props = unsafe { instance.get_physical_device_memory_properties(phys) };
        let Some(memory_type_index) = select_dmabuf_memory_type(
            &mem_props,
            mem_reqs.memory_type_bits,
            gpu.is_unified_memory(),
        ) else {
            return Err(SlotCreateError::Permanent(
                "no compatible Vulkan memory type for DMA-BUF image".to_string(),
            ));
        };

        let mut export_alloc = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(raw_image);
        let alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(mem_reqs.size)
            .memory_type_index(memory_type_index)
            .push_next(&mut export_alloc)
            .push_next(&mut dedicated);

        // SAFETY: `alloc_info` and its pNext chain are valid; `guard` frees `raw_image` on error.
        let raw_memory = unsafe { raw_device.allocate_memory(&alloc_info, None) }
            .map_err(|e| SlotCreateError::Transient(format!("vkAllocateMemory (DMA-BUF): {e:?}")))?;
        guard.memory = Some(raw_memory);

        // SAFETY: `raw_image` and `raw_memory` match `mem_reqs` with offset 0; `guard` cleans up on error.
        unsafe { raw_device.bind_image_memory(raw_image, raw_memory, 0) }
            .map_err(|e| SlotCreateError::Transient(format!("vkBindImageMemory (DMA-BUF): {e:?}")))?;

        // Query chosen DRM format modifier and plane-0 layout; fail cleanly rather than falling
        // back to `DRM_FORMAT_MOD_INVALID` (which consumers treat as LINEAR and corrupt tiled images).
        let drm_mod_fn = ash::ext::image_drm_format_modifier::Device::new(instance, &raw_device);
        let mut mod_props = vk::ImageDrmFormatModifierPropertiesEXT::default();
        // SAFETY: `raw_image` was created with `DRM_FORMAT_MODIFIER_EXT` and bound to memory.
        unsafe {
            drm_mod_fn.get_image_drm_format_modifier_properties(raw_image, &mut mod_props)
        }
        .map_err(|e| {
            SlotCreateError::Permanent(format!("vkGetImageDrmFormatModifierPropertiesEXT: {e:?}"))
        })?;
        let drm_modifier = mod_props.drm_format_modifier;
        if drm_modifier == DRM_FORMAT_MOD_INVALID {
            return Err(SlotCreateError::Permanent(
                "vkGetImageDrmFormatModifierPropertiesEXT returned DRM_FORMAT_MOD_INVALID".to_string(),
            ));
        }

        let subresource = vk::ImageSubresource {
            aspect_mask: vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
            mip_level: 0,
            array_layer: 0,
        };
        // SAFETY: `raw_image` is bound and uses `DRM_FORMAT_MODIFIER_EXT` (plane 0 is valid).
        let layout = unsafe { raw_device.get_image_subresource_layout(raw_image, subresource) };
        let stride = u32::try_from(layout.row_pitch).unwrap_or(width.saturating_mul(8));
        let offset = u32::try_from(layout.offset).unwrap_or(0);

        // Probe that the driver actually supports exporting a DMA-BUF FD from this memory now
        // (avoids allocating a broken pool on software or unified-memory ICDs without export).
        let ext_mem_fd = ash::khr::external_memory_fd::Device::new(instance, &raw_device);
        let fd_info = vk::MemoryGetFdInfoKHR::default()
            .memory(raw_memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        // SAFETY: `raw_memory` was allocated with `DMA_BUF_EXT`; immediately close the probe FD.
        match unsafe { ext_mem_fd.get_memory_fd(&fd_info) } {
            Ok(probe_fd) if probe_fd >= 0 => {
                // SAFETY: `probe_fd` is a fresh FD returned by `vkGetMemoryFdKHR`.
                drop(unsafe { OwnedFd::from_raw_fd(probe_fd) });
            }
            Ok(neg_fd) => {
                return Err(SlotCreateError::Permanent(format!(
                    "vkGetMemoryFdKHR (DMA_BUF_EXT) unsupported on this adapter (fd {neg_fd})"
                )));
            }
            Err(e) => {
                return Err(SlotCreateError::Permanent(format!(
                    "vkGetMemoryFdKHR (DMA_BUF_EXT) unsupported on this adapter: {e:?}"
                )));
            }
        }

        // Create exportable binary semaphore with `VkExportSemaphoreCreateInfo` chained onto
        // `VkSemaphoreCreateInfo::pNext` (never onto `VkSubmitInfo::pNext`).
        let mut export_sem_info = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        let sem_info = vk::SemaphoreCreateInfo::default().push_next(&mut export_sem_info);
        // SAFETY: `sem_info` and `export_sem_info` are valid for `create_semaphore`.
        let raw_semaphore = unsafe { raw_device.create_semaphore(&sem_info, None) }.map_err(|e| {
            let msg = format!("vkCreateSemaphore (SYNC_FD): {e:?}");
            if matches!(
                e,
                vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY
            ) {
                SlotCreateError::Transient(msg)
            } else {
                SlotCreateError::Permanent(msg)
            }
        })?;
        guard.semaphore = Some(raw_semaphore);

        let slot = Self::wrap_raw_handles(
            gpu,
            hal_dev,
            raw_device.clone(),
            raw_image,
            raw_memory,
            raw_semaphore,
            width,
            height,
            stride,
            offset,
            drm_modifier,
            mem_reqs.size,
            Box::new(|| {}),
        )?;
        guard.disarm();
        Ok(slot)
    }

    #[allow(clippy::too_many_arguments)]
    fn wrap_raw_handles(
        gpu: &Gpu,
        hal_dev: &wgpu::hal::vulkan::Device,
        raw_device: ash::Device,
        raw_image: vk::Image,
        raw_memory: vk::DeviceMemory,
        raw_semaphore: vk::Semaphore,
        width: u32,
        height: u32,
        stride: u32,
        offset: u32,
        drm_modifier: u64,
        alloc_size: u64,
        drop_callback: wgpu::hal::DropCallback,
    ) -> Result<Self, SlotCreateError> {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("omastudio dmabuf preview"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::wgt::TextureUses::STORAGE_READ_WRITE
                | wgpu::wgt::TextureUses::RESOURCE
                | wgpu::wgt::TextureUses::COPY_SRC
                | wgpu::wgt::TextureUses::COPY_DST,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            texture_binding_view_dimension: None,
            view_formats: Vec::new(),
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some("omastudio dmabuf preview"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };

        let val_scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_scope = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        // SAFETY: `raw_image` matches `hal_desc`. Passing `Some(drop_callback)` makes
        // wgpu-hal's `destroy_texture` skip `vkDestroyImage` (`drop_guard.is_some()`),
        // and `TextureMemory::External` skips `vkFreeMemory`, leaving raw handle destruction
        // exclusively to `ExportableSlot::drop` (or `RawSlotGuard::drop` on error) (`K-01`).
        let hal_tex = unsafe {
            hal_dev.texture_from_raw(
                raw_image,
                &hal_desc,
                Some(drop_callback),
                wgpu::hal::vulkan::TextureMemory::External,
            )
        };
        // SAFETY: `hal_tex` was created on this exact Vulkan device and starts in UNINITIALIZED
        // layout; `wgpu-core`'s `create_texture_from_hal` uses `TextureClearMode::None` (so passing
        // `cleared: false` rejects storage-texture submission with `NoValidTextureClearMode`), and
        // `pack_rgba16f` is write-only and overwrites every pixel before DMA-BUF export.
        let texture = unsafe {
            gpu.device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_tex,
                &wgpu_desc,
                wgpu::wgt::TextureUses::UNINITIALIZED,
                true,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        if let Err(e) = super::drain_scopes(oom_scope, val_scope) {
            drop(view);
            drop(texture);
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            return Err(SlotCreateError::Transient(format!("wgpu wrap DMA-BUF slot: {e}")));
        }

        Ok(Self {
            texture: ManuallyDrop::new(texture),
            view: ManuallyDrop::new(view),
            wgpu_device: ManuallyDrop::new(gpu.device.clone()),
            raw_device,
            raw_image,
            raw_memory,
            raw_semaphore,
            width,
            height,
            stride,
            offset,
            drm_modifier,
            alloc_size,
        })
    }

    fn export_dmabuf_fd(&self, instance: &ash::Instance) -> Result<OwnedFd, String> {
        let ext_mem_fd = ash::khr::external_memory_fd::Device::new(instance, &self.raw_device);
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(self.raw_memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        // SAFETY: `self.raw_memory` was allocated with `DMA_BUF_EXT` and remains valid for `self`.
        let fd = unsafe { ext_mem_fd.get_memory_fd(&info) }
            .map_err(|e| format!("vkGetMemoryFdKHR: {e:?}"))?;
        if fd < 0 {
            return Err("vkGetMemoryFdKHR returned negative fd".to_string());
        }
        // SAFETY: `fd >= 0` is a newly duplicated DMA-BUF descriptor owned by the caller.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn export_sync_fd(&self, instance: &ash::Instance) -> Result<Option<OwnedFd>, String> {
        let ext_sem_fd = ash::khr::external_semaphore_fd::Device::new(instance, &self.raw_device);
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.raw_semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        // SAFETY: `self.raw_semaphore` was created with `SYNC_FD` export enabled and just signaled.
        match classify_sync_fd_result(unsafe { ext_sem_fd.get_semaphore_fd(&info) })? {
            // SAFETY: `fd >= 0` is a newly exported Linux sync_file descriptor owned by the caller.
            SyncFdRaw::Fd(fd) => Ok(Some(unsafe { OwnedFd::from_raw_fd(fd) })),
            SyncFdRaw::AlreadySignaled => Ok(None),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncFdRaw {
    Fd(i32),
    AlreadySignaled,
}

/// Classifies raw `vkGetSemaphoreFdKHR(SYNC_FD)` outcomes per `VK_KHR_external_semaphore_fd`:
/// - `Ok(fd >= 0)`: valid `sync_file` descriptor (binary semaphore reset to unsignaled).
/// - `Ok(-1)`: already signaled (binary semaphore reset to unsignaled; no sync_fd wait needed).
/// - `Ok(neg < -1)` or `Err(e)`: fatal export error (binary semaphore state cannot be assumed reset).
fn classify_sync_fd_result(res: ash::prelude::VkResult<i32>) -> Result<SyncFdRaw, String> {
    match res {
        Ok(fd) if fd >= 0 => Ok(SyncFdRaw::Fd(fd)),
        Ok(-1) => Ok(SyncFdRaw::AlreadySignaled),
        Ok(neg) => Err(format!("vkGetSemaphoreFdKHR returned unexpected fd {neg}")),
        Err(e) => Err(format!("vkGetSemaphoreFdKHR: {e:?}")),
    }
}

fn query_usable_drm_modifiers(
    instance: &ash::Instance,
    phys: vk::PhysicalDevice,
    format: vk::Format,
    needed_features: vk::FormatFeatureFlags,
) -> Vec<u64> {
    let mut mod_list = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut fmt_props = vk::FormatProperties2::default().push_next(&mut mod_list);
    // SAFETY: first query counts available DRM format modifiers for `(phys, format)`.
    unsafe {
        instance.get_physical_device_format_properties2(phys, format, &mut fmt_props);
    }
    let count = mod_list.drm_format_modifier_count as usize;
    if count == 0 {
        return Vec::new();
    }
    let mut props = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut mod_list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut props);
    let mut fmt_props = vk::FormatProperties2::default().push_next(&mut mod_list);
    // SAFETY: second query fills `props` with exact modifier properties.
    unsafe {
        instance.get_physical_device_format_properties2(phys, format, &mut fmt_props);
    }

    select_usable_drm_modifiers(&props, needed_features)
}

/// Filters single-plane DRM modifiers that support `needed_features`, strips
/// `DRM_FORMAT_MOD_INVALID` and duplicates, and rotates `LINEAR (0)` to index 0
/// while preserving the driver's relative order for tiled modifiers.
fn select_usable_drm_modifiers(
    props: &[vk::DrmFormatModifierPropertiesEXT],
    needed_features: vk::FormatFeatureFlags,
) -> Vec<u64> {
    let mut usable = Vec::new();
    for p in props {
        let m = p.drm_format_modifier;
        if p.drm_format_modifier_plane_count == 1
            && m != DRM_FORMAT_MOD_INVALID
            && p.drm_format_modifier_tiling_features.contains(needed_features)
            && !usable.contains(&m)
        {
            usable.push(m);
        }
    }
    if let Some(pos) = usable.iter().position(|&m| m == 0) {
        usable[..=pos].rotate_right(1);
    }
    usable
}

fn find_memory_type_in(
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    required: vk::MemoryPropertyFlags,
) -> Option<u32> {
    let count = (mem_props.memory_type_count as usize).min(mem_props.memory_types.len());
    for (idx, mem_type) in mem_props.memory_types.iter().enumerate().take(count) {
        let supported = (type_bits & (1u32 << idx)) != 0;
        if supported && mem_type.property_flags.contains(required) {
            return Some(idx as u32);
        }
    }
    None
}

/// Selects a Vulkan memory type for an exportable DMA-BUF image.
/// On unified-memory platforms (Turnip, Honeykrisp, NVIDIA N1X/GB10, x86/ARM APUs),
/// prefers `DEVICE_LOCAL | HOST_VISIBLE` first to match shared system-RAM heaps.
fn select_dmabuf_memory_type(
    mem_props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    unified_memory: bool,
) -> Option<u32> {
    let tiers: &[vk::MemoryPropertyFlags] = if unified_memory {
        &[
            vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::empty(),
        ]
    } else {
        &[
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::empty(),
        ]
    };
    tiers
        .iter()
        .find_map(|&required| find_memory_type_in(mem_props, type_bits, required))
}

/// RAII guard for a Vulkan binary signal semaphore staged on `wgpu::hal::vulkan::Queue`.
/// Prevents dangling `VkSemaphore` handles in `hal_queue.signal_semaphores` when
/// `wgpu::Queue::submit` fails pre-HAL (validation/OOM) or unwinds before Vulkan submit (`Y-02`).
struct PendingSignalGuard<'a> {
    queue: &'a wgpu::Queue,
    semaphore: vk::Semaphore,
    armed: bool,
}

impl<'a> PendingSignalGuard<'a> {
    fn register(queue: &'a wgpu::Queue, semaphore: vk::Semaphore) -> Result<Self, String> {
        // SAFETY: `semaphore` is a live binary VkSemaphore created on `queue`'s Vulkan device.
        let hal_queue = unsafe { queue.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| "Vulkan HAL queue unavailable for SYNC_FD export".to_string())?;
        hal_queue.add_signal_semaphore(semaphore, None);
        Ok(Self {
            queue,
            semaphore,
            armed: true,
        })
    }

    /// Disarms the guard and removes `self.semaphore` if still pending in `hal_queue`.
    /// Returns `Ok(true)` if `queue.submit` rejected pre-HAL (semaphore was removed, NOT signaled),
    /// or `Ok(false)` if HAL submit already consumed it.
    fn take_still_queued(mut self) -> Result<bool, String> {
        self.armed = false;
        // SAFETY: `self.queue` is live on Vulkan; `remove_signal_semaphore` is internally
        // synchronized and returns `false` if HAL submit already drained it.
        let hal_queue = unsafe { self.queue.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| "Vulkan HAL queue unavailable after submit".to_string())?;
        Ok(hal_queue.remove_signal_semaphore(self.semaphore))
    }
}

impl Drop for PendingSignalGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        // SAFETY: Best-effort cleanup on early return/unwind so `self.semaphore` cannot dangle.
        if let Some(hal_queue) = unsafe { self.queue.as_hal::<wgpu::hal::api::Vulkan>() } {
            let _ = hal_queue.remove_signal_semaphore(self.semaphore);
        }
    }
}

/// Double-buffered `Rgba16Float` DMA-BUF swap pool + `pack_rgba16f` compute pipeline
/// with cached 33³ GPU soft-proof 3D LUT texture (`WP-16`).
pub(super) struct DmaBufPool {
    // SAFETY (Drop order): `slots` MUST be declared first so `ExportableSlot::drop`
    // (which waits for device idle and frees raw Vulkan handles) runs before pool pipelines/buffers.
    slots: Option<[ExportableSlot; 2]>,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    proof_sampler: wgpu::Sampler,
    dummy_proof_view: wgpu::TextureView,
    proof_tex: Option<super::CachedProofLut>,
    permanent_error: Option<String>,
    next_slot: usize,
    generation: u64,
}

impl DmaBufPool {
    pub(super) fn new(gpu: &Gpu) -> Result<Self, String> {
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dmabuf pack_rgba16f"),
            source: wgpu::ShaderSource::Wgsl(PACK_RGBA16F_WGSL.into()),
        });
        let layout = gpu.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dmabuf pack_rgba16f"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dmabuf pack_rgba16f"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("pack_rgba16f"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("pack_rgba16f"),
            compilation_options: Default::default(),
            cache: gpu.pipeline_cache.as_ref(),
        });
        let params = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmabuf pack_rgba16f params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let proof_sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dmabuf proof 3d sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let dummy_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmabuf proof dummy 3d"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let dummy_proof_view = dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());
        if let Some(err) = pollster::block_on(scope.pop()) {
            return Err(format!("dmabuf pack_rgba16f shader: {err}"));
        }
        Ok(Self {
            slots: None,
            pipeline,
            layout,
            params,
            proof_sampler,
            dummy_proof_view,
            proof_tex: None,
            permanent_error: None,
            next_slot: 0,
            generation: 0,
        })
    }

    /// Drops the cached 3D soft-proof LUT texture so error recovery never leaves
    /// an error-state `TextureView` cached (`O-15`).
    pub(super) fn clear_proof_lut(&mut self) {
        self.proof_tex = None;
    }

    /// Drops cached exportable slots (destroying their `VkSemaphore`, `VkImage`, `VkDeviceMemory`
    /// after `device_wait_idle`), while preserving `permanent_error` (`Y-02`).
    pub(super) fn clear_slots(&mut self) {
        self.slots = None;
        self.next_slot = 0;
    }

    #[cfg(test)]
    pub(super) fn has_proof_lut(&self) -> bool {
        self.proof_tex.is_some()
    }

    #[cfg(test)]
    pub(super) fn has_slots(&self) -> bool {
        self.slots.is_some()
    }

    pub(super) fn ensure_proof_lut(&mut self, gpu: &Gpu, lut: &crate::icc::SoftProofLut) -> Result<(), String> {
        let bytes_per_row = match super::validate_proof_lut(gpu, lut) {
            Ok(bpr) => bpr,
            Err(e) => {
                self.proof_tex = None;
                return Err(e);
            }
        };
        if self
            .proof_tex
            .as_ref()
            .is_some_and(|c| c.key == lut.key && c.size == lut.size)
        {
            return Ok(());
        }
        self.proof_tex = None;
        let uploaded = super::upload_proof_lut_unchecked(
            gpu,
            "dmabuf proof 33^3 3d",
            lut.key,
            lut.size,
            bytes_per_row,
            &lut.rgba_f16,
        )?;
        self.proof_tex = Some(uploaded);
        Ok(())
    }

    fn ensure_slots(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<usize, String> {
        if let Some(reason) = &self.permanent_error {
            return Err(reason.clone());
        }
        let reuse = self
            .slots
            .as_ref()
            .is_some_and(|[a, _]| a.width == width && a.height == height);
        if !reuse {
            self.slots = None;
            let create_one = |pool: &mut Self| -> Result<ExportableSlot, String> {
                match ExportableSlot::create(gpu, width, height) {
                    Ok(slot) => Ok(slot),
                    Err(SlotCreateError::Permanent(reason)) => {
                        pool.permanent_error = Some(reason.clone());
                        Err(reason)
                    }
                    Err(SlotCreateError::Transient(reason)) => Err(reason),
                }
            };
            let s0 = create_one(self)?;
            let s1 = create_one(self)?;
            self.slots = Some([s0, s1]);
            self.next_slot = 0;
        }
        let idx = self.next_slot % 2;
        self.next_slot = (idx + 1) % 2;
        Ok(idx)
    }

    fn export_slot_fds(
        gpu: &Gpu,
        slot: &ExportableSlot,
    ) -> Result<(OwnedFd, Option<OwnedFd>), String> {
        // SAFETY: `gpu.device` is live and `slot` belongs to it; export `sync_fd` FIRST
        // (resetting the binary semaphore even on `Ok(-1)`), then export `dmabuf_fd` (`Y-02`).
        let hal_dev = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| "Vulkan HAL device unavailable".to_string())?;
        let inst = hal_dev.shared_instance().raw_instance();
        let sync_fd = slot.export_sync_fd(inst)?;
        let dmabuf_fd = slot.export_dmabuf_fd(inst)?;
        Ok((dmabuf_fd, sync_fd))
    }

    fn submit_and_export_with<F>(
        &mut self,
        gpu: &Gpu,
        slot_idx: usize,
        cmd_buf: wgpu::CommandBuffer,
        export_fn: F,
    ) -> Result<(wgpu::SubmissionIndex, OwnedFd, Option<OwnedFd>), String>
    where
        F: FnOnce(&Gpu, &ExportableSlot) -> Result<(OwnedFd, Option<OwnedFd>), String>,
    {
        let raw_semaphore = self
            .slots
            .as_ref()
            .ok_or_else(|| "DMA-BUF slots uninitialized".to_string())?[slot_idx]
            .raw_semaphore;
        let sem_guard = PendingSignalGuard::register(&gpu.queue, raw_semaphore)?;
        let submission_index = gpu.queue.submit([cmd_buf]);
        let still_queued = match sem_guard.take_still_queued() {
            Ok(still) => still,
            Err(e) => {
                if submission_index.is_some() {
                    let _ = gpu.wait_submission(submission_index, gpu.poll_timeout(true));
                }
                self.clear_slots();
                return Err(e);
            }
        };
        if still_queued {
            // Pre-HAL rejection: `remove_signal_semaphore` cleanly removed `raw_semaphore`,
            // so it was NOT signaled. Do NOT call `wait_submission` and clear `self.slots`
            // so no potentially poisoned slot remains cached (`Y-02`).
            self.clear_slots();
            return Err("DMA-BUF submission rejected before Vulkan submit".to_string());
        }
        let Some(submission_index) = submission_index else {
            let _ = gpu.wait_submission(None, gpu.poll_timeout(true));
            self.clear_slots();
            return Err("DMA-BUF submission failed without submission index".to_string());
        };

        let export_res = {
            let slot = self
                .slots
                .as_ref()
                .and_then(|s| s.get(slot_idx))
                .ok_or_else(|| "DMA-BUF slot unavailable".to_string())?;
            export_fn(gpu, slot)
        };
        match export_res {
            Ok((dmabuf_fd, sync_fd)) => Ok((submission_index, dmabuf_fd, sync_fd)),
            Err(e) => {
                // HAL submit consumed `raw_semaphore`; wait for submitted GPU work and drop
                // `self.slots` so a signaled/failed binary semaphore is never reused (`Y-02`).
                let _ = gpu.wait_submission(Some(submission_index), gpu.poll_timeout(true));
                self.clear_slots();
                Err(e)
            }
        }
    }

    /// Encodes `pack_rgba16f` from unquantized float `rgb` (applying an optional 33³ GPU
    /// soft-proof 3D LUT) into the next double-buffered exportable `VkImage`, attaches its
    /// `SYNC_FD` export semaphore to `gpu.queue`, submits `enc`, and exports
    /// `(DmaBufFrameDesc, dmabuf_fd, sync_fd)` alongside the submission index.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_submit_and_export(
        &mut self,
        gpu: &Gpu,
        mut enc: wgpu::CommandEncoder,
        rgb: &wgpu::Buffer,
        width: u32,
        height: u32,
        color_space: ColorSpaceTag,
        proof_lut: Option<&crate::icc::SoftProofLut>,
    ) -> Result<(wgpu::SubmissionIndex, DmaBufFrameDesc, OwnedFd, Option<OwnedFd>), String> {
        let caps = gpu
            .dmabuf_caps
            .filter(|c| c.is_supported())
            .ok_or_else(|| "GPU lacks Vulkan DMA-BUF / SYNC_FD export support".to_string())?;

        if let Some(lut) = proof_lut {
            self.ensure_proof_lut(gpu, lut)?;
        }
        self.generation = self.generation.wrapping_add(1).max(1);
        let generation = self.generation;
        let slot_idx = self.ensure_slots(gpu, width, height)?;

        let (slot_width, slot_height, slot_stride, slot_offset, slot_drm_modifier, slot_alloc_size) = {
            let slot = self
                .slots
                .as_ref()
                .and_then(|s| s.get(slot_idx))
                .ok_or_else(|| "DMA-BUF slot unavailable".to_string())?;
            let (proof_size, proof_view) = match (proof_lut, self.proof_tex.as_ref()) {
                (Some(lut), Some(cached)) => (lut.size, &cached.view),
                _ => (0u32, &self.dummy_proof_view),
            };

            let uniform_words = [width, height, proof_size, 0u32];
            gpu.queue.write_buffer(&self.params, 0, super::as_bytes(&uniform_words));

            let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dmabuf pack_rgba16f bg"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: rgb.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&slot.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(proof_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.proof_sampler),
                    },
                ],
            });

            {
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("dmabuf pack_rgba16f"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.dispatch_workgroups(width.div_ceil(16), height.div_ceil(16), 1);
            }

            (
                slot.width,
                slot.height,
                slot.stride,
                slot.offset,
                slot.drm_modifier,
                slot.alloc_size,
            )
        };

        let cmd_buf = enc.finish();
        let (submission_index, dmabuf_fd, sync_fd) =
            self.submit_and_export_with(gpu, slot_idx, cmd_buf, Self::export_slot_fds)?;

        let desc = DmaBufFrameDesc {
            generation,
            width: slot_width,
            height: slot_height,
            stride: slot_stride,
            offset: slot_offset,
            vk_format: VK_FORMAT_R16G16B16A16_SFLOAT,
            drm_format: DRM_FORMAT_ABGR16161616F,
            drm_modifier: slot_drm_modifier,
            alloc_size: slot_alloc_size,
            color_space,
            has_sync_fd: sync_fd.is_some(),
            device_uuid: caps.device_uuid,
        };

        Ok((submission_index, desc, dmabuf_fd, sync_fd))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_props_with(flags_list: &[vk::MemoryPropertyFlags]) -> vk::PhysicalDeviceMemoryProperties {
        let mut props = vk::PhysicalDeviceMemoryProperties {
            memory_type_count: flags_list.len() as u32,
            ..Default::default()
        };
        for (i, &flags) in flags_list.iter().enumerate() {
            props.memory_types[i].property_flags = flags;
        }
        props
    }

    fn mod_prop(
        modifier: u64,
        planes: u32,
        features: vk::FormatFeatureFlags,
    ) -> vk::DrmFormatModifierPropertiesEXT {
        vk::DrmFormatModifierPropertiesEXT {
            drm_format_modifier: modifier,
            drm_format_modifier_plane_count: planes,
            drm_format_modifier_tiling_features: features,
        }
    }

    #[test]
    fn dmabuf_caps_requires_all_three_extensions() {
        let full = DmaBufCaps {
            device_uuid: [0x11; 16],
            external_memory_dma_buf: true,
            image_drm_format_modifier: true,
            external_semaphore_fd: true,
        };
        assert!(full.is_supported());
        assert!(!DmaBufCaps { external_memory_dma_buf: false, ..full }.is_supported());
        assert!(!DmaBufCaps { image_drm_format_modifier: false, ..full }.is_supported());
        assert!(!DmaBufCaps { external_semaphore_fd: false, ..full }.is_supported());
    }

    #[test]
    fn select_memory_type_unified_prefers_device_local_host_visible() {
        let props = mem_props_with(&[
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE,
        ]);
        // Unified-memory SoCs prefer DEVICE_LOCAL | HOST_VISIBLE (index 2) over DEVICE_LOCAL-only (0).
        assert_eq!(select_dmabuf_memory_type(&props, 0b111, true), Some(2));
        // Discrete GPUs prefer DEVICE_LOCAL first (index 0).
        assert_eq!(select_dmabuf_memory_type(&props, 0b111, false), Some(0));
    }

    #[test]
    fn select_memory_type_unified_fallbacks() {
        // Fallback 1: DEVICE_LOCAL when DEVICE_LOCAL | HOST_VISIBLE is unavailable.
        let p1 = mem_props_with(&[
            vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ]);
        assert_eq!(select_dmabuf_memory_type(&p1, 0b11, true), Some(1));

        // Fallback 2: HOST_VISIBLE when DEVICE_LOCAL is unavailable.
        let p2 = mem_props_with(&[
            vk::MemoryPropertyFlags::empty(),
            vk::MemoryPropertyFlags::HOST_VISIBLE,
        ]);
        assert_eq!(select_dmabuf_memory_type(&p2, 0b11, true), Some(1));

        // Fallback 3: empty() when neither DEVICE_LOCAL nor HOST_VISIBLE is present.
        let p3 = mem_props_with(&[vk::MemoryPropertyFlags::LAZILY_ALLOCATED]);
        assert_eq!(select_dmabuf_memory_type(&p3, 0b1, true), Some(0));
    }

    #[test]
    fn select_memory_type_discrete_prefers_device_local_and_falls_back() {
        let p_dl = mem_props_with(&[
            vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        ]);
        assert_eq!(select_dmabuf_memory_type(&p_dl, 0b11, false), Some(1));

        let p_hv = mem_props_with(&[
            vk::MemoryPropertyFlags::empty(),
            vk::MemoryPropertyFlags::HOST_VISIBLE,
        ]);
        assert_eq!(select_dmabuf_memory_type(&p_hv, 0b11, false), Some(1));

        let p_any = mem_props_with(&[vk::MemoryPropertyFlags::empty()]);
        assert_eq!(select_dmabuf_memory_type(&p_any, 0b1, false), Some(0));
    }

    #[test]
    fn select_memory_type_respects_type_bits_and_clamps_count() {
        let props = mem_props_with(&[
            vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE,
            vk::MemoryPropertyFlags::HOST_VISIBLE,
        ]);
        // type_bits == 0 -> None
        assert_eq!(select_dmabuf_memory_type(&props, 0, true), None);
        // Only bit 1 set -> must skip index 0
        assert_eq!(select_dmabuf_memory_type(&props, 0b10, true), Some(1));
        // Bit above memory_type_count -> None
        assert_eq!(select_dmabuf_memory_type(&props, 0b100, true), None);

        // Empty memory properties -> None
        let empty = vk::PhysicalDeviceMemoryProperties::default();
        assert_eq!(select_dmabuf_memory_type(&empty, u32::MAX, true), None);

        // Malformed memory_type_count > 32 must clamp cleanly without panic or shift overflow.
        let mut oversized = props;
        oversized.memory_type_count = 64;
        assert_eq!(select_dmabuf_memory_type(&oversized, 0b10, false), Some(1));
    }

    #[test]
    fn select_usable_drm_modifiers_filters_dedups_and_prioritizes_linear() {
        let needed = vk::FormatFeatureFlags::STORAGE_IMAGE | vk::FormatFeatureFlags::SAMPLED_IMAGE;
        let all = needed | vk::FormatFeatureFlags::TRANSFER_SRC;

        assert!(select_usable_drm_modifiers(&[], needed).is_empty());

        let props = [
            // Multi-plane (0 and 2) -> filtered
            mod_prop(0x100, 0, all),
            mod_prop(0x101, 2, all),
            // Missing STORAGE_IMAGE or SAMPLED_IMAGE -> filtered
            mod_prop(0x102, 1, vk::FormatFeatureFlags::SAMPLED_IMAGE),
            mod_prop(0x103, 1, vk::FormatFeatureFlags::STORAGE_IMAGE),
            // Invalid modifier -> filtered
            mod_prop(DRM_FORMAT_MOD_INVALID, 1, all),
            // Valid tiled modifiers + duplicate + LINEAR (0)
            mod_prop(0x200, 1, all),
            mod_prop(0x300, 1, all),
            mod_prop(0x200, 1, all),
            mod_prop(0, 1, all),
            mod_prop(0x400, 1, all),
        ];
        // LINEAR (0) rotates to front while preserving driver order (0x200, 0x300, 0x400).
        assert_eq!(select_usable_drm_modifiers(&props, needed), vec![0, 0x200, 0x300, 0x400]);

        // Tiled-only list (no LINEAR) is accepted in driver order.
        let tiled_only = [mod_prop(0x500, 1, all), mod_prop(0x600, 1, all)];
        assert_eq!(select_usable_drm_modifiers(&tiled_only, needed), vec![0x500, 0x600]);
    }

    /// Creates a real Vulkan 1.0 `Rgba16Float` image + device memory + binary semaphore wrapped via
    /// the exact production `ExportableSlot::wrap_raw_handles` path (works on Lavapipe & HW Vulkan).
    fn create_non_exportable_slot_for_test(
        gpu: &Gpu,
        width: u32,
        height: u32,
        drop_callback: wgpu::hal::DropCallback,
    ) -> Result<ExportableSlot, String> {
        // SAFETY: `gpu.device` is a live Vulkan device.
        let hal_dev = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
            .ok_or_else(|| "GPU backend is not Vulkan".to_string())?;
        let raw_device = hal_dev.raw_device().clone();
        let instance = hal_dev.shared_instance().raw_instance();
        let phys = hal_dev.raw_physical_device();

        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R16G16B16A16_SFLOAT)
            .extent(vk::Extent3D { width, height, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC
                    | vk::ImageUsageFlags::TRANSFER_DST,
            )
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let raw_image = unsafe { raw_device.create_image(&image_info, None) }
            .map_err(|e| format!("vkCreateImage (test): {e:?}"))?;
        let mut guard = RawSlotGuard {
            device: &raw_device,
            image: raw_image,
            memory: None,
            semaphore: None,
            armed: true,
        };

        let mem_reqs = unsafe { raw_device.get_image_memory_requirements(raw_image) };
        let mem_props = unsafe { instance.get_physical_device_memory_properties(phys) };
        let memory_type_index = select_dmabuf_memory_type(
            &mem_props,
            mem_reqs.memory_type_bits,
            gpu.is_unified_memory(),
        )
        .ok_or_else(|| "no compatible Vulkan memory type".to_string())?;
        let alloc_info = vk::MemoryAllocateInfo::default()
            .allocation_size(mem_reqs.size)
            .memory_type_index(memory_type_index);
        let raw_memory = unsafe { raw_device.allocate_memory(&alloc_info, None) }
            .map_err(|e| format!("vkAllocateMemory (test): {e:?}"))?;
        guard.memory = Some(raw_memory);
        unsafe { raw_device.bind_image_memory(raw_image, raw_memory, 0) }
            .map_err(|e| format!("vkBindImageMemory (test): {e:?}"))?;

        let raw_semaphore = unsafe { raw_device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
            .map_err(|e| format!("vkCreateSemaphore (test): {e:?}"))?;
        guard.semaphore = Some(raw_semaphore);

        let slot = ExportableSlot::wrap_raw_handles(
            gpu,
            &hal_dev,
            raw_device.clone(),
            raw_image,
            raw_memory,
            raw_semaphore,
            width,
            height,
            width.saturating_mul(8),
            0,
            0,
            mem_reqs.size,
            drop_callback,
        )
        .map_err(|e| match e {
            SlotCreateError::Permanent(s) | SlotCreateError::Transient(s) => s,
        })?;
        guard.disarm();
        Ok(slot)
    }

    fn encode_pack_into_slot(
        pool: &DmaBufPool,
        gpu: &Gpu,
        slot: &ExportableSlot,
        rgb: &wgpu::Buffer,
    ) -> wgpu::CommandBuffer {
        let uniform_words = [slot.width, slot.height, 0u32, 0u32];
        gpu.queue.write_buffer(&pool.params, 0, super::super::as_bytes(&uniform_words));
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dmabuf test pack bg"),
            layout: &pool.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pool.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: rgb.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&slot.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&pool.dummy_proof_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&pool.proof_sampler),
                },
            ],
        });
        let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("dmabuf test pack"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("dmabuf test pack"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pool.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(slot.width.div_ceil(16), slot.height.div_ceil(16), 1);
        }
        enc.finish()
    }

    fn test_rgb_buffer(gpu: &Gpu, width: u32, height: u32) -> wgpu::Buffer {
        let bytes = (width as u64) * (height as u64) * 12;
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmabuf test rgb"),
            size: bytes.max(16),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    #[test]
    fn y02_classify_sync_fd_maps_minus_one_and_rejects_invalid() {
        assert_eq!(classify_sync_fd_result(Ok(0)), Ok(SyncFdRaw::Fd(0)));
        assert_eq!(classify_sync_fd_result(Ok(42)), Ok(SyncFdRaw::Fd(42)));
        assert_eq!(classify_sync_fd_result(Ok(-1)), Ok(SyncFdRaw::AlreadySignaled));
        assert!(classify_sync_fd_result(Ok(-2)).is_err());
        assert!(classify_sync_fd_result(Ok(i32::MIN)).is_err());
        assert!(classify_sync_fd_result(Err(vk::Result::ERROR_TOO_MANY_OBJECTS)).is_err());
        assert!(classify_sync_fd_result(Err(vk::Result::ERROR_DEVICE_LOST)).is_err());
    }

    #[test]
    fn k01_exportable_slot_drop_callback_resize_and_owned_gpu_drop() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let _test_lock = super::super::TEST_GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gpu) = super::super::init_owned_for_test() else {
            eprintln!("no GPU, skipped");
            return;
        };
        if gpu.info.backend != wgpu::Backend::Vulkan {
            eprintln!("non-Vulkan backend, skipped");
            return;
        }

        let mut pool = DmaBufPool::new(&gpu).expect("DmaBufPool::new works on Vulkan/Lavapipe");

        let make_slot = |w: u32, h: u32| -> (ExportableSlot, Arc<AtomicBool>) {
            let fired = Arc::new(AtomicBool::new(false));
            let f_cb = Arc::clone(&fired);
            let slot = create_non_exportable_slot_for_test(
                &gpu,
                w,
                h,
                Box::new(move || {
                    f_cb.store(true, Ordering::Release);
                }),
            )
            .expect("create_non_exportable_slot_for_test");
            (slot, fired)
        };

        let (s0, cb0) = make_slot(64, 48);
        let (s1, cb1) = make_slot(64, 48);
        pool.slots = Some([s0, s1]);

        let rgb64 = test_rgb_buffer(&gpu, 64, 48);
        let cmd = encode_pack_into_slot(&pool, &gpu, &pool.slots.as_ref().unwrap()[0], &rgb64);
        let idx = gpu.queue.submit([cmd]);
        gpu.wait_submission(Some(idx.expect("submit")), gpu.poll_timeout(true))
            .expect("wait 64x48 pack");
        drop(rgb64);

        // Simulate slot resize (`self.slots = None` followed by new 96x64 slots).
        let (n0, ncb0) = make_slot(96, 64);
        let (n1, ncb1) = make_slot(96, 64);
        pool.slots = Some([n0, n1]);
        assert!(
            cb0.load(Ordering::Acquire) && cb1.load(Ordering::Acquire),
            "64x48 drop_callbacks must fire immediately during ExportableSlot::drop (proves drop_guard skipped vkDestroyImage and poll drained wgpu-core)"
        );

        let rgb96 = test_rgb_buffer(&gpu, 96, 64);
        let cmd2 = encode_pack_into_slot(&pool, &gpu, &pool.slots.as_ref().unwrap()[0], &rgb96);
        let idx2 = gpu.queue.submit([cmd2]);
        gpu.wait_submission(Some(idx2.expect("submit")), gpu.poll_timeout(true))
            .expect("wait 96x64 pack");
        drop(rgb96);

        // Install pool into owned Gpu, upload & clear preview_src (`preview_src == None`),
        // then drop owned Gpu to exercise Gpu field drop order (`dmabuf_pool` before `queue`/`device`).
        assert!(gpu.dmabuf_pool.set(Ok(std::sync::Mutex::new(pool))).is_ok());
        let src = vec![1024u16; 32 * 32 * 3];
        let _ = gpu.get_or_upload_preview_source(42, &src, 32, 32, 3, 1 << 20);
        gpu.clear_preview_source();
        drop(gpu);

        assert!(
            ncb0.load(Ordering::Acquire) && ncb1.load(Ordering::Acquire),
            "96x64 drop_callbacks must fire cleanly when owned Gpu drops with preview_src == None"
        );
    }

    #[test]
    fn k01_exportable_slot_outliving_gpu_keeps_vk_device_alive() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let _test_lock = super::super::TEST_GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gpu) = super::super::init_owned_for_test() else {
            eprintln!("no GPU, skipped");
            return;
        };
        if gpu.info.backend != wgpu::Backend::Vulkan {
            eprintln!("non-Vulkan backend, skipped");
            return;
        }

        let pool = DmaBufPool::new(&gpu).expect("DmaBufPool::new");
        let fired = Arc::new(AtomicBool::new(false));
        let f_cb = Arc::clone(&fired);
        let slot = create_non_exportable_slot_for_test(
            &gpu,
            64,
            48,
            Box::new(move || {
                f_cb.store(true, Ordering::Release);
            }),
        )
        .expect("create_non_exportable_slot_for_test");

        let rgb = test_rgb_buffer(&gpu, 64, 48);
        let cmd = encode_pack_into_slot(&pool, &gpu, &slot, &rgb);
        let idx = gpu.queue.submit([cmd]);
        gpu.wait_submission(Some(idx.expect("submit")), gpu.poll_timeout(true))
            .expect("wait pack");
        drop(rgb);
        drop(pool);
        gpu.clear_preview_source();

        // Drop `gpu` BEFORE `slot`: `slot.wgpu_device` must keep VkDevice alive until `slot` finishes Drop.
        drop(gpu);
        assert!(!fired.load(Ordering::Acquire));
        drop(slot);
        assert!(
            fired.load(Ordering::Acquire),
            "slot outliving Gpu must still run drop_callback and destroy raw handles while VkDevice is alive"
        );
    }

    #[test]
    fn y02_pending_signal_guard_cleans_up_on_drop_and_pre_hal_rejection() {
        let _test_lock = super::super::TEST_GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gpu) = super::super::init_owned_for_test() else {
            eprintln!("no GPU, skipped");
            return;
        };
        if gpu.info.backend != wgpu::Backend::Vulkan {
            eprintln!("non-Vulkan backend, skipped");
            return;
        }

        // Part A: PendingSignalGuard::drop removes semaphore on early return without submit.
        {
            let raw_device = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
                .expect("Vulkan HAL device")
                .raw_device()
                .clone();
            let sem = unsafe { raw_device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                .expect("create semaphore");
            {
                let _guard = PendingSignalGuard::register(&gpu.queue, sem)
                    .expect("register pending signal guard");
            }
            // Guard dropped -> semaphore must no longer be queued.
            let still = unsafe { gpu.queue.as_hal::<wgpu::hal::api::Vulkan>() }
                .expect("Vulkan HAL queue")
                .remove_signal_semaphore(sem);
            assert!(!still, "PendingSignalGuard::drop must remove unsubmitted semaphore");
            unsafe { raw_device.destroy_semaphore(sem, None) };

            let idx = gpu.queue.submit(std::iter::empty());
            gpu.wait_submission(Some(idx.expect("submit")), gpu.poll_timeout(true))
                .expect("subsequent empty submit after guard drop");
        }

        // Part B: Pre-HAL validation rejection on submit removes semaphore, clears slots,
        // does NOT mark Gpu lost (no WrongSubmissionIndex), and leaves queue usable.
        let mut pool = DmaBufPool::new(&gpu).expect("DmaBufPool::new");
        let s0 = create_non_exportable_slot_for_test(&gpu, 32, 32, Box::new(|| {})).expect("slot 0");
        let s1 = create_non_exportable_slot_for_test(&gpu, 32, 32, Box::new(|| {})).expect("slot 1");
        let sem0 = s0.raw_semaphore;
        pool.slots = Some([s0, s1]);

        let val_scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let bad_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("y02 destroyed buffer"),
            size: 64,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("y02 invalid cmd"),
        });
        enc.clear_buffer(&bad_buf, 0, Some(16));
        let bad_cmd = enc.finish();
        bad_buf.destroy();

        let err = pool
            .submit_and_export_with(&gpu, 0, bad_cmd, |_, _| {
                panic!("export callback must not run after pre-HAL submit rejection");
            })
            .expect_err("destroyed-buffer command buffer must be rejected pre-HAL");
        let captured_val = pollster::block_on(val_scope.pop());
        assert!(
            err.contains("rejected before Vulkan submit"),
            "unexpected error: {err}"
        );
        assert!(captured_val.is_some(), "Validation scope must capture destroyed-buffer error");
        assert!(pool.slots.is_none(), "pre-HAL rejection must clear pool.slots");
        let dangling = unsafe { gpu.queue.as_hal::<wgpu::hal::api::Vulkan>() }
            .expect("Vulkan HAL queue")
            .remove_signal_semaphore(sem0);
        assert!(!dangling, "rejected semaphore must not remain queued in hal_queue");
        assert!(!gpu.is_lost(), "pre-HAL rejection must NOT falsely mark Gpu lost");

        // Subsequent valid submit must succeed cleanly with zero dangling semaphores.
        let idx = gpu.queue.submit(std::iter::empty());
        gpu.wait_submission(Some(idx.expect("submit")), gpu.poll_timeout(true))
            .expect("subsequent submit after pre-HAL rejection");
    }

    #[test]
    fn y02_post_submit_export_failure_waits_and_clears_slots() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let _test_lock = super::super::TEST_GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gpu) = super::super::init_owned_for_test() else {
            eprintln!("no GPU, skipped");
            return;
        };
        if gpu.info.backend != wgpu::Backend::Vulkan {
            eprintln!("non-Vulkan backend, skipped");
            return;
        }

        let mut pool = DmaBufPool::new(&gpu).expect("DmaBufPool::new");
        let cb0 = Arc::new(AtomicBool::new(false));
        let cb1 = Arc::new(AtomicBool::new(false));
        let c0 = Arc::clone(&cb0);
        let c1 = Arc::clone(&cb1);
        let s0 = create_non_exportable_slot_for_test(&gpu, 64, 48, Box::new(move || c0.store(true, Ordering::Release)))
            .expect("slot 0");
        let s1 = create_non_exportable_slot_for_test(&gpu, 64, 48, Box::new(move || c1.store(true, Ordering::Release)))
            .expect("slot 1");
        let sem0 = s0.raw_semaphore;
        pool.slots = Some([s0, s1]);

        let rgb = test_rgb_buffer(&gpu, 64, 48);
        let cmd = encode_pack_into_slot(&pool, &gpu, &pool.slots.as_ref().unwrap()[0], &rgb);
        let err = pool
            .submit_and_export_with(&gpu, 0, cmd, |_gpu, _slot| {
                Err("simulated export failure".to_string())
            })
            .expect_err("simulated export error must propagate");
        assert_eq!(err, "simulated export failure");
        assert!(pool.slots.is_none(), "post-submit export failure must clear pool.slots");
        assert!(
            cb0.load(Ordering::Acquire) && cb1.load(Ordering::Acquire),
            "both slot drop_callbacks must fire when post-submit error clears slots"
        );
        let still = unsafe { gpu.queue.as_hal::<wgpu::hal::api::Vulkan>() }
            .expect("Vulkan HAL queue")
            .remove_signal_semaphore(sem0);
        assert!(!still, "semaphore was consumed by real Vulkan submit");
        assert!(!gpu.is_lost(), "export failure must not mark Gpu lost");

        let idx = gpu.queue.submit(std::iter::empty());
        gpu.wait_submission(Some(idx.expect("submit")), gpu.poll_timeout(true))
            .expect("subsequent submit after export failure");
    }

    #[test]
    fn dmabuf_pool_proof_lut_validation_error_clear_and_recovery() {
        let _test_lock = super::super::TEST_GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gpu) = super::super::acquire() else {
            eprintln!("no GPU, skipped");
            return;
        };
        let mut pool = DmaBufPool::new(&gpu).expect("DmaBufPool::new works on Lavapipe");

        let max_dim = gpu.limits.max_texture_dimension_3d;
        let bad_cases = [
            crate::icc::SoftProofLut { size: 0, key: 1, rgba_f16: Vec::new(), rgb_f32: Vec::new() },
            crate::icc::SoftProofLut { size: 1, key: 2, rgba_f16: vec![0; 4], rgb_f32: Vec::new() },
            crate::icc::SoftProofLut {
                size: max_dim.saturating_add(1),
                key: 3,
                rgba_f16: Vec::new(),
                rgb_f32: Vec::new(),
            },
            crate::icc::SoftProofLut { size: u32::MAX, key: 4, rgba_f16: Vec::new(), rgb_f32: Vec::new() },
            crate::icc::SoftProofLut { size: 2, key: 5, rgba_f16: vec![0; 31], rgb_f32: Vec::new() },
            crate::icc::SoftProofLut { size: 2, key: 6, rgba_f16: vec![0; 33], rgb_f32: Vec::new() },
        ];
        for bad in &bad_cases {
            assert!(
                pool.ensure_proof_lut(&gpu, bad).is_err(),
                "invalid proof LUT (size={}, len={}) must be rejected",
                bad.size,
                bad.rgba_f16.len()
            );
            assert!(pool.proof_tex.is_none(), "rejected LUT must leave proof_tex empty");
        }

        // Valid minimum 2^3 LUT succeeds and caches `(key, size)`.
        let valid_lut = crate::icc::SoftProofLut {
            size: 2,
            key: 0xDEAD_BEEF,
            rgba_f16: vec![0x3c00u16; 2 * 2 * 2 * 4],
            rgb_f32: vec![[1.0, 1.0, 1.0]; 8],
        };
        pool.ensure_proof_lut(&gpu, &valid_lut)
            .expect("valid 2^3 proof LUT must upload");
        assert!(
            pool.proof_tex
                .as_ref()
                .is_some_and(|c| c.key == valid_lut.key && c.size == valid_lut.size)
        );

        // Colliding key with invalid size must fail validation AND clear cache.
        let colliding_bad = crate::icc::SoftProofLut {
            size: 0,
            key: valid_lut.key,
            rgba_f16: Vec::new(),
            rgb_f32: Vec::new(),
        };
        assert!(pool.ensure_proof_lut(&gpu, &colliding_bad).is_err());
        assert!(pool.proof_tex.is_none(), "colliding-key invalid LUT must clear cached proof_tex");

        // Re-populate, clear_proof_lut, and recover cleanly with the same key.
        pool.ensure_proof_lut(&gpu, &valid_lut)
            .expect("re-populate valid proof LUT");
        assert!(pool.proof_tex.is_some());
        pool.clear_proof_lut();
        assert!(pool.proof_tex.is_none());
        pool.ensure_proof_lut(&gpu, &valid_lut)
            .expect("recover after clear_proof_lut with same key");
        assert!(pool.proof_tex.is_some());
    }
}
