//! Authentic Film Simulation and Medium Format Color Science Engine
//!
//! Provides faithful emulations of:
//! - Fujifilm X-Trans & GFX Medium Format Profiles:
//!   Provia, Velvia 50, Astia 100F, Classic Chrome, Classic Neg, Eterna Cinema,
//!   Acros 100 (Standard, Yellow, Red, Green filters).
//! - Hasselblad Natural Colour Solution (HNCS):
//!   16-bit sensor chroma isolation, non-twisting perceptual highlight roll-off.
//! - Hasselblad XPan 65:24 Panoramic Character.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::lut::{self, Lut3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FilmSimulation {
    #[default]
    None,
    // Fujifilm
    FujiProvia,
    FujiVelvia,
    FujiAstia,
    FujiClassicChrome,
    FujiClassicNeg,
    FujiNostalgicNeg,
    FujiProNegHi,
    FujiProNegStd,
    FujiRealaAce,
    FujiEterna,
    FujiEternaBleachBypass,
    FujiAcrosStandard,
    FujiAcrosYellow,
    FujiAcrosRed,
    FujiAcrosGreen,
    FujiMonochrome,
    FujiMonochromeYellow,
    FujiMonochromeRed,
    FujiMonochromeGreen,
    FujiSepia,
    // Hasselblad
    HasselbladHncs,
    HasselbladXPan,
}

impl FilmSimulation {
    pub fn from_id(id: &str) -> Self {
        match id.to_lowercase().replace('-', "_").as_str() {
            "fuji_provia" | "provia" => Self::FujiProvia,
            "fuji_velvia" | "velvia" => Self::FujiVelvia,
            "fuji_astia" | "astia" => Self::FujiAstia,
            "fuji_classic_chrome" | "classic_chrome" => Self::FujiClassicChrome,
            "fuji_classic_neg" | "classic_neg" => Self::FujiClassicNeg,
            "fuji_nostalgic_neg" | "nostalgic_neg" => Self::FujiNostalgicNeg,
            "fuji_pro_neg_hi" | "pro_neg_hi" | "proneghi" => Self::FujiProNegHi,
            "fuji_pro_neg_std" | "pro_neg_std" | "pronegstd" => Self::FujiProNegStd,
            "fuji_reala_ace" | "reala_ace" => Self::FujiRealaAce,
            "fuji_eterna" | "eterna" => Self::FujiEterna,
            "fuji_eterna_bleach_bypass" | "bleach_bypass" => Self::FujiEternaBleachBypass,
            "fuji_monochrome" | "monochrome" => Self::FujiMonochrome,
            "fuji_monochrome_yellow" | "monochrome_yellow" => Self::FujiMonochromeYellow,
            "fuji_monochrome_red" | "monochrome_red" => Self::FujiMonochromeRed,
            "fuji_monochrome_green" | "monochrome_green" => Self::FujiMonochromeGreen,
            "fuji_sepia" | "sepia" => Self::FujiSepia,
            "fuji_acros" | "acros" | "acros_standard" => Self::FujiAcrosStandard,
            "fuji_acros_yellow" | "acros_yellow" | "acros_ye" => Self::FujiAcrosYellow,
            "fuji_acros_red" | "acros_red" | "acros_r" => Self::FujiAcrosRed,
            "fuji_acros_green" | "acros_green" | "acros_g" => Self::FujiAcrosGreen,
            "hasselblad_hncs" | "hncs" => Self::HasselbladHncs,
            "hasselblad_xpan" | "xpan" => Self::HasselbladXPan,
            _ => Self::None,
        }
    }

    pub fn as_id(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FujiProvia => "fuji_provia",
            Self::FujiVelvia => "fuji_velvia",
            Self::FujiAstia => "fuji_astia",
            Self::FujiClassicChrome => "fuji_classic_chrome",
            Self::FujiClassicNeg => "fuji_classic_neg",
            Self::FujiNostalgicNeg => "fuji_nostalgic_neg",
            Self::FujiProNegHi => "fuji_pro_neg_hi",
            Self::FujiProNegStd => "fuji_pro_neg_std",
            Self::FujiRealaAce => "fuji_reala_ace",
            Self::FujiEterna => "fuji_eterna",
            Self::FujiEternaBleachBypass => "fuji_eterna_bleach_bypass",
            Self::FujiMonochrome => "fuji_monochrome",
            Self::FujiMonochromeYellow => "fuji_monochrome_yellow",
            Self::FujiMonochromeRed => "fuji_monochrome_red",
            Self::FujiMonochromeGreen => "fuji_monochrome_green",
            Self::FujiSepia => "fuji_sepia",
            Self::FujiAcrosStandard => "fuji_acros_standard",
            Self::FujiAcrosYellow => "fuji_acros_yellow",
            Self::FujiAcrosRed => "fuji_acros_red",
            Self::FujiAcrosGreen => "fuji_acros_green",
            Self::HasselbladHncs => "hasselblad_hncs",
            Self::HasselbladXPan => "hasselblad_xpan",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::None => "None / Standard",
            Self::FujiProvia => "Fujifilm Provia 100F",
            Self::FujiVelvia => "Fujifilm Velvia 50",
            Self::FujiAstia => "Fujifilm Astia 100F",
            Self::FujiClassicChrome => "Fujifilm Classic Chrome",
            Self::FujiClassicNeg => "Fujifilm Classic Neg",
            Self::FujiNostalgicNeg => "Fujifilm Nostalgic Neg (GFX)",
            Self::FujiProNegHi => "Fujifilm PRO Neg. Hi (Studio)",
            Self::FujiProNegStd => "Fujifilm PRO Neg. Std",
            Self::FujiRealaAce => "Fujifilm Reala Ace",
            Self::FujiEterna => "Fujifilm Eterna Cinema",
            Self::FujiEternaBleachBypass => "Fujifilm Eterna Bleach Bypass",
            Self::FujiMonochrome => "Fujifilm Monochrome",
            Self::FujiMonochromeYellow => "Fujifilm Monochrome (+Ye)",
            Self::FujiMonochromeRed => "Fujifilm Monochrome (+R)",
            Self::FujiMonochromeGreen => "Fujifilm Monochrome (+G)",
            Self::FujiSepia => "Fujifilm Sepia",
            Self::FujiAcrosStandard => "Fujifilm Acros 100",
            Self::FujiAcrosYellow => "Fujifilm Acros 100 (+Ye)",
            Self::FujiAcrosRed => "Fujifilm Acros 100 (+R)",
            Self::FujiAcrosGreen => "Fujifilm Acros 100 (+G)",
            Self::HasselbladHncs => "Hasselblad HNCS Neutral",
            Self::HasselbladXPan => "Hasselblad XPan Dramatic",
        }
    }

    pub fn is_monochrome(&self) -> bool {
        matches!(
            self,
            Self::FujiAcrosStandard
                | Self::FujiAcrosYellow
                | Self::FujiAcrosRed
                | Self::FujiAcrosGreen
                | Self::FujiMonochrome
                | Self::FujiMonochromeYellow
                | Self::FujiMonochromeRed
                | Self::FujiMonochromeGreen
                | Self::FujiSepia
        )
    }

    /// Evaluates the simulation on a linear RGB pixel in [0.0, 1.0]
    #[inline(always)]
    pub fn apply_pixel(&self, r: f32, g: f32, b: f32, intensity: f32) -> (f32, f32, f32) {
        if *self == Self::None || intensity <= 0.001 {
            return (r, g, b);
        }

        let (tr, tg, tb) = self.eval_simulation(r, g, b);

        if intensity >= 0.999 {
            (tr, tg, tb)
        } else {
            (
                r * (1.0 - intensity) + tr * intensity,
                g * (1.0 - intensity) + tg * intensity,
                b * (1.0 - intensity) + tb * intensity,
            )
        }
    }

    #[inline(always)]
    fn eval_simulation(&self, r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let ceil = r.max(g).max(b).max(1.0);

        match self {
            Self::None => (r, g, b),

            Self::FujiProvia => {
                // Provia: Natural realistic skin tones and linear balance
                let r_p = luma + (r - luma) * 1.05;
                let g_p = luma + (g - luma) * 1.02;
                let b_p = luma + (b - luma) * 1.02;
                (r_p.clamp(0.0, ceil), g_p.clamp(0.0, ceil), b_p.clamp(0.0, ceil))
            }

            Self::FujiVelvia => {
                // Velvia 50: Rich saturation, deep sky blue, vivid landscape foliage, punchy S-curve
                let curve = |v: f32| -> f32 {
                    let diff = v - 0.50;
                    s_curve(diff + 0.50, 0.50, 1.35, 0.49)
                };
                let r_c = curve(r);
                let g_c = curve(g);
                let b_c = curve(b);
                let l_c = 0.2126 * r_c + 0.7152 * g_c + 0.0722 * b_c;

                // Rich emerald green and deep blue saturation boost
                let r_v = l_c + (r_c - l_c) * 1.25;
                let g_v = l_c + (g_c - l_c) * 1.38;
                let b_v = l_c + (b_c - l_c) * 1.32;
                (r_v.clamp(0.0, ceil), g_v.clamp(0.0, ceil), b_v.clamp(0.0, ceil))
            }

            Self::FujiAstia => {
                // Astia 100F: Soft highlights, low shadow contrast, gentle pastel portraits
                let soft_curve = |v: f32| -> f32 {
                    if v < 0.5 {
                        v * 1.08 // Gentle shadow lift
                    } else if v <= 1.0 {
                        1.0 - (1.0 - v) * 0.94 // Protected highlight roll-off
                    } else {
                        v
                    }
                };
                let r_s = soft_curve(r);
                let g_s = soft_curve(g);
                let b_s = soft_curve(b);
                let l_s = 0.2126 * r_s + 0.7152 * g_s + 0.0722 * b_s;

                // Protect skin tones with smooth red/orange vibrance
                let r_a = l_s + (r_s - l_s) * 1.06;
                let g_a = l_s + (g_s - l_s) * 0.98;
                let b_a = l_s + (b_s - l_s) * 0.95;
                (r_a.clamp(0.0, ceil), g_a.clamp(0.0, ceil), b_a.clamp(0.0, ceil))
            }

            Self::FujiClassicChrome => {
                // Classic Chrome: Documentary muted vibrance, cyan-tinted blues, hard midtone contrast
                let diff = luma - 0.42;
                let contrast_luma = s_curve(diff + 0.42, 0.42, 1.28, 0.48);
                let luma_ratio = if luma > 1e-4 { contrast_luma / luma } else { 1.0 };

                let mut r_cc = r * luma_ratio;
                let mut g_cc = g * luma_ratio;
                let mut b_cc = b * luma_ratio;
                let new_luma = 0.2126 * r_cc + 0.7152 * g_cc + 0.0722 * b_cc;

                // Muted overall saturation
                r_cc = new_luma + (r_cc - new_luma) * 0.80;
                g_cc = new_luma + (g_cc - new_luma) * 0.84;
                // Shift sky blues toward cyan
                let blue_chroma = b_cc - new_luma;
                b_cc = new_luma + blue_chroma * 0.72 + (g_cc - r_cc) * 0.08;

                (r_cc.clamp(0.0, ceil), g_cc.clamp(0.0, ceil), b_cc.clamp(0.0, ceil))
            }

            Self::FujiClassicNeg => {
                // Classic Neg: Superia nostalgia, warm amber highlights, rich cool shadows
                let diff = luma - 0.48;
                let s_curve = s_curve(diff + 0.48, 0.48, 1.32, 0.50);
                let ratio = if luma > 1e-4 { s_curve / luma } else { 1.0 };

                let mut r_cn = r * ratio;
                let mut g_cn = g * ratio;
                let mut b_cn = b * ratio;
                let new_luma = 0.2126 * r_cn + 0.7152 * g_cn + 0.0722 * b_cn;

                // Warm amber highlights, emerald shadows
                if new_luma > 0.50 {
                    let h_weight = ((new_luma - 0.50) * 2.0).min(1.0);
                    r_cn += 0.03 * h_weight;
                    b_cn -= 0.02 * h_weight;
                } else {
                    let s_weight = (0.50 - new_luma) * 2.0;
                    g_cn += 0.025 * s_weight;
                    b_cn += 0.015 * s_weight;
                }

                (r_cn.clamp(0.0, ceil), g_cn.clamp(0.0, ceil), b_cn.clamp(0.0, ceil))
            }

            Self::FujiNostalgicNeg => {
                // Nostalgic Neg (GFX 100S Debut): Warm amber highlights, rich deep magenta/cyan shadows,
                // and distinct American New Color photography tones (William Eggleston / Stephen Shore).
                let diff = luma - 0.45;
                let s_curve = s_curve(diff + 0.45, 0.45, 1.22, 0.48);
                let ratio = if luma > 1e-4 { s_curve / luma } else { 1.0 };

                let mut r_nn = r * ratio;
                let mut g_nn = g * ratio;
                let mut b_nn = b * ratio;
                let new_luma = 0.2126 * r_nn + 0.7152 * g_nn + 0.0722 * b_nn;

                // Rich amber tone in midtones/highlights
                let amber = ((new_luma - 0.25).max(0.0) / 0.75).min(1.0);
                r_nn += 0.045 * amber;
                g_nn += 0.020 * amber;
                b_nn -= 0.035 * amber;

                // Cyan/magenta shadow richness
                if new_luma < 0.40 {
                    let s_fac = (0.40 - new_luma) / 0.40;
                    b_nn += 0.025 * s_fac;
                }

                (r_nn.clamp(0.0, ceil), g_nn.clamp(0.0, ceil), b_nn.clamp(0.0, ceil))
            }

            Self::FujiProNegHi => {
                // PRO Neg. Hi: Professional studio portrait profile with slightly higher contrast,
                // neutral skin tones, and rich controlled highlight roll-off.
                let diff = luma - 0.50;
                let contrast_luma = s_curve(diff + 0.50, 0.50, 1.15, 0.48);
                let ratio = if luma > 1e-4 { contrast_luma / luma } else { 1.0 };

                let r_pn = contrast_luma + (r * ratio - contrast_luma) * 1.02;
                let g_pn = contrast_luma + (g * ratio - contrast_luma) * 0.98;
                let b_pn = contrast_luma + (b * ratio - contrast_luma) * 0.98;

                (r_pn.clamp(0.0, ceil), g_pn.clamp(0.0, ceil), b_pn.clamp(0.0, ceil))
            }

            Self::FujiEterna => {
                // Eterna: Cinema film with wide dynamic range, flat gamma (-25 contrast), soft shadow toe
                let diff = luma.clamp(0.0, 1.0) - 0.46;
                let flat_luma = (0.46 + diff * 0.75).clamp(0.0, 1.0) + (luma - 1.0).max(0.0);
                let ratio = if luma > 1e-4 { flat_luma / luma } else { 1.0 };

                let r_e = flat_luma + (r * ratio - flat_luma) * 0.70;
                let g_e = flat_luma + (g * ratio - flat_luma) * 0.70;
                let b_e = flat_luma + (b * ratio - flat_luma) * 0.70;
                (r_e.clamp(0.0, ceil), g_e.clamp(0.0, ceil), b_e.clamp(0.0, ceil))
            }

            Self::FujiProNegStd => {
                // PRO Neg. Std: the softest colour simulation, low contrast and restrained
                // saturation for even studio skin tones
                let diff = luma - 0.50;
                let soft = s_curve(diff + 0.50, 0.50, 0.92, 0.50);
                let ratio = if luma > 1e-4 { soft / luma } else { 1.0 };
                let k = 0.90;
                (
                    (soft + (r * ratio - soft) * k).clamp(0.0, ceil),
                    (soft + (g * ratio - soft) * k).clamp(0.0, ceil),
                    (soft + (b * ratio - soft) * k * 0.97).clamp(0.0, ceil),
                )
            }

            Self::FujiRealaAce => {
                // Reala Ace: faithful hues with a little more contrast than Provia
                let diff = luma - 0.46;
                let tone = s_curve(diff + 0.46, 0.46, 1.12, 0.50);
                let ratio = if luma > 1e-4 { tone / luma } else { 1.0 };
                (
                    (tone + (r * ratio - tone) * 1.04).clamp(0.0, ceil),
                    (tone + (g * ratio - tone) * 1.03).clamp(0.0, ceil),
                    (tone + (b * ratio - tone) * 1.03).clamp(0.0, ceil),
                )
            }

            Self::FujiEternaBleachBypass => {
                // Bleach Bypass: silver retained in the print, so hard contrast and little colour
                let diff = luma - 0.45;
                let hard = s_curve(diff + 0.45, 0.45, 1.55, 0.52);
                let ratio = if luma > 1e-4 { hard / luma } else { 1.0 };
                let k = 0.38;
                (
                    (hard + (r * ratio - hard) * k).clamp(0.0, ceil),
                    (hard + (g * ratio - hard) * k).clamp(0.0, ceil),
                    (hard + (b * ratio - hard) * k).clamp(0.0, ceil),
                )
            }

            Self::FujiMonochrome => {
                let v = eval_mono_curve(0.30 * r + 0.59 * g + 0.11 * b);
                (v, v, v)
            }

            Self::FujiMonochromeYellow => {
                let v = eval_mono_curve(0.42 * r + 0.52 * g + 0.06 * b);
                (v, v, v)
            }

            Self::FujiMonochromeRed => {
                let v = eval_mono_curve(0.66 * r + 0.29 * g + 0.05 * b);
                (v, v, v)
            }

            Self::FujiMonochromeGreen => {
                let v = eval_mono_curve(0.22 * r + 0.68 * g + 0.10 * b);
                (v, v, v)
            }

            Self::FujiSepia => {
                // Monochrome toned warm brown; all channels from one luminance
                let v = eval_mono_curve(0.30 * r + 0.59 * g + 0.11 * b);
                ((v * 1.07).min(ceil), v * 0.94, v * 0.76)
            }

            Self::FujiAcrosStandard => {
                // Acros Standard Panchromatic: 0.32 R + 0.55 G + 0.13 B
                let y = 0.32 * r + 0.55 * g + 0.13 * b;
                let val = eval_acros_curve(y);
                (val, val, val)
            }

            Self::FujiAcrosYellow => {
                // Acros Yellow (+Ye): 0.45 R + 0.50 G + 0.05 B (Darkens blue skies, brightens skin)
                let y = 0.45 * r + 0.50 * g + 0.05 * b;
                let val = eval_acros_curve(y);
                (val, val, val)
            }

            Self::FujiAcrosRed => {
                // Acros Red (+R): 0.70 R + 0.25 G + 0.05 B (Dramatic contrast, dark stormy skies)
                let y = 0.70 * r + 0.25 * g + 0.05 * b;
                let val = eval_acros_curve(y);
                (val, val, val)
            }

            Self::FujiAcrosGreen => {
                // Acros Green (+G): 0.20 R + 0.70 G + 0.10 B (Rich foliage, smooth portrait tones)
                let y = 0.20 * r + 0.70 * g + 0.10 * b;
                let val = eval_acros_curve(y);
                (val, val, val)
            }

            Self::HasselbladHncs => {
                // Hasselblad Natural Colour Solution:
                // 1. Separation of Luminance and Chrominance (Hunt Effect compensation)
                // 2. 4th-root chroma scaling prevents color twisting in shadows and blown highlights
                let cr = r - luma;
                let cg = g - luma;
                let cb = b - luma;

                // Subtle medium format tone curve with natural highlight roll-off
                let hncs_luma = if luma < 0.50 {
                    // .max(0.0) keeps powf off negative bases: luma outside [0, 1] (normal after
                    // the tone stage) produced NaN and rendered highlights black
                    0.50 * (luma.max(0.0) / 0.50).powf(0.96) // Open clean shadows
                } else if luma <= 1.0 {
                    1.0 - 0.50 * ((1.0 - luma).max(0.0) / 0.50).powf(1.08) // Film-like highlight preservation
                } else {
                    luma
                };

                let scale = if luma > 1e-4 {
                    (hncs_luma / luma).powf(0.25)
                } else {
                    1.0
                };

                // Desaturate softly near specular highlights (Luma > 0.85) to avoid color banding
                let desat = if hncs_luma > 0.85 {
                    ((hncs_luma - 0.85) / 0.15).min(1.0) * 0.45
                } else {
                    0.0
                };

                let r_h = hncs_luma + cr * scale * (1.0 - desat);
                let g_h = hncs_luma + cg * scale * (1.0 - desat);
                let b_h = hncs_luma + cb * scale * (1.0 - desat);

                (r_h.clamp(0.0, ceil), g_h.clamp(0.0, ceil), b_h.clamp(0.0, ceil))
            }

            Self::HasselbladXPan => {
                // Hasselblad XPan: Dramatic cinematic contrast, velvety deep blacks, crisp micro-acutance
                let diff = luma - 0.45;
                let xpan_luma = s_curve(diff + 0.45, 0.45, 1.45, 0.52);
                let ratio = if luma > 1e-4 { xpan_luma / luma } else { 1.0 };

                let cr = (r * ratio - xpan_luma) * 0.85;
                let cg = (g * ratio - xpan_luma) * 0.85;
                let cb = (b * ratio - xpan_luma) * 0.82;

                (
                    (xpan_luma + cr).clamp(0.0, ceil),
                    (xpan_luma + cg).clamp(0.0, ceil),
                    (xpan_luma + cb).clamp(0.0, ceil),
                )
            }
        }
    }
}

/// Folder of film simulation LUTs calibrated from the user's own photos
/// (`omastudio-engine fuji-calibrate`), named `<simulation id>.cube`.
pub fn calibrated_lut_dir() -> PathBuf {
    crate::paths::app_data_dir().join("film-luts")
}

type LutCache = HashMap<&'static str, (Option<SystemTime>, Option<Arc<Lut3D>>)>;
static CALIBRATED: Mutex<Option<LutCache>> = Mutex::new(None);
static CALIBRATED_SUSPENDED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// RAII guard that suspends user-calibrated film simulation LUTs while baseline
/// exposure or calibration pairs are being measured, preventing feedback loops.
pub struct CalibratedLutGuard;

impl Drop for CalibratedLutGuard {
    fn drop(&mut self) {
        CALIBRATED_SUSPENDED.fetch_sub(1, std::sync::atomic::Ordering::Release);
    }
}

pub fn suspend_calibrated_luts() -> CalibratedLutGuard {
    CALIBRATED_SUSPENDED.fetch_add(1, std::sync::atomic::Ordering::Acquire);
    CalibratedLutGuard
}

/// The calibrated LUT for a simulation, if the user made one. Reloaded when the file
/// changes; `OMASTUDIO_FILM_LUTS=off` uses the built-in approximations only.
pub fn calibrated_lut(sim: FilmSimulation) -> Option<Arc<Lut3D>> {
    if sim == FilmSimulation::None
        || CALIBRATED_SUSPENDED.load(std::sync::atomic::Ordering::Acquire) > 0
        || std::env::var("OMASTUDIO_FILM_LUTS").is_ok_and(|v| v == "off")
    {
        return None;
    }
    let id = sim.as_id();
    let path = calibrated_lut_dir().join(format!("{}.cube", id));
    let mtime = std::fs::symlink_metadata(&path).ok().and_then(|m| m.modified().ok());
    let mut guard = CALIBRATED.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if let Some((cached_mtime, lut)) = cache.get(id)
        && *cached_mtime == mtime
    {
        return lut.clone();
    }
    let lut = mtime.and_then(|_| lut::read_cube_file(&path).ok()).map(Arc::new);
    cache.insert(id, (mtime, lut.clone()));
    lut
}

/// Applies a simulation, through its calibrated LUT when one exists.
#[inline(always)]
pub fn apply(sim: FilmSimulation, calibrated: Option<&Lut3D>, r: f32, g: f32, b: f32, intensity: f32) -> (f32, f32, f32) {
    match calibrated {
        Some(l) => lut::apply_lut_pixel(r, g, b, l, intensity),
        None => sim.apply_pixel(r, g, b, intensity),
    }
}

/// A film S-curve around `pivot`: `pivot + tanh((y - pivot) * k) * amp`, rescaled so
/// black stays black and white stays white. The bare tanh curve lifted black to about
/// 0.2 and capped white near 0.75, which also made the chroma-preserving sims divide
/// tiny luma values into extreme saturation in the shadows.
#[inline(always)]
fn s_curve(y: f32, pivot: f32, k: f32, amp: f32) -> f32 {
    let f = |v: f32| pivot + ((v - pivot) * k).tanh() * amp;
    let (lo, hi) = (f(0.0), f(1.0));
    ((f(y.clamp(0.0, 1.0)) - lo) / (hi - lo)).clamp(0.0, 1.0) + (y - 1.0).max(0.0)
}

/// Monochrome: a gentler S-curve than Acros
#[inline(always)]
fn eval_mono_curve(y: f32) -> f32 {
    let diff = y.max(0.0) - 0.46;
    s_curve(diff + 0.46, 0.46, 1.10, 0.52)
}

/// Acros high micro-contrast S-curve
#[inline(always)]
fn eval_acros_curve(y: f32) -> f32 {
    let diff = y.max(0.0) - 0.44;
    s_curve(diff + 0.44, 0.44, 1.30, 0.50)
}

/// Fujifilm Color Chrome Effect and Color Chrome FX Blue.
///
/// Deepens highly saturated colours (and, for FX Blue, blues) by lowering their
/// brightness while keeping hue and saturation, which restores gradation in
/// saturated areas the way the in-camera effect does. `amount` and `blue` are
/// 0..=100 (Fuji "Weak" = 50, "Strong" = 100).
#[inline(always)]
pub fn apply_color_chrome(r: f32, g: f32, b: f32, amount: f32, blue: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max <= 1e-6 {
        return (r, g, b);
    }
    let sat = ((max - min) / max).clamp(0.0, 1.0);
    // Saturated, bright colours lose the most gradation, so they get the most depth.
    let weight = sat * sat * (max.clamp(0.0, 1.0)).sqrt();
    let mut depth = 0.22 * (amount / 100.0).clamp(0.0, 1.0) * weight;
    if blue > 0.0 {
        // Blueness: how far blue leads the other two channels, relative to the chroma.
        let blueness = ((b - r.max(g)) / (max - min).max(1e-6)).clamp(0.0, 1.0);
        depth += 0.25 * (blue / 100.0).clamp(0.0, 1.0) * sat * blueness;
    }
    let k = 1.0 - depth.min(0.4);
    (r * k, g * k, b * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_film_simulations_roundtrip() {
        let (r, g, b) = (0.8f32, 0.4f32, 0.2f32);
        let sims = [
            FilmSimulation::FujiProvia,
            FilmSimulation::FujiVelvia,
            FilmSimulation::FujiAstia,
            FilmSimulation::FujiClassicChrome,
            FilmSimulation::FujiClassicNeg,
            FilmSimulation::FujiNostalgicNeg,
            FilmSimulation::FujiProNegHi,
            FilmSimulation::FujiEterna,
            FilmSimulation::FujiAcrosStandard,
            FilmSimulation::HasselbladHncs,
            FilmSimulation::HasselbladXPan,
        ];

        for sim in &sims {
            let (tr, tg, tb) = sim.apply_pixel(r, g, b, 1.0);
            assert!(tr.is_finite() && tg.is_finite() && tb.is_finite());
            assert!((0.0..=1.0).contains(&tr));
            assert!((0.0..=1.0).contains(&tg));
            assert!((0.0..=1.0).contains(&tb));
        }
    }

    #[test]
    fn test_acros_is_monochrome() {
        let (r, g, b) = (0.7f32, 0.5f32, 0.2f32);
        let (ar, ag, ab) = FilmSimulation::FujiAcrosStandard.apply_pixel(r, g, b, 1.0);
        assert!((ar - ag).abs() < 1e-5);
        assert!((ag - ab).abs() < 1e-5);
    }

    #[test]
    fn test_hasselblad_hncs_preserves_neutral_gray() {
        let gray = 0.5f32;
        let (hr, hg, hb) = FilmSimulation::HasselbladHncs.apply_pixel(gray, gray, gray, 1.0);
        assert!((hr - hg).abs() < 1e-4);
        assert!((hg - hb).abs() < 1e-4);
    }
    #[test]
    fn color_chrome_darkens_saturated_colours_only() {
        let grey = apply_color_chrome(0.6, 0.6, 0.6, 100.0, 100.0);
        assert_eq!(grey, (0.6, 0.6, 0.6));
        let (r, g, b) = apply_color_chrome(0.9, 0.1, 0.1, 100.0, 0.0);
        assert!(r < 0.9 && r > 0.65);
        // Hue and saturation are kept: channel ratios do not change.
        assert!((g / r - 0.1 / 0.9).abs() < 1e-5 && (b - g).abs() < 1e-6);
        let off = apply_color_chrome(0.9, 0.1, 0.1, 0.0, 0.0);
        assert_eq!(off, (0.9, 0.1, 0.1));
    }

    #[test]
    fn fx_blue_targets_blue() {
        let red = apply_color_chrome(0.9, 0.2, 0.1, 0.0, 100.0);
        let blue = apply_color_chrome(0.1, 0.2, 0.9, 0.0, 100.0);
        assert!(red.0 > 0.89);
        assert!(blue.2 < 0.8);
    }
}
