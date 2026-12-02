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
        c = textureSampleLevel(proof_lut, proof_sampler, uvw, 0.0).rgb;
    }
    textureStore(out_tex, vec2<i32>(i32(id.x), i32(id.y)), vec4<f32>(c, 1.0));
}
"#;

/// One exportable `Rgba16Float` Vulkan image + dedicated DMA-BUF memory + `SYNC_FD` semaphore.
struct ExportableSlot {
    /// Wrapped `wgpu::Texture` (`TextureMemory::External` — wgpu does not destroy `raw_image`).
    texture: ManuallyDrop<wgpu::Texture>,
    view: ManuallyDrop<wgpu::TextureView>,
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
        // SAFETY: Drop wgpu view & texture wrapper first (External memory: does not destroy raw_image),
        // then wait for idle and destroy the underlying Vulkan semaphore, image, and memory.
        unsafe {
            ManuallyDrop::drop(&mut self.view);
            ManuallyDrop::drop(&mut self.texture);
            let _ = self.raw_device.device_wait_idle();
            self.raw_device.destroy_semaphore(self.raw_semaphore, None);
            self.raw_device.destroy_image(self.raw_image, None);
            self.raw_device.free_memory(self.raw_memory, None);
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
        };

        // SAFETY: `raw_image` matches `hal_desc` and `TextureMemory::External` leaves destruction
        // to `ExportableSlot::drop` after `ManuallyDrop::drop(&mut self.texture)`.
        let hal_tex = unsafe {
            hal_dev.texture_from_raw(raw_image, &hal_desc, None, wgpu::hal::vulkan::TextureMemory::External)
        };
        // SAFETY: `hal_tex` was created on this exact Vulkan device and starts in UNINITIALIZED state;
        // `pack_rgba16f` overwrites every pixel before export.
        let texture = unsafe {
            gpu.device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_tex,
                &wgpu_desc,
                wgpu::wgt::TextureUses::UNINITIALIZED,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        guard.disarm();
        Ok(Self {
            texture: ManuallyDrop::new(texture),
            view: ManuallyDrop::new(view),
            raw_device,
            raw_image,
            raw_memory,
            raw_semaphore,
            width,
            height,
            stride,
            offset,
            drm_modifier,
            alloc_size: mem_reqs.size,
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

    fn export_sync_fd(&self, instance: &ash::Instance) -> Result<OwnedFd, String> {
        let ext_sem_fd = ash::khr::external_semaphore_fd::Device::new(instance, &self.raw_device);
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.raw_semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        // SAFETY: `self.raw_semaphore` was created with `SYNC_FD` export enabled and just signaled.
        let fd = unsafe { ext_sem_fd.get_semaphore_fd(&info) }
            .map_err(|e| format!("vkGetSemaphoreFdKHR: {e:?}"))?;
        if fd < 0 {
            return Err("vkGetSemaphoreFdKHR returned negative fd".to_string());
        }
        // SAFETY: `fd >= 0` is a newly exported Linux sync_file descriptor owned by the caller.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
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

/// Double-buffered `Rgba16Float` DMA-BUF swap pool + `pack_rgba16f` compute pipeline
/// with cached 33³ GPU soft-proof 3D LUT texture (`WP-16`).
pub(super) struct DmaBufPool {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    proof_sampler: wgpu::Sampler,
    dummy_proof_view: wgpu::TextureView,
    proof_tex: Option<(u64, wgpu::Texture, wgpu::TextureView)>,
    slots: Option<[ExportableSlot; 2]>,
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
        });
        let dummy_proof_view = dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());
        if let Some(err) = pollster::block_on(scope.pop()) {
            return Err(format!("dmabuf pack_rgba16f shader: {err}"));
        }
        Ok(Self {
            pipeline,
            layout,
            params,
            proof_sampler,
            dummy_proof_view,
            proof_tex: None,
            slots: None,
            permanent_error: None,
            next_slot: 0,
            generation: 0,
        })
    }

    fn ensure_proof_lut(&mut self, gpu: &Gpu, lut: &crate::icc::SoftProofLut) {
        if self.proof_tex.as_ref().is_some_and(|(k, _, _)| *k == lut.key) {
            return;
        }
        let n = lut.size;
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmabuf proof 33^3 3d"),
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: n,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            tex.as_image_copy(),
            super::as_bytes(&lut.rgba_f16),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(n * 8),
                rows_per_image: Some(n),
            },
            wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: n,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.proof_tex = Some((lut.key, tex, view));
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

        self.generation = self.generation.wrapping_add(1).max(1);
        let generation = self.generation;
        let slot_idx = self.ensure_slots(gpu, width, height)?;
        if let Some(lut) = proof_lut {
            self.ensure_proof_lut(gpu, lut);
        }
        let slot = &self.slots.as_ref().expect("just initialized")[slot_idx];
        let (proof_size, proof_view) = match (proof_lut, self.proof_tex.as_ref()) {
            (Some(lut), Some((_, _, view))) => (lut.size, view),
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

        // Register the exportable binary semaphore on wgpu-hal's Vulkan queue immediately
        // before `queue.submit(...)` so the submitted batch signals it atomically.
        {
            // SAFETY: `slot.raw_semaphore` is a valid binary semaphore created on `gpu.device` with
            // `VkExportSemaphoreCreateInfo { handle_types: SYNC_FD }`.
            let hal_queue = unsafe { gpu.queue.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or_else(|| "Vulkan HAL queue unavailable for SYNC_FD export".to_string())?;
            hal_queue.add_signal_semaphore(slot.raw_semaphore, None);
        }

        let cmd_buf = enc.finish();
        let submission_index = gpu.queue.submit([cmd_buf]);

        let (dmabuf_fd, sync_fd) = {
            // SAFETY: `gpu.device` is live and `slot` belongs to it; export both descriptors after submit.
            let hal_dev = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or_else(|| "Vulkan HAL device unavailable".to_string())?;
            let inst = hal_dev.shared_instance().raw_instance();
            let dmabuf_fd = slot.export_dmabuf_fd(inst)?;
            let sync_fd = slot.export_sync_fd(inst).ok();
            (dmabuf_fd, sync_fd)
        };

        let desc = DmaBufFrameDesc {
            generation,
            width: slot.width,
            height: slot.height,
            stride: slot.stride,
            offset: slot.offset,
            vk_format: VK_FORMAT_R16G16B16A16_SFLOAT,
            drm_format: DRM_FORMAT_ABGR16161616F,
            drm_modifier: slot.drm_modifier,
            alloc_size: slot.alloc_size,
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
}
