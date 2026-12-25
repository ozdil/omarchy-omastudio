#![allow(clippy::field_reassign_with_default)]
mod sqlite;

use crate::raw::RawMetadata;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
// time

fn default_perspective_scale() -> f32 {
    100.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Recipe {
    // White Balance
    pub wb_temperature: f32, // 2000K to 12000K (Default: 5500.0)
    pub wb_tint: f32,        // -100.0 to +100.0 (Default: 0.0)

    // Photometric Tone
    pub exposure: f32,   // -5.0 to +5.0 EV (Default: 0.0)
    pub contrast: f32,   // -100.0 to +100.0 (Default: 0.0)
    pub highlights: f32, // -100.0 to +100.0 (Default: 0.0)
    pub shadows: f32,    // -100.0 to +100.0 (Default: 0.0)
    pub whites: f32,     // -100.0 to +100.0 (Default: 0.0)
    pub blacks: f32,     // -100.0 to +100.0 (Default: 0.0)
    pub highlight_reconstruct: bool, // Luma-guided clipped channel inpainting
    #[serde(default)]
    pub filmic_agx: bool,            // Sigmoidal AgX perceptual tone mapper

    // Presence
    pub texture: f32,    // -100.0 to +100.0 (Default: 0.0)
    pub clarity: f32,    // -100.0 to +100.0 (Default: 0.0)
    pub dehaze: f32,     // -100.0 to +100.0 (Default: 0.0)
    pub vibrance: f32,   // -100.0 to +100.0 (Default: 0.0)
    pub saturation: f32, // -100.0 to +100.0 (Default: 0.0)

    // Tone Curve (Highlights, Lights, Darks, Shadows)
    pub curve_highlights: f32,
    pub curve_lights: f32,
    pub curve_darks: f32,
    pub curve_shadows: f32,
    // Point curves: [x, y] control points on display values 0..1; empty = straight
    pub curve_points: Vec<[f32; 2]>,
    pub curve_points_red: Vec<[f32; 2]>,
    pub curve_points_green: Vec<[f32; 2]>,
    pub curve_points_blue: Vec<[f32; 2]>,

    // HSL 8 Channels: [Red, Orange, Yellow, Green, Aqua, Blue, Purple, Magenta]
    pub hsl_hue: [f32; 8],
    pub hsl_sat: [f32; 8],
    pub hsl_lum: [f32; 8],

    // DaVinci Resolve Primaries: Lift, Gamma, Gain, Offset
    #[serde(default)]
    pub lift: [f32; 3], // RGB Tint (-1.0 to +1.0)
    #[serde(default)]
    pub lift_luma: f32, // Shadows Master Luma (-1.0 to +1.0)
    #[serde(default)]
    pub gamma: [f32; 3], // RGB Tint (-1.0 to +1.0)
    #[serde(default)]
    pub gamma_luma: f32, // Midtones Master Luma (-1.0 to +1.0)
    #[serde(default)]
    pub gain: [f32; 3], // RGB Tint (-1.0 to +1.0)
    #[serde(default)]
    pub gain_luma: f32, // Highlights Master Luma (-1.0 to +1.0)
    #[serde(default)]
    pub offset: [f32; 3], // RGB Tint (-1.0 to +1.0)
    #[serde(default)]
    pub offset_luma: f32, // Overall Master Luma (-1.0 to +1.0)

    // DaVinci Resolve Signature Primaries & 3D LUT
    #[serde(default = "default_contrast_pivot")]
    pub contrast_pivot: f32, // 0.0 to 1.0 (Default: 0.435)
    #[serde(default)]
    pub color_boost: f32, // -100.0 to +100.0 (Default: 0.0)
    #[serde(default)]
    pub midtone_detail: f32, // -100.0 to +100.0 (Default: 0.0)
    #[serde(default)]
    pub lut_name: Option<String>,
    #[serde(default = "default_lut_intensity")]
    pub lut_intensity: f32, // 0.0 to 1.0 (Default: 1.0)
    #[serde(default)]
    pub lut_path: Option<String>,

    // Detail & Optics
    pub sharpness: f32,   // 0.0 to 100.0
    pub denoise_lum: f32, // 0.0 to 100.0
    pub denoise_col: f32, // 0.0 to 100.0
    pub vignette: f32,    // -100.0 to +100.0
    #[serde(default)]
    pub lens_distortion: f32, // -100.0 to +100.0 (Barrel / Pincushion)
    /// Keystone correction: tilts the photo's plane about its horizontal axis
    /// (-100..100; positive widens the top, for converging verticals)
    #[serde(default)]
    pub perspective_vertical: f32,
    /// Tilt about the vertical axis (-100..100; positive enlarges the right side)
    #[serde(default)]
    pub perspective_horizontal: f32,
    /// Size of the corrected photo in percent (50..150)
    #[serde(default = "default_perspective_scale")]
    pub perspective_scale: f32,
    #[serde(default)]
    pub defringe: f32, // 0.0 to 100.0 (Chromatic Aberration reduction)

    // Geometry & Crop
    #[serde(default)]
    pub rotation: f32, // Degrees
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    #[serde(default)]
    pub crop_x: f32, // Normalized 0.0 to 1.0
    #[serde(default)]
    pub crop_y: f32,
    #[serde(default = "default_crop_dimension")]
    pub crop_w: f32,
    #[serde(default = "default_crop_dimension")]
    pub crop_h: f32,
    #[serde(default = "default_crop_aspect")]
    pub crop_aspect: String,

    // Preset identifier if applied
    pub preset_name: Option<String>,

    // Lightroom Studio Culling & Rating
    #[serde(default)]
    pub rating: u8, // 0 to 5 stars
    pub flag: String, // "none", "pick", "reject"

    // Colour management. `color_space` is kept for recipes written by earlier
    // versions: "ACEScg" there meant gamut compression on. The output colour
    // space is chosen at export.
    #[serde(default = "default_color_space")]
    pub color_space: String,
    #[serde(default)]
    pub gamut_compression: bool, // ACES reference gamut compression
    #[serde(default)]
    pub aces_tonemap: bool, // ACES filmic tone curve (fitted)

    // Authentic Film Simulations & Medium Format Color Science
    #[serde(default)]
    pub film_simulation: String, // "fuji_velvia", "fuji_classic_chrome", "hasselblad_hncs", etc.
    #[serde(default = "default_film_sim_intensity")]
    pub film_sim_intensity: f32, // 0.0 to 1.0 (Default: 1.0)

    // Capture One Pro Skin Tone Uniformity Engine
    #[serde(default)]
    pub skin_tone_enabled: bool,
    #[serde(default = "default_skin_target_hue")]
    pub skin_target_hue: f32, // Oklch target hue (Default: 50.0 deg)
    #[serde(default = "default_skin_hue_range")]
    pub skin_hue_range: f32, // Tolerance width (Default: 32.0 deg)
    #[serde(default)]
    pub skin_uniformity_hue: f32, // 0.0 to 100.0
    #[serde(default)]
    pub skin_uniformity_sat: f32, // 0.0 to 100.0
    #[serde(default)]
    pub skin_amount_hue: f32, // -100.0 to +100.0
    #[serde(default)]
    pub skin_amount_sat: f32, // -100.0 to +100.0

    // DaVinci Resolve RGB Primary Matrix Mixer
    #[serde(default)]
    pub rgb_mixer_enabled: bool,
    #[serde(default)]
    pub rgb_mixer_monochrome: bool,
    #[serde(default = "default_one")]
    pub mixer_red_in_r: f32,
    #[serde(default)]
    pub mixer_green_in_r: f32,
    #[serde(default)]
    pub mixer_blue_in_r: f32,
    #[serde(default)]
    pub mixer_red_in_g: f32,
    #[serde(default = "default_one")]
    pub mixer_green_in_g: f32,
    #[serde(default)]
    pub mixer_blue_in_g: f32,
    #[serde(default)]
    pub mixer_red_in_b: f32,
    #[serde(default)]
    pub mixer_green_in_b: f32,
    #[serde(default = "default_one")]
    pub mixer_blue_in_b: f32,

    // Photochemical Silver-Halide Film Grain
    #[serde(default)]
    pub grain_amount: f32, // 0.0 to 100.0 (Default: 0.0)
    #[serde(default = "default_one")]
    pub grain_size: f32, // 1.0 to 3.0 (Default: 1.0)
    #[serde(default = "default_fifty")]
    pub grain_roughness: f32, // 0.0 to 100.0 (Default: 50.0)

    // Fujifilm Color Chrome Effect / FX Blue: deepen saturated colours (and blues)
    #[serde(default)]
    pub color_chrome: f32, // 0.0 to 100.0 (Default: 0.0)
    #[serde(default)]
    pub color_chrome_blue: f32, // 0.0 to 100.0 (Default: 0.0)

    // Local Adjustment Layers (Linear, Radial, Luma Range Masks)
    #[serde(default)]
    pub layers: Vec<crate::pipeline::layers::AdjustmentLayer>,

    /// Heal and clone spots, applied to the linear input before every other stage
    #[serde(default)]
    pub retouch: Vec<crate::pipeline::retouch::RetouchSpot>,

    /// Named states of the edit the user saved to come back to. Kept in the sidecar
    /// for the editor only; rendering ignores them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<Snapshot>,

    /// Exposure the camera adds to this photo's raw data for its own rendering, in EV
    /// (Fujifilm's mid-point shift, DR200/DR400 included). Set from the photo when it
    /// is developed, never stored or exchanged with the recipe.
    #[serde(skip)]
    pub baseline_exposure: f32,
}

fn default_skin_target_hue() -> f32 {
    50.0
}

fn default_skin_hue_range() -> f32 {
    32.0
}

fn default_one() -> f32 {
    1.0
}

fn default_fifty() -> f32 {
    50.0
}

impl Recipe {
    /// Gamut compression is on when asked for, or for a recipe saved with the
    /// former "ACEScg" working-space option.
    pub fn gamut_compression_active(&self) -> bool {
        self.gamut_compression || self.color_space.eq_ignore_ascii_case("ACEScg")
    }
}

fn default_color_space() -> String {
    "sRGB".to_string()
}

fn default_film_sim_intensity() -> f32 {
    1.0
}

fn default_contrast_pivot() -> f32 {
    0.435
}

fn default_lut_intensity() -> f32 {
    1.0
}

fn default_crop_dimension() -> f32 {
    1.0
}

fn default_crop_aspect() -> String {
    "Original".to_string()
}

/// A saved state of the edit: the recipe as the editor sent it, without its own snapshots
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Snapshot {
    pub name: String,
    /// When it was taken, as the editor wrote it (ISO 8601)
    pub created: String,
    pub recipe: serde_json::Value,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            wb_temperature: 5500.0,
            wb_tint: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            highlight_reconstruct: true,
            filmic_agx: false,
            texture: 0.0,
            clarity: 0.0,
            dehaze: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            curve_highlights: 0.0,
            curve_lights: 0.0,
            curve_darks: 0.0,
            curve_shadows: 0.0,
            curve_points: Vec::new(),
            curve_points_red: Vec::new(),
            curve_points_green: Vec::new(),
            curve_points_blue: Vec::new(),
            hsl_hue: [0.0; 8],
            hsl_sat: [0.0; 8],
            hsl_lum: [0.0; 8],
            lift: [0.0; 3],
            lift_luma: 0.0,
            gamma: [0.0; 3],
            gamma_luma: 0.0,
            gain: [0.0; 3],
            gain_luma: 0.0,
            offset: [0.0; 3],
            offset_luma: 0.0,
            contrast_pivot: 0.435,
            color_boost: 0.0,
            midtone_detail: 0.0,
            lut_name: None,
            lut_intensity: 1.0,
            lut_path: None,
            sharpness: 25.0, // Default subtle lens sharpening
            denoise_lum: 0.0,
            denoise_col: 10.0, // Default chromatic cleanup
            vignette: 0.0,
            lens_distortion: 0.0,
            perspective_vertical: 0.0,
            perspective_horizontal: 0.0,
            perspective_scale: 100.0,
            defringe: 0.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            crop_x: 0.0,
            crop_y: 0.0,
            crop_w: 1.0,
            crop_h: 1.0,
            crop_aspect: "Original".to_string(),
            preset_name: None,
            rating: 0,
            flag: "none".to_string(),
            color_space: "sRGB".to_string(),
            gamut_compression: false,
            aces_tonemap: false,
            film_simulation: String::new(),
            film_sim_intensity: 1.0,
            skin_tone_enabled: false,
            skin_target_hue: 50.0,
            skin_hue_range: 32.0,
            skin_uniformity_hue: 0.0,
            skin_uniformity_sat: 0.0,
            skin_amount_hue: 0.0,
            skin_amount_sat: 0.0,
            rgb_mixer_enabled: false,
            rgb_mixer_monochrome: false,
            mixer_red_in_r: 1.0,
            mixer_green_in_r: 0.0,
            mixer_blue_in_r: 0.0,
            mixer_red_in_g: 0.0,
            mixer_green_in_g: 1.0,
            mixer_blue_in_g: 0.0,
            mixer_red_in_b: 0.0,
            mixer_green_in_b: 0.0,
            mixer_blue_in_b: 1.0,
            grain_amount: 0.0,
            grain_size: 1.0,
            grain_roughness: 50.0,
            color_chrome: 0.0,
            color_chrome_blue: 0.0,
            layers: Vec::new(),
            retouch: Vec::new(),
            snapshots: Vec::new(),
            baseline_exposure: 0.0,
        }
    }
}

include!("look_presets.inc");

impl Recipe {
    fn from_look_preset(spec: &LookPresetSpec) -> Self {
        let mut r = Self::default();
        r.preset_name = Some(spec.id.to_string());
        if let Some(temp) = spec.wb_temperature {
            r.wb_temperature = temp;
        }
        if let Some(tint) = spec.wb_tint {
            r.wb_tint = tint;
        }
        r.contrast = spec.contrast;
        r.highlights = spec.highlights;
        r.shadows = spec.shadows;
        r.whites = spec.whites;
        r.blacks = spec.blacks;
        r.texture = spec.texture;
        r.clarity = spec.clarity;
        r.vibrance = spec.vibrance;
        r.saturation = spec.saturation;
        r.sharpness = spec.sharpness;
        r.vignette = spec.vignette;
        r.lift = spec.lift;
        r.lift_luma = spec.lift_luma;
        r.gain = spec.gain;
        r.gain_luma = spec.gain_luma;
        r.hsl_hue = spec.hsl_hue;
        r.hsl_sat = spec.hsl_sat;
        r.hsl_lum = spec.hsl_lum;
        r
    }

    pub fn fuji_classic_chrome() -> Self {
        Self::from_look_preset(&LOOK_PRESETS[0])
    }

    pub fn fuji_velvia() -> Self {
        Self::from_look_preset(&LOOK_PRESETS[1])
    }

    pub fn leica_monochrom() -> Self {
        Self::from_look_preset(&LOOK_PRESETS[3])
    }

    pub fn kodak_portra() -> Self {
        Self::from_look_preset(&LOOK_PRESETS[2])
    }

    pub fn cinematic_teal_orange() -> Self {
        Self::from_look_preset(&LOOK_PRESETS[4])
    }

    pub fn fuji_nostalgic_neg() -> Self {
        let mut r = Self::default();
        r.preset_name = Some("Fujifilm Nostalgic Neg".to_string());
        r.film_simulation = "fuji_nostalgic_neg".to_string();
        r.film_sim_intensity = 1.0;
        r.contrast = 14.0;
        r.highlights = -12.0;
        r.shadows = 8.0;
        r.clarity = 10.0;
        r.vibrance = 12.0;
        r.color_boost = 6.0;
        // Warm amber highlights and rich cyan/magenta shadows
        r.lift = [-0.02, 0.02, 0.04];
        r.gain = [0.06, 0.03, -0.04];
        r.contrast_pivot = 0.45;
        r
    }

    /// Maximum serialized sidecar size (16 MiB, aligned with Catalog::load_from).
    pub const MAX_SIDECAR_BYTES: usize = 16 * 1024 * 1024;

    fn sidecar_paths<P: AsRef<Path>>(raw_path: P) -> [PathBuf; 2] {
        let path = raw_path.as_ref();
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("raw");
        [
            path.with_extension(format!("{ext}.omastudio")),
            path.with_extension(format!("{ext}.omaraw")),
        ]
    }

    /// Returns `true` only when neither `.omastudio` nor `.omaraw` exists on disk.
    /// Any existing entry (valid, corrupt, oversized, unreadable, or symlink) or
    /// metadata lookup failure other than `NotFound` returns `false` so existing
    /// edit data is never silently overwritten.
    fn neither_sidecar_exists<P: AsRef<Path>>(raw_path: P) -> bool {
        Self::sidecar_paths(raw_path).iter().all(|sidecar| {
            matches!(std::fs::symlink_metadata(sidecar), Err(e) if e.kind() == io::ErrorKind::NotFound)
        })
    }

    fn serialize_sidecar(&self) -> io::Result<Vec<u8>> {
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if json.len() > Self::MAX_SIDECAR_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Sidecar recipe size {} exceeds maximum allowed limit {} bytes",
                    json.len(),
                    Self::MAX_SIDECAR_BYTES
                ),
            ));
        }
        Ok(json)
    }

    pub fn save_sidecar<P: AsRef<Path>>(&self, raw_path: P) -> io::Result<PathBuf> {
        let [sidecar_path, _] = Self::sidecar_paths(raw_path);
        let json = self.serialize_sidecar()?;
        crate::security::atomic_write_user(&sidecar_path, &json)?;
        Ok(sidecar_path)
    }

    /// Creates a `.omastudio` sidecar only when neither `.omastudio` nor `.omaraw`
    /// exists on disk, using non-overwriting atomic creation so existing (including
    /// unreadable, corrupt, oversized, or symlinked) edit data is preserved.
    fn save_sidecar_if_absent<P: AsRef<Path>>(&self, raw_path: P) -> io::Result<Option<PathBuf>> {
        let path = raw_path.as_ref();
        if !Self::neither_sidecar_exists(path) {
            return Ok(None);
        }
        let [sidecar_path, _] = Self::sidecar_paths(path);
        let json = self.serialize_sidecar()?;
        match crate::security::atomic_write_user_if_absent(&sidecar_path, &json) {
            Ok(()) => Ok(Some(sidecar_path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The recipe a photo opens with: its sidecar if one exists, else the settings the
    /// camera recorded (Fujifilm film simulation, tone, grain, ...), else the defaults.
    pub fn load_initial<P: AsRef<Path>>(raw_path: P) -> Self {
        let path = raw_path.as_ref();
        Self::load_sidecar(path)
            .or_else(|| crate::fuji::CameraRecipe::read(path).map(|c| c.to_recipe()))
            .or_else(|| crate::medium_format::camera_recipe(path))
            .unwrap_or_default()
    }

    /// Clamps numeric fields, ratings, and collection lengths on locally loaded recipes
    /// while preserving a validated local `lut_path`.
    pub fn sanitize_for_local(&mut self) {
        let fc = |v: f32, def: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        self.wb_temperature = fc(self.wb_temperature, 5500.0, 1500.0, 50000.0);
        self.wb_tint = fc(self.wb_tint, 0.0, -150.0, 150.0);
        self.exposure = fc(self.exposure, 0.0, -5.0, 5.0);
        self.contrast = fc(self.contrast, 0.0, -100.0, 100.0);
        self.highlights = fc(self.highlights, 0.0, -100.0, 100.0);
        self.shadows = fc(self.shadows, 0.0, -100.0, 100.0);
        self.whites = fc(self.whites, 0.0, -100.0, 100.0);
        self.blacks = fc(self.blacks, 0.0, -100.0, 100.0);
        self.texture = fc(self.texture, 0.0, -100.0, 100.0);
        self.clarity = fc(self.clarity, 0.0, -100.0, 100.0);
        self.dehaze = fc(self.dehaze, 0.0, -100.0, 100.0);
        self.vibrance = fc(self.vibrance, 0.0, -100.0, 100.0);
        self.saturation = fc(self.saturation, 0.0, -100.0, 100.0);
        self.curve_highlights = fc(self.curve_highlights, 0.0, -100.0, 100.0);
        self.curve_lights = fc(self.curve_lights, 0.0, -100.0, 100.0);
        self.curve_darks = fc(self.curve_darks, 0.0, -100.0, 100.0);
        self.curve_shadows = fc(self.curve_shadows, 0.0, -100.0, 100.0);
        for c in [&mut self.curve_points, &mut self.curve_points_red, &mut self.curve_points_green, &mut self.curve_points_blue] {
            c.truncate(64);
            for pt in c.iter_mut() {
                pt[0] = fc(pt[0], 0.0, 0.0, 1.0);
                pt[1] = fc(pt[1], 0.0, 0.0, 1.0);
            }
        }
        for arr in [&mut self.hsl_hue, &mut self.hsl_sat, &mut self.hsl_lum] {
            for v in arr.iter_mut() {
                *v = fc(*v, 0.0, -100.0, 100.0);
            }
        }
        for arr in [&mut self.lift, &mut self.gamma, &mut self.gain, &mut self.offset] {
            for v in arr.iter_mut() {
                *v = fc(*v, 0.0, -1.0, 1.0);
            }
        }
        self.lift_luma = fc(self.lift_luma, 0.0, -1.0, 1.0);
        self.gamma_luma = fc(self.gamma_luma, 0.0, -1.0, 1.0);
        self.gain_luma = fc(self.gain_luma, 0.0, -1.0, 1.0);
        self.offset_luma = fc(self.offset_luma, 0.0, -1.0, 1.0);
        self.contrast_pivot = fc(self.contrast_pivot, 0.435, 0.05, 0.95);
        self.color_boost = fc(self.color_boost, 0.0, -100.0, 100.0);
        self.midtone_detail = fc(self.midtone_detail, 0.0, -100.0, 100.0);
        self.lut_intensity = fc(self.lut_intensity, 1.0, 0.0, 1.0);
        if let Some(ref lp) = self.lut_path
            && (lp.is_empty() || lp.contains('\0'))
        {
            self.lut_path = None;
        }
        self.sharpness = fc(self.sharpness, 0.0, 0.0, 100.0);
        self.denoise_lum = fc(self.denoise_lum, 0.0, 0.0, 100.0);
        self.denoise_col = fc(self.denoise_col, 0.0, 0.0, 100.0);
        self.vignette = fc(self.vignette, 0.0, -100.0, 100.0);
        self.lens_distortion = fc(self.lens_distortion, 0.0, -100.0, 100.0);
        self.perspective_vertical = fc(self.perspective_vertical, 0.0, -100.0, 100.0);
        self.perspective_horizontal = fc(self.perspective_horizontal, 0.0, -100.0, 100.0);
        self.perspective_scale = fc(self.perspective_scale, 100.0, 50.0, 150.0);
        self.defringe = fc(self.defringe, 0.0, 0.0, 100.0);
        self.rotation = fc(self.rotation, 0.0, -360.0, 360.0);
        self.crop_x = fc(self.crop_x, 0.0, 0.0, 1.0);
        self.crop_y = fc(self.crop_y, 0.0, 0.0, 1.0);
        self.crop_w = fc(self.crop_w, 1.0, 0.0, 1.0);
        self.crop_h = fc(self.crop_h, 1.0, 0.0, 1.0);
        self.rating = self.rating.min(5);
        self.film_sim_intensity = fc(self.film_sim_intensity, 1.0, 0.0, 1.0);
        self.skin_target_hue = if self.skin_target_hue.is_finite() && (0.0..=360.0).contains(&self.skin_target_hue) {
            self.skin_target_hue.rem_euclid(360.0)
        } else {
            50.0
        };
        self.skin_hue_range = if self.skin_hue_range.is_finite() && self.skin_hue_range > 0.0 {
            self.skin_hue_range.clamp(1.0, 180.0)
        } else {
            32.0
        };
        self.skin_uniformity_hue = fc(self.skin_uniformity_hue, 0.0, 0.0, 100.0);
        self.skin_uniformity_sat = fc(self.skin_uniformity_sat, 0.0, 0.0, 100.0);
        self.skin_amount_hue = fc(self.skin_amount_hue, 0.0, -100.0, 100.0);
        self.skin_amount_sat = fc(self.skin_amount_sat, 0.0, -100.0, 100.0);
        for (v, def) in [
            (&mut self.mixer_red_in_r, 1.0),
            (&mut self.mixer_green_in_r, 0.0),
            (&mut self.mixer_blue_in_r, 0.0),
            (&mut self.mixer_red_in_g, 0.0),
            (&mut self.mixer_green_in_g, 1.0),
            (&mut self.mixer_blue_in_g, 0.0),
            (&mut self.mixer_red_in_b, 0.0),
            (&mut self.mixer_green_in_b, 0.0),
            (&mut self.mixer_blue_in_b, 1.0),
        ] {
            *v = fc(*v, def, -2.0, 2.0);
        }
        self.grain_amount = fc(self.grain_amount, 0.0, 0.0, 100.0);
        self.grain_size = fc(self.grain_size, 1.0, 1.0, 3.0);
        self.grain_roughness = fc(self.grain_roughness, 50.0, 0.0, 100.0);
        self.color_chrome = fc(self.color_chrome, 0.0, 0.0, 100.0);
        self.color_chrome_blue = fc(self.color_chrome_blue, 0.0, 0.0, 100.0);
        self.baseline_exposure = fc(self.baseline_exposure, 0.0, -6.0, 6.0);
        self.layers.truncate(crate::pipeline::layers::MAX_LAYERS);
        self.retouch.truncate(crate::pipeline::retouch::MAX_RETOUCH_SPOTS);
        self.snapshots.truncate(64);
    }

    pub fn load_sidecar<P: AsRef<Path>>(raw_path: P) -> Option<Self> {
        for sidecar in Self::sidecar_paths(raw_path) {
            match crate::security::read_secure_file(&sidecar, Self::MAX_SIDECAR_BYTES) {
                Ok(data) => match serde_json::from_slice::<Recipe>(&data) {
                    Ok(mut recipe) => {
                        recipe.sanitize_for_local();
                        return Some(recipe);
                    }
                    Err(e) => {
                        eprintln!("omastudio-engine: failed to parse sidecar {}: {e}", sidecar.display());
                        return None;
                    }
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    eprintln!("omastudio-engine: failed to read sidecar {}: {e}", sidecar.display());
                    return None;
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: String,
    pub path: String,
    pub remote_path: Option<String>,
    pub thumbnail_path: String,
    pub metadata: RawMetadata,
    pub rating: u8,
    pub color_label: String,
    pub flag: String,
    pub recipe: Recipe,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Catalog {
    pub version: u32,
    pub items: HashMap<String, CatalogItem>,
    /// The file on disk exists but could not be read; see [`Catalog::save`].
    #[serde(skip)]
    pub unreadable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CatalogFilter {
    pub min_rating: Option<u8>,
    pub flag: Option<String>, // "pick", "reject", "none" (or "unflagged")
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub min_iso: Option<f32>,
    pub max_iso: Option<f32>,
    pub search_query: Option<String>,
}

struct CatalogLock(#[allow(dead_code)] std::fs::File);

impl CatalogLock {
    fn acquire(catalog_path: &Path, exclusive: bool) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::io::AsRawFd;

        let parent = catalog_path.parent().unwrap_or_else(|| Path::new("."));
        crate::security::ensure_secure_dir(parent)?;
        let lock_path = catalog_path.with_extension("lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&lock_path)?;
        let op = if exclusive { libc::LOCK_EX } else { libc::LOCK_SH };
        loop {
            // SAFETY: file.as_raw_fd() is an open descriptor owned by `file` for the duration of flock.
            let rc = unsafe { libc::flock(file.as_raw_fd(), op) };
            if rc == 0 {
                return Ok(Self(file));
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }
}

fn backup_unreadable(path: &Path) -> io::Result<()> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut backup = path.as_os_str().to_owned();
    backup.push(format!(".unreadable-{secs}"));
    std::fs::rename(path, PathBuf::from(backup))?;
    for suffix in ["-wal", "-shm"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        let side_path = PathBuf::from(side);
        if side_path.exists() {
            let _ = std::fs::remove_file(side_path);
        }
    }
    Ok(())
}

impl Catalog {
    pub fn default_catalog_path() -> PathBuf {
        crate::paths::app_data_dir().join("catalog.db")
    }

    fn legacy_json_path(db_path: &Path) -> PathBuf {
        db_path.with_extension("json")
    }

    fn migrated_backup_path(legacy_json: &Path) -> PathBuf {
        let mut bak = legacy_json.as_os_str().to_owned();
        bak.push(".migrated.bak");
        PathBuf::from(bak)
    }

    /// Migrates a legacy `catalog.json` beside `db_path` into SQLite (WAL) once,
    /// archiving the original file read-only as `catalog.json.migrated.bak`.
    /// Returns `Ok(Some(items))` if migrated, `Ok(None)` if no migration was needed,
    /// or `Err(())` if the legacy JSON file exists but could not be parsed.
    fn migrate_legacy_json_if_needed(db_path: &Path) -> Result<Option<HashMap<String, CatalogItem>>, ()> {
        let legacy = Self::legacy_json_path(db_path);
        if db_path.exists() || !legacy.exists() {
            return Ok(None);
        }
        let _lock = CatalogLock::acquire(db_path, true).map_err(|_| ())?;
        if db_path.exists() || !legacy.exists() {
            return Ok(None);
        }
        let bytes = crate::security::read_secure_file(&legacy, 16 * 1024 * 1024).map_err(|_| ())?;
        let parsed = serde_json::from_slice::<Catalog>(&bytes).map_err(|_| ())?;
        let db = sqlite::SqliteDb::open(db_path).map_err(|_| ())?;
        db.replace_all(&parsed.items).map_err(|_| ())?;
        // Preserve non-default edited recipes from legacy catalog.json into per-photo sidecars
        // only when neither .omastudio nor .omaraw exists on disk.
        let default_recipe = Recipe::default();
        for item in parsed.items.values() {
            let mut r = item.recipe.clone();
            r.rating = default_recipe.rating;
            r.flag = default_recipe.flag.clone();
            if r != default_recipe
                && Path::new(&item.path).exists()
                && Recipe::neither_sidecar_exists(&item.path)
            {
                let _ = item.recipe.save_sidecar_if_absent(&item.path);
            }
        }
        let bak = Self::migrated_backup_path(&legacy);
        let _ = std::fs::rename(&legacy, &bak);
        Ok(Some(parsed.items))
    }

    /// Reads the catalogue. Entries are kept even when their file is missing: a photo
    /// on an unmounted drive or a network share must keep its rating, flag and label.
    /// Use [`Catalog::present_items`] for what can be opened right now.
    pub fn load() -> Self {
        Self::load_from(&Self::default_catalog_path())
    }

    fn load_from(db_path: &Path) -> Self {
        if !db_path.exists() {
            match Self::migrate_legacy_json_if_needed(db_path) {
                Ok(Some(items)) => return Self { version: 2, items, unreadable: false },
                Ok(None) => return Self { version: 2, items: HashMap::new(), unreadable: false },
                Err(()) => return Self { version: 2, items: HashMap::new(), unreadable: true },
            }
        }
        let _lock = if db_path.parent().is_some_and(|p| p.exists()) {
            CatalogLock::acquire(db_path, false).ok()
        } else {
            None
        };
        match sqlite::SqliteDb::open(db_path).and_then(|db| db.load_all()) {
            Ok(items) => Self { version: 2, items, unreadable: false },
            Err(_) => Self { version: 2, items: HashMap::new(), unreadable: true },
        }
    }

    /// Queries the SQLite WAL catalog directly using indexed SQL filters (`rating`,
    /// `flag`, `film_sim`, camera/lens, ISO, text search) without loading the entire catalog.
    pub fn query_indexed(filter: &CatalogFilter) -> io::Result<Vec<CatalogItem>> {
        Self::query_indexed_at(&Self::default_catalog_path(), filter)
    }

    fn query_indexed_at(db_path: &Path, filter: &CatalogFilter) -> io::Result<Vec<CatalogItem>> {
        if !db_path.exists() {
            if Self::migrate_legacy_json_if_needed(db_path).is_err() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Legacy catalog.json could not be parsed",
                ));
            }
            if !db_path.exists() {
                return Ok(Vec::new());
            }
        }
        let _lock = CatalogLock::acquire(db_path, false)?;
        let db = sqlite::SqliteDb::open(db_path)?;
        db.query(filter)
    }

    /// Atomically upserts a single photo entry into the SQLite WAL catalog.
    pub fn upsert_indexed(item: &CatalogItem) -> io::Result<()> {
        Self::upsert_indexed_at(&Self::default_catalog_path(), item)
    }

    fn upsert_indexed_at(db_path: &Path, item: &CatalogItem) -> io::Result<()> {
        if !db_path.exists() {
            Self::migrate_legacy_json_if_needed(db_path).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Legacy catalog.json could not be parsed",
                )
            })?;
        }
        let _lock = CatalogLock::acquire(db_path, true)?;
        let db = sqlite::SqliteDb::open(db_path)?;
        db.upsert_item(item)
    }

    /// Atomically updates culling metadata for a single photo row in SQLite WAL.
    pub fn update_culling_indexed(
        path: &str,
        rating: Option<u8>,
        flag: Option<&str>,
        color_label: Option<&str>,
    ) -> io::Result<bool> {
        Self::update_culling_indexed_at(&Self::default_catalog_path(), path, rating, flag, color_label)
    }

    fn update_culling_indexed_at(
        db_path: &Path,
        path: &str,
        rating: Option<u8>,
        flag: Option<&str>,
        color_label: Option<&str>,
    ) -> io::Result<bool> {
        if !db_path.exists() {
            if Self::migrate_legacy_json_if_needed(db_path).is_err() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Legacy catalog.json could not be parsed",
                ));
            }
            if !db_path.exists() {
                return Ok(false);
            }
        }
        let _lock = CatalogLock::acquire(db_path, true)?;
        let updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let db = sqlite::SqliteDb::open(db_path)?;
        db.update_culling(path, rating, flag, color_label, updated_at)
    }

    /// The entries whose photo is on disk now.
    pub fn present_items(&self) -> HashMap<String, CatalogItem> {
        self.items.iter().filter(|(p, _)| Path::new(p).exists()).map(|(p, i)| (p.clone(), i.clone())).collect()
    }

    /// Writes the catalogue. When the existing file could not be read, it is first
    /// kept as `*.unreadable-<time>` so a newer or damaged catalogue is never
    /// replaced by an empty one.
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&Self::default_catalog_path())
    }

    fn save_to(&self, db_path: &Path) -> io::Result<()> {
        let _lock = CatalogLock::acquire(db_path, true)?;
        if self.unreadable {
            if db_path.exists() {
                backup_unreadable(db_path)?;
            } else {
                let legacy = Self::legacy_json_path(db_path);
                if legacy.exists() {
                    backup_unreadable(&legacy)?;
                }
            }
        }
        let db = sqlite::SqliteDb::open(db_path)?;
        db.replace_all(&self.items)
    }

    pub fn upsert(&mut self, item: CatalogItem) {
        self.items.insert(item.path.clone(), item);
    }

    pub fn get(&self, path: &str) -> Option<&CatalogItem> {
        self.items.get(path)
    }

    pub fn update_culling(&mut self, path: &str, rating: Option<u8>, flag: Option<&str>, color_label: Option<&str>) -> bool {
        if let Some(item) = self.items.get_mut(path) {
            if let Some(r) = rating {
                item.rating = r.min(5);
                item.recipe.rating = r.min(5);
            }
            if let Some(f) = flag {
                item.flag = f.to_string();
                item.recipe.flag = f.to_string();
            }
            if let Some(cl) = color_label {
                item.color_label = cl.to_string();
            }
            item.updated_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            true
        } else {
            false
        }
    }

    pub fn filter_items(&self, filter: &CatalogFilter) -> Vec<&CatalogItem> {
        let mut matched: Vec<&CatalogItem> = self.items.values().filter(|item| {
            if let Some(min_r) = filter.min_rating
                && item.rating < min_r
            {
                return false;
            }
            // "none" and the older "unflagged" both mean no flag
            let unflagged = |f: &str| f.is_empty() || f == "none" || f == "unflagged";
            if let Some(ref fl) = filter.flag
                && !fl.is_empty()
                && !(item.flag == *fl || unflagged(fl) && unflagged(&item.flag))
            {
                return false;
            }
            if let Some(ref make) = filter.camera_make
                && !make.is_empty() && !item.metadata.make.to_lowercase().contains(&make.to_lowercase())
            {
                return false;
            }
            if let Some(ref model) = filter.camera_model
                && !model.is_empty() && !item.metadata.model.to_lowercase().contains(&model.to_lowercase())
            {
                return false;
            }
            if let Some(ref lens) = filter.lens
                && !lens.is_empty() && !item.metadata.lens.to_lowercase().contains(&lens.to_lowercase())
            {
                return false;
            }
            if let Some(min_iso) = filter.min_iso
                && item.metadata.iso < min_iso
            {
                return false;
            }
            if let Some(max_iso) = filter.max_iso
                && item.metadata.iso > max_iso
            {
                return false;
            }
            if let Some(ref q) = filter.search_query
                && !q.is_empty()
            {
                let q_lower = q.to_lowercase();
                let matches_name = item.path.to_lowercase().contains(&q_lower);
                let matches_model = item.metadata.model.to_lowercase().contains(&q_lower);
                let matches_lens = item.metadata.lens.to_lowercase().contains(&q_lower);
                if !matches_name && !matches_model && !matches_lens {
                    return false;
                }
            }
            true
        }).collect();

        matched.sort_by_key(|m| std::cmp::Reverse(m.updated_at));
        matched
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omastudio-catalog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(path: &str, rating: u8) -> CatalogItem {
        CatalogItem {
            id: "x".into(),
            path: path.into(),
            remote_path: None,
            thumbnail_path: String::new(),
            metadata: RawMetadata {
                width: 8256,
                height: 6192,
                raw_width: 8256,
                raw_height: 6192,
                make: "FUJIFILM".into(),
                model: "GFX 50R".into(),
                lens: "GF63mmF2.8 R WR".into(),
                iso: 400.0,
                shutter: 0.004,
                aperture: 2.8,
                focal_length: 63.0,
                timestamp: 1_700_000_000,
                cam_mul: [1.8, 1.0, 1.5, 1.0],
            },
            rating,
            color_label: String::new(),
            flag: "none".into(),
            recipe: Recipe {
                rating,
                film_simulation: "fuji_classic_chrome".into(),
                ..Recipe::default()
            },
            updated_at: 100,
        }
    }

    /// Photos on an unmounted drive keep their ratings through a SQLite WAL load and save.
    #[test]
    fn missing_photos_keep_their_entries() {
        let dir = temp_dir("missing");
        let path = dir.join("catalog.db");
        let mut cat = Catalog { version: 2, ..Default::default() };
        cat.upsert(item("/run/media/offline/DSCF0001.RAF", 5));
        cat.save_to(&path).unwrap();

        let db = sqlite::SqliteDb::open(&path).unwrap();
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        drop(db);

        let back = Catalog::load_from(&path);
        assert!(back.items.contains_key("/run/media/offline/DSCF0001.RAF"));
        assert!(back.present_items().is_empty());
        assert_eq!(back.items["/run/media/offline/DSCF0001.RAF"].recipe.film_simulation, "fuji_classic_chrome");
        back.save_to(&path).unwrap();
        assert_eq!(Catalog::load_from(&path).items["/run/media/offline/DSCF0001.RAF"].rating, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Legacy `catalog.json` migrates once into `catalog.db` and is preserved as `.migrated.bak`.
    #[test]
    fn legacy_json_migrates_once_to_sqlite_wal() {
        let dir = temp_dir("migrate");
        let legacy_json = dir.join("catalog.json");
        let db_path = dir.join("catalog.db");

        let mut legacy = Catalog { version: 1, ..Default::default() };
        let mut first = item("/photos/DSCF1001.RAF", 4);
        first.flag = "pick".into();
        first.updated_at = 200;
        legacy.upsert(first);
        let mut second = item("/photos/X2D_0002.3FR", 2);
        second.metadata.make = "Hasselblad".into();
        second.metadata.model = "X2D 100C".into();
        second.metadata.iso = 1600.0;
        second.updated_at = 300;
        legacy.upsert(second);
        crate::security::atomic_write_secure(&legacy_json, &serde_json::to_vec(&legacy).unwrap()).unwrap();

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        assert_eq!(loaded.items.len(), 2);
        assert!(db_path.exists());
        assert!(!legacy_json.exists());
        assert!(dir.join("catalog.json.migrated.bak").exists());

        // Indexed SQL query and single-row culling update work directly on the migrated DB.
        let picks = Catalog::query_indexed_at(
            &db_path,
            &CatalogFilter {
                min_rating: Some(4),
                flag: Some("pick".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].path, "/photos/DSCF1001.RAF");

        assert!(
            Catalog::update_culling_indexed_at(&db_path, "/photos/X2D_0002.3FR", Some(5), Some("pick"), Some("red"))
                .unwrap()
        );
        let high = Catalog::query_indexed_at(
            &db_path,
            &CatalogFilter {
                min_rating: Some(5),
                camera_make: Some("hassel".into()),
                min_iso: Some(800.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(high.len(), 1);
        assert_eq!(high[0].color_label, "red");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A corrupt SQLite database or unreadable legacy JSON is set aside, not overwritten.
    #[test]
    fn unreadable_catalog_is_kept() {
        let dir = temp_dir("unreadable");
        let legacy_path = dir.join("catalog.json");
        let db_path = dir.join("catalog.db");
        std::fs::write(&legacy_path, b"{\"version\": 9, \"items\": {\"/a\": {\"future\": true}}}").unwrap();
        let mut cat = Catalog::load_from(&db_path);
        assert!(cat.unreadable && cat.items.is_empty());
        cat.upsert(item("/b", 1));
        cat.save_to(&db_path).unwrap();
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("catalog.json.unreadable-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(std::fs::read_to_string(kept[0].path()).unwrap().contains("future"));

        // Corrupt SQLite file directly: must also be set aside on next save.
        std::fs::write(&db_path, b"not a valid sqlite database header").unwrap();
        let mut bad_db = Catalog::load_from(&db_path);
        assert!(bad_db.unreadable && bad_db.items.is_empty());
        bad_db.upsert(item("/c", 3));
        bad_db.save_to(&db_path).unwrap();
        let kept_db: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("catalog.db.unreadable-"))
            .collect();
        assert_eq!(kept_db.len(), 1);
        assert_eq!(Catalog::load_from(&db_path).items["/c"].rating, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_indexed_propagates_corrupt_legacy_json_error_without_creating_db() {
        let dir = temp_dir("upsert_corrupt_legacy");
        let legacy_path = dir.join("catalog.json");
        let db_path = dir.join("catalog.db");
        let corrupt = b"{not valid json";
        std::fs::write(&legacy_path, corrupt).unwrap();

        let err = Catalog::upsert_indexed_at(&db_path, &item("/photos/NEW.RAF", 3))
            .expect_err("corrupt legacy catalog.json must fail upsert_indexed_at");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(!db_path.exists(), "must not create an empty catalog.db over corrupt legacy JSON");
        assert_eq!(std::fs::read(&legacy_path).unwrap(), corrupt);

        let q_err = Catalog::query_indexed_at(&db_path, &CatalogFilter::default()).unwrap_err();
        assert_eq!(q_err.kind(), io::ErrorKind::InvalidData);
        let c_err = Catalog::update_culling_indexed_at(&db_path, "/photos/NEW.RAF", Some(4), None, None).unwrap_err();
        assert_eq!(c_err.kind(), io::ErrorKind::InvalidData);
        assert!(!db_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_indexed_migrates_valid_legacy_json_before_upserting() {
        let dir = temp_dir("upsert_valid_legacy");
        let legacy_path = dir.join("catalog.json");
        let db_path = dir.join("catalog.db");

        let mut legacy = Catalog { version: 1, ..Default::default() };
        legacy.upsert(item("/photos/LEGACY.RAF", 4));
        crate::security::atomic_write_secure(&legacy_path, &serde_json::to_vec(&legacy).unwrap()).unwrap();

        Catalog::upsert_indexed_at(&db_path, &item("/photos/NEW.RAF", 5)).unwrap();
        assert!(db_path.exists());
        assert!(!legacy_path.exists());
        assert!(dir.join("catalog.json.migrated.bak").exists());

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        assert_eq!(loaded.items["/photos/LEGACY.RAF"].rating, 4);
        assert_eq!(loaded.items["/photos/NEW.RAF"].rating, 5);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_legacy_catalog_for_photo(dir: &Path, photo_path: &Path, exposure: f32) -> PathBuf {
        let legacy_json = dir.join("catalog.json");
        let db_path = dir.join("catalog.db");
        let mut legacy = Catalog { version: 1, ..Default::default() };
        let mut entry = item(&photo_path.to_string_lossy(), 4);
        entry.recipe.exposure = exposure;
        legacy.upsert(entry);
        crate::security::atomic_write_secure(&legacy_json, &serde_json::to_vec(&legacy).unwrap()).unwrap();
        db_path
    }

    #[test]
    fn legacy_migration_creates_sidecar_when_neither_sidecar_exists() {
        let dir = temp_dir("migrate_sidecar_absent");
        let photo = dir.join("DSCF2001.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, 1.25);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);

        let sidecar = dir.join("DSCF2001.RAF.omastudio");
        assert!(sidecar.exists(), "migrated sidecar must be created when neither sidecar exists");
        let migrated = Recipe::load_sidecar(&photo).expect("migrated sidecar should load");
        assert_eq!(migrated.exposure, 1.25);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_preserves_corrupt_omastudio_sidecar() {
        let dir = temp_dir("migrate_sidecar_corrupt");
        let photo = dir.join("DSCF2002.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let sidecar = dir.join("DSCF2002.RAF.omastudio");
        let original = b"{corrupt-or-future-sidecar-data";
        std::fs::write(&sidecar, original).unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, -1.5);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        assert_eq!(
            std::fs::read(&sidecar).unwrap(),
            original,
            "corrupt or unparseable .omastudio sidecar must be preserved verbatim"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_preserves_oversized_omastudio_sidecar() {
        let dir = temp_dir("migrate_sidecar_oversized");
        let photo = dir.join("DSCF2003.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let sidecar = dir.join("DSCF2003.RAF.omastudio");
        let oversized_len = Recipe::MAX_SIDECAR_BYTES + 64;
        let mut oversized = vec![b' '; oversized_len];
        oversized[..16].copy_from_slice(b"{\"exposure\":3.5}");
        std::fs::write(&sidecar, &oversized).unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, -1.0);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        let meta = std::fs::symlink_metadata(&sidecar).unwrap();
        assert_eq!(
            meta.len() as usize,
            oversized_len,
            "oversized .omastudio sidecar must not be replaced with an older legacy recipe"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_preserves_unreadable_omastudio_sidecar() {
        use std::os::unix::fs::PermissionsExt;

        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = temp_dir("migrate_sidecar_unreadable");
        let photo = dir.join("DSCF2004.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let sidecar = dir.join("DSCF2004.RAF.omastudio");
        let original = b"{\"exposure\":2.75}";
        std::fs::write(&sidecar, original).unwrap();
        std::fs::set_permissions(&sidecar, std::fs::Permissions::from_mode(0o000)).unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, -2.0);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);

        std::fs::set_permissions(&sidecar, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            std::fs::read(&sidecar).unwrap(),
            original,
            "unreadable .omastudio sidecar must not be overwritten during migration"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_skips_creation_when_omaraw_sidecar_exists_unreadable() {
        let dir = temp_dir("migrate_sidecar_omaraw");
        let photo = dir.join("DSCF2005.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let omaraw = dir.join("DSCF2005.RAF.omaraw");
        let original = b"{unparseable-legacy-omaraw-sidecar";
        std::fs::write(&omaraw, original).unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, 1.75);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        assert!(
            std::fs::symlink_metadata(dir.join("DSCF2005.RAF.omastudio")).is_err(),
            "must not create .omastudio when .omaraw already exists"
        );
        assert_eq!(std::fs::read(&omaraw).unwrap(), original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_skips_creation_when_dangling_sidecar_symlink_exists() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("migrate_sidecar_symlink");
        let photo = dir.join("DSCF2006.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();
        let sidecar = dir.join("DSCF2006.RAF.omastudio");
        let missing_target = dir.join("offline-drive-sidecar.omastudio");
        symlink(&missing_target, &sidecar).unwrap();
        let db_path = write_legacy_catalog_for_photo(&dir, &photo, 0.75);

        let loaded = Catalog::load_from(&db_path);
        assert!(!loaded.unreadable);
        let meta = std::fs::symlink_metadata(&sidecar).unwrap();
        assert!(
            meta.file_type().is_symlink(),
            "existing sidecar symlink must not be replaced during migration"
        );
        assert_eq!(std::fs::read_link(&sidecar).unwrap(), missing_target);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_sidecar_does_not_fall_back_to_omaraw_when_omastudio_is_unreadable() {
        let dir = temp_dir("load_sidecar_precedence");
        let photo = dir.join("DSCF2007.RAF");
        std::fs::write(&photo, b"raw-bytes").unwrap();

        let omaraw = dir.join("DSCF2007.RAF.omaraw");
        let mut legacy = Recipe::default();
        legacy.exposure = 0.5;
        std::fs::write(&omaraw, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(
            Recipe::load_sidecar(&photo).expect(".omaraw should load when .omastudio is absent").exposure,
            0.5
        );

        let omastudio = dir.join("DSCF2007.RAF.omastudio");
        std::fs::write(&omastudio, b"{corrupt-omastudio").unwrap();
        assert!(
            Recipe::load_sidecar(&photo).is_none(),
            "unreadable .omastudio must not silently fall back to older .omaraw"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    /// Snapshots survive a sidecar round trip, and a recipe without any writes none.
    #[test]
    fn snapshots_round_trip_and_are_omitted_when_empty() {
        let plain = serde_json::to_value(Recipe::default()).unwrap();
        assert!(plain.get("snapshots").is_none());

        let mut r = Recipe::default();
        r.snapshots.push(Snapshot {
            name: "Warm".into(),
            created: "2026-10-23T11:00:00Z".into(),
            recipe: serde_json::json!({ "exposure": 0.5, "retouch": [] }),
        });
        let back: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.snapshots, r.snapshots);
    }
}
