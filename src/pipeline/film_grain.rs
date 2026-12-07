//! Photochemical Silver-Halide Film Grain Engine
//!
//! Simulates realistic analog film grain:
//! - Luminance-dependent grain distribution (strongest in Zone V-VI midtones, decaying in deep shadows and highlights).
//! - Adjustable grain size (coarseness) and roughness (organic clumping).
//! - High-speed deterministic PRNG per-pixel to ensure reproducibility without memory allocations.

use rayon::prelude::*;

/// Fast deterministic hash to generate pseudo-random float in [-1.0, 1.0] from pixel coordinate and seed
#[inline(always)]
fn hash_noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut n = (x.wrapping_mul(374761393))
        ^ (y.wrapping_mul(668265263))
        ^ (seed.wrapping_mul(314159265));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    let f = (n & 0x007FFFFF) as f32 / 8388607.0; // 0.0 to 1.0
    f * 2.0 - 1.0
}

/// Applies photochemical film grain to an f32 RGB image buffer in-place
pub fn apply_film_grain(
    buffer: &mut [f32],
    width: u32,
    height: u32,
    amount: f32,    // 0.0 to 100.0 (Default: 0.0)
    size: f32,      // 1.0 to 3.0 (Default: 1.0)
    roughness: f32, // 0.0 to 100.0 (Default: 50.0)
) {
    let Some(expected) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
    else {
        return;
    };
    if expected == 0 || buffer.len() < expected {
        return;
    }
    apply_film_grain_window(&mut buffer[..expected], width, 0, 0, amount, size, roughness, 1.0);
}

/// [`apply_film_grain`] for a window of the image whose top-left pixel is image pixel
/// (`first_col`, `first_row`), so the grain pattern is the same as when the whole
/// image is processed at once. `scale` is the frame's size relative to the
/// preview's (see [`crate::pipeline::REFERENCE_EDGE`]): the grain covers the same part
/// of the photo in the preview and in the full-size export.
#[allow(clippy::too_many_arguments)]
pub fn apply_film_grain_window(
    buffer: &mut [f32],
    width: u32,
    first_col: u32,
    first_row: u32,
    amount: f32,
    size: f32,
    roughness: f32,
    scale: f32,
) {
    if !amount.is_finite() || amount <= 0.001 || width == 0 {
        return;
    }

    let w = width as usize;
    let Some(row_stride) = w.checked_mul(3) else {
        return;
    };
    if buffer.len() < row_stride {
        return;
    }
    let amount = amount.clamp(0.0, 100.0);
    let size = if size.is_finite() { size.clamp(1.0, 3.0) } else { 1.0 };
    let roughness = if roughness.is_finite() { roughness.clamp(0.0, 100.0) } else { 50.0 };
    let scale = if scale.is_finite() { scale.clamp(0.25, 1024.0) } else { 1.0 };
    let norm_amount = (amount / 100.0) * 0.12; // Scaled to photographic realistic contrast
    let step = (size * scale).max(1.0);
    let fine_step = scale.max(1.0);
    let rough_weight = roughness / 100.0;

    buffer
        .par_chunks_exact_mut(row_stride)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let y = first_row.wrapping_add(y_idx as u32);
            let sample_y = (y as f32 / step) as u32;
            let fine_y = (y as f32 / fine_step) as u32;

            for x in 0..w {
                let px = x * 3;
                let gx = first_col.wrapping_add(x as u32);
                let sample_x = (gx as f32 / step) as u32;

                let r = row[px];
                let g = row[px + 1];
                let b = row[px + 2];

                // Relative Photometric Luminance (Rec.709)
                let luma_raw = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let luma = if luma_raw.is_finite() { luma_raw.clamp(0.0, 1.0) } else { 0.0 };

                // Physical Silver-Halide grain bell curve:
                // Peak grain visibility around 18% gray (Zone V ~ 0.40 - 0.50 linear),
                // rapidly tapering off at pure black (0.0) and specular highlights (1.0).
                let luma_response = (4.0 * luma * (1.0 - luma)).powf(1.15).max(0.0);

                // Multi-scale noise: Base grain + Fine particulate roughness
                let n1 = hash_noise(sample_x, sample_y, 42);
                let n2 = hash_noise((gx as f32 / fine_step) as u32, fine_y, 1337);
                let combined_noise = n1 * (1.0 - rough_weight * 0.4) + n2 * (rough_weight * 0.4);

                let delta = combined_noise * norm_amount * luma_response;

                // Additive grain in linear space
                row[px] = (r + delta).max(0.0);
                row[px + 1] = (g + delta).max(0.0);
                row[px + 2] = (b + delta).max(0.0);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_film_grain_zero_amount() {
        let mut buf = vec![0.5f32; 100 * 3];
        let copy = buf.clone();
        apply_film_grain(&mut buf, 10, 10, 0.0, 1.0, 50.0);
        assert_eq!(buf, copy);
    }

    #[test]
    fn test_film_grain_preserves_pure_black_and_white() {
        let mut buf = vec![
            0.0, 0.0, 0.0, // Pure black
            1.0, 1.0, 1.0, // Pure white
            0.5, 0.5, 0.5, // Mid gray
        ];
        apply_film_grain(&mut buf, 3, 1, 50.0, 1.0, 50.0);

        // Black (luma=0) has zero luma_response -> unchanged
        assert_eq!(buf[0], 0.0);
        assert_eq!(buf[1], 0.0);
        assert_eq!(buf[2], 0.0);

        // White (luma=1) has zero luma_response -> unchanged
        assert_eq!(buf[3], 1.0);
        assert_eq!(buf[4], 1.0);
        assert_eq!(buf[5], 1.0);

        // Mid gray should have received grain
        assert!((buf[6] - 0.5).abs() > 0.0001);
    }

    #[test]
    fn apply_film_grain_window_guards_coord_overflow_invalid_dims_and_non_finite() {
        // u32::MAX origin must wrap cleanly without overflowing debug addition checks.
        let mut buf = vec![0.5f32; 4 * 4 * 3];
        apply_film_grain_window(&mut buf, 4, u32::MAX, u32::MAX, 50.0, 1.5, 50.0, 1.0);
        assert!(buf.iter().all(|v| v.is_finite() && *v >= 0.0));

        // Zero width, zero height, short buffer, oversized trailing floats, and non-finite args.
        let mut short = vec![0.5f32; 5];
        apply_film_grain_window(&mut short, 0, 0, 0, 50.0, 1.0, 50.0, 1.0);
        apply_film_grain_window(&mut short, 4, 0, 0, 50.0, 1.0, 50.0, 1.0);
        apply_film_grain(&mut short, 1, 0, 50.0, 1.0, 50.0);
        assert_eq!(short, vec![0.5f32; 5]);

        let mut trailing = vec![0.5f32; 4 * 4 * 3 + 2];
        apply_film_grain_window(&mut trailing, 4, 0, 0, 50.0, f32::NAN, f32::NAN, f32::NAN);
        assert!(trailing.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert_eq!(&trailing[4 * 4 * 3..], &[0.5, 0.5]);

        let before = trailing.clone();
        apply_film_grain_window(&mut trailing, 4, 0, 0, f32::NAN, 1.0, 50.0, 1.0);
        apply_film_grain_window(&mut trailing, 4, 0, 0, f32::INFINITY, 1.0, 50.0, 1.0);
        assert_eq!(trailing, before);
    }

    #[test]
    fn apply_film_grain_enforces_height_bounds_and_preserves_trailing_rows() {
        // Oversized 4x5x3 buffer called with height=4 must grain rows 0..4 and leave row 5 untouched.
        let mut oversized = vec![0.5f32; 4 * 5 * 3];
        apply_film_grain(&mut oversized, 4, 4, 80.0, 1.5, 50.0);
        assert!(oversized.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(oversized[..4 * 4 * 3].iter().any(|&v| (v - 0.5).abs() > 1e-4));
        assert_eq!(&oversized[4 * 4 * 3..], &[0.5f32; 12], "trailing row 5 must remain unmodified");

        // Short 4x2x3 buffer with larger height or u32::MAX must remain completely unmodified.
        let mut short_rows = vec![0.5f32; 4 * 2 * 3];
        apply_film_grain(&mut short_rows, 4, 10, 80.0, 1.5, 50.0);
        assert_eq!(short_rows, vec![0.5f32; 4 * 2 * 3]);
        apply_film_grain(&mut short_rows, 4, u32::MAX, 80.0, 1.5, 50.0);
        assert_eq!(short_rows, vec![0.5f32; 4 * 2 * 3]);
        apply_film_grain(&mut short_rows, u32::MAX, u32::MAX, 80.0, 1.5, 50.0);
        assert_eq!(short_rows, vec![0.5f32; 4 * 2 * 3]);

        // Extreme finite scale must stay finite without overflowing size * scale.
        let mut ext_scale = vec![0.5f32; 4 * 4 * 3];
        apply_film_grain_window(&mut ext_scale, 4, 0, 0, 80.0, 3.0, 50.0, 1e38);
        assert!(ext_scale.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
}
