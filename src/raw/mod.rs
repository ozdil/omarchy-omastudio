pub mod demosaic;
pub mod develop;
pub mod dng;
pub mod ffi;
pub mod lens;
pub mod pixel_shift;
pub mod raster;
#[cfg(test)]
mod libraw_version;

use crate::pipeline::transfer::Transfer;
use ffi::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawMetadata {
    pub width: u32,
    pub height: u32,
    pub raw_width: u32,
    pub raw_height: u32,
    pub make: String,
    pub model: String,
    pub lens: String,
    pub iso: f32,
    pub shutter: f32,
    pub aperture: f32,
    pub focal_length: f32,
    pub timestamp: i64,
    pub cam_mul: [f32; 4],
}

pub enum BufferStorage {
    LibRaw(*mut u8),
    OwnedU8(Vec<u8>),
    OwnedU16(Vec<u16>),
    /// Unclipped scene-linear float RGB (`>= 0.0`, preserving HDR headroom above `1.0`).
    OwnedF32(Vec<f32>),
}

pub struct ProcessedBuffer {
    storage: BufferStorage,
    pub width: u32,
    pub height: u32,
    pub channels: u32,
    pub bits_per_sample: u32,
    pub data_size: usize,
    /// Display curve of this buffer's colour space. 16-bit and float buffers hold linear light
    /// and the pipeline encodes them with this curve; 8-bit buffers are already encoded.
    pub transfer: Transfer,
}

// SAFETY: The buffer is exclusively owned and safe to pass across threads
unsafe impl Send for ProcessedBuffer {}
unsafe impl Sync for ProcessedBuffer {}

impl ProcessedBuffer {
    pub fn is_float(&self) -> bool {
        matches!(self.storage, BufferStorage::OwnedF32(_))
    }

    pub fn as_slice_f32(&self) -> Option<&[f32]> {
        match &self.storage {
            BufferStorage::OwnedF32(vec) => Some(&vec[..(self.data_size / 4).min(vec.len())]),
            _ => None,
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        if self.data_size == 0 {
            &[]
        } else {
            match &self.storage {
                BufferStorage::LibRaw(ptr) => {
                    if ptr.is_null() {
                        &[]
                    } else {
                        // SAFETY: ptr points to valid heap memory of data_size allocated by C shim
                        unsafe { std::slice::from_raw_parts(*ptr, self.data_size) }
                    }
                }
                BufferStorage::OwnedU8(vec) => &vec[..self.data_size.min(vec.len())],
                BufferStorage::OwnedU16(vec) => {
                    // SAFETY: Vec<u16> cast to &[u8] slice of byte length data_size
                    unsafe {
                        std::slice::from_raw_parts(vec.as_ptr() as *const u8, self.data_size.min(vec.len() * 2))
                    }
                }
                BufferStorage::OwnedF32(vec) => {
                    // SAFETY: Vec<f32> cast to &[u8] slice of byte length data_size
                    unsafe {
                        std::slice::from_raw_parts(vec.as_ptr() as *const u8, self.data_size.min(vec.len() * 4))
                    }
                }
            }
        }
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }

    /// Converts a 1-channel buffer into an owned interleaved 3-channel buffer.
    /// Applies radial lens corrections. 16-bit buffers are linear light; 8-bit ones are
    /// encoded with the buffer's curve.
    fn with_lens_correction(self, corr: &lens::RadialCorrection) -> ProcessedBuffer {
        if self.is_float() {
            return self;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let (storage, data_size) = if self.bits_per_sample == 16 {
            let out = corr.apply_linear_u16(&self.as_slice_u16()[..w * h * 3], w, h);
            let len = out.len() * 2;
            (BufferStorage::OwnedU16(out), len)
        } else {
            let out = corr.apply_encoded_u8(&self.as_slice()[..w * h * 3], w, h, self.transfer);
            let len = out.len();
            (BufferStorage::OwnedU8(out), len)
        };
        ProcessedBuffer { storage, data_size, ..self }
    }

    fn expand_gray_to_rgb(self) -> ProcessedBuffer {
        let pixels = (self.width as usize) * (self.height as usize);
        let (storage, data_size) = if let Some(src) = self.as_slice_f32() {
            let out: Vec<f32> = src.iter().take(pixels).flat_map(|&v| [v, v, v]).collect();
            let len = out.len() * 4;
            (BufferStorage::OwnedF32(out), len)
        } else if self.bits_per_sample == 16 {
            let src = self.as_slice_u16();
            let out: Vec<u16> = src.iter().take(pixels).flat_map(|&v| [v, v, v]).collect();
            let len = out.len() * 2;
            (BufferStorage::OwnedU16(out), len)
        } else {
            let src = self.as_slice();
            let out: Vec<u8> = src.iter().take(pixels).flat_map(|&v| [v, v, v]).collect();
            let len = out.len();
            (BufferStorage::OwnedU8(out), len)
        };
        ProcessedBuffer {
            storage,
            width: self.width,
            height: self.height,
            channels: 3,
            bits_per_sample: self.bits_per_sample,
            data_size,
            transfer: self.transfer,
        }
    }

    pub fn as_slice_u16(&self) -> &[u16] {
        if self.data_size < 2 {
            &[]
        } else {
            match &self.storage {
                BufferStorage::LibRaw(ptr) => {
                    if ptr.is_null() {
                        &[]
                    } else {
                        // SAFETY: ptr was allocated by malloc in C shim, aligned to at least 8/16 bytes
                        unsafe {
                            std::slice::from_raw_parts(*ptr as *const u16, self.data_size / 2)
                        }
                    }
                }
                BufferStorage::OwnedU16(vec) => &vec[..(self.data_size / 2).min(vec.len())],
                BufferStorage::OwnedU8(vec) => {
                    let ptr = vec.as_ptr();
                    let byte_len = self.data_size.min(vec.len());
                    if (ptr as usize).is_multiple_of(std::mem::align_of::<u16>()) {
                        // SAFETY: vec pointer is 2-byte aligned and byte_len <= vec.len()
                        unsafe {
                            std::slice::from_raw_parts(ptr as *const u16, byte_len / 2)
                        }
                    } else {
                        &[]
                    }
                }
                BufferStorage::OwnedF32(_) => &[],
            }
        }
    }

    pub fn to_vec_u16(&self) -> Vec<u16> {
        match &self.storage {
            BufferStorage::OwnedU16(vec) => vec[..(self.data_size / 2).min(vec.len())].to_vec(),
            BufferStorage::OwnedF32(vec) => vec[..(self.data_size / 4).min(vec.len())]
                .iter()
                .map(|&v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)
                .collect(),
            BufferStorage::OwnedU8(vec) => {
                let ptr = vec.as_ptr();
                let byte_len = self.data_size.min(vec.len());
                if (ptr as usize).is_multiple_of(std::mem::align_of::<u16>()) {
                    self.as_slice_u16().to_vec()
                } else {
                    let mut u16_vec = Vec::with_capacity(byte_len / 2);
                    for chunk in vec[..byte_len].as_chunks::<2>().0 {
                        u16_vec.push(u16::from_ne_bytes([chunk[0], chunk[1]]));
                    }
                    u16_vec
                }
            }
            BufferStorage::LibRaw(_) => self.as_slice_u16().to_vec(),
        }
    }
}

impl Drop for ProcessedBuffer {
    fn drop(&mut self) {
        if let BufferStorage::LibRaw(ptr) = self.storage
            && !ptr.is_null()
        {
            // SAFETY: ptr was allocated by malloc in C shim and is freed here
            unsafe {
                omaraw_free_image(ptr);
            }
        }
    }
}

/// RGB spaces LibRaw can render directly, with the transfer curve each ICC expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputColorSpace {
    Srgb,
    AdobeRgb,
    ProPhotoRgb,
    DisplayP3,
    Rec2020,
}

impl OutputColorSpace {
    /// Maps an export ICC profile id ("AdobeRGB1998", "DisplayP3", ...) to a space.
    pub fn from_profile_name(name: &str) -> Option<Self> {
        let n = name.to_lowercase().replace([' ', '-', '_', '.'], "");
        if n.contains("adobe") || n.contains("a98") {
            Some(Self::AdobeRgb)
        } else if n.contains("prophoto") || n.contains("romm") {
            Some(Self::ProPhotoRgb)
        } else if n.contains("p3") {
            Some(Self::DisplayP3)
        } else if n.contains("2020") {
            Some(Self::Rec2020)
        } else if n.contains("srgb") {
            Some(Self::Srgb)
        } else {
            None
        }
    }

    /// Display curve of this space (the one its ICC profile expects).
    pub fn transfer(self) -> Transfer {
        let (_, power, slope) = self.libraw_params();
        Transfer::from_libraw(power, slope)
    }

    /// (LibRaw output_color, gamm[0], gamm[1])
    fn libraw_params(self) -> (i32, f64, f64) {
        match self {
            // IEC 61966-2.1 sRGB TRC matching embedded `Profile::new_srgb()` (BUG-BE-17)
            Self::Srgb => (1, 1.0 / 2.4, 12.92),
            Self::AdobeRgb => (2, 1.0 / 2.199_218_75, 0.0),
            Self::ProPhotoRgb => (4, 1.0 / 1.8, 0.0),
            Self::DisplayP3 => (7, 1.0 / 2.4, 12.92),
            Self::Rec2020 => (8, 0.45, 4.5),
        }
    }
}

/// Who turns sensor data into RGB for 16-bit (linear) decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemosaicEngine {
    /// OmaStudio's own development ([`develop`]); falls back to LibRaw for sensors it
    /// does not handle (Foveon, linear DNG, Fuji SuperCCD, 4-colour CFAs).
    Own,
    /// LibRaw's `dcraw_process`.
    LibRaw,
}

impl DemosaicEngine {
    /// `OMASTUDIO_DEMOSAIC=libraw` switches back to LibRaw's processing.
    pub fn from_env() -> Self {
        match std::env::var("OMASTUDIO_DEMOSAIC") {
            Ok(v) if v.eq_ignore_ascii_case("libraw") => Self::LibRaw,
            _ => Self::Own,
        }
    }
}

pub enum RawBackend {
    LibRaw(*mut std::os::raw::c_void),
    Raster {
        img: image::DynamicImage,
    },
}

pub struct RawImage {
    backend: RawBackend,
    path: PathBuf,
    /// Colour space the next LibRaw decode renders into (sRGB unless an export picks another).
    output_space: Cell<OutputColorSpace>,
    /// Lens corrections recorded by the camera, read on first decode.
    lens: std::cell::OnceCell<Option<lens::RadialCorrection>>,
    /// LibRaw `flip` of the last image developed by the own pipeline.
    developed_flip: Cell<i32>,
    /// Keeps the cloned descriptor alive when opened via `open_from_file`.
    _owned_file: Option<std::fs::File>,
}

// SAFETY: RawImage handle/backend is managed exclusively by Rust wrapper
unsafe impl Send for RawImage {}

include!("supported_extensions.inc");

/// RAW or raster extension that OmaStudio opens.
/// Cameras the linked LibRaw can read, as "Make Model".
pub fn supported_cameras() -> Vec<String> {
    // SAFETY: the shim returns LibRaw's static, NUL-terminated camera names
    let n = unsafe { ffi::omaraw_camera_count() }.max(0);
    (0..n)
        .filter_map(|i| {
            // SAFETY: omaraw_camera_name returns either null or a static NUL-terminated string owned by LibRaw.
            let p = unsafe { ffi::omaraw_camera_name(i) };
            // SAFETY: checked non-null above; LibRaw camera name pointers remain valid for program lifetime.
            (!p.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
        })
        .collect()
}

pub fn is_supported_extension(ext: &str) -> bool {
    let ext = ext.to_lowercase();
    RAW_EXTENSIONS.contains(&ext.as_str()) || raster::RASTER_EXTENSIONS.contains(&ext.as_str())
}

fn is_raster_extension(path: &Path) -> bool {
    raster::is_raster(path)
}

fn path_to_cstring(path: &Path) -> Result<CString, String> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes())
        .map_err(|e| format!("Invalid path string: {}", e))
}

impl RawImage {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let path_ref = path.as_ref();
        crate::security::verify_safe_file(path_ref)
            .map_err(|e| format!("Security check failed for {}: {}", path_ref.display(), e))?;

        if is_raster_extension(path_ref) {
            let img = raster::decode(path_ref)?;
            return Ok(Self {
                backend: RawBackend::Raster { img },
                path: path_ref.to_path_buf(),
                output_space: Cell::new(OutputColorSpace::Srgb),
                lens: std::cell::OnceCell::new(),
                developed_flip: Cell::new(0),
                _owned_file: None,
            });
        }

        let c_path = path_to_cstring(path_ref)?;

        let mut errcode: std::os::raw::c_int = 0;
        // SAFETY: c_path is a null-terminated C string, errcode is a valid pointer
        let handle = unsafe { omaraw_open(c_path.as_ptr(), &mut errcode) };

        if handle.is_null() {
            // Not a RAW after all: try it as an image
            if let Ok(img) = raster::decode(path_ref) {
                return Ok(Self {
                    backend: RawBackend::Raster { img },
                    path: path_ref.to_path_buf(),
                    output_space: Cell::new(OutputColorSpace::Srgb),
                    lens: std::cell::OnceCell::new(),
                    developed_flip: Cell::new(0),
                    _owned_file: None,
                });
            }
            return Err(format!("LibRaw failed to open {}: code {}", path_ref.display(), errcode));
        }

        Ok(Self {
            backend: RawBackend::LibRaw(handle),
            path: path_ref.to_path_buf(),
            output_space: Cell::new(OutputColorSpace::Srgb),
            lens: std::cell::OnceCell::new(),
            developed_flip: Cell::new(0),
            _owned_file: None,
        })
    }

    /// Opens an image directly from a verified open file descriptor via /proc/self/fd/{fd}
    /// without releasing the descriptor or following mutable disk paths.
    pub fn open_from_file(file: &std::fs::File) -> Result<Self, String> {
        use std::os::unix::io::AsRawFd;

        let owned = file
            .try_clone()
            .map_err(|e| format!("Failed to clone descriptor: {}", e))?;
        let fd = owned.as_raw_fd();
        let meta = owned
            .metadata()
            .map_err(|e| format!("Failed to inspect descriptor {}: {}", fd, e))?;
        if !meta.file_type().is_file() {
            return Err(format!("Descriptor {} is not a regular file", fd));
        }
        let proc_path = format!("/proc/self/fd/{}", fd);
        let c_path = CString::new(proc_path.as_bytes())
            .map_err(|e| format!("Invalid proc path string: {}", e))?;

        let mut errcode: std::os::raw::c_int = 0;
        // SAFETY: c_path is a valid null-terminated C string, errcode is a valid pointer
        let handle = unsafe { omaraw_open(c_path.as_ptr(), &mut errcode) };

        if handle.is_null() {
            // Fallback: decode extensionless /proc/self/fd/<fd> via magic-byte format
            // sniffing, ICC-to-sRGB conversion, and float HDR preservation.
            match raster::decode_with_image(Path::new(&proc_path)) {
                Ok(img) => {
                    return Ok(Self {
                        backend: RawBackend::Raster { img },
                        path: PathBuf::from(proc_path),
                        output_space: Cell::new(OutputColorSpace::Srgb),
                        lens: std::cell::OnceCell::new(),
                        developed_flip: Cell::new(0),
                        _owned_file: Some(owned),
                    });
                }
                Err(raster_err) => {
                    return Err(format!(
                        "LibRaw failed to open descriptor {}: code {} ({})",
                        fd, errcode, raster_err
                    ));
                }
            }
        }

        Ok(Self {
            backend: RawBackend::LibRaw(handle),
            path: PathBuf::from(proc_path),
            output_space: Cell::new(OutputColorSpace::Srgb),
            lens: std::cell::OnceCell::new(),
            developed_flip: Cell::new(0),
            _owned_file: Some(owned),
        })
    }

    pub fn get_metadata(&self) -> Result<RawMetadata, String> {
        match &self.backend {
            RawBackend::Raster { img } => {
                let (w, h) = (img.width(), img.height());
                let ext = self
                    .path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("IMG")
                    .to_uppercase();

                Ok(RawMetadata {
                    width: w,
                    height: h,
                    raw_width: w,
                    raw_height: h,
                    make: "Standard Image".to_string(),
                    model: ext,
                    lens: "Standard Lens".to_string(),
                    iso: 100.0,
                    shutter: 0.01,
                    aperture: 2.8,
                    focal_length: 50.0,
                    timestamp: 0,
                    cam_mul: [1.0, 1.0, 1.0, 1.0],
                })
            }
            RawBackend::LibRaw(handle) => {
                let mut cmeta = COmaRawMetadata {
                    width: 0,
                    height: 0,
                    raw_width: 0,
                    raw_height: 0,
                    make: [0; 64],
                    model: [0; 64],
                    lens: [0; 128],
                    iso: 0.0,
                    shutter: 0.0,
                    aperture: 0.0,
                    focal_len: 0.0,
                    timestamp: 0,
                    cam_mul: [1.0, 1.0, 1.0, 1.0],
                };

                // SAFETY: handle is valid and cmeta is allocated on stack
                let ret = unsafe { omaraw_get_metadata(*handle, &mut cmeta) };
                if ret != 0 {
                    return Err("Failed to extract metadata from RAW file".to_string());
                }

                // SAFETY: libraw_shim.c zero-initializes cmeta and populates make/model/lens via snprintf.
                let make = unsafe { CStr::from_ptr(cmeta.make.as_ptr()) }
                    .to_string_lossy()
                    .trim()
                    .to_string();
                // SAFETY: cmeta.model is NUL-terminated by snprintf in omaraw_get_metadata.
                let model = unsafe { CStr::from_ptr(cmeta.model.as_ptr()) }
                    .to_string_lossy()
                    .trim()
                    .to_string();
                // SAFETY: cmeta.lens is NUL-terminated by snprintf in omaraw_get_metadata.
                let lens = unsafe { CStr::from_ptr(cmeta.lens.as_ptr()) }
                    .to_string_lossy()
                    .trim()
                    .to_string();

                Ok(RawMetadata {
                    width: cmeta.width.max(0) as u32,
                    height: cmeta.height.max(0) as u32,
                    raw_width: cmeta.raw_width.max(0) as u32,
                    raw_height: cmeta.raw_height.max(0) as u32,
                    make,
                    model,
                    lens,
                    iso: cmeta.iso,
                    shutter: cmeta.shutter,
                    aperture: cmeta.aperture,
                    focal_length: cmeta.focal_len,
                    timestamp: cmeta.timestamp,
                    cam_mul: cmeta.cam_mul,
                })
            }
        }
    }

    pub fn extract_thumbnail<P: AsRef<Path>>(&self, dest_path: P) -> Result<(), String> {
        let dest = dest_path.as_ref();
        if let Some(parent) = dest.parent() {
            crate::security::ensure_secure_dir(parent)
                .map_err(|e| format!("Failed to secure thumbnail directory: {}", e))?;
        }

        match &self.backend {
            RawBackend::Raster { img } => {
                let thumb = match img {
                    image::DynamicImage::ImageRgb32F(f32_img) => {
                        let srgb = Transfer::srgb();
                        let scaled = image::DynamicImage::ImageRgb32F(f32_img.clone()).thumbnail(400, 400).to_rgb32f();
                        let (tw, th) = scaled.dimensions();
                        let u8_raw: Vec<u8> = scaled
                            .into_raw()
                            .into_iter()
                            .map(|v| (srgb.encode(v.max(0.0)).clamp(0.0, 1.0) * 255.0).round() as u8)
                            .collect();
                        image::ImageBuffer::<image::Rgb<u8>, Vec<u8>>::from_raw(tw, th, u8_raw)
                            .map(image::DynamicImage::ImageRgb8)
                            .unwrap_or_else(|| img.thumbnail(400, 400))
                    }
                    _ => img.thumbnail(400, 400),
                };
                let mut buf = std::io::Cursor::new(Vec::new());
                let ext = dest
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("jpg")
                    .to_lowercase();
                let fmt = match ext.as_str() {
                    "png" => image::ImageFormat::Png,
                    "webp" => image::ImageFormat::WebP,
                    _ => image::ImageFormat::Jpeg,
                };
                thumb
                    .write_to(&mut buf, fmt)
                    .map_err(|e| format!("Failed to encode raster thumbnail: {}", e))?;
                crate::security::atomic_write_secure(dest, &buf.into_inner())
                    .map_err(|e| format!("Failed to securely save raster thumbnail: {}", e))?;
                Ok(())
            }
            RawBackend::LibRaw(handle) => {
                struct LibRawMemGuard(*mut u8);
                impl Drop for LibRawMemGuard {
                    fn drop(&mut self) {
                        if !self.0.is_null() {
                            // SAFETY: pointer was returned by omaraw_extract_thumb_mem (malloc'd in C shim).
                            unsafe { omaraw_free_image(self.0) };
                        }
                    }
                }

                let mut out_size: usize = 0;
                // SAFETY: handle is a valid open LibRaw handle owned by self; out_size is a valid stack pointer.
                let ptr = unsafe { omaraw_extract_thumb_mem(*handle, &mut out_size) };
                let _guard = LibRawMemGuard(ptr);
                if ptr.is_null() || out_size == 0 {
                    return Err("Failed to extract embedded thumbnail".to_string());
                }
                // SAFETY: ptr is non-null and owns out_size valid bytes until _guard drops.
                let bytes = unsafe { std::slice::from_raw_parts(ptr, out_size) };
                crate::security::atomic_write_secure(dest, bytes)
                    .map_err(|e| format!("Failed to securely save embedded thumbnail: {}", e))?;
                Ok(())
            }
        }
    }

    pub fn process_custom(&self, half_size: bool, quality: i32, bps: i32) -> Result<ProcessedBuffer, String> {
        self.process_with(DemosaicEngine::from_env(), half_size, quality, bps)
    }

    /// Like [`RawImage::process_custom`] with an explicit demosaic engine.
    ///
    /// Lens corrections recorded in the file (Fujifilm RAF data, DNG OpcodeList3) are
    /// applied to every decode, as the camera does for its own JPEGs. `OMASTUDIO_LENS_CORRECTION=off`
    /// turns them off.
    pub fn process_with(
        &self,
        engine: DemosaicEngine,
        half_size: bool,
        quality: i32,
        bps: i32,
    ) -> Result<ProcessedBuffer, String> {
        let mut prof = crate::pipeline::Profile::start();
        let buf = self.process_uncorrected(engine, half_size, quality, bps)?;
        prof.mark("decode");
        let buf = match self.lens_correction() {
            Some(corr) if buf.channels == 3 => buf.with_lens_correction(corr),
            _ => buf,
        };
        prof.mark("file_lens");
        prof.finish_as("raw_process");
        Ok(buf)
    }

    /// Exposure the camera adds for its own rendering of this photo, in EV (see
    /// [`crate::fuji::baseline`]). `OMASTUDIO_BASELINE_EXPOSURE=off` ignores it.
    pub fn baseline_exposure(&self) -> f32 {
        crate::fuji::baseline::exposure(self, None)
    }

    /// Same as [`RawImage::baseline_exposure`], measured on a development the caller has.
    pub fn baseline_exposure_from(&self, decoded: &ProcessedBuffer) -> f32 {
        crate::fuji::baseline::exposure(self, Some(decoded))
    }

    /// Lens corrections recorded in the file, if any and not turned off.
    pub fn lens_correction(&self) -> Option<&lens::RadialCorrection> {
        if !matches!(self.backend, RawBackend::LibRaw(_))
            || std::env::var("OMASTUDIO_LENS_CORRECTION").is_ok_and(|v| v == "off" || v == "0")
        {
            return None;
        }
        // Medium format raws are TIFF-based too but carry no DNG opcodes; their lens
        // corrections run in develop_own (medium_format::lens)
        if crate::medium_format::is_medium_format(&self.path) {
            return None;
        }
        self.lens.get_or_init(|| crate::fuji::lens::read(&self.path).or_else(|| dng::read_corrections(&self.path))).as_ref()
    }

    fn process_uncorrected(
        &self,
        engine: DemosaicEngine,
        half_size: bool,
        quality: i32,
        bps: i32,
    ) -> Result<ProcessedBuffer, String> {
        if engine == DemosaicEngine::Own
            && bps == 16
            && let Some(buf) = self.develop_own(half_size)
        {
            return Ok(buf);
        }
        match &self.backend {
            RawBackend::Raster { img } => {
                if let image::DynamicImage::ImageRgb32F(f32_img) = img {
                    let (w, h, raw_f32) = if half_size && f32_img.width() > 2 && f32_img.height() > 2 {
                        downsample_rgb32f_half(f32_img)
                    } else {
                        (f32_img.width(), f32_img.height(), f32_img.as_raw().clone())
                    };
                    if bps == 16 {
                        let data_size = raw_f32.len() * 4;
                        return Ok(ProcessedBuffer {
                            storage: BufferStorage::OwnedF32(raw_f32),
                            width: w,
                            height: h,
                            channels: 3,
                            bits_per_sample: 32,
                            data_size,
                            transfer: Transfer::srgb(),
                        });
                    }
                    let srgb = Transfer::srgb();
                    let raw_vec: Vec<u8> = raw_f32
                        .into_iter()
                        .map(|v| (srgb.encode(v.max(0.0)).clamp(0.0, 1.0) * 255.0).round() as u8)
                        .collect();
                    let data_size = raw_vec.len();
                    return Ok(ProcessedBuffer {
                        storage: BufferStorage::OwnedU8(raw_vec),
                        width: w,
                        height: h,
                        channels: 3,
                        bits_per_sample: 8,
                        data_size,
                        transfer: Transfer::srgb(),
                    });
                }

                let target_img = if half_size {
                    let w = (img.width() / 2).max(1);
                    let h = (img.height() / 2).max(1);
                    img.resize_exact(w, h, image::imageops::FilterType::Triangle)
                } else {
                    img.clone()
                };

                let w = target_img.width();
                let h = target_img.height();
                let channels = 3u32;

                if bps == 16 {
                    // 16-bit buffers are linear light: undo the file's sRGB curve.
                    let srgb = Transfer::srgb();
                    let lut: Vec<u16> = (0..=u16::MAX)
                        .map(|v| (srgb.decode(v as f32 / 65535.0) * 65535.0).round().clamp(0.0, 65535.0) as u16)
                        .collect();
                    let mut raw_u16 = target_img.to_rgb16().into_raw();
                    for v in raw_u16.iter_mut() {
                        *v = lut[*v as usize];
                    }
                    let data_size = raw_u16.len() * 2;
                    Ok(ProcessedBuffer {
                        storage: BufferStorage::OwnedU16(raw_u16),
                        width: w,
                        height: h,
                        channels,
                        bits_per_sample: 16,
                        data_size,
                        transfer: Transfer::srgb(),
                    })
                } else {
                    let rgb8 = target_img.to_rgb8();
                    let raw_vec = rgb8.into_raw();
                    let data_size = raw_vec.len();
                    Ok(ProcessedBuffer {
                        storage: BufferStorage::OwnedU8(raw_vec),
                        width: w,
                        height: h,
                        channels,
                        bits_per_sample: 8,
                        data_size,
                        transfer: Transfer::srgb(),
                    })
                }
            }
            RawBackend::LibRaw(handle) => {
                let mut out_w = 0;
                let mut out_h = 0;
                let mut out_colors = 0;
                let mut out_size: usize = 0;

                // 16-bit decodes are linear light; the pipeline applies the space's curve after
                // white balance and exposure. 8-bit decodes keep LibRaw's encoded output.
                let space = self.output_space.get();
                let (code, power, slope) = space.libraw_params();
                let (power, slope) = if bps == 16 { (1.0, 1.0) } else { (power, slope) };
                // SAFETY: handle is a valid open LibRaw handle owned by self
                if unsafe { omaraw_set_output_space(*handle, code, power, slope) } != 0 {
                    return Err("Failed to configure RAW output space".to_string());
                }

                let hs = if half_size { 1 } else { 0 };
                // SAFETY: handle is valid, all output pointers point to stack variables
                let ptr = unsafe {
                    omaraw_process_image(
                        *handle,
                        hs,
                        quality,
                        bps,
                        &mut out_w,
                        &mut out_h,
                        &mut out_colors,
                        &mut out_size,
                    )
                };

                if ptr.is_null() {
                    return Err("Failed to process RAW image".to_string());
                }
                if out_size == 0 || out_w <= 0 || out_h <= 0 || out_colors <= 0 {
                    // SAFETY: ptr is non-null and was allocated by omaraw_process_image via malloc.
                    unsafe { omaraw_free_image(ptr) };
                    return Err("Failed to process RAW image: invalid dimensions".to_string());
                }

                let buf = ProcessedBuffer {
                    storage: BufferStorage::LibRaw(ptr),
                    width: out_w as u32,
                    height: out_h as u32,
                    channels: out_colors as u32,
                    bits_per_sample: if bps == 16 { 16 } else { 8 },
                    data_size: out_size,
                    transfer: space.transfer(),
                };

                match buf.channels {
                    3 => Ok(buf),
                    // Monochrome sensors (Leica Monochrom, some DNGs) decode to 1 channel; the
                    // whole pipeline assumes interleaved RGB, so replicate the sample.
                    1 => Ok(buf.expand_gray_to_rgb()),
                    n => Err(format!("Unsupported channel count from decoder: {}", n)),
                }
            }
        }
    }

    /// Black-subtracted, white-balanced sensor data of a plain 3-colour CFA (Bayer or
    /// X-Trans), or None for other sensors and raster files.
    pub fn cfa_frame(&self) -> Option<develop::CfaFrame> {
        let RawBackend::LibRaw(handle) = &self.backend else {
            return None;
        };
        // SAFETY: COmaRawCfaInfo is plain old data; all-zero is a valid value
        let mut info: COmaRawCfaInfo = unsafe { std::mem::zeroed() };
        // SAFETY: handle is a valid open LibRaw handle owned by self; info is a valid pointer
        let raw = unsafe { omaraw_unpack_cfa(*handle, &mut info) };
        // Medium format raws keep dark border photosites inside LibRaw's visible area;
        // the file's own crop (3FR DefaultCrop) says which part is image
        if let Some(crop) = crate::medium_format::develop_crop(&self.path) {
            apply_crop(&mut info, crop);
        }
        // SAFETY: the shim returns the handle's raw plane (raw_pitch * raw_height values),
        // which stays valid while self (and so the handle) is alive
        unsafe { develop::CfaFrame::from_libraw(raw, &info) }
    }

    /// Monochrome or linear (already demosaiced) sensor data, or None for mosaic
    /// sensors and raster files.
    pub fn linear_frame(&self) -> Option<develop::LinearFrame> {
        let RawBackend::LibRaw(handle) = &self.backend else {
            return None;
        };
        // SAFETY: COmaRawCfaInfo is plain old data; all-zero is a valid value
        let mut info: COmaRawCfaInfo = unsafe { std::mem::zeroed() };
        let mut stride = 0;
        // SAFETY: handle is a valid open LibRaw handle owned by self; pointers are valid
        let raw = unsafe { omaraw_unpack_linear(*handle, &mut info, &mut stride) };
        // SAFETY: the shim returns the handle's pixel plane (raw_pitch * raw_height * stride
        // values), which stays valid while self (and so the handle) is alive
        unsafe { develop::LinearFrame::from_libraw(raw, &info, stride.max(0) as usize) }
    }

    fn develop_own(&self, half_size: bool) -> Option<ProcessedBuffer> {
        let mut prof = crate::pipeline::Profile::start();
        let Some(frame) = self.cfa_frame() else {
            return self.develop_linear(half_size);
        };
        prof.mark("unpack");
        // Binning an X-Trans sensor gives a 1/3-size preview; LibRaw's half-size decode
        // is larger and renders the same colours, so previews keep using it
        if half_size && matches!(frame.pattern, demosaic::CfaPattern::XTrans(_)) {
            return None;
        }
        let space = self.output_space.get();
        let flip = frame.flip;
        self.developed_flip.set(flip);
        let (mut data, width, height) = frame.develop(space, half_size);
        prof.mark("develop");
        if let Ok(meta) = self.get_metadata() {
            crate::medium_format::lens::correct_developed(&self.path, &meta.lens, meta.focal_length, meta.aperture, &mut data, width as usize, height as usize, flip);
        }
        prof.mark("mf_lens");
        prof.finish_as("develop_own");
        let data_size = data.len() * 2;
        Some(ProcessedBuffer {
            storage: BufferStorage::OwnedU16(data),
            width,
            height,
            channels: 3,
            bits_per_sample: 16,
            data_size,
            // Linear data; the pipeline encodes it with the output space's curve
            transfer: space.transfer(),
        })
    }

    fn develop_linear(&self, half_size: bool) -> Option<ProcessedBuffer> {
        let frame = self.linear_frame()?;
        let space = self.output_space.get();
        self.developed_flip.set(frame.flip);
        let (data, width, height) = frame.develop(space, half_size);
        let data_size = data.len() * 2;
        Some(ProcessedBuffer {
            storage: BufferStorage::OwnedU16(data),
            width,
            height,
            channels: 3,
            bits_per_sample: 16,
            data_size,
            transfer: space.transfer(),
        })
    }

    /// Selects the RGB output space for the next decode. Only LibRaw sources can be
    /// converted; raster sources stay sRGB and return false.
    pub fn set_output_space(&self, space: OutputColorSpace) -> bool {
        match &self.backend {
            RawBackend::LibRaw(_) => {
                self.output_space.set(space);
                true
            }
            RawBackend::Raster { .. } => space == OutputColorSpace::Srgb,
        }
    }

    pub fn process_preview(&self, half_size: bool) -> Result<ProcessedBuffer, String> {
        self.process_custom(half_size, 0, 8)
    }

    pub fn process_preview_16(&self, half_size: bool) -> Result<ProcessedBuffer, String> {
        self.process_custom(half_size, 0, 16)
    }

    pub fn process_full(&self, quality: i32) -> Result<ProcessedBuffer, String> {
        self.process_custom(false, quality, 8)
    }

    pub fn process_full_16(&self, quality: i32) -> Result<ProcessedBuffer, String> {
        self.process_custom(false, quality, 16)
    }
}

impl Drop for RawImage {
    fn drop(&mut self) {
        if let RawBackend::LibRaw(handle) = self.backend
            && !handle.is_null()
        {
            // SAFETY: handle was opened by omaraw_open and is cleanly released here
            unsafe {
                omaraw_close(handle);
            }
        }
    }
}

impl RawImage {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Rotation (LibRaw `flip`) the last own-pipeline develop applied.
    pub fn developed_flip(&self) -> i32 {
        self.developed_flip.get()
    }
}

/// Narrows the developed area to `crop` (raw plane coordinates). The CFA pattern is
/// re-based when the new origin is not on a pattern boundary. A crop that does not fit
/// the raw plane is ignored.
fn apply_crop(info: &mut COmaRawCfaInfo, crop: crate::medium_format::Rect) {
    let (x, y, w, h) = (crop.x as i64, crop.y as i64, crop.width as i64, crop.height as i64);
    if w < 16 || h < 16 || x + w > info.raw_pitch.min(info.raw_width) as i64 || y + h > info.raw_height as i64 {
        return;
    }
    let dy = y - info.top_margin as i64;
    let dx = x - info.left_margin as i64;
    if info.filters == 9 {
        let old = info.xtrans;
        for (r, row) in info.xtrans.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = old[(r as i64 + dy).rem_euclid(6) as usize][(c as i64 + dx).rem_euclid(6) as usize];
            }
        }
    } else if info.filters > 1000 {
        info.filters = crate::medium_format::shift_bayer_filters(info.filters, dy.rem_euclid(8) as usize, dx.rem_euclid(2) as usize);
    } else {
        return;
    }
    info.top_margin = y as i32;
    info.left_margin = x as i32;
    info.width = w as i32;
    info.height = h as i32;
}

/// 2×2 scene-linear box downsampler for unclipped float HDR previews (never clamps `> 1.0`).
fn downsample_rgb32f_half(img: &image::Rgb32FImage) -> (u32, u32, Vec<f32>) {
    let (sw, sh) = (img.width() as usize, img.height() as usize);
    let (dw, dh) = ((sw / 2).max(1), (sh / 2).max(1));
    let src = img.as_raw();
    let mut out = vec![0.0f32; dw * dh * 3];
    for y in 0..dh {
        let sy0 = (y * 2).min(sh - 1);
        let sy1 = (sy0 + 1).min(sh - 1);
        for x in 0..dw {
            let sx0 = (x * 2).min(sw - 1);
            let sx1 = (sx0 + 1).min(sw - 1);
            let dst = (y * dw + x) * 3;
            let p00 = (sy0 * sw + sx0) * 3;
            let p10 = (sy0 * sw + sx1) * 3;
            let p01 = (sy1 * sw + sx0) * 3;
            let p11 = (sy1 * sw + sx1) * 3;
            for c in 0..3 {
                out[dst + c] = 0.25 * (src[p00 + c] + src[p10 + c] + src[p01 + c] + src[p11 + c]);
            }
        }
    }
    (dw as u32, dh as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    struct CleanupDir(PathBuf);
    impl Drop for CleanupDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn unique_test_dir(tag: &str) -> CleanupDir {
        let dir = std::env::temp_dir().join(format!("omastudio_raw_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        CleanupDir(dir)
    }

    #[test]
    fn open_from_file_decodes_png_and_jpeg_via_extensionless_fd() {
        let tmp = unique_test_dir("d03_raster");
        let img = image::RgbImage::from_pixel(16, 12, image::Rgb([40, 140, 220]));

        let png_path = tmp.0.join("sample.png");
        img.save_with_format(&png_path, image::ImageFormat::Png).unwrap();
        let png_file = std::fs::File::open(&png_path).unwrap();
        let raw_png = RawImage::open_from_file(&png_file).expect("open_from_file must decode PNG FD");
        drop(png_file);
        let meta = raw_png.get_metadata().unwrap();
        assert_eq!((meta.width, meta.height), (16, 12));
        let buf = raw_png.process_custom(false, 0, 8).unwrap();
        assert_eq!((buf.width, buf.height, buf.channels), (16, 12, 3));
        assert_eq!(buf.as_slice().len(), 16 * 12 * 3);
        assert_eq!(&buf.as_slice()[..3], &[40, 140, 220]);

        let jpg_path = tmp.0.join("sample.jpg");
        img.save_with_format(&jpg_path, image::ImageFormat::Jpeg).unwrap();
        let jpg_file = std::fs::File::open(&jpg_path).unwrap();
        let raw_jpg = RawImage::open_from_file(&jpg_file).expect("open_from_file must decode JPEG FD");
        drop(jpg_file);
        let jmeta = raw_jpg.get_metadata().unwrap();
        assert_eq!((jmeta.width, jmeta.height), (16, 12));
        let jbuf = raw_jpg.process_custom(false, 0, 8).unwrap();
        assert_eq!((jbuf.width, jbuf.height, jbuf.channels), (16, 12, 3));
        assert_eq!(jbuf.as_slice().len(), 16 * 12 * 3);
        assert!(jbuf.as_slice()[0].abs_diff(40) <= 10);
        assert!(jbuf.as_slice()[1].abs_diff(140) <= 10);
        assert!(jbuf.as_slice()[2].abs_diff(220) <= 10);
    }

    #[test]
    fn open_from_file_rejects_corrupt_and_directory_fds() {
        let tmp = unique_test_dir("d03_err");
        let corrupt_path = tmp.0.join("corrupt.bin");
        std::fs::write(&corrupt_path, b"not an image").unwrap();
        let corrupt_file = std::fs::File::open(&corrupt_path).unwrap();
        assert!(RawImage::open_from_file(&corrupt_file).is_err());

        let dir_file = std::fs::File::open(&tmp.0).unwrap();
        let err = RawImage::open_from_file(&dir_file)
            .err()
            .expect("directory FD must be rejected");
        assert!(err.contains("not a regular file"), "unexpected error: {err}");
    }

    #[test]
    fn path_to_cstring_preserves_non_utf8_bytes_and_rejects_nul() {
        let raw_bytes = b"/tmp/dir_\xfe/photo_\xff.raf";
        let path = Path::new(OsStr::from_bytes(raw_bytes));
        let cstr = path_to_cstring(path).expect("non-UTF-8 Unix path must convert losslessly");
        assert_eq!(cstr.as_bytes(), raw_bytes);

        let nul_path = Path::new(OsStr::from_bytes(b"/tmp/bad\0name.raf"));
        assert!(path_to_cstring(nul_path).is_err());
    }

    #[test]
    fn open_decodes_real_non_utf8_linear_dng_via_libraw_ffi() {
        let tmp = unique_test_dir("d15_nonutf8");
        let dng_path = tmp.0.join(OsStr::from_bytes(b"nonutf8_\xff_grey.dng"));
        let (w, h) = (64usize, 48usize);
        let rgb = vec![16384u16; w * h * 3];
        let info = dng::DngInfo {
            make: "FUJIFILM",
            model: "GFX100S",
            unique_model: "FUJIFILM GFX100S Test",
            orientation: 1,
            color_matrix: [
                [1.7167, -0.3557, -0.2534],
                [-0.6667, 1.6165, 0.0158],
                [0.0176, -0.0428, 0.9421],
            ],
            lens: None,
        };
        dng::write_linear_rgb(&dng_path, &rgb, w, h, &info).unwrap();
        let img = RawImage::open(&dng_path).expect("non-UTF-8 linear DNG must open via LibRaw FFI");
        assert!(img.linear_frame().is_some());
        let buf = img.process_custom(false, 0, 16).unwrap();
        assert_eq!((buf.width, buf.height, buf.channels), (w as u32, h as u32, 3));
    }
}
