//! Spot healing and cloning on the linear input, before any other stage.
//!
//! Each spot copies a disc of the frame from a source position onto a target
//! position. Cloning copies it as it is. Healing also matches the light and colour
//! of the surroundings: the ratio between the target's and the source's edges is
//! spread over the disc with the Poisson kernel, which is the smooth (harmonic)
//! interpolation of the edge values, so the copy takes on the target's shading.
//!
//! Positions are normalised to the frame (x across the width, y down the height)
//! and the radius is a share of the frame width, so spots work at any resolution.
//! Spots apply in order; a later spot sees the result of the earlier ones.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RetouchMode {
    #[default]
    Heal,
    Clone,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RetouchSpot {
    pub mode: RetouchMode,
    /// Centre of the area that is replaced
    pub x: f32,
    pub y: f32,
    /// Centre of the area copied from
    pub source_x: f32,
    pub source_y: f32,
    /// Radius in frame widths
    pub radius: f32,
    /// Soft edge as a share of the radius (0 hard .. 1 fully soft)
    pub feather: f32,
    pub opacity: f32,
}

impl Default for RetouchSpot {
    fn default() -> Self {
        Self { mode: RetouchMode::Heal, x: 0.5, y: 0.5, source_x: 0.6, source_y: 0.5, radius: 0.02, feather: 0.3, opacity: 1.0 }
    }
}

/// Edge samples taken around each disc for healing
const EDGE_SAMPLES: usize = 64;
/// Radius above which healing evaluates the harmonic Poisson log-ratio field on a
/// `129x129` normalized grid and bilinearly samples per pixel.
const POISSON_GRID_THRESHOLD: f32 = 128.0;
const POISSON_GRID: usize = 128;
/// Maximum retouch spots applied per pass (also enforced in XMP sanitization).
pub const MAX_RETOUCH_SPOTS: usize = 512;
/// Maximum spot radius in frame widths (UI slider max in RetouchPanel.qml is 0.10).
pub const MAX_RETOUCH_RADIUS: f32 = 0.25;
/// Base maximum cumulative retouch work ops across all spots for a 512x512 frame.
/// Scaled proportionally to frame pixel count up to 64x for high-megapixel exports.
pub const MAX_RETOUCH_WORK_OPS: usize = 64_000_000;

trait RetouchSample: Copy {
    const BIAS: f32;
    fn to_f32(self) -> f32;
    fn from_f32(v: f32) -> Self;
}

impl RetouchSample for u16 {
    const BIAS: f32 = 16.0;
    #[inline]
    fn to_f32(self) -> f32 {
        self as f32
    }
    #[inline]
    fn from_f32(v: f32) -> Self {
        v.round().clamp(0.0, 65535.0) as u16
    }
}

impl RetouchSample for f32 {
    const BIAS: f32 = 16.0 / 65535.0;
    #[inline]
    fn to_f32(self) -> f32 {
        if self.is_finite() { self.max(0.0) } else { 0.0 }
    }
    #[inline]
    fn from_f32(v: f32) -> Self {
        if v.is_finite() { v.max(0.0) } else { 0.0 }
    }
}

fn scaled_budget(w: usize, h: usize) -> usize {
    let scale = (w.saturating_mul(h) / (512 * 512)).clamp(1, 64);
    MAX_RETOUCH_WORK_OPS.saturating_mul(scale)
}

/// The 16-bit input with the spots applied, or the input itself when there are none.
pub fn apply<'a>(input: &'a [u16], w: usize, h: usize, ch: usize, spots: &[RetouchSpot]) -> Cow<'a, [u16]> {
    apply_with_budget_generic(input, w, h, ch, spots, scaled_budget(w, h)).0
}

/// The scene-linear `f32` input with the spots applied, preserving HDR headroom above `1.0`.
pub fn apply_f32<'a>(input: &'a [f32], w: usize, h: usize, ch: usize, spots: &[RetouchSpot]) -> Cow<'a, [f32]> {
    apply_with_budget_generic(input, w, h, ch, spots, scaled_budget(w, h)).0
}

#[cfg(test)]
fn apply_with_budget<'a>(
    input: &'a [u16],
    w: usize,
    h: usize,
    ch: usize,
    spots: &[RetouchSpot],
    max_work_ops: usize,
) -> (Cow<'a, [u16]>, usize, usize) {
    apply_with_budget_generic(input, w, h, ch, spots, max_work_ops)
}

fn apply_with_budget_generic<'a, T: RetouchSample>(
    input: &'a [T],
    w: usize,
    h: usize,
    ch: usize,
    spots: &[RetouchSpot],
    max_work_ops: usize,
) -> (Cow<'a, [T]>, usize, usize) {
    let Some(expected) = w.checked_mul(h).and_then(|px| px.checked_mul(ch)) else {
        return (Cow::Borrowed(input), 0, 0);
    };
    if w < 2 || h < 2 || ch < 3 || input.len() < expected {
        return (Cow::Borrowed(input), 0, 0);
    }
    let spots: Vec<&RetouchSpot> = spots
        .iter()
        .filter(|s| is_usable(s))
        .take(MAX_RETOUCH_SPOTS)
        .collect();
    if spots.is_empty() {
        return (Cow::Borrowed(input), 0, 0);
    }
    let mut out = input.to_vec();
    let mut work_ops = 0usize;
    let mut spots_started = 0usize;
    for spot in spots {
        if work_ops >= max_work_ops {
            break;
        }
        if !apply_spot(&mut out, w, h, ch, spot, &mut work_ops, max_work_ops) {
            // Budget exhausted before mutating this spot; record saturation and stop cleanly
            // without leaving a partially healed horizontal slice.
            work_ops = max_work_ops;
            break;
        }
        spots_started += 1;
    }
    (Cow::Owned(out), work_ops, spots_started)
}

fn is_usable(s: &RetouchSpot) -> bool {
    [s.x, s.y, s.source_x, s.source_y, s.radius, s.feather, s.opacity].iter().all(|v| v.is_finite())
        && s.radius > 0.0
        && s.opacity > 0.0
}

/// Reads a pixel channel with the position clamped into the frame.
#[inline]
fn at<T: RetouchSample>(buf: &[T], w: usize, h: usize, ch: usize, x: f32, y: f32, c: usize) -> f32 {
    let xi = (x.round().max(0.0) as usize).min(w - 1);
    let yi = (y.round().max(0.0) as usize).min(h - 1);
    buf[(yi * w + xi) * ch + c].to_f32()
}

/// Mean of a 3x3 neighbourhood, so one noisy pixel does not set an edge value.
fn edge_mean<T: RetouchSample>(buf: &[T], w: usize, h: usize, ch: usize, x: f32, y: f32, c: usize) -> f32 {
    let mut sum = 0.0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            sum += at(buf, w, h, ch, x + dx as f32, y + dy as f32, c);
        }
    }
    sum / 9.0
}

/// Evaluates the harmonic Poisson log-ratio interpolation on a normalized `[-1, 1]^2` grid
/// for large spots (`r > POISSON_GRID_THRESHOLD`).
fn build_poisson_grid(edge: &[[f32; 3]], edge_unit: &[(f32, f32)]) -> Vec<[f32; 3]> {
    let side = POISSON_GRID + 1;
    let mut grid = vec![[0.0f32; 3]; side * side];
    let inv = 2.0 / POISSON_GRID as f32;
    for gy in 0..side {
        let v = gy as f32 * inv - 1.0;
        for gx in 0..side {
            let u = gx as f32 * inv - 1.0;
            let p2 = u * u + v * v;
            let (pu, pv, pp2) = if p2 >= 0.999 {
                let len = p2.sqrt().max(1e-6);
                let nu = (u / len) * 0.995;
                let nv = (v / len) * 0.995;
                (nu, nv, nu * nu + nv * nv)
            } else {
                (u, v, p2)
            };
            let mut wsum = 0.0f32;
            let mut acc = [0.0f32; 3];
            for (e, &(ex, ey)) in edge.iter().zip(edge_unit.iter()) {
                let q = (pu - ex) * (pu - ex) + (pv - ey) * (pv - ey);
                let wk = (1.0 - pp2).max(0.0) / q.max(1e-4);
                wsum += wk;
                for c in 0..3 {
                    acc[c] += wk * e[c];
                }
            }
            let inv_w = 1.0 / wsum.max(1e-6);
            grid[gy * side + gx] = [acc[0] * inv_w, acc[1] * inv_w, acc[2] * inv_w];
        }
    }
    grid
}

#[inline]
fn sample_poisson_grid(grid: &[[f32; 3]], u: f32, v: f32) -> [f32; 3] {
    let side = POISSON_GRID + 1;
    let gx = ((u + 1.0) * 0.5 * POISSON_GRID as f32).clamp(0.0, POISSON_GRID as f32);
    let gy = ((v + 1.0) * 0.5 * POISSON_GRID as f32).clamp(0.0, POISSON_GRID as f32);
    let x0 = (gx.floor() as usize).min(POISSON_GRID);
    let y0 = (gy.floor() as usize).min(POISSON_GRID);
    let x1 = (x0 + 1).min(POISSON_GRID);
    let y1 = (y0 + 1).min(POISSON_GRID);
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;
    let c00 = grid[y0 * side + x0];
    let c10 = grid[y0 * side + x1];
    let c01 = grid[y1 * side + x0];
    let c11 = grid[y1 * side + x1];
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let top = c00[c] * (1.0 - fx) + c10[c] * fx;
        let bot = c01[c] * (1.0 - fx) + c11[c] * fx;
        out[c] = (top * (1.0 - fy) + bot * fy).exp();
    }
    out
}

/// Returns `true` if the spot completed, or `false` if its estimated cost exceeded
/// `max_work_ops` before modifying any pixels.
fn apply_spot<T: RetouchSample>(
    buf: &mut [T],
    w: usize,
    h: usize,
    ch: usize,
    spot: &RetouchSpot,
    work_ops: &mut usize,
    max_work_ops: usize,
) -> bool {
    let r = (spot.radius.clamp(0.0, MAX_RETOUCH_RADIUS) * w as f32).clamp(1.0, w.max(h) as f32);
    let (tx, ty) = (spot.x * w as f32, spot.y * h as f32);
    let (sx, sy) = (spot.source_x * w as f32, spot.source_y * h as f32);
    let (dx, dy) = (sx - tx, sy - ty);
    if ![r, tx, ty, sx, sy, dx, dy].iter().all(|v| v.is_finite()) {
        return true;
    }
    let x0 = (tx - r).floor().max(0.0) as usize;
    let x1 = ((tx + r).ceil().max(0.0) as usize).min(w - 1);
    let y0 = (ty - r).floor().max(0.0) as usize;
    let y1 = ((ty + r).ceil().max(0.0) as usize).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return true;
    }
    let (sx0, sx1) = (((x0 as f32 + dx).floor().max(0.0) as usize).min(w - 1), ((x1 as f32 + dx).ceil().max(0.0) as usize).min(w - 1));
    let (sy0, sy1) = (((y0 as f32 + dy).floor().max(0.0) as usize).min(h - 1), ((y1 as f32 + dy).ceil().max(0.0) as usize).min(h - 1));
    if sx0 > sx1 || sy0 > sy1 {
        return true;
    }
    let feather = spot.feather.clamp(0.0, 1.0);
    let opacity = spot.opacity.clamp(0.0, 1.0);
    let heal = spot.mode == RetouchMode::Heal;
    let use_grid = heal && r > POISSON_GRID_THRESHOLD;

    let sw = sx1 - sx0 + 1;
    let sh = sy1 - sy0 + 1;
    let copy_ops = sw.saturating_mul(sh);
    let edge_ops = if heal { EDGE_SAMPLES * 54 } else { 0 };
    let grid_ops = if use_grid { (POISSON_GRID + 1) * (POISSON_GRID + 1) * EDGE_SAMPLES } else { 0 };

    // Estimate exact pixel op cost before mutating pixels so no spot is sliced mid-disc.
    let mut est_pixel_ops = 0usize;
    let rr = r * r;
    if heal && !use_grid {
        for y in y0..=y1 {
            let py = y as f32 - ty;
            let py2 = py * py;
            for x in x0..=x1 {
                let px = x as f32 - tx;
                if px * px + py2 < rr {
                    est_pixel_ops = est_pixel_ops.saturating_add(EDGE_SAMPLES);
                } else {
                    est_pixel_ops = est_pixel_ops.saturating_add(1);
                }
            }
        }
    } else {
        let box_px = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
        est_pixel_ops = box_px;
    }
    let est_total = work_ops
        .saturating_add(edge_ops)
        .saturating_add(grid_ops)
        .saturating_add(copy_ops)
        .saturating_add(est_pixel_ops);
    if est_total > max_work_ops {
        return false;
    }

    // Healing: log ratio of target to source on the edge, per channel. The edge sits
    // just outside the disc, on pixels the spot does not replace.
    let edge_r = r + 1.5;
    let mut edge = vec![[0.0f32; 3]; if heal { EDGE_SAMPLES } else { 0 }];
    let mut edge_unit = vec![(0.0f32, 0.0f32); edge.len()];
    let mut edge_dir = vec![(0.0f32, 0.0f32); edge.len()];
    for k in 0..edge.len() {
        let a = k as f32 / EDGE_SAMPLES as f32 * std::f32::consts::TAU;
        let (ca, sa) = (a.cos(), a.sin());
        edge_unit[k] = (ca, sa);
        edge_dir[k] = (ca * r, sa * r);
        for (c, out_edge) in edge[k].iter_mut().enumerate() {
            let t = edge_mean(buf, w, h, ch, tx + ca * edge_r, ty + sa * edge_r, c);
            let s = edge_mean(buf, w, h, ch, sx + ca * edge_r, sy + sa * edge_r, c);
            *out_edge = ((t + T::BIAS) / (s + T::BIAS)).ln();
        }
    }

    let poisson_grid = use_grid.then(|| build_poisson_grid(&edge, &edge_unit));

    // The source is read from a copy, so a source overlapping the target reads the
    // pixels as they were before this spot.
    let Some(src_cap) = sw.checked_mul(sh).and_then(|n| n.checked_mul(3)) else {
        return true;
    };
    let mut src = Vec::with_capacity(src_cap);
    for y in sy0..=sy1 {
        for x in sx0..=sx1 {
            let k = (y * w + x) * ch;
            src.extend_from_slice(&buf[k..k + 3]);
        }
    }
    let src_at = |x: f32, y: f32, c: usize| -> f32 {
        let xi = (x.round().max(0.0) as usize).clamp(sx0, sx1) - sx0;
        let yi = (y.round().max(0.0) as usize).clamp(sy0, sy1) - sy0;
        src[(yi * sw + xi) * 3 + c].to_f32()
    };

    let inner = 1.0 - feather;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = (x as f32 - tx, y as f32 - ty);
            let d = (px * px + py * py).sqrt() / r;
            if d >= 1.0 {
                continue;
            }
            let alpha = if d <= inner {
                1.0
            } else {
                let t = ((1.0 - d) / feather.max(1e-4)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } * opacity;

            // Poisson kernel weights for this point, shared by the three channels.
            let mut corr = [0.0f32; 3];
            if let Some(ref grid) = poisson_grid {
                corr = sample_poisson_grid(grid, px / r, py / r);
            } else if heal {
                let p2 = px * px + py * py;
                let mut wsum = 0.0;
                for (e, &(ex, ey)) in edge.iter().zip(edge_dir.iter()) {
                    let q = (px - ex) * (px - ex) + (py - ey) * (py - ey);
                    let wk = (rr - p2).max(0.0) / q.max(1e-3);
                    wsum += wk;
                    for c in 0..3 {
                        corr[c] += wk * e[c];
                    }
                }
                for v in corr.iter_mut() {
                    *v = (*v / wsum.max(1e-6)).exp();
                }
            }

            let k = (y * w + x) * ch;
            for c in 0..3 {
                let s = src_at(x as f32 + dx, y as f32 + dy, c);
                let s = if heal { (s + T::BIAS) * corr[c] - T::BIAS } else { s };
                let v = buf[k + c].to_f32() * (1.0 - alpha) + s * alpha;
                buf[k + c] = T::from_f32(v);
            }
        }
    }
    *work_ops = est_total;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, f: impl Fn(usize, usize) -> [u16; 3]) -> Vec<u16> {
        let mut v = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                v.extend(f(x, y));
            }
        }
        v
    }

    fn px(buf: &[u16], w: usize, x: usize, y: usize) -> [u16; 3] {
        let k = (y * w + x) * 3;
        [buf[k], buf[k + 1], buf[k + 2]]
    }

    #[test]
    fn no_spots_borrows_the_input() {
        let input = flat(8, 8, |_, _| [1000; 3]);
        assert!(matches!(apply(&input, 8, 8, 3, &[]), Cow::Borrowed(_)));
    }

    #[test]
    fn clone_copies_the_source_pixels() {
        let input = flat(64, 64, |x, _| if x > 40 { [40000, 10000, 2000] } else { [5000; 3] });
        let spot = RetouchSpot {
            mode: RetouchMode::Clone,
            x: 0.3,
            y: 0.5,
            source_x: 0.8,
            source_y: 0.5,
            radius: 0.1,
            feather: 0.0,
            opacity: 1.0,
        };
        let out = apply(&input, 64, 64, 3, &[spot]);
        assert_eq!(px(&out, 64, 19, 32), [40000, 10000, 2000]);
        assert_eq!(px(&out, 64, 0, 0), [5000; 3]);
    }

    #[test]
    fn heal_matches_the_target_shading_and_removes_a_spot() {
        // Vertical light gradient with a dark dust spot at (60, 60)
        let input = flat(120, 120, |x, y| {
            let v = if (x as i32 - 60).pow(2) + (y as i32 - 60).pow(2) < 9 { 2000 } else { 10000 + y as u16 * 250 };
            [v; 3]
        });
        let spot = RetouchSpot {
            mode: RetouchMode::Heal,
            x: 60.0 / 120.0,
            y: 60.0 / 120.0,
            source_x: 60.0 / 120.0,
            source_y: 20.0 / 120.0,
            radius: 8.0 / 120.0,
            feather: 0.3,
            opacity: 1.0,
        };
        let out = apply(&input, 120, 120, 3, &[spot]);
        let expected = 10000 + 60 * 250;
        let healed = px(&out, 120, 60, 60)[0] as i32;
        assert!((healed - expected).abs() < 400, "got {healed}, expected near {expected}");
    }

    #[test]
    fn heal_keeps_the_source_texture() {
        // Flat mid-grey target, textured brighter source; texture ratio survives healing
        let input = flat(120, 120, |x, y| {
            if x >= 60 {
                let grain = if (x + y) % 2 == 0 { 4000 } else { -4000 };
                [(30000 + grain) as u16; 3]
            } else {
                [15000; 3]
            }
        });
        let spot = RetouchSpot {
            mode: RetouchMode::Heal,
            x: 0.25,
            y: 0.5,
            source_x: 0.75,
            source_y: 0.5,
            radius: 0.08,
            feather: 0.0,
            opacity: 1.0,
        };
        let out = apply(&input, 120, 120, 3, &[spot]);
        let a = px(&out, 120, 30, 60)[0] as i32;
        let b = px(&out, 120, 31, 60)[0] as i32;
        assert!((a - b).abs() > 2500, "texture lost: {a} vs {b}");
        assert!(((a + b) / 2 - 15000).abs() < 1500, "brightness shifted: {}", (a + b) / 2);
    }

    #[test]
    fn overlapping_source_uses_pixels_from_before_the_spot() {
        let input = flat(80, 80, |x, _| if x >= 40 { [40000; 3] } else { [10000; 3] });
        let spot = RetouchSpot {
            mode: RetouchMode::Clone,
            x: 0.5,
            y: 0.5,
            source_x: 0.56,
            source_y: 0.5,
            radius: 0.12,
            feather: 0.0,
            opacity: 1.0,
        };
        let out = apply(&input, 80, 80, 3, &[spot]);
        // Pixel 38 pulls from pixel 43, which was 40000 before the spot started
        assert_eq!(px(&out, 80, 38, 40)[0], 40000);
    }

    #[test]
    fn apply_handles_large_grid_poisson_and_f32_hdr() {
        let (w, h) = (600usize, 400usize);
        let mut input = vec![0.2f32; w * h * 3];
        // HDR bright spot well above 1.0 at source, dark dust spot at target
        let dst_k = (200 * w + 200) * 3;
        input[dst_k..dst_k + 3].copy_from_slice(&[0.01, 0.01, 0.01]);
        let src_k = (200 * w + 420) * 3;
        input[src_k..src_k + 3].copy_from_slice(&[2.5, 2.5, 2.5]);
        let spot = RetouchSpot {
            mode: RetouchMode::Heal,
            x: 200.0 / w as f32,
            y: 200.0 / h as f32,
            source_x: 420.0 / w as f32,
            source_y: 200.0 / h as f32,
            radius: 0.25, // r = 150 > POISSON_GRID_THRESHOLD (128)
            feather: 0.2,
            opacity: 1.0,
        };
        let out = apply_f32(&input, w, h, 3, &[spot]);
        let healed = out[dst_k];
        assert!(healed > 1.0, "f32 retouch must preserve HDR headroom > 1.0, got {healed}");
    }

    #[test]
    fn malformed_spots_and_short_buffers_are_ignored() {
        let input = flat(16, 16, |_, _| [1000; 3]);
        let bad = [
            RetouchSpot { x: f32::NAN, ..Default::default() },
            RetouchSpot { radius: 0.0, ..Default::default() },
            RetouchSpot { opacity: -1.0, ..Default::default() },
            RetouchSpot { x: -5.0, source_x: 5.0, ..Default::default() },
        ];
        assert_eq!(&*apply(&input, 16, 16, 3, &bad), &input[..]);
        assert_eq!(&*apply(&input[..10], 16, 16, 3, &[RetouchSpot::default()]), &input[..10]);
        assert_eq!(&*apply(&input, 0, 16, 3, &[RetouchSpot::default()]), &input[..]);
    }

    #[test]
    fn apply_enforces_cumulative_work_budget_on_hostile_heal_spots() {
        let mut hostile = vec![
            RetouchSpot {
                mode: RetouchMode::Heal,
                x: 0.5,
                y: 0.5,
                source_x: 0.75,
                source_y: 0.5,
                radius: 5.0, // Hostile oversized radius; clamped to MAX_RETOUCH_RADIUS (0.25)
                feather: 0.2,
                opacity: 1.0,
            };
            MAX_RETOUCH_SPOTS - 1
        ];
        // Distinct tail canary spot at index MAX_RETOUCH_SPOTS - 1 targeting (0.9, 0.9),
        // well outside the clamped 0.25-radius center disc.
        hostile.push(RetouchSpot {
            mode: RetouchMode::Heal,
            x: 0.9,
            y: 0.9,
            source_x: 0.7,
            source_y: 0.9,
            radius: 0.04,
            feather: 0.2,
            opacity: 1.0,
        });
        assert_eq!(hostile.len(), MAX_RETOUCH_SPOTS);

        let make_hostile_buf = |w: usize, h: usize| -> (Vec<u16>, usize, usize) {
            let mut buf = vec![20000u16; w * h * 3];
            let center_k = ((h / 2) * w + (w / 2)) * 3;
            buf[center_k..center_k + 3].copy_from_slice(&[500, 500, 500]);
            let canary_x = (0.9 * w as f32) as usize;
            let canary_y = (0.9 * h as f32) as usize;
            let canary_k = (canary_y * w + canary_x) * 3;
            buf[canary_k..canary_k + 3].copy_from_slice(&[500, 500, 500]);
            (buf, canary_x, canary_y)
        };

        // 1. One full MAX_RETOUCH_WORK_OPS run on 512x512: deterministic budget cutoff,
        //    radius clamp, first-spot effect, and untouched tail canary (no brittle wall-clock assert).
        {
            let (w, h) = (512usize, 512usize);
            let (buf, canary_x, canary_y) = make_hostile_buf(w, h);
            let (out, work_ops, spots_started) =
                apply_with_budget(&buf, w, h, 3, &hostile, MAX_RETOUCH_WORK_OPS);
            assert_eq!(out.len(), buf.len());
            assert!(
                work_ops >= MAX_RETOUCH_WORK_OPS,
                "hostile 512x512 workload should saturate MAX_RETOUCH_WORK_OPS ({work_ops})"
            );
            assert!(
                spots_started < 32,
                "early cutoff must stop far below 512 spots, started {spots_started}"
            );
            assert!(px(&out, w, w / 2, h / 2)[0] > 10000, "first heal spot must still take effect");
            assert_eq!(
                px(&out, w, 0, 0),
                [20000, 20000, 20000],
                "MAX_RETOUCH_RADIUS clamp keeps corners untouched"
            );
            assert_eq!(
                px(&out, w, canary_x, canary_y),
                [500, 500, 500],
                "early budget cutoff must skip tail canary spot"
            );
        }

        // 2. Fast 256x256 run with a 2_000_000-op budget verifying the same invariants.
        {
            let (w, h) = (256usize, 256usize);
            let (buf, canary_x, canary_y) = make_hostile_buf(w, h);
            let budget = 2_000_000usize;
            let (out, work_ops, spots_started) = apply_with_budget(&buf, w, h, 3, &hostile, budget);
            assert_eq!(out.len(), buf.len());
            assert!(work_ops >= budget, "256x256 workload should hit {budget} budget ({work_ops})");
            assert!(
                spots_started < MAX_RETOUCH_SPOTS,
                "early cutoff must stop before all {MAX_RETOUCH_SPOTS} spots, started {spots_started}"
            );
            assert!(px(&out, w, w / 2, h / 2)[0] > 10000, "first heal spot must still take effect");
            assert_eq!(
                px(&out, w, 0, 0),
                [20000, 20000, 20000],
                "MAX_RETOUCH_RADIUS clamp keeps corners untouched"
            );
            assert_eq!(
                px(&out, w, canary_x, canary_y),
                [500, 500, 500],
                "early budget cutoff must skip tail canary spot"
            );
        }

        // 3. Realistic multi-spot workload: 20 dust/blemish Heal spots (radius=0.02) on 256x256
        //    must ALL heal completely well below MAX_RETOUCH_WORK_OPS.
        let (w, h) = (256usize, 256usize);
        let mut buf = vec![30000u16; w * h * 3];
        let mut spots = Vec::new();
        for idx in 0..20usize {
            let cx = 24 + (idx % 5) * 48;
            let cy = 24 + (idx / 5) * 56;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let k = (((cy as isize + dy) as usize) * w + (cx as isize + dx) as usize) * 3;
                    buf[k..k + 3].copy_from_slice(&[500, 500, 500]);
                }
            }
            spots.push(RetouchSpot {
                mode: RetouchMode::Heal,
                x: (cx as f32 + 0.5) / w as f32,
                y: (cy as f32 + 0.5) / h as f32,
                source_x: ((cx + 16) as f32 + 0.5) / w as f32,
                source_y: (cy as f32 + 0.5) / h as f32,
                radius: 0.02,
                feather: 0.25,
                opacity: 1.0,
            });
        }
        let (out, work_ops, spots_started) =
            apply_with_budget(&buf, w, h, 3, &spots, MAX_RETOUCH_WORK_OPS);
        assert!(
            work_ops < MAX_RETOUCH_WORK_OPS,
            "20 realistic heal spots should stay below budget ({work_ops})"
        );
        assert_eq!(spots_started, 20);
        for idx in 0..20usize {
            let cx = 24 + (idx % 5) * 48;
            let cy = 24 + (idx / 5) * 56;
            let got = px(&out, w, cx, cy)[0];
            assert!(got > 25000, "realistic heal spot #{idx} at ({cx},{cy}) was not healed: {got}");
        }
    }
}
