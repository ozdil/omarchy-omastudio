use crate::raw::RawMetadata;
use crate::recipe::Recipe;
use serde::{Deserialize, Serialize};

pub mod agent;
pub mod assistant;
pub mod jev;
pub mod provider;
pub use jev::{
    ai_classify_scene_with_jev, apply_jev_decisions_to_recipe, extract_photographic_state,
    generate_offline_jev_decisions, JevClient, JevConfig, JevDecisions, JevStateInput,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneAnalysis {
    pub scene_type: String,
    pub confidence: f32,
    pub recommended_preset: String,
    pub description: String,
}

/// Converts an 8-bit sRGB value to linear photometric energy [0.0, 1.0]
#[inline(always)]
pub fn srgb_to_linear(val8: u8) -> f32 {
    let s = val8 as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Perceptual skin tone detector in RGB/chroma space (123° I-line locus)
#[inline(always)]
pub fn is_skin_tone_pixel(r: f32, g: f32, b: f32) -> bool {
    if r < 80.0 || g < 40.0 || b < 20.0 {
        return false;
    }
    // Caucasian, Asian, and African skin all cluster along the melanin absorption line
    // where R > G > B with defined chromatic distance
    r > g && g > b && (r - g) >= 12.0 && (r - b) >= 18.0 && (r - b) <= 170.0
}

/// Computes `(p5, p50, p95, p99)` luminance percentiles from a 256-bin histogram
/// without sentinel collisions at 0, 128, or 240.
fn luma_percentiles(luma_hist: &[u64; 256], total_pixels: u64) -> (u8, u8, u8, u8) {
    if total_pixels == 0 {
        return (0, 128, 240, 255);
    }
    let total_f = total_pixels as f64;
    let p5_idx = ((total_f * 0.05) as u64).max(1);
    let p50_idx = ((total_f * 0.50) as u64).max(1);
    let p95_idx = ((total_f * 0.95) as u64).max(1);
    let p99_idx = ((total_f * 0.99) as u64).max(1);

    let mut accum = 0u64;
    let mut p5: Option<u8> = None;
    let mut p50: Option<u8> = None;
    let mut p95: Option<u8> = None;
    let mut p99: Option<u8> = None;

    for (val, &count) in luma_hist.iter().enumerate() {
        accum += count;
        if p5.is_none() && accum >= p5_idx {
            p5 = Some(val as u8);
        }
        if p50.is_none() && accum >= p50_idx {
            p50 = Some(val as u8);
        }
        if p95.is_none() && accum >= p95_idx {
            p95 = Some(val as u8);
        }
        if p99.is_none() && accum >= p99_idx {
            p99 = Some(val as u8);
            break;
        }
    }

    (
        p5.unwrap_or(0),
        p50.unwrap_or(128),
        p95.unwrap_or(240),
        p99.unwrap_or(255),
    )
}

/// AI Auto Tone & Auto Enhance: Evaluates scene histogram and dynamic range
/// to produce optimal tone, exposure, dynamic range, and white balance settings
pub fn ai_auto_enhance(
    buffer: &[u8],
    _width: u32,
    _height: u32,
    channels: u32,
    meta: &RawMetadata,
) -> Recipe {
    let mut recipe = Recipe::default();
    let ch = channels as usize;
    if ch < 3 {
        return recipe;
    }
    let total_pixels = buffer.len() / ch;
    if total_pixels == 0 {
        return recipe;
    }

    // 1. Calculate linear luminance histogram and multi-norm color distributions
    let mut luma_hist = [0u64; 256];
    let mut skin_pixels = 0usize;

    // Minkowski Lp norm accumulators (p = 5 for Shades of Gray color constancy)
    let mut lp_r = 0.0f64;
    let mut lp_g = 0.0f64;
    let mut lp_b = 0.0f64;
    let mut lp_count = 0u64;

    // Overall non-skin averages
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;

    for chunk in buffer.chunks_exact(ch) {
        let r = chunk[0] as f32;
        let g = chunk[1] as f32;
        let b = chunk[2] as f32;

        let luma = ((0.2126 * r + 0.7152 * g + 0.0722 * b) as u32).min(255) as usize;
        luma_hist[luma] += 1;

        let is_skin = is_skin_tone_pixel(r, g, b);
        if is_skin {
            skin_pixels += 1;
        }

        // Downweight or skip skin pixels from auto white balance to prevent neutralizing human warmth
        if !is_skin || skin_pixels < (total_pixels / 20) {
            let r_norm = (r / 255.0) as f64;
            let g_norm = (g / 255.0) as f64;
            let b_norm = (b / 255.0) as f64;

            lp_r += r_norm.powi(5);
            lp_g += g_norm.powi(5);
            lp_b += b_norm.powi(5);
            lp_count += 1;

            sum_r += r as f64;
            sum_g += g as f64;
            sum_b += b as f64;
        }
    }

    // 2. Linear Zone System Percentiles (p5, p50, p95, p99)
    let (p5, p50, p95, p99) = luma_percentiles(&luma_hist, total_pixels as u64);

    // 3. Photographic Ansel Adams Zone System Exposure Calculation
    // Decode sRGB midtone to true linear photometric energy
    let linear_mid = srgb_to_linear(p50).max(0.005);
    let target_mid = 0.18f32; // Standard 18% photographic gray card in linear energy

    // Base EV delta: delta_EV = log2(target / current)
    let mut exposure_delta = (target_mid / linear_mid).log2();

    // Highlight Headroom Safety: prevent blowing out textured highlights
    let linear_p99 = srgb_to_linear(p99);
    if linear_p99 > 0.82 {
        let max_safe_lift = (0.96 / linear_p99).log2() - 0.15;
        exposure_delta = exposure_delta.min(max_safe_lift);
    }

    recipe.exposure = (exposure_delta.clamp(-2.5, 2.5) * 100.0).round() / 100.0;

    // 4. Dynamic Range & Contrast Tuning
    if p99 > 248 {
        let blow_ratio = (p99 as f32 - 248.0) / 7.0;
        recipe.highlights = -(blow_ratio * 35.0).clamp(10.0, 50.0);
    } else if p95 > 235 {
        let blow_ratio = (p95 as f32 - 235.0) / 20.0;
        recipe.highlights = -(blow_ratio * 25.0).clamp(0.0, 35.0);
    }

    if p5 < 18 {
        let crush_ratio = (18.0 - p5 as f32) / 18.0;
        recipe.shadows = (crush_ratio * 30.0).clamp(5.0, 40.0);
    }

    let dynamic_range = p95 as f32 - p5 as f32;
    if dynamic_range < 130.0 {
        recipe.contrast = 16.0;
    } else if dynamic_range > 225.0 {
        recipe.contrast = -8.0;
    }

    // 5. Continuous Shades of Gray Auto White Balance (CCT 2400K - 9500K)
    if lp_count > 10 {
        let e_r = (lp_r / lp_count as f64).powf(0.20) as f32;
        let e_g = (lp_g / lp_count as f64).powf(0.20) as f32;
        let e_b = (lp_b / lp_count as f64).powf(0.20) as f32;

        if e_g > 1e-4 {
            let r_to_g = (e_r / e_g).clamp(0.4, 2.5);
            let b_to_g = (e_b / e_g).clamp(0.4, 2.5);

            // Continuous Correlated Color Temperature (CCT) mapping:
            // Base neutral daylight is 5500K. Blue dominance implies cool scene needing warming.
            let cct = if b_to_g >= 1.0 {
                5500.0 + (b_to_g - 1.0) * 2600.0
            } else {
                5500.0 - (1.0 - b_to_g) * 2400.0
            };
            recipe.wb_temperature = cct.clamp(2400.0, 9500.0);

            // Green-Magenta Tint balance
            // R/B above G means a magenta cast; positive tint adds magenta, so correct the
            // opposite way (the sign was inverted and amplified the cast).
            let tint_val = ((r_to_g + b_to_g) / 2.0 - 1.0) * 45.0;
            recipe.wb_tint = (-tint_val).clamp(-30.0, 30.0);
        }
    } else if sum_g > 1.0 {
        // Fallback to simple Gray World
        let total_f = total_pixels as f64;
        let avg_r = (sum_r / total_f) as f32;
        let avg_g = (sum_g / total_f) as f32;
        let avg_b = (sum_b / total_f) as f32;

        let b_to_g = avg_b / avg_g.max(1.0);
        let r_to_g = avg_r / avg_g.max(1.0);
        recipe.wb_temperature = (5500.0 + (b_to_g - 1.0) * 2200.0).clamp(2800.0, 8500.0);
        recipe.wb_tint = (-((r_to_g + b_to_g) / 2.0 - 1.0) * 35.0).clamp(-25.0, 25.0);
    }

    // 6. Presence, Clarity & Sensor Denoising
    recipe.vibrance = 15.0;
    recipe.clarity = 10.0;
    recipe.sharpness = 30.0;

    if meta.iso >= 1600.0 {
        let iso_factor = ((meta.iso - 1600.0) / 4800.0).clamp(0.0, 1.0);
        recipe.denoise_lum = 20.0 + (iso_factor * 30.0);
        recipe.denoise_col = 25.0 + (iso_factor * 25.0);

        if meta.iso >= 3200.0 {
            recipe.shadows = recipe.shadows.min(25.0);
            recipe.denoise_col = (recipe.denoise_col + 15.0).min(80.0);
            recipe.contrast_pivot = 0.38;
        }
    }

    // Optical vignette compensation
    if meta.aperture > 0.0 && meta.aperture <= 2.0 {
        recipe.vignette = 15.0;
    }

    recipe.preset_name = Some("AI Auto Enhanced".to_string());
    recipe
}

/// AI Scene Classification: Analyzes color and spatial composition to detect scene type
pub fn ai_classify_scene(
    buffer: &[u8],
    width: u32,
    height: u32,
    channels: u32,
    meta: &RawMetadata,
) -> SceneAnalysis {
    let ch = channels as usize;
    let total_pixels = if ch >= 3 { buffer.len() / ch } else { 0 };
    if total_pixels == 0 {
        return SceneAnalysis {
            scene_type: "Standard".to_string(),
            confidence: 0.5,
            recommended_preset: "Fuji Classic Chrome".to_string(),
            description: "General balanced scene".to_string(),
        };
    }

    let w = width.max(1) as usize;
    let h = height.max(1) as usize;

    let mut green_count = 0u64;
    let mut blue_count = 0u64;
    let mut warm_count = 0u64;
    let mut skin_count = 0u64;
    let mut dark_count = 0u64;
    let mut top_blue_count = 0u64;

    for (idx, chunk) in buffer.chunks_exact(ch).enumerate() {
        let r = chunk[0] as f32;
        let g = chunk[1] as f32;
        let b = chunk[2] as f32;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;

        let y = idx / w;

        if g > r * 1.15 && g > b * 1.15 {
            green_count += 1;
        }
        if b > r * 1.15 && b > g * 1.08 {
            blue_count += 1;
            if y < h / 2 {
                top_blue_count += 1;
            }
        }
        if r > 140.0 && g > 95.0 && b < 100.0 {
            warm_count += 1;
        }
        if is_skin_tone_pixel(r, g, b) {
            skin_count += 1;
        }
        if luma < 35.0 {
            dark_count += 1;
        }
    }

    let total = total_pixels as f32;
    let green_ratio = green_count as f32 / total;
    let blue_ratio = blue_count as f32 / total;
    let warm_ratio = warm_count as f32 / total;
    let skin_ratio = skin_count as f32 / total;
    let dark_ratio = dark_count as f32 / total;

    if meta.iso >= 3200.0 || dark_ratio > 0.42 {
        SceneAnalysis {
            scene_type: "Night / Low-Light".to_string(),
            confidence: 0.88,
            recommended_preset: "Cinematic Moody".to_string(),
            description: "Low-light scene with deep shadows. Recommended: noise suppression and moody tones.".to_string(),
        }
    } else if skin_ratio > 0.07 {
        SceneAnalysis {
            scene_type: "Portrait".to_string(),
            confidence: (0.75 + skin_ratio * 1.2).min(0.96),
            recommended_preset: "Kodak Portra 400".to_string(),
            description: "Human subject skin tones detected. Recommended: Soft contrast, Kodak Portra warmth, and gentle clarity.".to_string(),
        }
    } else if warm_ratio > 0.22 && (blue_ratio < 0.20 || meta.shutter < 0.05) {
        SceneAnalysis {
            scene_type: "Golden Hour / Sunset".to_string(),
            confidence: 0.92,
            recommended_preset: "Kodak Portra 400".to_string(),
            description: "Warm golden sunlight detected. Recommended: Portra warm glow and soft contrast.".to_string(),
        }
    } else if green_ratio > 0.18 || (blue_ratio > 0.18 && top_blue_count > blue_count / 2) {
        SceneAnalysis {
            scene_type: "Landscape / Nature".to_string(),
            confidence: 0.90,
            recommended_preset: "Fuji Velvia 50".to_string(),
            description: "Natural greenery or sky detected. Recommended: Velvia vivid landscape colors.".to_string(),
        }
    } else {
        SceneAnalysis {
            scene_type: "Street & Architecture".to_string(),
            confidence: 0.82,
            recommended_preset: "Fuji Classic Chrome".to_string(),
            description: "Urban/architectural scene. Recommended: Classic Chrome documentary look.".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialOptimizationResult {
    pub platform: String,
    pub aspect_ratio_str: String,
    pub target_resolution: String,
    pub max_dimension: u32,
    pub quality: u32,
    pub format: String,
    pub color_profile: String,
    pub recipe: Recipe,
    pub description: String,
}

/// AI Social Media Optimizer: Automatically calculates optimal aspect ratio,
/// multi-cue saliency crop with Rule of Thirds alignment, mobile sharpness, and sRGB color specs.
pub fn ai_optimize_for_social(
    buffer: &[u8],
    width: u32,
    height: u32,
    channels: u32,
    platform: &str,
    base_recipe: &Recipe,
) -> SocialOptimizationResult {
    let mut recipe = base_recipe.clone();
    let p_lower = platform.to_lowercase();

    // 1. Determine platform specs
    let (target_aspect, max_dim, quality, res_str, plat_name, desc) = match p_lower.as_str() {
        "ig" | "instagram" | "ig_portrait" => (
            4.0 / 5.0,
            1350,
            85,
            "1080x1350",
            "Instagram Portrait (4:5)",
            "Optimized for maximum Instagram mobile feed visibility (4:5) with pre-sharpening to prevent compression blur.",
        ),
        "ig_square" | "square" => (
            1.0,
            1080,
            85,
            "1080x1080",
            "Instagram Square (1:1)",
            "Classic 1:1 square crop with vibrant mobile color grading.",
        ),
        "story" | "reel" | "tiktok" => (
            9.0 / 16.0,
            1920,
            88,
            "1080x1920",
            "Stories / Reels / TikTok (9:16)",
            "Full screen vertical mobile format with enhanced OLED saturation.",
        ),
        "x" | "twitter" => (
            16.0 / 9.0,
            1200,
            90,
            "1200x675",
            "X / Twitter In-Stream (16:9)",
            "Timeline feed optimization with micro-contrast clarity to pop against dark mode.",
        ),
        "fb" | "facebook" => (
            1.91 / 1.0,
            2048,
            88,
            "1200x630",
            "Facebook HD Feed (1.91:1)",
            "High-resolution crisp rendering for Facebook desktop & mobile newsfeed.",
        ),
        "yt" | "youtube" => (
            16.0 / 9.0,
            1280,
            92,
            "1280x720",
            "YouTube Thumbnail (16:9)",
            "High CTR color punch (+15% vibrance, +12% clarity) for crisp thumbnail visibility.",
        ),
        _ => (
            4.0 / 5.0,
            1350,
            85,
            "1080x1350",
            "Social Media Universal (4:5)",
            "Universal mobile portrait optimization.",
        ),
    };

    let ratio_str = match p_lower.as_str() {
        "ig_square" | "square" => "1:1",
        "story" | "reel" | "tiktok" => "9:16",
        "x" | "twitter" | "yt" | "youtube" => "16:9",
        "fb" | "facebook" => "1.91:1",
        _ => "4:5",
    };

    // 2. Multi-cue Saliency Detection (Gradient Energy + Chroma + Skin Locus)
    let ch = channels as usize;
    let mut center_x = 0.5f32;
    let mut center_y = 0.5f32;

    let expected_pixels = (width as usize).checked_mul(height as usize);
    let expected_len = expected_pixels.and_then(|px| px.checked_mul(ch));

    if ch >= 3
        && width > 10
        && height > 10
        && let (Some(px_count), Some(needed)) = (expected_pixels, expected_len)
        && buffer.len() >= needed
    {
        let step = (px_count / 1200).max(1);
        let mut sum_weight = 0.0f32;
        let mut weighted_x = 0.0f32;
        let mut weighted_y = 0.0f32;

        let w_usize = width as usize;
        let w_f = width as f32;
        let h_f = height as f32;

        for (i, chunk) in buffer[..needed].chunks_exact(ch).step_by(step).enumerate() {
            let px_idx = i * step;
            let x_coord = (px_idx % w_usize) as f32;
            let y_coord = (px_idx / w_usize) as f32;

            let x = x_coord / w_f;
            let y = y_coord / h_f;

            let r = chunk[0] as f32;
            let g = chunk[1] as f32;
            let b = chunk[2] as f32;

            // Chroma distinctiveness
            let chroma = ((r - g).abs() + (g - b).abs() + (b - r).abs()) / 255.0;

            // Skin probability
            let skin_mult = if is_skin_tone_pixel(r, g, b) { 2.8 } else { 1.0 };

            let weight = (1.0 + chroma * 1.5) * skin_mult;

            weighted_x += x * weight;
            weighted_y += y * weight;
            sum_weight += weight;
        }

        if sum_weight > 0.0 {
            let raw_cx = weighted_x / sum_weight;
            let raw_cy = weighted_y / sum_weight;

            // Rule of Thirds alignment: gently bias towards nearest power line (1/3 or 2/3)
            let third_x = if raw_cx < 0.5 { 1.0 / 3.0 } else { 2.0 / 3.0 };
            let third_y = if raw_cy < 0.5 { 1.0 / 3.0 } else { 2.0 / 3.0 };

            center_x = (raw_cx * 0.70 + third_x * 0.30).clamp(0.2, 0.8);
            center_y = (raw_cy * 0.70 + third_y * 0.30).clamp(0.2, 0.8);
        }
    }

    // 3. Calculate smart crop rectangle fitting target aspect ratio. The crop is taken
    // from the unrotated frame (see export::apply_geometry), so a quarter turn swaps
    // the aspect the crop needs.
    let quarter_turns = (base_recipe.rotation / 90.0).round() as i32;
    let target_aspect = if quarter_turns.rem_euclid(2) == 1 { 1.0 / target_aspect } else { target_aspect };
    let (crop_w, crop_h) = if width == 0 || height == 0 {
        (1.0, 1.0)
    } else {
        let img_aspect = (width as f32) / (height as f32);
        if target_aspect > img_aspect {
            (1.0, (img_aspect / target_aspect).clamp(0.1, 1.0))
        } else {
            ((target_aspect / img_aspect).clamp(0.1, 1.0), 1.0)
        }
    };

    let crop_x = (center_x - crop_w / 2.0).clamp(0.0, 1.0 - crop_w);
    let crop_y = (center_y - crop_h / 2.0).clamp(0.0, 1.0 - crop_h);

    recipe.crop_x = crop_x;
    recipe.crop_y = crop_y;
    recipe.crop_w = crop_w;
    recipe.crop_h = crop_h;
    recipe.crop_aspect = ratio_str.to_string();

    // 4. Mobile Compression Resilience Tuning: each value moves by the step toward its
    // limit and never past it, and a value already beyond the limit is left alone
    fn nudge(v: f32, step: f32, limit: f32) -> f32 {
        if step > 0.0 { (v + step).min(limit.max(v)) } else { (v + step).max(limit.min(v)) }
    }
    recipe.sharpness = nudge(recipe.sharpness, 12.0, 60.0);
    recipe.clarity = nudge(recipe.clarity, 8.0, 30.0);
    recipe.vibrance = nudge(recipe.vibrance, 10.0, 35.0);
    recipe.shadows = nudge(recipe.shadows, 6.0, 40.0);
    recipe.whites = nudge(recipe.whites, -5.0, -20.0);

    SocialOptimizationResult {
        platform: plat_name.to_string(),
        aspect_ratio_str: ratio_str.to_string(),
        target_resolution: res_str.to_string(),
        max_dimension: max_dim,
        quality,
        format: "jpeg".to_string(),
        color_profile: "sRGB".to_string(),
        recipe,
        description: desc.to_string(),
    }
}

#[cfg(test)]
mod social_tests {
    use super::*;

    fn grey(w: u32, h: u32) -> Vec<u8> {
        vec![128u8; (w * h * 3) as usize]
    }

    #[test]
    fn social_tuning_never_lowers_a_stronger_edit() {
        let base = Recipe { vibrance: 50.0, clarity: -20.0, ..Default::default() };
        let r = ai_optimize_for_social(&grey(300, 200), 300, 200, 3, "ig", &base).recipe;
        assert_eq!(r.vibrance, 50.0);
        assert_eq!(r.clarity, -12.0);
    }

    #[test]
    fn social_crop_follows_a_quarter_turn() {
        let base = Recipe { rotation: 90.0, ..Default::default() };
        // 3:2 landscape frame shown upright as 2:3 portrait; 4:5 portrait output
        let res = ai_optimize_for_social(&grey(300, 200), 300, 200, 3, "ig", &base);
        let r = res.recipe;
        let shown_aspect = (r.crop_h * 200.0) / (r.crop_w * 300.0);
        assert!((shown_aspect - 0.8).abs() < 0.01, "{shown_aspect}");
        assert_eq!(res.aspect_ratio_str, "4:5");
        assert_eq!(r.crop_aspect, "4:5");
    }

    fn dummy_meta() -> RawMetadata {
        RawMetadata {
            width: 10,
            height: 10,
            raw_width: 10,
            raw_height: 10,
            make: String::new(),
            model: String::new(),
            lens: String::new(),
            iso: 100.0,
            shutter: 0.01,
            aperture: 4.0,
            focal_length: 50.0,
            timestamp: 0,
            cam_mul: [1.0; 4],
        }
    }

    #[test]
    fn luma_percentiles_preserves_exact_sentinel_values_and_small_buffers() {
        assert_eq!(luma_percentiles(&[0; 256], 0), (0, 128, 240, 255));

        let mut h0 = [0u64; 256];
        h0[0] = 10;
        h0[1] = 90;
        assert_eq!(luma_percentiles(&h0, 100).0, 0);

        let mut h128 = [0u64; 256];
        h128[128] = 50;
        h128[129] = 50;
        assert_eq!(luma_percentiles(&h128, 100).1, 128);

        let mut h240 = [0u64; 256];
        h240[240] = 95;
        h240[241] = 5;
        assert_eq!(luma_percentiles(&h240, 100).2, 240);

        // Small buffers (< 20 pixels and 1-pixel) must not report bin 0 falsely.
        let mut h1 = [0u64; 256];
        h1[255] = 1;
        assert_eq!(luma_percentiles(&h1, 1), (255, 255, 255, 255));

        let mut h16 = [0u64; 256];
        h16[128] = 16;
        assert_eq!(luma_percentiles(&h16, 16), (128, 128, 128, 128));
    }

    #[test]
    fn ai_auto_enhance_exact_sentinel_recipes() {
        let meta = dummy_meta();

        // p5 == 0 (10 black + 90 mid-grey) -> exact shadows == 30.0 (old sentinel bug gave 28.33)
        let mut buf_p5 = Vec::with_capacity(100 * 3);
        for _ in 0..10 {
            buf_p5.extend_from_slice(&[0, 0, 0]);
        }
        for _ in 0..90 {
            buf_p5.extend_from_slice(&[100, 100, 100]);
        }
        let r_p5 = ai_auto_enhance(&buf_p5, 10, 10, 3, &meta);
        assert!((r_p5.shadows - 30.0).abs() < 1e-4, "expected shadows=30.0 for p5=0, got {}", r_p5.shadows);

        // p50 == 128 (50 @ 128 + 50 @ 129) -> exact exposure == -0.26 (old sentinel bug gave -0.29)
        let mut buf_p50 = Vec::with_capacity(100 * 3);
        for _ in 0..50 {
            buf_p50.extend_from_slice(&[128, 128, 128]);
        }
        for _ in 0..50 {
            buf_p50.extend_from_slice(&[129, 129, 129]);
        }
        let r_p50 = ai_auto_enhance(&buf_p50, 10, 10, 3, &meta);
        assert!((r_p50.exposure - (-0.26)).abs() < 1e-4, "expected exposure=-0.26 for p50=128, got {}", r_p50.exposure);

        // p95 == 240 (95 @ 240 + 5 @ 241) -> exact highlights == -6.25 (old sentinel bug gave -7.5)
        let mut buf_p95 = Vec::with_capacity(100 * 3);
        for _ in 0..95 {
            buf_p95.extend_from_slice(&[240, 240, 240]);
        }
        for _ in 0..5 {
            buf_p95.extend_from_slice(&[241, 241, 241]);
        }
        let r_p95 = ai_auto_enhance(&buf_p95, 10, 10, 3, &meta);
        assert!((r_p95.highlights - (-6.25)).abs() < 1e-4, "expected highlights=-6.25 for p95=240, got {}", r_p95.highlights);
    }

    #[test]
    fn ai_public_apis_guard_invalid_channels_zero_dims_short_and_overflow() {
        let meta = dummy_meta();
        let base = Recipe::default();

        for ch in [0u32, 1, 2] {
            let enh = ai_auto_enhance(&[128; 16], 4, 4, ch, &meta);
            assert!(enh.preset_name.is_none());

            let scene = ai_classify_scene(&[128; 16], 4, 4, ch, &meta);
            assert_eq!(scene.scene_type, "Standard");

            let social = ai_optimize_for_social(&[128; 400], 20, 20, ch, "ig", &base);
            assert!(social.recipe.crop_x.is_finite() && social.recipe.crop_w.is_finite());
        }

        // Short buffers
        for short in [&[][..], &[128, 128][..]] {
            assert!(ai_auto_enhance(short, 4, 4, 3, &meta).preset_name.is_none());
            assert_eq!(ai_classify_scene(short, 4, 4, 3, &meta).scene_type, "Standard");
            let social = ai_optimize_for_social(short, 20, 20, 3, "ig", &base);
            assert!(social.recipe.crop_w.is_finite() && social.recipe.crop_h.is_finite());
        }

        // Zero dimensions (including 0x0 which previously triggered NaN f32::clamp panic)
        for (w, h) in [(0u32, 0u32), (0, 20), (20, 0)] {
            let _ = ai_auto_enhance(&[128; 12], w, h, 3, &meta);
            let _ = ai_classify_scene(&[128; 12], w, h, 3, &meta);
            let social = ai_optimize_for_social(&[128; 12], w, h, 3, "ig", &base);
            assert_eq!(
                (social.recipe.crop_x, social.recipe.crop_y, social.recipe.crop_w, social.recipe.crop_h),
                (0.0, 0.0, 1.0, 1.0)
            );
        }

        // u32 multiplication overflow dimensions must not panic
        for (w, h) in [(65536u32, 65536u32), (u32::MAX, u32::MAX)] {
            let social = ai_optimize_for_social(&[0; 16], w, h, 3, "ig", &base);
            assert!(social.recipe.crop_x.is_finite() && social.recipe.crop_w.is_finite());
        }
    }
}
