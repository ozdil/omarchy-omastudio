//! Non-RAW images: JPEG, PNG, WebP, TIFF (8/16-bit and float), HEIF/HEIC, AVIF,
//! JPEG XL, OpenEXR, Radiance HDR and PNM.
//!
//! Everything is returned the way the raster pipeline expects it: sRGB-encoded RGB.
//! An embedded ICC profile is converted to sRGB with Little CMS, and float images
//! (scene-linear EXR, HDR, float TIFF) are encoded with the sRGB curve. HEIF, AVIF
//! and JPEG XL are decoded by their reference tools (libheif, libavif, libjxl) into
//! a 16-bit PNG in a private temporary directory.

use crate::icc::{self, RenderingIntent};
use crate::raw::OutputColorSpace;
use crate::security::{TempDirGuard, run_bounded_command, secure_command_with_mem_limit};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::path::Path;
use std::time::Duration;

pub use crate::raw::RASTER_EXTENSIONS;

/// Largest memory an external decoder may use.
const DECODER_MEMORY: u64 = 4 * 1024 * 1024 * 1024;

pub fn is_raster(path: &Path) -> bool {
    extension(path).is_some_and(|e| RASTER_EXTENSIONS.contains(&e.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase())
}

/// Decodes a raster image to sRGB-encoded RGB (8-bit stays 8-bit when no conversion
/// is needed, everything else becomes 16-bit).
pub fn decode(path: &Path) -> Result<DynamicImage, String> {
    match extension(path).as_deref() {
        Some("heic" | "heif" | "hif") => via_png(path, &["heif-dec", "heif-convert"], |tool, src, dst| {
            let mut cmd = secure_command_with_mem_limit(tool, Some(DECODER_MEMORY));
            cmd.arg("--").arg(src).arg(dst);
            cmd
        }),
        Some("avif") => via_png(path, &["avifdec"], |tool, src, dst| {
            let mut cmd = secure_command_with_mem_limit(tool, Some(DECODER_MEMORY));
            cmd.arg("-d").arg("16").arg("--").arg(src).arg(dst);
            cmd
        }),
        Some("jxl") => via_png(path, &["djxl"], |tool, src, dst| {
            let mut cmd = secure_command_with_mem_limit(tool, Some(DECODER_MEMORY));
            cmd.arg("--").arg(src).arg(dst);
            cmd
        }),
        _ => decode_with_image(path),
    }
}

fn create_decode_temp_dir(parent: &Path) -> Result<TempDirGuard, String> {
    TempDirGuard::create_private(parent, "omastudio-decode")
        .map_err(|e| format!("Could not create a temporary directory: {}", e))
}

/// Runs the first available external decoder into a temporary PNG and reads it.
fn via_png(
    path: &Path,
    tools: &[&str],
    build: impl Fn(&str, &Path, &Path) -> std::process::Command,
) -> Result<DynamicImage, String> {
    let dir = create_decode_temp_dir(&crate::paths::app_cache_dir())?;
    let out = dir.path().join("decoded.png");
    let mut last_err = String::new();
    for tool in tools {
        match run_bounded_command(build(tool, path, &out), Duration::from_secs(120)) {
            Ok((0, _, _)) if out.exists() => return decode_with_image(&out),
            Ok((code, _, stderr)) => {
                last_err = format!("{} failed ({}): {}", tool, code, String::from_utf8_lossy(&stderr).trim())
            }
            Err(e) => last_err = format!("could not run {} (is it installed?): {}", tool, e),
        }
    }
    Err(format!("Could not decode {}: {}", path.display(), last_err))
}

pub(super) fn decode_with_image(path: &Path) -> Result<DynamicImage, String> {
    let reader = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("Failed to open image {}: {}", path.display(), e))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Failed to read image {}: {}", path.display(), e))?;
    let icc = decoder.icc_profile().ok().flatten();
    let img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Failed to decode image {}: {}", path.display(), e))?;
    Ok(to_srgb(img, icc.as_deref()))
}

/// Preserves scene-linear float images (EXR, HDR, float TIFF) as unclipped non-negative
/// `ImageRgb32F` (so > 1.0 HDR highlight headroom survives into exposure & HDR export, `BUG-BE-18`),
/// and converts embedded non-sRGB ICC profiles on integer and float rasters to sRGB.
pub fn to_srgb(img: DynamicImage, icc: Option<&[u8]>) -> DynamicImage {
    let is_float = matches!(img, DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_));
    if is_float {
        let mut rgb = img.to_rgb32f();
        for v in rgb.as_mut() {
            *v = if v.is_finite() && *v > 0.0 { *v } else { 0.0 };
        }
        if let Some(bytes) = icc
            && let Ok(profile) = lcms2::Profile::new_icc(bytes)
            && profile.color_space() == lcms2::ColorSpaceSignature::RgbData
        {
            let desc = profile
                .info(lcms2::InfoType::Description, lcms2::Locale::none())
                .unwrap_or_default()
                .to_lowercase();
            let is_linear_srgb = desc.contains("linear rec.709") || desc.contains("linear srgb") || desc.contains("scrgb");
            if !is_linear_srgb {
                let dst = icc::linear_profile(OutputColorSpace::Srgb);
                if let Ok(t) = lcms2::Transform::<[f32; 3], [f32; 3]>::new(
                    &profile,
                    lcms2::PixelFormat::RGB_FLT,
                    &dst,
                    lcms2::PixelFormat::RGB_FLT,
                    RenderingIntent::RelativeColorimetric.into(),
                ) {
                    let (pixels, _) = rgb.as_mut().as_chunks_mut::<3>();
                    t.transform_in_place(pixels);
                    for v in rgb.as_mut() {
                        *v = if v.is_finite() && *v > 0.0 { *v } else { 0.0 };
                    }
                }
            }
        }
        return DynamicImage::ImageRgb32F(rgb);
    }
    let Some(bytes) = icc else { return img };
    let Ok(profile) = lcms2::Profile::new_icc(bytes) else { return img };
    let description = profile
        .info(lcms2::InfoType::Description, lcms2::Locale::none())
        .unwrap_or_default()
        .to_lowercase();
    let is_standard_srgb = description.contains("srgb")
        && !description.contains("linear")
        && !description.contains("scrgb");
    let srgb = icc::builtin_profile(OutputColorSpace::Srgb);
    match profile.color_space() {
        lcms2::ColorSpaceSignature::RgbData => {
            if is_standard_srgb {
                return img;
            }
            let mut rgb = img.to_rgb16();
            if icc::convert_rgb16(&mut rgb, &profile, &srgb, RenderingIntent::RelativeColorimetric).is_err() {
                return img;
            }
            DynamicImage::ImageRgb16(rgb)
        }
        lcms2::ColorSpaceSignature::GrayData => {
            let gray = img.to_luma16();
            let (w, h) = gray.dimensions();
            let src_px: Vec<u16> = gray.into_raw();
            let mut dst_px = vec![[0u16; 3]; src_px.len()];
            let Ok(t) = lcms2::Transform::new(
                &profile,
                lcms2::PixelFormat::GRAY_16,
                &srgb,
                lcms2::PixelFormat::RGB_16,
                RenderingIntent::RelativeColorimetric.into(),
            ) else {
                return img;
            };
            t.transform_pixels(&src_px, &mut dst_px);
            let flat: Vec<u16> = dst_px.into_iter().flatten().collect();
            image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(w, h, flat)
                .map(DynamicImage::ImageRgb16)
                .unwrap_or(img)
        }
        lcms2::ColorSpaceSignature::CmykData => {
            // DynamicImage has already converted CMYK raster decoding to RGBA/RGB when loaded
            // via the `image` crate, so skip double-transforming RGB pixels as CMYK bytes.
            img
        }
        _ => img,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_images_preserve_hdr_headroom_unclipped() {
        let img = image::Rgb32FImage::from_pixel(2, 2, image::Rgb([-0.5, 0.214, 4.0]));
        let out = to_srgb(DynamicImage::ImageRgb32F(img), None);
        let DynamicImage::ImageRgb32F(rgb) = out else {
            panic!("expected unclipped ImageRgb32F");
        };
        let p = rgb.get_pixel(0, 0);
        assert_eq!(p[0], 0.0, "negative values sanitize to 0.0");
        assert!((p[1] - 0.214).abs() < 1e-6);
        assert!((p[2] - 4.0).abs() < 1e-6, "HDR > 1.0 highlight headroom must survive unclipped");
    }

    #[test]
    fn wide_gamut_profiles_are_converted_to_srgb() {
        let icc = icc::builtin_profile(OutputColorSpace::ProPhotoRgb).icc().unwrap();
        let img = image::RgbImage::from_pixel(1, 1, image::Rgb([40, 160, 40]));
        let out = to_srgb(DynamicImage::ImageRgb8(img.clone()), Some(&icc)).to_rgb16();
        // ProPhoto green is far more saturated than sRGB can show: red drops to 0
        assert!(out.get_pixel(0, 0)[0] < 2000, "{:?}", out.get_pixel(0, 0));
        // An sRGB profile leaves the pixels alone
        let srgb = icc::builtin_profile(OutputColorSpace::Srgb).icc().unwrap();
        assert!(matches!(to_srgb(DynamicImage::ImageRgb8(img), Some(&srgb)), DynamicImage::ImageRgb8(_)));
    }

    #[test]
    fn extensions() {
        assert!(is_raster(Path::new("a/IMG_0001.HEIC")));
        assert!(is_raster(Path::new("x.jxl")));
        assert!(!is_raster(Path::new("x.raf")));
    }

    #[test]
    fn concurrent_decode_temp_dirs_are_unique_private_and_cleaned_up() {
        use std::collections::HashSet;
        use std::os::unix::fs::PermissionsExt;
        use std::path::PathBuf;
        use std::sync::{Arc, Barrier};

        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let parent = std::env::temp_dir().join(format!("omastudio_raster_d13_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&parent).unwrap();
        let _cleanup = Cleanup(parent.clone());

        let n = 32usize;
        let barrier = Arc::new(Barrier::new(n));
        let mut handles = Vec::with_capacity(n);
        for _ in 0..n {
            let p = parent.clone();
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                let guard = create_decode_temp_dir(&p).expect("TempDirGuard creation must succeed");
                assert!(guard.path().is_dir());
                let mode = std::fs::metadata(guard.path()).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o700, "decode temp dir must be 0700");
                std::fs::write(guard.path().join("probe.txt"), b"ok").unwrap();
                guard
            }));
        }

        let guards: Vec<TempDirGuard> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let paths: Vec<PathBuf> = guards.iter().map(|g| g.path().to_path_buf()).collect();
        let unique: HashSet<&PathBuf> = paths.iter().collect();
        assert_eq!(unique.len(), n, "all concurrent decode temp dirs must be unique");

        drop(guards);
        for p in &paths {
            assert!(!p.exists(), "dropped TempDirGuard must remove {}", p.display());
        }
    }
}
