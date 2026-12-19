pub mod aces;
pub mod color_grading;
pub mod curves;
pub mod detail;
pub mod film_grain;
pub mod film_sim;
pub mod histogram;
pub mod layers;
pub mod lut;
pub mod peaking;
pub mod presence;
pub mod retouch;
pub mod rgb_mixer;
pub mod skin_tone;
pub mod tone;
pub mod transfer;
pub mod white_balance;

use crate::recipe::Recipe;
use histogram::{compute_histogram_with_dimensions, compute_histogram_16_with_dimensions, HistogramData};
use rayon::prelude::*;
use transfer::Transfer;

/// Resolves active 3D LUT (built-in cinematic profile or external .cube file)
pub fn resolve_recipe_lut(recipe: &Recipe) -> Option<lut::Lut3D> {
    if let Some(ref path) = recipe.lut_path
        && !path.is_empty()
        && let Ok(l) = lut::read_cube_file(path)
    {
        return Some(l);
    }
    if let Some(ref name) = recipe.lut_name {
        match name.as_str() {
            "Kodak 2383" => Some(lut::Lut3D::kodak_2383()),
            "Teal & Orange" => Some(lut::Lut3D::teal_and_orange()),
            "Fuji Eterna" => Some(lut::Lut3D::fuji_eterna()),
            "Silver Nitrate" => Some(lut::Lut3D::silver_nitrate()),
            _ => None,
        }
    } else {
        None
    }
}

#[inline]
fn validate_buffer_dims(
    width: u32,
    height: u32,
    channels: u32,
    input_len: usize,
) -> Option<(usize, usize, usize, usize, usize)> {
    let w = width as usize;
    let h = height as usize;
    let ch = channels as usize;
    if w == 0 || h == 0 || ch < 3 {
        return None;
    }
    let num_pixels = w.checked_mul(h)?;
    num_pixels.checked_mul(3)?;
    let expected = num_pixels.checked_mul(ch)?;
    if input_len < expected {
        return None;
    }
    Some((w, h, ch, num_pixels, expected))
}

#[inline]
fn split_column(width: u32, split_ratio: f32) -> usize {
    let ratio = if split_ratio.is_finite() { split_ratio.clamp(0.0, 1.0) } else { 0.5 };
    ((width as f32) * ratio) as usize
}

#[inline]
fn finite_clamp(v: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { default }
}

#[inline]
fn safe_exp_factor(exposure: f32, baseline_exposure: f32) -> f32 {
    let e = finite_clamp(exposure, 0.0, -5.0, 5.0);
    let b = finite_clamp(baseline_exposure, 0.0, -6.0, 6.0);
    2.0f32.powf(e + b)
}

fn shape_is_finite_for_gpu(shape: &layers::MaskShape) -> bool {
    let in_unit = |v: f32| (0.0..=1.0).contains(&v);
    let in_coord = |v: f32| (-1e6..=1e6).contains(&v);
    match shape {
        layers::MaskShape::LinearGradient { start_x, start_y, end_x, end_y } => {
            [*start_x, *start_y, *end_x, *end_y].into_iter().all(in_coord)
        }
        layers::MaskShape::RadialGradient { center_x, center_y, radius_x, radius_y, feather } => {
            [*center_x, *center_y, *radius_x, *radius_y, *feather].into_iter().all(in_coord)
        }
        layers::MaskShape::LumaRange { min_luma, max_luma, falloff } => {
            [*min_luma, *max_luma, *falloff].into_iter().all(in_coord)
        }
        layers::MaskShape::ColorRange { r, g, b, range, feather } => {
            [*r, *g, *b, *range, *feather].into_iter().all(in_unit)
        }
        layers::MaskShape::Bitmap { .. } | layers::MaskShape::Brush { .. } => true,
    }
}

/// Returns `true` iff every scalar float read by GPU point/local/layer shaders is finite
/// and within its valid range, so out-of-range/non-finite direct library recipes fall back
/// cleanly to the sanitized CPU pipeline without producing NaN/Inf on GPU.
fn recipe_scalars_safe_for_gpu(r: &Recipe) -> bool {
    let in_100 = |v: f32| (-100.0..=100.0).contains(&v);
    let in_0_100 = |v: f32| (0.0..=100.0).contains(&v);
    let in_unit = |v: f32| (0.0..=1.0).contains(&v);
    let in_sym1 = |v: f32| (-1.0..=1.0).contains(&v);
    let in_sym2 = |v: f32| (-2.0..=2.0).contains(&v);

    (1500.0..=50000.0).contains(&r.wb_temperature)
        && (-150.0..=150.0).contains(&r.wb_tint)
        && (-5.0..=5.0).contains(&r.exposure)
        && (-6.0..=6.0).contains(&r.baseline_exposure)
        && in_100(r.contrast)
        && in_100(r.highlights)
        && in_100(r.shadows)
        && in_100(r.whites)
        && in_100(r.blacks)
        && in_100(r.texture)
        && in_100(r.clarity)
        && in_100(r.dehaze)
        && in_100(r.vibrance)
        && in_100(r.saturation)
        && in_100(r.curve_highlights)
        && in_100(r.curve_lights)
        && in_100(r.curve_darks)
        && in_100(r.curve_shadows)
        && r.hsl_hue.iter().all(|&v| in_100(v))
        && r.hsl_sat.iter().all(|&v| in_100(v))
        && r.hsl_lum.iter().all(|&v| in_100(v))
        && r.lift.iter().all(|&v| in_sym1(v))
        && in_sym1(r.lift_luma)
        && r.gamma.iter().all(|&v| in_sym1(v))
        && in_sym1(r.gamma_luma)
        && r.gain.iter().all(|&v| in_sym1(v))
        && in_sym1(r.gain_luma)
        && r.offset.iter().all(|&v| in_sym1(v))
        && in_sym1(r.offset_luma)
        && (0.05..=0.95).contains(&r.contrast_pivot)
        && in_100(r.color_boost)
        && in_100(r.midtone_detail)
        && in_unit(r.lut_intensity)
        && in_0_100(r.sharpness)
        && in_0_100(r.denoise_lum)
        && in_0_100(r.denoise_col)
        && in_100(r.vignette)
        && in_100(r.lens_distortion)
        && in_100(r.perspective_vertical)
        && in_100(r.perspective_horizontal)
        && (50.0..=150.0).contains(&r.perspective_scale)
        && in_0_100(r.defringe)
        && in_unit(r.film_sim_intensity)
        && (0.0..=360.0).contains(&r.skin_target_hue)
        && (0.0..=180.0).contains(&r.skin_hue_range)
        && in_0_100(r.skin_uniformity_hue)
        && in_0_100(r.skin_uniformity_sat)
        && in_100(r.skin_amount_hue)
        && in_100(r.skin_amount_sat)
        && in_sym2(r.mixer_red_in_r)
        && in_sym2(r.mixer_green_in_r)
        && in_sym2(r.mixer_blue_in_r)
        && in_sym2(r.mixer_red_in_g)
        && in_sym2(r.mixer_green_in_g)
        && in_sym2(r.mixer_blue_in_g)
        && in_sym2(r.mixer_red_in_b)
        && in_sym2(r.mixer_green_in_b)
        && in_sym2(r.mixer_blue_in_b)
        && in_0_100(r.grain_amount)
        && (1.0..=3.0).contains(&r.grain_size)
        && in_0_100(r.grain_roughness)
        && in_0_100(r.color_chrome)
        && in_0_100(r.color_chrome_blue)
        && r.layers.len() <= layers::MAX_LAYERS
        && r.layers.iter().all(|l| {
            !l.enabled
                || (in_unit(l.opacity)
                    && (-5.0..=5.0).contains(&l.exposure)
                    && in_100(l.contrast)
                    && in_100(l.highlights)
                    && in_100(l.shadows)
                    && in_100(l.whites)
                    && in_100(l.blacks)
                    && in_100(l.saturation)
                    && in_sym1(l.tint_r)
                    && in_sym1(l.tint_g)
                    && in_sym1(l.tint_b)
                    && l.components.len() <= layers::MAX_MASK_COMPONENTS
                    && shape_is_finite_for_gpu(&l.shape)
                    && l.components.iter().all(|c| shape_is_finite_for_gpu(&c.shape)))
        })
}

/// Builds a zero-allocation scalar-only sanitized copy of `r` (leaving all `String`/`Vec`/`Option`
/// fields empty so `recipe.layers` and its `BrushCache` are never cloned or invalidated).
fn sanitized_scalar_recipe(r: &Recipe) -> Recipe {
    Recipe {
        wb_temperature: finite_clamp(r.wb_temperature, 5500.0, 1500.0, 50000.0),
        wb_tint: finite_clamp(r.wb_tint, 0.0, -150.0, 150.0),
        exposure: finite_clamp(r.exposure, 0.0, -5.0, 5.0),
        contrast: finite_clamp(r.contrast, 0.0, -100.0, 100.0),
        highlights: finite_clamp(r.highlights, 0.0, -100.0, 100.0),
        shadows: finite_clamp(r.shadows, 0.0, -100.0, 100.0),
        whites: finite_clamp(r.whites, 0.0, -100.0, 100.0),
        blacks: finite_clamp(r.blacks, 0.0, -100.0, 100.0),
        highlight_reconstruct: r.highlight_reconstruct,
        filmic_agx: r.filmic_agx,
        texture: finite_clamp(r.texture, 0.0, -100.0, 100.0),
        clarity: finite_clamp(r.clarity, 0.0, -100.0, 100.0),
        dehaze: finite_clamp(r.dehaze, 0.0, -100.0, 100.0),
        vibrance: finite_clamp(r.vibrance, 0.0, -100.0, 100.0),
        saturation: finite_clamp(r.saturation, 0.0, -100.0, 100.0),
        curve_highlights: finite_clamp(r.curve_highlights, 0.0, -100.0, 100.0),
        curve_lights: finite_clamp(r.curve_lights, 0.0, -100.0, 100.0),
        curve_darks: finite_clamp(r.curve_darks, 0.0, -100.0, 100.0),
        curve_shadows: finite_clamp(r.curve_shadows, 0.0, -100.0, 100.0),
        curve_points: Vec::new(),
        curve_points_red: Vec::new(),
        curve_points_green: Vec::new(),
        curve_points_blue: Vec::new(),
        hsl_hue: r.hsl_hue.map(|v| finite_clamp(v, 0.0, -100.0, 100.0)),
        hsl_sat: r.hsl_sat.map(|v| finite_clamp(v, 0.0, -100.0, 100.0)),
        hsl_lum: r.hsl_lum.map(|v| finite_clamp(v, 0.0, -100.0, 100.0)),
        lift: r.lift.map(|v| finite_clamp(v, 0.0, -1.0, 1.0)),
        lift_luma: finite_clamp(r.lift_luma, 0.0, -1.0, 1.0),
        gamma: r.gamma.map(|v| finite_clamp(v, 0.0, -1.0, 1.0)),
        gamma_luma: finite_clamp(r.gamma_luma, 0.0, -1.0, 1.0),
        gain: r.gain.map(|v| finite_clamp(v, 0.0, -1.0, 1.0)),
        gain_luma: finite_clamp(r.gain_luma, 0.0, -1.0, 1.0),
        offset: r.offset.map(|v| finite_clamp(v, 0.0, -1.0, 1.0)),
        offset_luma: finite_clamp(r.offset_luma, 0.0, -1.0, 1.0),
        contrast_pivot: finite_clamp(r.contrast_pivot, 0.435, 0.05, 0.95),
        color_boost: finite_clamp(r.color_boost, 0.0, -100.0, 100.0),
        midtone_detail: finite_clamp(r.midtone_detail, 0.0, -100.0, 100.0),
        lut_name: None,
        lut_intensity: finite_clamp(r.lut_intensity, 1.0, 0.0, 1.0),
        lut_path: None,
        sharpness: finite_clamp(r.sharpness, 0.0, 0.0, 100.0),
        denoise_lum: finite_clamp(r.denoise_lum, 0.0, 0.0, 100.0),
        denoise_col: finite_clamp(r.denoise_col, 0.0, 0.0, 100.0),
        vignette: finite_clamp(r.vignette, 0.0, -100.0, 100.0),
        lens_distortion: finite_clamp(r.lens_distortion, 0.0, -100.0, 100.0),
        perspective_vertical: finite_clamp(r.perspective_vertical, 0.0, -100.0, 100.0),
        perspective_horizontal: finite_clamp(r.perspective_horizontal, 0.0, -100.0, 100.0),
        perspective_scale: finite_clamp(r.perspective_scale, 100.0, 50.0, 150.0),
        defringe: finite_clamp(r.defringe, 0.0, 0.0, 100.0),
        rotation: finite_clamp(r.rotation, 0.0, -360.0, 360.0),
        flip_h: r.flip_h,
        flip_v: r.flip_v,
        crop_x: finite_clamp(r.crop_x, 0.0, 0.0, 1.0),
        crop_y: finite_clamp(r.crop_y, 0.0, 0.0, 1.0),
        crop_w: finite_clamp(r.crop_w, 1.0, 0.0, 1.0),
        crop_h: finite_clamp(r.crop_h, 1.0, 0.0, 1.0),
        crop_aspect: String::new(),
        preset_name: None,
        rating: r.rating.min(5),
        flag: String::new(),
        color_space: String::new(),
        gamut_compression: r.gamut_compression_active(),
        aces_tonemap: r.aces_tonemap,
        film_simulation: String::new(),
        film_sim_intensity: finite_clamp(r.film_sim_intensity, 1.0, 0.0, 1.0),
        skin_tone_enabled: r.skin_tone_enabled,
        skin_target_hue: if r.skin_target_hue.is_finite() && (0.0..=360.0).contains(&r.skin_target_hue) {
            r.skin_target_hue.rem_euclid(360.0)
        } else {
            50.0
        },
        skin_hue_range: if r.skin_hue_range.is_finite() && r.skin_hue_range > 0.0 {
            r.skin_hue_range.clamp(1.0, 180.0)
        } else {
            32.0
        },
        skin_uniformity_hue: finite_clamp(r.skin_uniformity_hue, 0.0, 0.0, 100.0),
        skin_uniformity_sat: finite_clamp(r.skin_uniformity_sat, 0.0, 0.0, 100.0),
        skin_amount_hue: finite_clamp(r.skin_amount_hue, 0.0, -100.0, 100.0),
        skin_amount_sat: finite_clamp(r.skin_amount_sat, 0.0, -100.0, 100.0),
        rgb_mixer_enabled: r.rgb_mixer_enabled,
        rgb_mixer_monochrome: r.rgb_mixer_monochrome,
        mixer_red_in_r: finite_clamp(r.mixer_red_in_r, 1.0, -2.0, 2.0),
        mixer_green_in_r: finite_clamp(r.mixer_green_in_r, 0.0, -2.0, 2.0),
        mixer_blue_in_r: finite_clamp(r.mixer_blue_in_r, 0.0, -2.0, 2.0),
        mixer_red_in_g: finite_clamp(r.mixer_red_in_g, 0.0, -2.0, 2.0),
        mixer_green_in_g: finite_clamp(r.mixer_green_in_g, 1.0, -2.0, 2.0),
        mixer_blue_in_g: finite_clamp(r.mixer_blue_in_g, 0.0, -2.0, 2.0),
        mixer_red_in_b: finite_clamp(r.mixer_red_in_b, 0.0, -2.0, 2.0),
        mixer_green_in_b: finite_clamp(r.mixer_green_in_b, 0.0, -2.0, 2.0),
        mixer_blue_in_b: finite_clamp(r.mixer_blue_in_b, 1.0, -2.0, 2.0),
        grain_amount: finite_clamp(r.grain_amount, 0.0, 0.0, 100.0),
        grain_size: finite_clamp(r.grain_size, 1.0, 1.0, 3.0),
        grain_roughness: finite_clamp(r.grain_roughness, 50.0, 0.0, 100.0),
        color_chrome: finite_clamp(r.color_chrome, 0.0, 0.0, 100.0),
        color_chrome_blue: finite_clamp(r.color_chrome_blue, 0.0, 0.0, 100.0),
        layers: Vec::new(),
        retouch: Vec::new(),
        snapshots: Vec::new(),
        baseline_exposure: finite_clamp(r.baseline_exposure, 0.0, -6.0, 6.0),
    }
}

/// Processes an 8-bit linear RGB buffer according to the given Recipe using parallel multi-threading
pub fn process_buffer(
    input: &[u8],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
) -> (Vec<u8>, HistogramData) {
    let Some((w, h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default());
    };

    let srgb = Transfer::srgb();
    let retouched_linear = if !recipe.retouch.is_empty() {
        let mut linear = vec![0.0f32; num_pixels * 3];
        linear.par_chunks_mut(w * 3).enumerate().for_each(|(y_idx, row)| {
            let in_row = &input[y_idx * w * ch..(y_idx + 1) * w * ch];
            for x in 0..w {
                let px_in = x * ch;
                let px_out = x * 3;
                row[px_out] = srgb.decode(in_row[px_in] as f32 / 255.0);
                row[px_out + 1] = srgb.decode(in_row[px_in + 1] as f32 / 255.0);
                row[px_out + 2] = srgb.decode(in_row[px_in + 2] as f32 / 255.0);
            }
        });
        Some(retouch::apply_f32(&linear, w, h, 3, &recipe.retouch).into_owned())
    } else {
        None
    };

    let (wb_r, wb_g, wb_b) = white_balance::kelvin_to_rgb_multipliers(
        recipe.wb_temperature,
        recipe.wb_tint,
    );
    let exp_factor = safe_exp_factor(recipe.exposure, recipe.baseline_exposure);
    let ops = PointOps::new_with_transfer(recipe, srgb);

    // Intermediate float buffer for multi-stage 16-bit precision processing
    let mut f32_buf = vec![0.0f32; num_pixels * 3];

    // PASS 1: Point Operations (White Balance, Exposure, Tone, Color Wheels, HSL Mixer, 3D LUT, Film Sim, ACES)
    f32_buf
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y_idx, row_f32)| {
            let in_row = &input[y_idx * w * ch..(y_idx + 1) * w * ch];
            let lin_row = retouched_linear.as_deref().map(|b| &b[y_idx * w * 3..(y_idx + 1) * w * 3]);

            for x in 0..w {
                let px_in = x * ch;
                let px_out = x * 3;

                let (lin_r, lin_g, lin_b) = match lin_row {
                    Some(lr) => (lr[px_out], lr[px_out + 1], lr[px_out + 2]),
                    None => (
                        srgb.decode(in_row[px_in] as f32 / 255.0),
                        srgb.decode(in_row[px_in + 1] as f32 / 255.0),
                        srgb.decode(in_row[px_in + 2] as f32 / 255.0),
                    ),
                };
                let r_norm = srgb.encode(lin_r * wb_r * exp_factor);
                let g_norm = srgb.encode(lin_g * wb_g * exp_factor);
                let b_norm = srgb.encode(lin_b * wb_b * exp_factor);

                let (r6, g6, b6) = ops.apply(r_norm, g_norm, b_norm);

                row_f32[px_out] = r6;
                row_f32[px_out + 1] = g6;
                row_f32[px_out + 2] = b6;
            }
        });

    // PASS 1.5: Local Layered Mask Adjustments (Linear, Radial, Luma Range)
    if !recipe.layers.is_empty() {
        let inv_w = 1.0 / (w as f32).max(1.0);
        let inv_h = 1.0 / (h as f32).max(1.0);
        f32_buf
            .par_chunks_mut(w * 3)
            .enumerate()
            .for_each(|(y_idx, row_f32)| {
                let v = (y_idx as f32 + 0.5) * inv_h;
                for x in 0..w {
                    let u = (x as f32 + 0.5) * inv_w;
                    let px = x * 3;
                    let (lr, lg, lb) = layers::apply_layers_pixel_with_transfer(
                        row_f32[px],
                        row_f32[px + 1],
                        row_f32[px + 2],
                        &recipe.layers,
                        u,
                        v,
                        &srgb,
                    );
                    row_f32[px] = lr;
                    row_f32[px + 1] = lg;
                    row_f32[px + 2] = lb;
                }
            });
    }

    let scale = frame_scale(w, h);

    // PASSES 2 and 3: presence, detail and defringe
    neighbourhood_passes(&mut f32_buf, w, h, recipe, scale, true);

    // PASS 4: Photochemical Silver-Halide Film Grain
    if recipe.grain_amount.is_finite() && recipe.grain_amount > 0.001 {
        film_grain::apply_film_grain_window(
            &mut f32_buf,
            width,
            0,
            0,
            recipe.grain_amount,
            recipe.grain_size,
            recipe.grain_roughness,
            scale,
        );
    }

    // PASS 5: Geometry: lens distortion and perspective (if enabled)
    if let Some(geometry) = detail::Geometry::new(w, h, recipe) {
        f32_buf = detail::apply_geometry(&f32_buf, w, h, 3, &geometry);
    }

    // PASS 6: Defringe, Vignette & Final Quantization to 8-bit output
    let mut output = vec![0u8; num_pixels * ch];
    let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
    output
        .par_chunks_mut(w * ch)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let in_f32 = &f32_buf[y_idx * w * 3..(y_idx + 1) * w * 3];

            for x in 0..w {
                let px_out = x * ch;
                let px_f32 = x * 3;

                let (r4, g4, b4) = (in_f32[px_f32], in_f32[px_f32 + 1], in_f32[px_f32 + 2]);

                let (r5, g5, b5) = detail::apply_vignette_cropped(
                    r4,
                    g4,
                    b4,
                    x,
                    y_idx,
                    w,
                    h,
                    recipe.vignette,
                    crop,
                );

                row[px_out] = (r5.clamp(0.0, 1.0) * 255.0) as u8;
                row[px_out + 1] = (g5.clamp(0.0, 1.0) * 255.0) as u8;
                row[px_out + 2] = (b5.clamp(0.0, 1.0) * 255.0) as u8;

                if ch == 4 {
                    let orig_alpha = input[y_idx * w * ch + px_out + 3];
                    row[px_out + 3] = orig_alpha;
                }
            }
        });

    let hist = compute_histogram_with_dimensions(&output, w, h, ch);
    (output, hist)
}

static INTERACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Marks this process as an interactive previewer (the editor's daemon): viewport
/// renders may then trade a sub-level colour difference for speed. Exports never do.
pub fn set_interactive(on: bool) {
    INTERACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn interactive() -> bool {
    INTERACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Grid size of the baked point-operation LUT, and the image size from which baking
/// (BAKE_GRID³ evaluations) is cheaper than evaluating every pixel.
const BAKE_GRID: usize = 65;
const BAKE_MIN_PIXELS: usize = 1 << 20;
/// Upper end of the baked domain. The highlight knee and desaturation near clipping
/// bend too sharply for a lattice, so brighter pixels are evaluated exactly.
pub const BAKE_MAX: f32 = 0.9;
/// Image size from which the per-channel input curves are tabulated.
const ENCODE_TABLE_MIN_PIXELS: usize = 1 << 16;

/// The creative per-pixel operations after white balance, exposure and the display
/// curve: tone, RGB mixer, skin tone, colour wheels, HSL, LUT, film simulation,
/// Color Chrome and ACES gamut compression.
pub struct PointOps<'a> {
    _marker: std::marker::PhantomData<&'a Recipe>,
    recipe: Recipe,
    transfer: Transfer,
    look_lut: Option<lut::Lut3D>,
    film_sim: film_sim::FilmSimulation,
    film_lut: Option<std::sync::Arc<lut::Lut3D>>,
    color_chrome: bool,
    aces: bool,
    curves: curves::Curves,
}

impl<'a> PointOps<'a> {
    pub fn new(recipe: &'a Recipe) -> Self {
        Self::new_with_transfer(recipe, Transfer::srgb())
    }

    pub fn new_with_transfer(recipe: &'a Recipe, transfer: Transfer) -> Self {
        let sanitized = sanitized_scalar_recipe(recipe);
        let film_sim = film_sim::FilmSimulation::from_id(&recipe.film_simulation);
        Self {
            _marker: std::marker::PhantomData,
            color_chrome: sanitized.color_chrome > 0.0 || sanitized.color_chrome_blue > 0.0,
            recipe: sanitized,
            transfer,
            look_lut: resolve_recipe_lut(recipe),
            film_sim,
            film_lut: film_sim::calibrated_lut(film_sim),
            aces: recipe.gamut_compression_active(),
            curves: curves::Curves::from_recipe(recipe),
        }
    }

    #[inline]
    pub fn apply(&self, r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        self.apply_with_exposure(r, g, b, 1.0)
    }

    /// Evaluates the full 8-stage creative point pipeline with an optional inline exposure factor
    /// (used by 8-bit `process_buffer`; linear 16-bit paths apply exposure prior to transfer encoding
    /// and pass `exp_factor = 1.0` via [`Self::apply`]).
    #[inline(always)]
    pub fn apply_with_exposure(&self, r: f32, g: f32, b: f32, exp_factor: f32) -> (f32, f32, f32) {
        let r = if r.is_finite() { r } else { 0.0 };
        let g = if g.is_finite() { g } else { 0.0 };
        let b = if b.is_finite() { b } else { 0.0 };
        let exp_factor = if exp_factor.is_finite() { exp_factor.clamp(0.0, 2048.0) } else { 1.0 };
        let recipe = &self.recipe;
        // 1. Tone & Dynamic range
        let (r, g, b) = tone::apply_tone_pixel(r, g, b, recipe, exp_factor);
        let (r, g, b) = self.curves.apply(r, g, b);
        // 2. RGB primary mixer
        let (r, g, b) = rgb_mixer::apply_rgb_mixer(r, g, b, recipe);
        // 3. Skin tone uniformity
        let (r, g, b) = skin_tone::apply_skin_tone_uniformity_with_transfer(r, g, b, recipe, &self.transfer);
        // 4. 3-way colour wheels
        let (r, g, b) = color_grading::apply_color_wheels(r, g, b, recipe);
        // 5. 8-band HSL mixer
        let (r, g, b) = color_grading::apply_hsl_mixer_with_transfer(r, g, b, recipe, &self.transfer);
        // 6. Look LUT
        let (r, g, b) = match &self.look_lut {
            Some(l) => lut::apply_lut_pixel(r, g, b, l, recipe.lut_intensity),
            None => (r, g, b),
        };
        // 7. Film simulation and Color Chrome
        let (r, g, b) = if self.film_sim != film_sim::FilmSimulation::None {
            film_sim::apply(self.film_sim, self.film_lut.as_deref(), r, g, b, recipe.film_sim_intensity)
        } else {
            (r, g, b)
        };
        let (r, g, b) = if self.color_chrome {
            film_sim::apply_color_chrome(r, g, b, recipe.color_chrome, recipe.color_chrome_blue)
        } else {
            (r, g, b)
        };
        // 8. ACES gamut compression
        let (r, g, b) = if self.aces { aces::apply_gamut_compression_encoded(r, g, b) } else { (r, g, b) };
        (
            if r.is_finite() { r } else { 0.0 },
            if g.is_finite() { g } else { 0.0 },
            if b.is_finite() { b } else { 0.0 },
        )
    }

    /// What the GPU version of these operations needs; `gain` is white balance times
    /// the exposure factor.
    pub fn gpu_inputs(&self, gain: [f32; 3], transfer: Transfer) -> crate::gpu::point_ops::PointInputs<'_> {
        crate::gpu::point_ops::PointInputs {
            gain,
            transfer,
            curves: &self.curves,
            look_lut: self.look_lut.as_ref(),
            film_sim: self.film_sim,
            film_lut: self.film_lut.as_deref(),
            color_chrome: self.color_chrome,
            gamut_compress: self.aces,
        }
    }

    /// The operations sampled on a BAKE_GRID³ lattice over 0..BAKE_MAX.
    pub fn bake(&self) -> lut::Lut3D {
        let n = BAKE_GRID;
        let step = BAKE_MAX / (n - 1) as f32;
        let mut table = vec![[0.0f32; 3]; n * n * n];
        table.par_chunks_mut(n * n).enumerate().for_each(|(bi, plane)| {
            for gi in 0..n {
                for ri in 0..n {
                    let (r, g, b) = self.apply(ri as f32 * step, gi as f32 * step, bi as f32 * step);
                    plane[gi * n + ri] = [r, g, b];
                }
            }
        });
        lut::Lut3D { size: n, domain_min: [0.0; 3], domain_max: [BAKE_MAX; 3], table }
    }
}

/// Per-pass timings on stderr when OMASTUDIO_PROFILE is set, for finding what the
/// GPU should take over.
pub(crate) struct Profile {
    on: bool,
    last: std::time::Instant,
    begin: std::time::Instant,
    marks: Vec<(&'static str, f64)>,
}

impl Profile {
    pub(crate) fn start() -> Self {
        let now = std::time::Instant::now();
        Self { on: std::env::var_os("OMASTUDIO_PROFILE").is_some(), last: now, begin: now, marks: Vec::new() }
    }

    pub(crate) fn mark(&mut self, name: &'static str) {
        if self.on {
            let now = std::time::Instant::now();
            self.marks.push((name, (now - self.last).as_secs_f64() * 1e3));
            self.last = now;
        }
    }

    fn finish(&self, w: usize, h: usize) {
        self.finish_as(&format!("{w}x{h}"));
    }

    /// Prints the marks under `label` (a stage name, a size).
    pub(crate) fn finish_as(&self, label: &str) {
        if self.on {
            let parts: Vec<String> = self.marks.iter().filter(|m| m.1 >= 0.05).map(|(n, t)| format!("{n} {t:.1}")).collect();
            eprintln!("profile {label} total {:.1} ms: {}", self.begin.elapsed().as_secs_f64() * 1e3, parts.join(", "));
        }
    }
}

/// Processes a 16-bit linear RGB buffer (0..65535) and outputs an 8-bit RGB buffer for high-speed viewport rendering.
/// The output uses the IEC 61966-2.1 sRGB curve; use [`process_buffer_16_to_8_ex`] for another colour space.
pub fn process_buffer_16_to_8(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
) -> (Vec<u8>, HistogramData) {
    process_buffer_16_to_8_ex(input, width, height, channels, recipe, Transfer::srgb(), false, false)
}

/// Attempts the zero-copy Vulkan DMA-BUF + explicit `SYNC_FD` interactive preview path
/// (`WP-15`/`WP-16`), applying an optional cached 33³ GPU soft-proof / display-gamut 3D LUT
/// directly onto unquantized FP16 pixels. Returns `None` cleanly whenever the GPU/driver or
/// current view options require the `memfd` / CPU path.
#[allow(clippy::too_many_arguments)]
pub fn try_process_preview_dmabuf(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    color_space: crate::preview_shm::ColorSpaceTag,
    proof_lut: Option<&crate::icc::SoftProofLut>,
) -> Option<crate::gpu::dmabuf::ExportedDmaBufFrame> {
    let (w, h, ch, _, _) = validate_buffer_dims(width, height, channels, input.len())?;
    if !recipe_scalars_safe_for_gpu(recipe) {
        return None;
    }
    let retouched = retouch::apply(input, w, h, ch, &recipe.retouch);
    let (wb_r, wb_g, wb_b) = white_balance::kelvin_to_rgb_multipliers(
        recipe.wb_temperature,
        recipe.wb_tint,
    );
    let exp_factor = safe_exp_factor(recipe.exposure, recipe.baseline_exposure);
    let ops = PointOps::new_with_transfer(recipe, transfer);
    let gain = [wb_r * exp_factor, wb_g * exp_factor, wb_b * exp_factor];
    let scale = frame_scale(w, h);
    crate::gpu::local::run_display_dmabuf(
        &retouched,
        w,
        h,
        ch,
        recipe,
        &ops.gpu_inputs(gain, transfer),
        scale,
        color_space,
        proof_lut,
    )
}

/// Extended 16-to-8 processing supporting zebra highlight & shadow clipping mask overlays
#[allow(clippy::too_many_arguments)]
pub fn process_buffer_16_to_8_ex(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    highlight_mask: bool,
    shadow_mask: bool,
) -> (Vec<u8>, HistogramData) {
    let (pixels, hist, _) = process_buffer_16_to_8_proof(
        input,
        width,
        height,
        channels,
        recipe,
        transfer,
        highlight_mask,
        shadow_mask,
        None,
    );
    (pixels, hist)
}

/// Extended 16-to-8 processing with an optional 33³ GPU soft-proof / display-gamut 3D LUT.
/// Returns `(pixels, histogram, gpu_proofed)` where `gpu_proofed` is `true` iff `proof_lut`
/// was already applied on the GPU.
#[allow(clippy::too_many_arguments)]
pub fn process_buffer_16_to_8_proof(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    highlight_mask: bool,
    shadow_mask: bool,
    proof_lut: Option<&crate::icc::SoftProofLut>,
) -> (Vec<u8>, HistogramData, bool) {
    let Some((w, h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default(), false);
    };
    let mut prof = Profile::start();
    let retouched = retouch::apply(input, w, h, ch, &recipe.retouch);
    prof.mark("retouch");
    let input = &*retouched;

    let (wb_r, wb_g, wb_b) = white_balance::kelvin_to_rgb_multipliers(
        recipe.wb_temperature,
        recipe.wb_tint,
    );
    let exp_factor = safe_exp_factor(recipe.exposure, recipe.baseline_exposure);

    // PASS 1: Point Operations (White Balance, Exposure, Tone, Color Wheels, HSL Mixer, 3D LUT, Film Sim, ACES)
    let ops = PointOps::new_with_transfer(recipe, transfer);
    // On its own, the GPU point stage only pays off for exact renders: interactive
    // previews keep the CPU's baked LUT, because copying the frame to the GPU and back
    // costs about what the bake saves (RTX 4060 laptop: 27 against 31 ms for a 3840 px
    // frame).
    let gain = [wb_r * exp_factor, wb_g * exp_factor, wb_b * exp_factor];
    let scale = frame_scale(w, h);
    let mut gpu_failed = !recipe_scalars_safe_for_gpu(recipe);
    // The whole preview runs on the GPU when there is one worth using, and only the
    // 8-bit frame and the scope counts come back
    if !gpu_failed {
        match crate::gpu::local::run_display_checked_with_proof(
            input,
            w,
            h,
            ch,
            recipe,
            &ops.gpu_inputs(gain, transfer),
            scale,
            proof_lut,
        ) {
            crate::gpu::StageOutcome::Done((mut output, hist)) => {
                prof.mark("gpu_display");
                clipping_overlay(&mut output, ch, highlight_mask, shadow_mask);
                prof.mark("overlay");
                prof.finish(w, h);
                return (output, hist, proof_lut.is_some());
            }
            crate::gpu::StageOutcome::Failed => {
                gpu_failed = true;
            }
            crate::gpu::StageOutcome::Skipped => {}
        }
    }
    // The point stage's result can stay on the GPU for the masks, presence and
    // detail, which makes the GPU worth it for interactive previews too
    let (local_done, chained) = if gpu_failed {
        (false, None)
    } else {
        match crate::gpu::local::run_chained_checked(input, w, ch, 0, h, recipe, &ops.gpu_inputs(gain, transfer), scale, (0, 0, w, h)) {
            crate::gpu::StageOutcome::Done(buf) => (true, Some(buf)),
            crate::gpu::StageOutcome::Failed => {
                gpu_failed = true;
                (false, None)
            }
            crate::gpu::StageOutcome::Skipped => (false, None),
        }
    };
    let gpu = if local_done {
        chained
    } else if gpu_failed || interactive() {
        None
    } else {
        match crate::gpu::point_ops::run_checked(input, w, ch, 0, h, recipe, &ops.gpu_inputs(gain, transfer)) {
            crate::gpu::StageOutcome::Done(buf) => Some(buf),
            crate::gpu::StageOutcome::Failed => {
                gpu_failed = true;
                None
            }
            crate::gpu::StageOutcome::Skipped => None,
        }
    };
    let on_gpu = gpu.is_some();
    // Intermediate float buffer for multi-stage 16-bit precision processing
    let mut f32_buf = gpu.unwrap_or_else(|| vec![0.0f32; num_pixels * 3]);
    // Interactive previews bake the creative point operations into a 3D LUT once per
    // render instead of evaluating them for every pixel
    let baked = (!on_gpu && interactive() && num_pixels >= BAKE_MIN_PIXELS).then(|| ops.bake());
    // White balance, exposure and the display curve depend only on the 16-bit input
    // value, so each channel is a 65536-entry table instead of a power per pixel
    let curves = (!on_gpu && num_pixels >= ENCODE_TABLE_MIN_PIXELS).then(|| {
        [wb_r, wb_g, wb_b].map(|m| {
            let k = m * exp_factor / 65535.0;
            (0..=u16::MAX).map(|v| transfer.encode(v as f32 * k)).collect::<Vec<f32>>()
        })
    });
    f32_buf
        .par_chunks_mut(w * 3)
        .enumerate()
        .filter(|_| !on_gpu)
        .for_each(|(y_idx, row_f32)| {
            let in_row = &input[y_idx * w * ch..(y_idx + 1) * w * ch];

            for x in 0..w {
                let px_in = x * ch;
                let px_out = x * 3;

                // Scene-linear stage: white balance and exposure act on linear light,
                // then the buffer's display curve is applied once for the creative stage.
                let (r_norm, g_norm, b_norm) = match &curves {
                    Some([cr, cg, cb]) => (cr[in_row[px_in] as usize], cg[in_row[px_in + 1] as usize], cb[in_row[px_in + 2] as usize]),
                    None => (
                        transfer.encode((in_row[px_in] as f32 / 65535.0) * wb_r * exp_factor),
                        transfer.encode((in_row[px_in + 1] as f32 / 65535.0) * wb_g * exp_factor),
                        transfer.encode((in_row[px_in + 2] as f32 / 65535.0) * wb_b * exp_factor),
                    ),
                };

                let (r6, g6, b6) = match &baked {
                    Some(lut) if r_norm <= BAKE_MAX && g_norm <= BAKE_MAX && b_norm <= BAKE_MAX => lut.sample(r_norm, g_norm, b_norm),
                    _ => ops.apply(r_norm, g_norm, b_norm),
                };

                row_f32[px_out] = r6;
                row_f32[px_out + 1] = g6;
                row_f32[px_out + 2] = b6;
            }
        });

    prof.mark("pass1_point");
    // PASS 1.5: Local Layered Mask Adjustments (Linear, Radial, Luma Range)
    if !local_done && !recipe.layers.is_empty() {
        let inv_w = 1.0 / (w as f32).max(1.0);
        let inv_h = 1.0 / (h as f32).max(1.0);
        f32_buf
            .par_chunks_mut(w * 3)
            .enumerate()
            .for_each(|(y_idx, row_f32)| {
                let v = (y_idx as f32 + 0.5) * inv_h;
                for x in 0..w {
                    let u = (x as f32 + 0.5) * inv_w;
                    let px = x * 3;
                    let (lr, lg, lb) = layers::apply_layers_pixel_with_transfer(
                        row_f32[px],
                        row_f32[px + 1],
                        row_f32[px + 2],
                        &recipe.layers,
                        u,
                        v,
                        &transfer,
                    );
                    row_f32[px] = lr;
                    row_f32[px + 1] = lg;
                    row_f32[px + 2] = lb;
                }
            });
    }

    prof.mark("layers");

    // PASSES 2 and 3: presence (texture, clarity, dehaze, midtone detail), detail
    // (sharpness, luma and chroma noise reduction) and defringe
    if !local_done {
        neighbourhood_passes(&mut f32_buf, w, h, recipe, scale, !gpu_failed);
    }

    prof.mark("presence_detail");
    // PASS 4: Photochemical Silver-Halide Film Grain
    if recipe.grain_amount.is_finite() && recipe.grain_amount > 0.001 {
        film_grain::apply_film_grain_window(
            &mut f32_buf,
            width,
            0,
            0,
            recipe.grain_amount,
            recipe.grain_size,
            recipe.grain_roughness,
            scale,
        );
    }

    prof.mark("grain");
    // PASS 5: Geometry: lens distortion and perspective (if enabled)
    if let Some(geometry) = detail::Geometry::new(w, h, recipe) {
        f32_buf = detail::apply_geometry(&f32_buf, w, h, 3, &geometry);
    }

    prof.mark("geometry");
    // PASS 6: Defringe, Vignette & Final Quantization to 8-bit viewport output
    let mut output = vec![0u8; num_pixels * ch];
    let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
    output
        .par_chunks_mut(w * ch)
        .enumerate()
        .for_each(|(y_idx, row)| {
            let in_f32 = &f32_buf[y_idx * w * 3..(y_idx + 1) * w * 3];

            for x in 0..w {
                let px_out = x * ch;
                let px_f32 = x * 3;

                let (r4, g4, b4) = (in_f32[px_f32], in_f32[px_f32 + 1], in_f32[px_f32 + 2]);

                let (r5, g5, b5) = detail::apply_vignette_cropped(
                    r4,
                    g4,
                    b4,
                    x,
                    y_idx,
                    w,
                    h,
                    recipe.vignette,
                    crop,
                );

                row[px_out] = (r5.clamp(0.0, 1.0) * 255.0) as u8;
                row[px_out + 1] = (g5.clamp(0.0, 1.0) * 255.0) as u8;
                row[px_out + 2] = (b5.clamp(0.0, 1.0) * 255.0) as u8;

                if ch == 4 {
                    let orig_alpha = input[y_idx * w * ch + px_out + 3];
                    row[px_out + 3] = (orig_alpha >> 8) as u8;
                }
            }
        });

    prof.mark("quantize");
    let hist = compute_histogram_with_dimensions(&output, w, h, ch);

    prof.mark("histogram");
    let proof_applied = ch == 3 && proof_lut.is_some();
    if ch == 3
        && let Some(lut) = proof_lut
    {
        lut.apply_rgb8(&mut output);
    }
    clipping_overlay(&mut output, ch, highlight_mask, shadow_mask);

    prof.mark("overlay");
    prof.finish(w, h);
    (output, hist, proof_applied)
}

/// Processes a 16-bit linear RGB buffer and outputs a 16-bit RGB buffer (0..65535) for master export.
/// The output uses the IEC 61966-2.1 sRGB curve; use [`process_buffer_16_to_16_ex`] for another colour space.
pub fn process_buffer_16_to_16(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
) -> (Vec<u16>, HistogramData) {
    process_buffer_16_to_16_ex(input, width, height, channels, recipe, Transfer::srgb())
}

/// Rows per band of the master export. Each band is processed on its own with
/// [`BAND_HALO`] extra rows above and below, so working memory no longer grows with
/// the size of the photo (a 100 MP GFX frame needs the same scratch space as a 24 MP one).
const BAND_ROWS: usize = 384;
/// Context rows around a band at the reference size: the widest neighbourhood any
/// pass reads (clarity's 16-pixel blur), plus colour noise reduction, sharpening and
/// defringe, which run on presence's result. See [`band_halo`].
const BAND_HALO: usize = 24;

/// Long edge, in pixels, of the frame the neighbourhood sizes (clarity, texture, dehaze,
/// midtone detail, colour noise reduction, defringe, grain) are tuned for: the size of
/// the editor's preview. Larger frames scale them up, so an export at full resolution
/// looks like the preview instead of having 3x finer clarity and grain.
pub const REFERENCE_EDGE: f32 = 3840.0;

/// Visual clipping overlay: red for highlights (any channel >= 254), blue for shadows
/// (every channel <= 1).
pub fn clipping_overlay(output: &mut [u8], ch: usize, highlight_mask: bool, shadow_mask: bool) {
    if (highlight_mask || shadow_mask) && ch >= 3 {
        output
            .par_chunks_exact_mut(ch)
            .for_each(|px| {
                let r = px[0];
                let g = px[1];
                let b = px[2];
                if highlight_mask && (r >= 254 || g >= 254 || b >= 254) {
                    px[0] = 255;
                    px[1] = 0;
                    px[2] = 0;
                } else if shadow_mask && (r <= 1 && g <= 1 && b <= 1) {
                    px[0] = 0;
                    px[1] = 80;
                    px[2] = 255;
                }
            });
    }
}

/// Presence, detail and defringe on a `w` x `h` RGB buffer: on the GPU when one pays
/// off (see [`crate::gpu::local`]) and `allow_gpu` is true, otherwise on the CPU, with
/// the same result.
fn neighbourhood_passes(buf: &mut [f32], w: usize, h: usize, recipe: &Recipe, scale: f32, allow_gpu: bool) {
    let clean = sanitized_scalar_recipe(recipe);
    if allow_gpu && crate::gpu::local::run(buf, w, h, &clean, scale) {
        return;
    }
    presence::apply_presence_scaled(buf, w, h, clean.clarity, clean.texture, clean.dehaze, clean.midtone_detail, scale);
    detail::apply_detail_scaled(buf, w, h, clean.sharpness, clean.denoise_lum, clean.denoise_col, scale);
    detail::apply_defringe_buffer(buf, w, h, clean.defringe, scale);
}

/// How much larger than [`REFERENCE_EDGE`] a `w` x `h` frame is.
pub fn frame_scale(w: usize, h: usize) -> f32 {
    (w.max(h) as f32 / REFERENCE_EDGE).max(0.25)
}

/// [`BAND_HALO`] for a frame `scale` times the reference size.
pub fn band_halo(scale: f32) -> usize {
    let s = if scale.is_finite() { scale.clamp(1.0, 1024.0) } else { 1.0 };
    (16.0 * s).ceil() as usize + 2 * (2.0 * s).ceil() as usize + 4
}
/// Pre-distortion rows are kept as u16 covering 0..2, so values pushed above white by
/// sharpening or clarity survive until the final clamp.
const PRE_DISTORTION_SCALE: f32 = 32767.5;

/// [`process_buffer_16_to_16`] for a buffer whose colour space uses `transfer`.
///
/// The photo is processed in bands of rows. The result is the same as processing it in
/// one piece; only the scratch memory is bounded.
pub fn process_buffer_16_to_16_ex(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
) -> (Vec<u16>, HistogramData) {
    let out = process_16_to_16_banded(input, width, height, channels, recipe, transfer, BAND_ROWS);
    let hist = compute_histogram_16_with_dimensions(&out, width as usize, height as usize, channels as usize);
    (out, hist)
}

/// [`process_buffer_16_to_16_ex`] without the histogram, which an export doesn't show.
pub fn render_16(input: &[u16], width: u32, height: u32, channels: u32, recipe: &Recipe, transfer: Transfer) -> Vec<u16> {
    process_16_to_16_banded(input, width, height, channels, recipe, transfer, BAND_ROWS)
}

fn process_16_to_16_banded(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    max_band_rows: usize,
) -> Vec<u16> {
    let Some((w, h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return Vec::new();
    };
    let mut prof = Profile::start();
    let retouched = retouch::apply(input, w, h, ch, &recipe.retouch);
    let input = &*retouched;
    prof.mark("retouch");

    let stage = PointStage::new(recipe, transfer);
    let lens = detail::Geometry::new(w, h, recipe);
    let clean = sanitized_scalar_recipe(recipe);
    let gpu_safe = recipe_scalars_safe_for_gpu(recipe);
    let scale = frame_scale(w, h);
    let halo = crate::gpu::local::required_halo(&clean, scale);
    let effective_max_rows = if gpu_safe {
        match crate::gpu::local::recommended_band_rows(w, h, &clean, scale) {
            Some(gpu_rows) => max_band_rows.min(gpu_rows).max(1),
            None => max_band_rows.max(1),
        }
    } else {
        max_band_rows.max(1)
    };

    // Bands of equal height, so the last one is never a sliver
    let bands = h.div_ceil(effective_max_rows).max(1);
    let band_rows = h.div_ceil(bands).max(1);

    // Filled band by band, or at the end when the lens remap reads across bands
    let mut output = if lens.is_some() { Vec::new() } else { vec![0u16; num_pixels * ch] };
    // With lens distortion the remap can read rows of any band, so the bands are
    // collected first and the remap, defringe and vignette run on the whole frame
    let mut pre = if lens.is_some() { vec![0u16; num_pixels * 3] } else { Vec::new() };
    let mut gpu_failed = !gpu_safe;

    for y0 in (0..h).step_by(band_rows) {
        let y1 = (y0 + band_rows).min(h);
        let (by0, by1) = (y0.saturating_sub(halo), (y1 + halo).min(h));
        let band = process_band(input, w, ch, by0, by1, Window::whole(w, h), recipe, &stage, &mut gpu_failed);
        let inner = &band[(y0 - by0) * w * 3..(y1 - by0) * w * 3];

        if lens.is_some() {
            pre[y0 * w * 3..y1 * w * 3].par_iter_mut().zip(inner.par_iter()).for_each(|(o, &v)| {
                *o = (v.clamp(0.0, 2.0) * PRE_DISTORTION_SCALE + 0.5) as u16;
            });
            continue;
        }
        output[y0 * w * ch..y1 * w * ch]
            .par_chunks_mut(w * ch)
            .zip(inner.par_chunks(w * 3))
            .enumerate()
            .for_each(|(i, (row, src))| {
                let y = y0 + i;
                for x in 0..w {
                    let px = (src[x * 3], src[x * 3 + 1], src[x * 3 + 2]);
                    finish_pixel(&mut row[x * ch..x * ch + 3], px, x, y, width, height, recipe);
                    if ch == 4 {
                        row[x * ch + 3] = input[(y * w + x) * ch + 3];
                    }
                }
            });
    }

    prof.mark("bands");
    if let Some(lens) = lens {
        // Stays on the CPU: on an RTX 4060 laptop the upload and readback of the frame
        // cost more than the CPU's remap (250 against 197 ms for a GFX 50R photo)
        let rgb = remap_16_cpu(&pre, w, h, &lens, recipe);
        drop(pre);
        if ch == 3 {
            output = rgb;
        } else {
            output = vec![0u16; num_pixels * ch];
            output.par_chunks_mut(w * ch).zip(rgb.par_chunks(w * 3)).enumerate().for_each(|(y, (row, src))| {
                for x in 0..w {
                    row[x * ch..x * ch + 3].copy_from_slice(&src[x * 3..x * 3 + 3]);
                    row[x * ch + 3] = input[(y * w + x) * ch + 3];
                }
            });
        }
    }
    prof.mark("geometry");
    prof.finish(w, h);
    output
}

/// The export's lens remap on the CPU: `pre` (u16 RGB scaled by
/// [`PRE_DISTORTION_SCALE`]) resampled through `lens`, with vignette and 16-bit
/// quantization, as RGB.
fn remap_16_cpu(pre: &[u16], w: usize, h: usize, lens: &detail::Geometry, recipe: &Recipe) -> Vec<u16> {
    let Some(expected) = w.checked_mul(h).and_then(|n| n.checked_mul(3)) else {
        return Vec::new();
    };
    if w == 0 || h == 0 || pre.len() < expected {
        return Vec::new();
    }
    let mut output = vec![0u16; expected];
    output.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let px = match lens.source(x as f32, y as f32) {
                Some((sx, sy)) if sx >= 0.0 && sx <= (w - 1) as f32 && sy >= 0.0 && sy <= (h - 1) as f32 => {
                    let (x0, y0) = ((sx.floor() as usize).min(w - 1), (sy.floor() as usize).min(h - 1));
                    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                    let (fx, fy) = ((sx - x0 as f32).clamp(0.0, 1.0), (sy - y0 as f32).clamp(0.0, 1.0));
                    let at = |yy: usize, xx: usize, c: usize| pre[(yy * w + xx) * 3 + c] as f32 / PRE_DISTORTION_SCALE;
                    let sample = |c: usize| {
                        let top = at(y0, x0, c) * (1.0 - fx) + at(y0, x1, c) * fx;
                        let bottom = at(y1, x0, c) * (1.0 - fx) + at(y1, x1, c) * fx;
                        top * (1.0 - fy) + bottom * fy
                    };
                    (sample(0), sample(1), sample(2))
                }
                _ => (0.0, 0.0, 0.0),
            };
            finish_pixel(&mut row[x * 3..x * 3 + 3], px, x, y, w as u32, h as u32, recipe);
        }
    });
    output
}

/// Vignette and 16-bit quantisation of one output pixel.
#[inline(always)]
fn finish_pixel(out: &mut [u16], (r, g, b): (f32, f32, f32), x: usize, y: usize, width: u32, height: u32, recipe: &Recipe) {
    let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
    let (r, g, b) = detail::apply_vignette_cropped(r, g, b, x, y, width as usize, height as usize, recipe.vignette, crop);
    out[0] = (r.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
    out[1] = (g.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
    out[2] = (b.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
}

/// Per-recipe state of the point operations (pass 1) for linear 16-bit buffers.
struct PointStage<'a> {
    wb: (f32, f32, f32),
    exp_factor: f32,
    transfer: Transfer,
    ops: PointOps<'a>,
}

impl<'a> PointStage<'a> {
    fn new(recipe: &'a Recipe, transfer: Transfer) -> Self {
        Self {
            wb: white_balance::kelvin_to_rgb_multipliers(recipe.wb_temperature, recipe.wb_tint),
            exp_factor: safe_exp_factor(recipe.exposure, recipe.baseline_exposure),
            transfer,
            ops: PointOps::new_with_transfer(recipe, transfer),
        }
    }

    fn gpu_inputs(&self) -> crate::gpu::point_ops::PointInputs<'_> {
        let (r, g, b) = self.wb;
        self.ops.gpu_inputs(
            [r * self.exp_factor, g * self.exp_factor, b * self.exp_factor],
            self.transfer,
        )
    }

    /// White balance, exposure, transfer encoding, and the unified 8-stage creative
    /// point pipeline for one linear 16-bit pixel.
    #[inline(always)]
    fn apply(&self, r: u16, g: u16, b: u16) -> (f32, f32, f32) {
        let (wb_r, wb_g, wb_b) = self.wb;
        // Scene-linear stage: white balance and exposure act on linear light,
        // then the buffer's display curve is applied once for the creative stage.
        let r = self.transfer.encode((r as f32 / 65535.0) * wb_r * self.exp_factor);
        let g = self.transfer.encode((g as f32 / 65535.0) * wb_g * self.exp_factor);
        let b = self.transfer.encode((b as f32 / 65535.0) * wb_b * self.exp_factor);
        self.ops.apply(r, g, b)
    }
}

/// Where a buffer sits in the frame it belongs to: position-dependent effects (local
/// masks, grain, vignette, lens distortion) use frame coordinates, so a window of the
/// frame renders the same as that part of the whole.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub x0: usize,
    pub y0: usize,
    pub frame_w: usize,
    pub frame_h: usize,
}

impl Window {
    pub fn whole(w: usize, h: usize) -> Self {
        Self { x0: 0, y0: 0, frame_w: w, frame_h: h }
    }
}

/// Context the neighbourhood passes need around a region of a frame at the reference
/// size (see [`band_halo`] for larger frames).
pub const REGION_HALO: usize = BAND_HALO;

/// Renders part of a frame to 8-bit RGB, for the viewport's detail view.
///
/// `input` is 3-channel linear RGB, `w` x `h`, placed in a `window.frame_w` x
/// `window.frame_h` frame at (`window.x0`, `window.y0`). The output is the frame
/// rectangle `out` = (x, y, width, height). `input` must cover `out` plus
/// [`band_halo`] pixels (and, with lens distortion, the area the distortion reads
/// from); see [`region_source`].
pub fn render_region_8(
    input: &[u16],
    w: usize,
    h: usize,
    window: Window,
    out: (usize, usize, usize, usize),
    recipe: &Recipe,
    transfer: Transfer,
) -> Vec<u8> {
    let (ox, oy, ow, oh) = out;
    let Some(out_len) = ow.checked_mul(oh).and_then(|n| n.checked_mul(3)) else {
        return Vec::new();
    };
    let Some(in_len) = w.checked_mul(h).and_then(|n| n.checked_mul(3)) else {
        return Vec::new();
    };
    if w == 0
        || h == 0
        || ow == 0
        || oh == 0
        || window.frame_w == 0
        || window.frame_h == 0
        || input.len() < in_len
    {
        return Vec::new();
    }
    if ox.checked_add(ow).is_none_or(|end| end > window.frame_w)
        || oy.checked_add(oh).is_none_or(|end| end > window.frame_h)
    {
        return Vec::new();
    }
    let mut output = Vec::new();
    if output.try_reserve_exact(out_len).is_err() {
        return Vec::new();
    }
    let stage = PointStage::new(recipe, transfer);
    let mut gpu_failed = !recipe_scalars_safe_for_gpu(recipe);
    let buf = process_band(input, w, 3, 0, h, window, recipe, &stage, &mut gpu_failed);
    let lens = detail::Geometry::new(window.frame_w, window.frame_h, recipe);
    let (fw, fh) = (window.frame_w as f32, window.frame_h as f32);
    let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
    output.resize(out_len, 0u8);
    output.par_chunks_mut(ow * 3).enumerate().for_each(|(j, row)| {
        let gy = oy.saturating_add(j);
        for i in 0..ow {
            let gx = ox.saturating_add(i);
            let src = match &lens {
                Some(l) => l.source(gx as f32, gy as f32),
                None => Some((gx as f32, gy as f32)),
            };
            let px = match src {
                Some((sx, sy)) if sx >= 0.0 && sx <= fw - 1.0 && sy >= 0.0 && sy <= fh - 1.0 => {
                    // Source position inside this buffer; clamped at its edges
                    let lx = (sx - window.x0 as f32).clamp(0.0, (w - 1) as f32);
                    let ly = (sy - window.y0 as f32).clamp(0.0, (h - 1) as f32);
                    let (x0, y0) = ((lx.floor() as usize).min(w - 1), (ly.floor() as usize).min(h - 1));
                    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                    let (fx, fy) = ((lx - x0 as f32).clamp(0.0, 1.0), (ly - y0 as f32).clamp(0.0, 1.0));
                    let at = |yy: usize, xx: usize, c: usize| buf[(yy * w + xx) * 3 + c];
                    let sample = |c: usize| {
                        let top = at(y0, x0, c) * (1.0 - fx) + at(y0, x1, c) * fx;
                        let bottom = at(y1, x0, c) * (1.0 - fx) + at(y1, x1, c) * fx;
                        top * (1.0 - fy) + bottom * fy
                    };
                    (sample(0), sample(1), sample(2))
                }
                _ => (0.0, 0.0, 0.0),
            };
            let (r, g, b) = detail::apply_vignette_cropped(
                px.0,
                px.1,
                px.2,
                gx,
                gy,
                window.frame_w,
                window.frame_h,
                recipe.vignette,
                crop,
            );
            row[i * 3] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            row[i * 3 + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            row[i * 3 + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    output
}

/// Renders part of an unclipped scene-linear float frame to 8-bit RGB, for the viewport's
/// 1:1 detail / loupe view on OpenEXR / Radiance HDR / float TIFF files (`BUG-BE-18`).
pub fn render_region_f32_8(
    input: &[f32],
    w: usize,
    h: usize,
    window: Window,
    out: (usize, usize, usize, usize),
    recipe: &Recipe,
    transfer: Transfer,
) -> Vec<u8> {
    let (ox, oy, ow, oh) = out;
    let Some(out_len) = ow.checked_mul(oh).and_then(|n| n.checked_mul(3)) else {
        return Vec::new();
    };
    let Some(in_len) = w.checked_mul(h).and_then(|n| n.checked_mul(3)) else {
        return Vec::new();
    };
    if w == 0
        || h == 0
        || ow == 0
        || oh == 0
        || window.frame_w == 0
        || window.frame_h == 0
        || input.len() < in_len
    {
        return Vec::new();
    }
    if ox.checked_add(ow).is_none_or(|end| end > window.frame_w)
        || oy.checked_add(oh).is_none_or(|end| end > window.frame_h)
    {
        return Vec::new();
    }
    let mut output = Vec::new();
    if output.try_reserve_exact(out_len).is_err() {
        return Vec::new();
    }
    let (wb_r, wb_g, wb_b) = white_balance::kelvin_to_rgb_multipliers(recipe.wb_temperature, recipe.wb_tint);
    let exp_factor = safe_exp_factor(recipe.exposure, recipe.baseline_exposure);
    let ops = PointOps::new_with_transfer(recipe, transfer);
    let (kr, kg, kb) = (wb_r * exp_factor, wb_g * exp_factor, wb_b * exp_factor);

    let mut buf = vec![0.0f32; in_len];
    buf.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        let in_row = &input[y * w * 3..(y + 1) * w * 3];
        for x in 0..w {
            let px = x * 3;
            let (r, g, b) = ops.apply(
                transfer.encode(in_row[px].max(0.0) * kr),
                transfer.encode(in_row[px + 1].max(0.0) * kg),
                transfer.encode(in_row[px + 2].max(0.0) * kb),
            );
            row[px] = r.max(0.0);
            row[px + 1] = g.max(0.0);
            row[px + 2] = b.max(0.0);
        }
    });
    if !recipe.layers.is_empty() {
        let inv_w = 1.0 / (window.frame_w as f32).max(1.0);
        let inv_h = 1.0 / (window.frame_h as f32).max(1.0);
        buf.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
            let v = (window.y0.saturating_add(y) as f32 + 0.5) * inv_h;
            for x in 0..w {
                let u = (window.x0.saturating_add(x) as f32 + 0.5) * inv_w;
                let px = x * 3;
                let (lr, lg, lb) = layers::apply_layers_pixel_with_transfer(row[px], row[px + 1], row[px + 2], &recipe.layers, u, v, &transfer);
                row[px] = lr.max(0.0);
                row[px + 1] = lg.max(0.0);
                row[px + 2] = lb.max(0.0);
            }
        });
    }
    let scale = frame_scale(window.frame_w, window.frame_h);
    neighbourhood_passes(&mut buf, w, h, recipe, scale, true);
    if recipe.grain_amount.is_finite()
        && recipe.grain_amount > 0.001
        && let Ok(w_u32) = u32::try_from(w)
    {
        film_grain::apply_film_grain_window(
            &mut buf,
            w_u32,
            window.x0 as u32,
            window.y0 as u32,
            recipe.grain_amount,
            recipe.grain_size,
            recipe.grain_roughness,
            scale,
        );
    }

    let lens = detail::Geometry::new(window.frame_w, window.frame_h, recipe);
    let (fw, fh) = (window.frame_w as f32, window.frame_h as f32);
    let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
    output.resize(out_len, 0u8);
    output.par_chunks_mut(ow * 3).enumerate().for_each(|(j, row)| {
        let gy = oy.saturating_add(j);
        for i in 0..ow {
            let gx = ox.saturating_add(i);
            let src = match &lens {
                Some(l) => l.source(gx as f32, gy as f32),
                None => Some((gx as f32, gy as f32)),
            };
            let px = match src {
                Some((sx, sy)) if sx >= 0.0 && sx <= fw - 1.0 && sy >= 0.0 && sy <= fh - 1.0 => {
                    let lx = (sx - window.x0 as f32).clamp(0.0, (w - 1) as f32);
                    let ly = (sy - window.y0 as f32).clamp(0.0, (h - 1) as f32);
                    let (x0, y0) = ((lx.floor() as usize).min(w - 1), (ly.floor() as usize).min(h - 1));
                    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                    let (fx, fy) = ((lx - x0 as f32).clamp(0.0, 1.0), (ly - y0 as f32).clamp(0.0, 1.0));
                    let at = |yy: usize, xx: usize, c: usize| buf[(yy * w + xx) * 3 + c];
                    let sample = |c: usize| {
                        let top = at(y0, x0, c) * (1.0 - fx) + at(y0, x1, c) * fx;
                        let bottom = at(y1, x0, c) * (1.0 - fx) + at(y1, x1, c) * fx;
                        top * (1.0 - fy) + bottom * fy
                    };
                    (sample(0), sample(1), sample(2))
                }
                _ => (0.0, 0.0, 0.0),
            };
            let (r, g, b) = detail::apply_vignette_cropped(
                px.0,
                px.1,
                px.2,
                gx,
                gy,
                window.frame_w,
                window.frame_h,
                recipe.vignette,
                crop,
            );
            row[i * 3] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            row[i * 3 + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            row[i * 3 + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    output
}

/// The frame rectangle (x, y, width, height) [`render_region_8`] needs as input to
/// render `out` of a `frame_w` x `frame_h` frame with `recipe`.
pub fn region_source(out: (usize, usize, usize, usize), frame_w: usize, frame_h: usize, recipe: &Recipe) -> (usize, usize, usize, usize) {
    if frame_w == 0 || frame_h == 0 {
        return (0, 0, 0, 0);
    }
    let (ox, oy, ow, oh) = out;
    let ox_end = ox.saturating_add(ow);
    let oy_end = oy.saturating_add(oh);
    let (mut x0, mut y0, mut x1, mut y1) = (ox as f32, oy as f32, ox_end as f32, oy_end as f32);
    if let Some(lens) = detail::Geometry::new(frame_w, frame_h, recipe) {
        // The distortion is radial and monotonic, so the border of the output maps to
        // the border of what it reads
        let steps = 32;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let (ex, ey) = (ox as f32 + t * ow as f32, oy as f32 + t * oh as f32);
            for (x, y) in [(ex, oy as f32), (ex, oy_end as f32), (ox as f32, ey), (ox_end as f32, ey)] {
                if let Some((sx, sy)) = lens.source(x, y)
                    && sx.is_finite()
                    && sy.is_finite()
                {
                    x0 = x0.min(sx);
                    y0 = y0.min(sy);
                    x1 = x1.max(sx);
                    y1 = y1.max(sy);
                }
            }
        }
    }
    let halo = band_halo(frame_scale(frame_w, frame_h)) as f32 + 2.0;
    let x0 = ((x0 - halo).floor().clamp(0.0, frame_w as f32) as usize).min(frame_w - 1);
    let y0 = ((y0 - halo).floor().clamp(0.0, frame_h as f32) as usize).min(frame_h - 1);
    let x1 = ((x1 + halo).ceil().clamp(0.0, frame_w as f32) as usize).min(frame_w);
    let y1 = ((y1 + halo).ceil().clamp(0.0, frame_h as f32) as usize).min(frame_h);
    (x0, y0, x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1))
}

/// Passes 1 to 4 (point operations, local masks, presence, detail, defringe, grain) for rows
/// `y0..y1` of `input` (`w` pixels wide), which sits in the frame as `window` says. Rows near the band's edges only serve as context for the neighbourhood
/// passes; the caller keeps the rows at least [`band_halo`] away from a cut.
#[allow(clippy::too_many_arguments)]
fn process_band(
    input: &[u16],
    w: usize,
    ch: usize,
    y0: usize,
    y1: usize,
    window: Window,
    recipe: &Recipe,
    stage: &PointStage<'_>,
    gpu_failed: &mut bool,
) -> Vec<f32> {
    let rows = y1.saturating_sub(y0);
    let scale = frame_scale(window.frame_w, window.frame_h);
    let frame = (window.x0, window.y0.saturating_add(y0), window.frame_w, window.frame_h);
    if !recipe_scalars_safe_for_gpu(recipe) {
        *gpu_failed = true;
    }
    let (local_done, chained) = if *gpu_failed {
        (false, None)
    } else {
        match crate::gpu::local::run_chained_checked(input, w, ch, y0, y1, recipe, &stage.gpu_inputs(), scale, frame) {
            crate::gpu::StageOutcome::Done(buf) => (true, Some(buf)),
            crate::gpu::StageOutcome::Failed => {
                *gpu_failed = true;
                (false, None)
            }
            crate::gpu::StageOutcome::Skipped => (false, None),
        }
    };
    let gpu = if local_done {
        chained
    } else if *gpu_failed {
        None
    } else {
        match crate::gpu::point_ops::run_checked(input, w, ch, y0, y1, recipe, &stage.gpu_inputs()) {
            crate::gpu::StageOutcome::Done(buf) => Some(buf),
            crate::gpu::StageOutcome::Failed => {
                *gpu_failed = true;
                None
            }
            crate::gpu::StageOutcome::Skipped => None,
        }
    };
    let on_gpu = gpu.is_some();
    let mut buf = gpu.unwrap_or_else(|| vec![0.0f32; rows * w * 3]);

    buf.par_chunks_mut(w * 3).enumerate().filter(|_| !on_gpu).for_each(|(i, row)| {
        let y = y0 + i;
        let in_row = &input[y * w * ch..(y + 1) * w * ch];
        for x in 0..w {
            let (r, g, b) = stage.apply(in_row[x * ch], in_row[x * ch + 1], in_row[x * ch + 2]);
            row[x * 3] = r;
            row[x * 3 + 1] = g;
            row[x * 3 + 2] = b;
        }
    });

    // Local layered mask adjustments, positioned in whole-frame coordinates
    if !local_done && !recipe.layers.is_empty() {
        let inv_w = 1.0 / (window.frame_w as f32).max(1.0);
        let inv_h = 1.0 / (window.frame_h as f32).max(1.0);
        buf.par_chunks_mut(w * 3).enumerate().for_each(|(i, row)| {
            let v = (window.y0.saturating_add(y0).saturating_add(i) as f32 + 0.5) * inv_h;
            for x in 0..w {
                let u = (window.x0.saturating_add(x) as f32 + 0.5) * inv_w;
                let px = x * 3;
                let (lr, lg, lb) = layers::apply_layers_pixel_with_transfer(
                    row[px],
                    row[px + 1],
                    row[px + 2],
                    &recipe.layers,
                    u,
                    v,
                    &stage.transfer,
                );
                row[px] = lr;
                row[px + 1] = lg;
                row[px + 2] = lb;
            }
        });
    }

    if !local_done {
        neighbourhood_passes(&mut buf, w, rows, recipe, scale, !*gpu_failed);
    }
    if recipe.grain_amount.is_finite()
        && recipe.grain_amount > 0.001
        && let Ok(w_u32) = u32::try_from(w)
    {
        film_grain::apply_film_grain_window(
            &mut buf,
            w_u32,
            window.x0 as u32,
            window.y0.saturating_add(y0) as u32,
            recipe.grain_amount,
            recipe.grain_size,
            recipe.grain_roughness,
            scale,
        );
    }
    buf
}

/// Generates a Before / After split comparison buffer
pub fn process_split_comparison(
    input: &[u8],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    split_ratio: f32,
) -> (Vec<u8>, HistogramData) {
    let Some((w, _h, ch, _, expected)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default());
    };
    let (processed, hist) = process_buffer(input, width, height, channels, recipe);
    if processed.len() < expected {
        return (Vec::new(), hist);
    }
    let split_x = split_column(width, split_ratio);

    let mut output = vec![0u8; expected];
    output
        .par_chunks_mut(w * ch)
        .enumerate()
        .for_each(|(y, row)| {
            let orig_row = &input[y * w * ch..(y + 1) * w * ch];
            let proc_row = &processed[y * w * ch..(y + 1) * w * ch];

            for x in 0..w {
                let px = x * ch;
                if x < split_x {
                    // BEFORE
                    row[px..px + ch].copy_from_slice(&orig_row[px..px + ch]);
                } else if x == split_x || x == split_x.saturating_add(1) {
                    // Split dividing white line
                    row[px] = 255;
                    row[px + 1] = 255;
                    row[px + 2] = 255;
                    if ch == 4 {
                        row[px + 3] = 255;
                    }
                } else {
                    // AFTER
                    row[px..px + ch].copy_from_slice(&proc_row[px..px + ch]);
                }
            }
        });

    (output, hist)
}

/// Generates a Before / After split comparison buffer from a 16-bit source to an 8-bit viewport buffer
pub fn process_split_comparison_16_to_8(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    split_ratio: f32,
) -> (Vec<u8>, HistogramData) {
    process_split_comparison_16_to_8_ex(input, width, height, channels, recipe, Transfer::srgb(), split_ratio, false, false)
}

/// Extended Before / After split comparison buffer with clipping mask overlay support
pub fn process_split_comparison_16_to_8_ex(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    split_ratio: f32,
    highlight_mask: bool,
    shadow_mask: bool,
) -> (Vec<u8>, HistogramData) {
    let Some((w, _h, ch, _, expected)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default());
    };
    let (processed, hist) = process_buffer_16_to_8_ex(input, width, height, channels, recipe, transfer, highlight_mask, shadow_mask);
    if processed.len() < expected {
        return (Vec::new(), hist);
    }
    let split_x = split_column(width, split_ratio);

    let base_exp = safe_exp_factor(0.0, recipe.baseline_exposure);
    // The source is linear light; BEFORE gets the same baseline exposure and display
    // curve the AFTER path applies, so a neutral recipe looks identical on both halves.
    let before_lut: Vec<u8> = (0u32..=65535u32)
        .map(|v| (transfer.encode((v as f32 / 65535.0) * base_exp).clamp(0.0, 1.0) * 255.0) as u8)
        .collect();

    let mut output = vec![0u8; expected];
    output
        .par_chunks_mut(w * ch)
        .enumerate()
        .for_each(|(y, row)| {
            let orig_row = &input[y * w * ch..(y + 1) * w * ch];
            let proc_row = &processed[y * w * ch..(y + 1) * w * ch];

            for x in 0..w {
                let px = x * ch;
                if x < split_x {
                    // BEFORE (original decoded RAW, same baseline & encoding as AFTER)
                    row[px] = before_lut[orig_row[px] as usize];
                    row[px + 1] = before_lut[orig_row[px + 1] as usize];
                    row[px + 2] = before_lut[orig_row[px + 2] as usize];
                    if ch == 4 {
                        row[px + 3] = (orig_row[px + 3] >> 8) as u8;
                    }
                } else if x == split_x || x == split_x.saturating_add(1) {
                    // White split separator line
                    row[px] = 255;
                    row[px + 1] = 255;
                    row[px + 2] = 255;
                    if ch == 4 {
                        row[px + 3] = 255;
                    }
                } else {
                    // AFTER (Fine-tuned Recipe)
                    row[px..px + ch].copy_from_slice(&proc_row[px..px + ch]);
                }
            }
        });

    (output, hist)
}

/// Processes an unclipped scene-linear `f32` RGB buffer (`>= 0.0`, preserving HDR values
/// above `1.0` from EXR/HDR/float TIFF, `BUG-BE-18`) through the full edit pipeline and
/// returns unclipped display-encoded `f32` RGB (`>= 0.0`).
pub fn render_f32_to_f32(
    input: &[f32],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
) -> Vec<f32> {
    let Some((w, h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return Vec::new();
    };

    let retouched = retouch::apply_f32(input, w, h, ch, &recipe.retouch);
    let input = &*retouched;
    let (wb_r, wb_g, wb_b) = white_balance::kelvin_to_rgb_multipliers(
        recipe.wb_temperature,
        recipe.wb_tint,
    );
    let exp_factor = safe_exp_factor(recipe.exposure, recipe.baseline_exposure);
    let ops = PointOps::new_with_transfer(recipe, transfer);
    let kr = wb_r * exp_factor;
    let kg = wb_g * exp_factor;
    let kb = wb_b * exp_factor;

    let mut f32_buf = vec![0.0f32; num_pixels * 3];
    f32_buf
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y_idx, row_f32)| {
            let in_row = &input[y_idx * w * ch..(y_idx + 1) * w * ch];
            for x in 0..w {
                let px_in = x * ch;
                let px_out = x * 3;
                let r_enc = transfer.encode(in_row[px_in].max(0.0) * kr);
                let g_enc = transfer.encode(in_row[px_in + 1].max(0.0) * kg);
                let b_enc = transfer.encode(in_row[px_in + 2].max(0.0) * kb);
                let (r6, g6, b6) = ops.apply(r_enc, g_enc, b_enc);
                row_f32[px_out] = r6.max(0.0);
                row_f32[px_out + 1] = g6.max(0.0);
                row_f32[px_out + 2] = b6.max(0.0);
            }
        });

    if !recipe.layers.is_empty() {
        let inv_w = 1.0 / (w as f32).max(1.0);
        let inv_h = 1.0 / (h as f32).max(1.0);
        f32_buf
            .par_chunks_mut(w * 3)
            .enumerate()
            .for_each(|(y_idx, row_f32)| {
                let v = (y_idx as f32 + 0.5) * inv_h;
                for x in 0..w {
                    let u = (x as f32 + 0.5) * inv_w;
                    let px = x * 3;
                    let (lr, lg, lb) = layers::apply_layers_pixel_with_transfer(
                        row_f32[px],
                        row_f32[px + 1],
                        row_f32[px + 2],
                        &recipe.layers,
                        u,
                        v,
                        &transfer,
                    );
                    row_f32[px] = lr.max(0.0);
                    row_f32[px + 1] = lg.max(0.0);
                    row_f32[px + 2] = lb.max(0.0);
                }
            });
    }

    let scale = frame_scale(w, h);
    neighbourhood_passes(&mut f32_buf, w, h, recipe, scale, true);

    if recipe.grain_amount.is_finite() && recipe.grain_amount > 0.001 {
        film_grain::apply_film_grain_window(
            &mut f32_buf,
            width,
            0,
            0,
            recipe.grain_amount,
            recipe.grain_size,
            recipe.grain_roughness,
            scale,
        );
    }

    if let Some(geometry) = detail::Geometry::new(w, h, recipe) {
        f32_buf = detail::apply_geometry(&f32_buf, w, h, 3, &geometry);
    }

    if recipe.vignette.is_finite() && recipe.vignette.abs() >= 0.01 {
        let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
        f32_buf
            .par_chunks_mut(w * 3)
            .enumerate()
            .for_each(|(y_idx, row)| {
                for x in 0..w {
                    let px = x * 3;
                    let (r, g, b) = detail::apply_vignette_cropped(
                        row[px],
                        row[px + 1],
                        row[px + 2],
                        x,
                        y_idx,
                        w,
                        h,
                        recipe.vignette,
                        crop,
                    );
                    row[px] = r.max(0.0);
                    row[px + 1] = g.max(0.0);
                    row[px + 2] = b.max(0.0);
                }
            });
    }

    f32_buf
}

/// Renders an unclipped scene-linear `f32` RGB buffer into 16-bit display-encoded RGB (`0..65535`).
pub fn render_f32_to_16(
    input: &[f32],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
) -> Vec<u16> {
    let f32_buf = render_f32_to_f32(input, width, height, channels, recipe, transfer);
    f32_buf
        .into_par_iter()
        .map(|v| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16)
        .collect()
}

/// Renders a 16-bit linear RGB RAW buffer into unclipped display-encoded `f32` RGB (`>= 0.0`,
/// retaining > 1.0 highlight headroom for PQ10 / HLG10 / ISO 21496-1 Gain Map and OpenEXR exports).
pub fn render_16_to_f32(
    input: &[u16],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
) -> Vec<f32> {
    let Some((w, h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return Vec::new();
    };

    let retouched = retouch::apply(input, w, h, ch, &recipe.retouch);
    let input = &*retouched;
    let stage = PointStage::new(recipe, transfer);
    let lens = detail::Geometry::new(w, h, recipe);
    let clean = sanitized_scalar_recipe(recipe);
    let gpu_safe = recipe_scalars_safe_for_gpu(recipe);
    let scale = frame_scale(w, h);
    let halo = crate::gpu::local::required_halo(&clean, scale);
    let effective_max_rows = if gpu_safe {
        match crate::gpu::local::recommended_band_rows(w, h, &clean, scale) {
            Some(gpu_rows) => BAND_ROWS.min(gpu_rows).max(1),
            None => BAND_ROWS,
        }
    } else {
        BAND_ROWS
    };
    let bands = h.div_ceil(effective_max_rows).max(1);
    let band_rows = h.div_ceil(bands).max(1);

    let mut out = vec![0.0f32; num_pixels * 3];
    let mut gpu_failed = !gpu_safe;
    for y0 in (0..h).step_by(band_rows) {
        let y1 = (y0 + band_rows).min(h);
        let (by0, by1) = (y0.saturating_sub(halo), (y1 + halo).min(h));
        let band = process_band(input, w, ch, by0, by1, Window::whole(w, h), recipe, &stage, &mut gpu_failed);
        let inner = &band[(y0 - by0) * w * 3..(y1 - by0) * w * 3];
        out[y0 * w * 3..y1 * w * 3].copy_from_slice(inner);
    }

    if let Some(lens) = lens {
        out = detail::apply_geometry(&out, w, h, 3, &lens);
    }
    if recipe.vignette.is_finite() && recipe.vignette.abs() >= 0.01 {
        let crop = (recipe.crop_x, recipe.crop_y, recipe.crop_w, recipe.crop_h);
        out.par_chunks_mut(w * 3).enumerate().for_each(|(y_idx, row)| {
            for x in 0..w {
                let px = x * 3;
                let (r, g, b) = detail::apply_vignette_cropped(
                    row[px],
                    row[px + 1],
                    row[px + 2],
                    x,
                    y_idx,
                    w,
                    h,
                    recipe.vignette,
                    crop,
                );
                row[px] = r.max(0.0);
                row[px + 1] = g.max(0.0);
                row[px + 2] = b.max(0.0);
            }
        });
    }
    out
}

/// Interactive 8-bit preview renderer for unclipped scene-linear `f32` HDR buffers (`BUG-BE-18`).
#[allow(clippy::too_many_arguments)]
pub fn process_buffer_f32_to_8_proof(
    input: &[f32],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    highlight_mask: bool,
    shadow_mask: bool,
    proof_lut: Option<&crate::icc::SoftProofLut>,
) -> (Vec<u8>, HistogramData) {
    let Some((w, h, _, _, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default());
    };
    let f32_buf = render_f32_to_f32(input, width, height, channels, recipe, transfer);
    let mut output: Vec<u8> = f32_buf
        .into_par_iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
        .collect();
    let hist = compute_histogram_with_dimensions(&output, w, h, 3);
    if let Some(lut) = proof_lut {
        lut.apply_rgb8(&mut output);
    }
    clipping_overlay(&mut output, 3, highlight_mask, shadow_mask);
    (output, hist)
}

/// Convenience 8-bit preview wrapper for unclipped `f32` HDR buffers using IEC sRGB transfer.
pub fn process_buffer_f32_to_8(
    input: &[f32],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
) -> (Vec<u8>, HistogramData) {
    process_buffer_f32_to_8_proof(input, width, height, channels, recipe, Transfer::srgb(), false, false, None)
}

/// Before / After split comparison for unclipped scene-linear `f32` HDR buffers.
#[allow(clippy::too_many_arguments)]
pub fn process_split_comparison_f32_to_8_ex(
    input: &[f32],
    width: u32,
    height: u32,
    channels: u32,
    recipe: &Recipe,
    transfer: Transfer,
    split_ratio: f32,
    highlight_mask: bool,
    shadow_mask: bool,
) -> (Vec<u8>, HistogramData) {
    let Some((w, _h, ch, num_pixels, _)) = validate_buffer_dims(width, height, channels, input.len()) else {
        return (Vec::new(), HistogramData::default());
    };
    let out_len = num_pixels * 3;
    let (processed, hist) = process_buffer_f32_to_8_proof(
        input,
        width,
        height,
        channels,
        recipe,
        transfer,
        highlight_mask,
        shadow_mask,
        None,
    );
    if processed.len() < out_len {
        return (Vec::new(), hist);
    }
    let split_x = split_column(width, split_ratio);
    let base_exp = safe_exp_factor(0.0, recipe.baseline_exposure);

    let mut output = vec![0u8; out_len];
    output
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            let orig_row = &input[y * w * ch..(y + 1) * w * ch];
            let proc_row = &processed[y * w * 3..(y + 1) * w * 3];
            for x in 0..w {
                let dst = x * 3;
                if x < split_x {
                    let src = x * ch;
                    row[dst] = (transfer.encode(orig_row[src].max(0.0) * base_exp).clamp(0.0, 1.0) * 255.0) as u8;
                    row[dst + 1] = (transfer.encode(orig_row[src + 1].max(0.0) * base_exp).clamp(0.0, 1.0) * 255.0) as u8;
                    row[dst + 2] = (transfer.encode(orig_row[src + 2].max(0.0) * base_exp).clamp(0.0, 1.0) * 255.0) as u8;
                } else if x == split_x || x == split_x.saturating_add(1) {
                    row[dst] = 255;
                    row[dst + 1] = 255;
                    row[dst + 2] = 255;
                } else {
                    row[dst..dst + 3].copy_from_slice(&proc_row[dst..dst + 3]);
                }
            }
        });
    (output, hist)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Banding must not change the result: every neighbourhood pass and the grain are on.
    #[test]
    fn banded_export_matches_single_piece() {
        let (w, h) = (97usize, 260usize);
        let input: Vec<u16> = (0..w * h * 3)
            .map(|i| {
                let (p, c) = (i / 3, i % 3);
                let (x, y) = (p % w, p / w);
                (((x * 37 + y * 53 + c * 101) % 251) as u16) * 200 + ((x ^ y) as u16 & 63) * 100
            })
            .collect();
        let mut recipe = Recipe {
            clarity: 40.0,
            texture: 30.0,
            dehaze: 20.0,
            midtone_detail: 25.0,
            sharpness: 50.0,
            denoise_lum: 30.0,
            denoise_col: 60.0,
            grain_amount: 20.0,
            vignette: -30.0,
            defringe: 60.0,
            ..Default::default()
        };
        for lens in [0.0, 25.0] {
            recipe.lens_distortion = lens;
            let t = Transfer::bt709();
            let whole = process_16_to_16_banded(&input, w as u32, h as u32, 3, &recipe, t, h);
            let banded = process_16_to_16_banded(&input, w as u32, h as u32, 3, &recipe, t, 40);
            let worst = whole.iter().zip(&banded).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            // Rolling blur sums start at a different row, so float rounding can move a
            // value by one step (two with lens distortion's 15-bit intermediate)
            assert!(worst <= 2, "lens {lens}: max difference {worst}");
        }
    }

    /// A region rendered from its source window matches the same pixels of the whole frame.
    #[test]
    fn region_render_matches_whole_frame() {
        let (w, h) = (180usize, 140usize);
        let input: Vec<u16> = (0..w * h * 3)
            .map(|i| {
                let (p, c) = (i / 3, i % 3);
                let (x, y) = (p % w, p / w);
                (((x * 37 + y * 53 + c * 101) % 251) as u16) * 200 + ((x ^ y) as u16 & 63) * 100
            })
            .collect();
        let mut recipe = Recipe {
            clarity: 40.0,
            sharpness: 50.0,
            denoise_col: 60.0,
            grain_amount: 20.0,
            vignette: -30.0,
            defringe: 60.0,
            ..Default::default()
        };
        let t = Transfer::bt709();
        for (lens, keystone) in [(0.0, 0.0), (25.0, 0.0), (-25.0, 0.0), (0.0, 40.0), (15.0, -30.0)] {
            recipe.lens_distortion = lens;
            recipe.perspective_vertical = keystone;
            recipe.perspective_horizontal = keystone * 0.5;
            let whole = render_region_8(&input, w, h, Window::whole(w, h), (0, 0, w, h), &recipe, t);
            let out = (110, 9, 50, 40);
            let (sx, sy, sw, sh) = region_source(out, w, h, &recipe);
            let crop: Vec<u16> = (sy..sy + sh).flat_map(|y| input[(y * w + sx) * 3..(y * w + sx + sw) * 3].to_vec()).collect();
            let window = Window { x0: sx, y0: sy, frame_w: w, frame_h: h };
            let part = render_region_8(&crop, sw, sh, window, out, &recipe, t);
            let mut worst = 0;
            for j in 0..out.3 {
                for i in 0..out.2 * 3 {
                    let a = whole[((out.1 + j) * w + out.0) * 3 + i];
                    worst = worst.max(a.abs_diff(part[j * out.2 * 3 + i]));
                }
            }
            assert!(worst <= 1, "lens {lens}, keystone {keystone}: max difference {worst}");
        }
    }

    #[test]
    fn baked_point_ops_match_direct_evaluation() {
        let mut recipe = Recipe {
            contrast: 30.0,
            highlights: -40.0,
            shadows: 35.0,
            vibrance: 25.0,
            saturation: 10.0,
            film_simulation: "fuji_classic_chrome".into(),
            color_chrome: 50.0,
            ..Recipe::default()
        };
        recipe.hsl_hue[2] = 20.0;
        recipe.hsl_sat[4] = -30.0;
        let ops = PointOps::new(&recipe);
        let lut = ops.bake();
        let (mut worst, mut total, mut n) = (0.0f32, 0.0f32, 0);
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..200_000 {
            let (r, g, b) = (rnd() * BAKE_MAX, rnd() * BAKE_MAX, rnd() * BAKE_MAX);
            let exact = ops.apply(r, g, b);
            let baked = lut.sample(r, g, b);
            for (e, k) in [(exact.0, baked.0), (exact.1, baked.1), (exact.2, baked.2)] {
                let d = (e.clamp(0.0, 1.0) - k.clamp(0.0, 1.0)).abs() * 255.0;
                worst = worst.max(d);
                total += d;
                n += 1;
            }
        }
        let mean = total / n as f32;
        // Sub-level on average; only saturated colours right at black, where the tone
        // stage crushes to zero, stay a few levels apart
        assert!(mean < 0.25, "mean difference {mean}");
        assert!(worst < 6.0, "max difference {worst}");
    }

    #[test]
    fn bilinear_samplers_preserve_right_and_bottom_edges() {
        let (w, h) = (16usize, 12usize);
        let input = vec![32768u16; w * h * 3];
        let recipe = Recipe::default();
        let t = Transfer::bt709();

        let rendered = render_region_8(&input, w, h, Window::whole(w, h), (0, 0, w, h), &recipe, t);
        let center_px = &rendered[(6 * w + 8) * 3..(6 * w + 8) * 3 + 3];
        let right_edge_px = &rendered[(6 * w + (w - 1)) * 3..(6 * w + (w - 1)) * 3 + 3];
        let bottom_edge_px = &rendered[((h - 1) * w + 8) * 3..((h - 1) * w + 8) * 3 + 3];
        let corner_px = &rendered[((h - 1) * w + (w - 1)) * 3..((h - 1) * w + (w - 1)) * 3 + 3];
        assert!(center_px[0] > 100, "center pixel should be bright, got {:?}", center_px);
        assert_eq!(right_edge_px, center_px, "right edge must match interior");
        assert_eq!(bottom_edge_px, center_px, "bottom edge must match interior");
        assert_eq!(corner_px, center_px, "bottom-right corner must match interior");

        let geom_recipe = Recipe { lens_distortion: 10.0, ..Recipe::default() };
        let geom = detail::Geometry::new(w, h, &geom_recipe).expect("geometry active");
        let flat_f32 = vec![0.5f32; w * h * 3];
        let warped_f32 = detail::apply_geometry(&flat_f32, w, h, 3, &geom);
        for y in 0..h {
            if let Some((sx, sy)) = geom.source((w - 1) as f32, y as f32)
                && sx >= 0.0
                && sx <= (w - 1) as f32
                && sy >= 0.0
                && sy <= (h - 1) as f32
            {
                assert!(
                    (warped_f32[(y * w + (w - 1)) * 3] - 0.5).abs() < 1e-4,
                    "apply_geometry right edge at y={y} must not be black"
                );
            }
        }
        let flat_pre = vec![(0.5 * PRE_DISTORTION_SCALE) as u16; w * h * 3];
        let remapped = remap_16_cpu(&flat_pre, w, h, &geom, &geom_recipe);
        for x in 0..w {
            if let Some((sx, sy)) = geom.source(x as f32, (h - 1) as f32)
                && sx >= 0.0
                && sx <= (w - 1) as f32
                && sy >= 0.0
                && sy <= (h - 1) as f32
            {
                assert!(
                    remapped[((h - 1) * w + x) * 3] > 30000,
                    "remap_16_cpu bottom edge at x={x} must not be black"
                );
            }
        }
    }

    #[test]
    fn split_comparison_before_matches_neutral_after_with_baseline_exposure() {
        let (w, h) = (32u32, 16u32);
        let input = vec![16384u16; (w * h * 3) as usize];
        let recipe = Recipe {
            baseline_exposure: 1.0,
            sharpness: 0.0,
            denoise_col: 0.0,
            denoise_lum: 0.0,
            ..Recipe::default()
        };
        let (split, _) = process_split_comparison_16_to_8_ex(
            &input,
            w,
            h,
            3,
            &recipe,
            Transfer::bt709(),
            0.5,
            false,
            false,
        );
        let before_px = &split[(8 * w as usize + 4) * 3..(8 * w as usize + 4) * 3 + 3];
        let after_px = &split[(8 * w as usize + 24) * 3..(8 * w as usize + 24) * 3 + 3];
        for c in 0..3 {
            assert!(
                before_px[c].abs_diff(after_px[c]) <= 1,
                "BEFORE ({:?}) and neutral AFTER ({:?}) must match when baseline_exposure != 0",
                before_px,
                after_px
            );
        }
    }

    #[test]
    fn public_apis_guard_invalid_dims_channels_overflow_and_short_buffers() {
        let recipe = Recipe::default();
        let t = Transfer::srgb();
        let bad_cases: &[(u32, u32, u32)] = &[
            (0, 4, 3),
            (4, 0, 3),
            (4, 4, 0),
            (4, 4, 1),
            (4, 4, 2),
            (u32::MAX, u32::MAX, 3),
            (16, 16, 3), // short buffer below
        ];
        let short_u8 = [128u8; 6];
        let short_u16 = [32768u16; 6];
        let short_f32 = [0.5f32; 6];

        for &(w, h, ch) in bad_cases {
            assert!(process_buffer(&short_u8, w, h, ch, &recipe).0.is_empty());
            assert!(process_buffer_16_to_8(&short_u16, w, h, ch, &recipe).0.is_empty());
            assert!(process_buffer_16_to_8_ex(&short_u16, w, h, ch, &recipe, t, true, true).0.is_empty());
            assert!(process_buffer_16_to_8_proof(&short_u16, w, h, ch, &recipe, t, false, false, None).0.is_empty());
            assert!(try_process_preview_dmabuf(
                &short_u16,
                w,
                h,
                ch,
                &recipe,
                t,
                crate::preview_shm::ColorSpaceTag::Srgb,
                None
            ).is_none());
            assert!(process_buffer_16_to_16(&short_u16, w, h, ch, &recipe).0.is_empty());
            assert!(process_buffer_16_to_16_ex(&short_u16, w, h, ch, &recipe, t).0.is_empty());
            assert!(render_16(&short_u16, w, h, ch, &recipe, t).is_empty());
            assert!(render_f32_to_f32(&short_f32, w, h, ch, &recipe, t).is_empty());
            assert!(render_f32_to_16(&short_f32, w, h, ch, &recipe, t).is_empty());
            assert!(render_16_to_f32(&short_u16, w, h, ch, &recipe, t).is_empty());
            assert!(process_buffer_f32_to_8(&short_f32, w, h, ch, &recipe).0.is_empty());
            assert!(process_buffer_f32_to_8_proof(&short_f32, w, h, ch, &recipe, t, true, true, None).0.is_empty());
            assert!(process_split_comparison(&short_u8, w, h, ch, &recipe, f32::NAN).0.is_empty());
            assert!(process_split_comparison_16_to_8(&short_u16, w, h, ch, &recipe, f32::NAN).0.is_empty());
            assert!(process_split_comparison_16_to_8_ex(&short_u16, w, h, ch, &recipe, t, f32::NAN, false, false).0.is_empty());
            assert!(process_split_comparison_f32_to_8_ex(&short_f32, w, h, ch, &recipe, t, f32::NAN, false, false).0.is_empty());
        }

        // Oversized input with trailing bytes + NaN split_ratio must not panic in process_split_comparison.
        let oversized_u8 = vec![100u8; 4 * 4 * 3 + 7];
        let (split_out, _) = process_split_comparison(&oversized_u8, 4, 4, 3, &recipe, f32::NAN);
        assert_eq!(split_out.len(), 4 * 4 * 3);

        // render_region_8 / render_region_f32_8 / region_source overflow, OOM, and short-input guards.
        assert!(render_region_8(&short_u16, 4, 4, Window::whole(4, 4), (0, 0, 2, 2), &recipe, t).is_empty());
        assert!(render_region_8(&short_u16, 4, 4, Window::whole(4, 4), (0, 0, usize::MAX, 2), &recipe, t).is_empty());
        assert!(render_region_f32_8(&short_f32, 4, 4, Window::whole(4, 4), (0, 0, 2, 2), &recipe, t).is_empty());
        assert!(render_region_f32_8(&short_f32, 4, 4, Window::whole(4, 4), (0, 0, usize::MAX, 2), &recipe, t).is_empty());
        // Invalid/empty input with huge output rect must return empty immediately (no 30 GB OOM).
        assert!(render_region_8(&[], 0, 0, Window::whole(0, 0), (0, 0, 1_000_000_000, 10), &recipe, t).is_empty());
        assert!(render_region_f32_8(&[], 0, 0, Window::whole(0, 0), (0, 0, 1_000_000_000, 10), &recipe, t).is_empty());

        // Defect 4D: valid 4x4 input + out-of-frame `out` (and spoofed huge Window failing try_reserve_exact)
        // must return empty immediately without OOM abort.
        let valid_u16 = [10000u16; 4 * 4 * 3];
        let valid_f32 = [0.5f32; 4 * 4 * 3];
        for bad_out in [
            (0, 0, 1_000_000_000, 10),
            (2, 2, 3, 3),
            (usize::MAX, 0, 1, 1),
            (0, usize::MAX, 1, 1),
        ] {
            assert!(render_region_8(&valid_u16, 4, 4, Window::whole(4, 4), bad_out, &recipe, t).is_empty());
            assert!(render_region_f32_8(&valid_f32, 4, 4, Window::whole(4, 4), bad_out, &recipe, t).is_empty());
        }
        let spoofed_window = Window {
            x0: 0,
            y0: 0,
            frame_w: 1_000_000_000,
            frame_h: 1_000_000,
        };
        assert!(render_region_8(&valid_u16, 4, 4, spoofed_window, (0, 0, 1_000_000_000, 1_000_000), &recipe, t).is_empty());
        assert!(render_region_f32_8(&valid_f32, 4, 4, spoofed_window, (0, 0, 1_000_000_000, 1_000_000), &recipe, t).is_empty());

        // region_source with usize::MAX + perspective must not overflow and must satisfy sx + sw <= frame_w.
        assert_eq!(region_source((usize::MAX, usize::MAX, 10, 10), 0, 0, &recipe), (0, 0, 0, 0));
        let persp_recipe = Recipe { perspective_vertical: 10.0, ..Default::default() };
        let (rsx, rsy, rsw, rsh) = region_source((0, 0, 10, 10), usize::MAX, usize::MAX, &persp_recipe);
        assert!(rsw >= 1 && rsx.checked_add(rsw).is_some());
        assert!(rsh >= 1 && rsy.checked_add(rsh).is_some());
        let (rx2, ry2, rw2, rh2) = region_source((16_777_210, 16_777_210, 10, 10), 16_777_220, 16_777_220, &persp_recipe);
        assert!(rx2 + rw2 <= 16_777_220 && ry2 + rh2 <= 16_777_220);

        // render_region_8 / render_region_f32_8 with huge Window (u32::MAX origin & 1<<32 frame)
        // plus perspective, film grain, and vignette must complete cleanly with exact 2x2x3 output.
        let extreme_window = Window {
            x0: u32::MAX as usize,
            y0: u32::MAX as usize,
            frame_w: 1usize << 32,
            frame_h: 1usize << 32,
        };
        let combined_recipe = Recipe {
            perspective_vertical: 10.0,
            grain_amount: 50.0,
            vignette: -40.0,
            ..Default::default()
        };
        let reg_u16 = vec![10000u16; 4 * 4 * 3];
        let reg_f32 = vec![0.25f32; 4 * 4 * 3];
        assert_eq!(render_region_8(&reg_u16, 4, 4, extreme_window, (0, 0, 2, 2), &combined_recipe, t).len(), 12);
        assert_eq!(render_region_f32_8(&reg_f32, 4, 4, extreme_window, (0, 0, 2, 2), &combined_recipe, t).len(), 12);

        // clipping_overlay with ch < 3 and non-multiple trailing bytes must not panic.
        let mut buf5 = vec![255u8; 5];
        clipping_overlay(&mut buf5, 0, true, true);
        clipping_overlay(&mut buf5, 2, true, true);
        clipping_overlay(&mut buf5, 3, true, true);
        assert_eq!(&buf5[..3], &[255, 0, 0]);
        assert_eq!(&buf5[3..], &[255, 255]);

        // band_halo with non-finite scales must not overflow.
        assert!(band_halo(f32::INFINITY) > 0);
        assert_eq!(band_halo(f32::NAN), band_halo(1.0));
    }

    #[test]
    fn render_f32_and_16_to_f32_stay_finite_on_non_finite_and_extreme_recipes() {
        let (w, h) = (16usize, 16usize);
        let sdr_f32: Vec<f32> = (0..w * h * 3)
            .map(|i| 0.1 + ((i * 41 + 17) % 100) as f32 / 99.0 * 0.7)
            .collect();
        let hdr_f32: Vec<f32> = (0..w * h * 3)
            .map(|i| 0.5 + ((i * 59 + 11) % 100) as f32 / 99.0 * 120.0)
            .collect();
        let img_u16: Vec<u16> = (0..w * h * 3)
            .map(|i| 2000 + (((i * 67 + 23) % 200) as u16) * 280)
            .collect();
        let img_u8: Vec<u8> = (0..w * h * 3)
            .map(|i| 20 + ((i * 31 + 13) % 210) as u8)
            .collect();
        let t = Transfer::srgb();

        let bad_vals = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e38, -1e38, f32::MAX];
        for &v in &bad_vals {
            let single_field_recipes = [
                Recipe { clarity: v, ..Recipe::default() },
                Recipe { texture: v, ..Recipe::default() },
                Recipe { dehaze: v, ..Recipe::default() },
                Recipe { midtone_detail: v, ..Recipe::default() },
                Recipe { sharpness: v, ..Recipe::default() },
                Recipe { denoise_lum: v, ..Recipe::default() },
                Recipe { denoise_col: v, ..Recipe::default() },
                Recipe { vignette: v, ..Recipe::default() },
                Recipe { exposure: v, ..Recipe::default() },
                Recipe { baseline_exposure: v, ..Recipe::default() },
                Recipe { contrast: v, contrast_pivot: v, ..Recipe::default() },
                Recipe { highlights: v, shadows: v, whites: v, blacks: v, ..Recipe::default() },
                Recipe { saturation: v, vibrance: v, color_boost: v, ..Recipe::default() },
                Recipe { lift: [v; 3], gamma: [v; 3], gain: [v; 3], offset: [v; 3], lift_luma: v, gamma_luma: v, gain_luma: v, offset_luma: v, ..Recipe::default() },
                Recipe { hsl_hue: [v; 8], hsl_sat: [v; 8], hsl_lum: [v; 8], ..Recipe::default() },
                Recipe { skin_tone_enabled: true, skin_target_hue: v, skin_hue_range: v, skin_uniformity_hue: v, skin_uniformity_sat: v, skin_amount_hue: v, skin_amount_sat: v, ..Recipe::default() },
                Recipe { rgb_mixer_enabled: true, mixer_red_in_r: v, mixer_green_in_r: v, mixer_blue_in_r: v, mixer_red_in_g: v, mixer_green_in_g: v, mixer_blue_in_g: v, mixer_red_in_b: v, mixer_green_in_b: v, mixer_blue_in_b: v, ..Recipe::default() },
                Recipe { film_simulation: "fuji_classic_chrome".into(), film_sim_intensity: v, color_chrome: v, color_chrome_blue: 50.0, ..Recipe::default() },
                // Combined hostile recipe with every scalar set to `v`.
                Recipe {
                    wb_temperature: v,
                    wb_tint: v,
                    exposure: v,
                    baseline_exposure: v,
                    contrast: v,
                    contrast_pivot: v,
                    highlights: v,
                    shadows: v,
                    whites: v,
                    blacks: v,
                    texture: v,
                    clarity: v,
                    dehaze: v,
                    midtone_detail: v,
                    vibrance: v,
                    saturation: v,
                    color_boost: v,
                    curve_highlights: v,
                    curve_lights: v,
                    curve_darks: v,
                    curve_shadows: v,
                    hsl_hue: [v; 8],
                    hsl_sat: [v; 8],
                    hsl_lum: [v; 8],
                    lift: [v; 3],
                    lift_luma: v,
                    gamma: [v; 3],
                    gamma_luma: v,
                    gain: [v; 3],
                    gain_luma: v,
                    offset: [v; 3],
                    offset_luma: v,
                    sharpness: v,
                    denoise_lum: v,
                    denoise_col: v,
                    vignette: v,
                    lens_distortion: v,
                    perspective_vertical: v,
                    perspective_horizontal: v,
                    perspective_scale: v,
                    defringe: v,
                    grain_amount: v,
                    grain_size: v,
                    grain_roughness: v,
                    film_simulation: "fuji_velvia".into(),
                    film_sim_intensity: v,
                    color_chrome: v,
                    color_chrome_blue: v,
                    skin_tone_enabled: true,
                    skin_target_hue: v,
                    skin_hue_range: v,
                    skin_uniformity_hue: v,
                    skin_uniformity_sat: v,
                    skin_amount_hue: v,
                    skin_amount_sat: v,
                    rgb_mixer_enabled: true,
                    mixer_red_in_r: v,
                    mixer_green_in_r: v,
                    mixer_blue_in_r: v,
                    mixer_red_in_g: v,
                    mixer_green_in_g: v,
                    mixer_blue_in_g: v,
                    mixer_red_in_b: v,
                    mixer_green_in_b: v,
                    mixer_blue_in_b: v,
                    ..Recipe::default()
                },
            ];

            for (idx, r) in single_field_recipes.iter().enumerate() {
                assert!(!recipe_scalars_safe_for_gpu(r), "hostile recipe #{idx} (val={v}) must not pass GPU scalar gate");
                let out_sdr = render_f32_to_f32(&sdr_f32, w as u32, h as u32, 3, r, t);
                assert_eq!(out_sdr.len(), w * h * 3);
                assert!(
                    out_sdr.iter().all(|x| x.is_finite()),
                    "render_f32_to_f32 (SDR) produced non-finite float for recipe #{idx} val={v}"
                );
                let out_hdr = render_f32_to_f32(&hdr_f32, w as u32, h as u32, 3, r, t);
                assert_eq!(out_hdr.len(), w * h * 3);
                assert!(
                    out_hdr.iter().all(|x| x.is_finite()),
                    "render_f32_to_f32 (HDR) produced non-finite float for recipe #{idx} val={v}"
                );
                let out_16 = render_16_to_f32(&img_u16, w as u32, h as u32, 3, r, t);
                assert_eq!(out_16.len(), w * h * 3);
                assert!(
                    out_16.iter().all(|x| x.is_finite()),
                    "render_16_to_f32 produced non-finite float for recipe #{idx} val={v}"
                );
            }

            // Combined recipe through 8-bit & region renderers too.
            let combined = single_field_recipes.last().unwrap();
            assert_eq!(process_buffer(&img_u8, w as u32, h as u32, 3, combined).0.len(), w * h * 3);
            assert_eq!(process_buffer_16_to_8(&img_u16, w as u32, h as u32, 3, combined).0.len(), w * h * 3);
            assert_eq!(render_region_8(&img_u16, w, h, Window::whole(w, h), (0, 0, w, h), combined, t).len(), w * h * 3);
            assert_eq!(render_region_f32_8(&sdr_f32, w, h, Window::whole(w, h), (0, 0, w, h), combined, t).len(), w * h * 3);
        }
    }

    #[test]
    fn hostile_layer_shapes_rejected_from_gpu_and_stay_finite_on_cpu() {
        let hostile_shapes = [
            layers::MaskShape::ColorRange { r: 1e20, g: 0.0, b: 0.0, range: 0.2, feather: 0.5 },
            layers::MaskShape::ColorRange { r: 0.5, g: -0.01, b: 0.5, range: 0.2, feather: 0.5 },
            layers::MaskShape::ColorRange { r: 0.5, g: 0.5, b: 1.01, range: 0.2, feather: 0.5 },
            layers::MaskShape::ColorRange { r: 0.5, g: 0.5, b: 0.5, range: 1.5, feather: 0.5 },
            layers::MaskShape::ColorRange { r: 0.5, g: 0.5, b: 0.5, range: 0.2, feather: f32::NAN },
            layers::MaskShape::LinearGradient { start_x: -1e38, start_y: 0.0, end_x: 1e38, end_y: 0.0 },
            layers::MaskShape::LinearGradient { start_x: 0.0, start_y: 2e6, end_x: 1.0, end_y: 0.0 },
            layers::MaskShape::RadialGradient { center_x: 1e7, center_y: 0.5, radius_x: 0.3, radius_y: 0.3, feather: 0.5 },
            layers::MaskShape::LumaRange { min_luma: -2e6, max_luma: 1.0, falloff: 0.1 },
        ];
        let (w, h) = (16usize, 16usize);
        let img_f32 = vec![0.4f32; w * h * 3];
        let img_u16 = vec![24_000u16; w * h * 3];
        let t = Transfer::srgb();

        for (idx, shape) in hostile_shapes.into_iter().enumerate() {
            assert!(
                !shape_is_finite_for_gpu(&shape),
                "hostile shape #{idx} must fail shape_is_finite_for_gpu"
            );
            let recipe = Recipe {
                layers: vec![layers::AdjustmentLayer {
                    enabled: true,
                    opacity: 1.0,
                    exposure: 1.0,
                    shape,
                    ..layers::AdjustmentLayer::default()
                }],
                ..Recipe::default()
            };
            assert!(
                !recipe_scalars_safe_for_gpu(&recipe),
                "hostile layer shape #{idx} must reject GPU offload"
            );
            let out_f32 = render_f32_to_f32(&img_f32, w as u32, h as u32, 3, &recipe, t);
            assert_eq!(out_f32.len(), w * h * 3);
            assert!(out_f32.iter().all(|v| v.is_finite()), "CPU f32 render non-finite for shape #{idx}");
            let (out_u8, _) = process_buffer_16_to_8(&img_u16, w as u32, h as u32, 3, &recipe);
            assert_eq!(out_u8.len(), w * h * 3);
        }

        // Valid shapes remain eligible for GPU offload.
        let valid_shapes = [
            layers::MaskShape::ColorRange { r: 0.6, g: 0.4, b: 0.2, range: 0.25, feather: 0.5 },
            layers::MaskShape::LinearGradient { start_x: 0.0, start_y: 0.0, end_x: 1.0, end_y: 1.0 },
            layers::MaskShape::RadialGradient { center_x: 0.5, center_y: 0.5, radius_x: 0.3, radius_y: 0.2, feather: 0.5 },
            layers::MaskShape::LumaRange { min_luma: 0.1, max_luma: 0.8, falloff: 0.1 },
        ];
        for (idx, shape) in valid_shapes.into_iter().enumerate() {
            assert!(shape_is_finite_for_gpu(&shape), "valid shape #{idx} must pass shape_is_finite_for_gpu");
            let recipe = Recipe {
                layers: vec![layers::AdjustmentLayer {
                    enabled: true,
                    opacity: 1.0,
                    exposure: 0.5,
                    shape,
                    ..layers::AdjustmentLayer::default()
                }],
                ..Recipe::default()
            };
            assert!(recipe_scalars_safe_for_gpu(&recipe), "valid shape #{idx} must remain GPU-eligible");
        }
    }
}
