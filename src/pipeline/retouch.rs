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
/// Maximum retouch spots applied per pass (also enforced in XMP sanitization).
pub const MAX_RETOUCH_SPOTS: usize = 512;
/// Maximum spot radius in frame widths (UI slider max in RetouchPanel.qml is 0.10).
pub const MAX_RETOUCH_RADIUS: f32 = 0.25;
/// Maximum cumulative retouch work ops across all spots in one pass.
/// Heal disc pixels cost `EDGE_SAMPLES` (64) ops; Clone / outside-disc / source-copy pixels cost 1.
pub const MAX_RETOUCH_WORK_OPS: usize = 64_000_000;

/// The input with the spots applied, or the input itself when there are none.
pub fn apply<'a>(input: &'a [u16], w: usize, h: usize, ch: usize, spots: &[RetouchSpot]) -> Cow<'a, [u16]> {
    apply_with_budget(input, w, h, ch, spots, MAX_RETOUCH_WORK_OPS).0
}

fn apply_with_budget<'a>(
    input: &'a [u16],
    w: usize,
    h: usize,
    ch: usize,
    spots: &[RetouchSpot],
    max_work_ops: usize,
) -> (Cow<'a, [u16]>, usize, usize) {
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
        spots_started += 1;
        apply_spot(&mut out, w, h, ch, spot, &mut work_ops, max_work_ops);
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
fn at(buf: &[u16], w: usize, h: usize, ch: usize, x: f32, y: f32, c: usize) -> f32 {
    let xi = (x.round().max(0.0) as usize).min(w - 1);
    let yi = (y.round().max(0.0) as usize).min(h - 1);
    buf[(yi * w + xi) * ch + c] as f32
}

/// Mean of a 3x3 neighbourhood, so one noisy pixel does not set an edge value.
fn edge_mean(buf: &[u16], w: usize, h: usize, ch: usize, x: f32, y: f32, c: usize) -> f32 {
    let mut sum = 0.0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            sum += at(buf, w, h, ch, x + dx as f32, y + dy as f32, c);
        }
    }
    sum / 9.0
}

fn apply_spot(
    buf: &mut [u16],
    w: usize,
    h: usize,
    ch: usize,
    spot: &RetouchSpot,
    work_ops: &mut usize,
    max_work_ops: usize,
) {
    let r = (spot.radius.clamp(0.0, MAX_RETOUCH_RADIUS) * w as f32).clamp(1.0, w.max(h) as f32);
    let (tx, ty) = (spot.x * w as f32, spot.y * h as f32);
    let (sx, sy) = (spot.source_x * w as f32, spot.source_y * h as f32);
    let (dx, dy) = (sx - tx, sy - ty);
    if ![r, tx, ty, sx, sy, dx, dy].iter().all(|v| v.is_finite()) {
        return;
    }
    let x0 = (tx - r).floor().max(0.0) as usize;
    let x1 = ((tx + r).ceil().max(0.0) as usize).min(w - 1);
    let y0 = (ty - r).floor().max(0.0) as usize;
    let y1 = ((ty + r).ceil().max(0.0) as usize).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let feather = spot.feather.clamp(0.0, 1.0);
    let opacity = spot.opacity.clamp(0.0, 1.0);
    let heal = spot.mode == RetouchMode::Heal;

    if heal {
        *work_ops = work_ops.saturating_add(EDGE_SAMPLES * 54);
        if *work_ops >= max_work_ops {
            return;
        }
    }

    // Healing: log ratio of target to source on the edge, per channel. The edge sits
    // just outside the disc, on pixels the spot does not replace.
    let edge_r = r + 1.5;
    let mut edge = vec![[0.0f32; 3]; if heal { EDGE_SAMPLES } else { 0 }];
    let mut edge_dir = vec![(0.0f32, 0.0f32); edge.len()];
    for (k, (e, d)) in edge.iter_mut().zip(edge_dir.iter_mut()).enumerate() {
        let a = k as f32 / EDGE_SAMPLES as f32 * std::f32::consts::TAU;
        let (ca, sa) = (a.cos(), a.sin());
        *d = (ca * r, sa * r);
        for (c, v) in e.iter_mut().enumerate() {
            let t = edge_mean(buf, w, h, ch, tx + ca * edge_r, ty + sa * edge_r, c);
            let s = edge_mean(buf, w, h, ch, sx + ca * edge_r, sy + sa * edge_r, c);
            *v = ((t + 16.0) / (s + 16.0)).ln();
        }
    }

    // The source is read from a copy, so a source overlapping the target reads the
    // pixels as they were before this spot
    let (sx0, sx1) = (((x0 as f32 + dx).floor().max(0.0) as usize).min(w - 1), ((x1 as f32 + dx).ceil().max(0.0) as usize).min(w - 1));
    let (sy0, sy1) = (((y0 as f32 + dy).floor().max(0.0) as usize).min(h - 1), ((y1 as f32 + dy).ceil().max(0.0) as usize).min(h - 1));
    if sx0 > sx1 || sy0 > sy1 {
        return;
    }
    let sw = sx1 - sx0 + 1;
    let sh = sy1 - sy0 + 1;
    *work_ops = work_ops.saturating_add(sw.saturating_mul(sh));
    if *work_ops >= max_work_ops {
        return;
    }
    let Some(src_cap) = sw.checked_mul(sh).and_then(|n| n.checked_mul(3)) else {
        return;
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
        src[(yi * sw + xi) * 3 + c] as f32
    };

    let inner = 1.0 - feather;
    let mut ops = *work_ops;
    'rows: for y in y0..=y1 {
        for x in x0..=x1 {
            if ops >= max_work_ops {
                break 'rows;
            }
            let (px, py) = (x as f32 - tx, y as f32 - ty);
            let d = (px * px + py * py).sqrt() / r;
            if d >= 1.0 {
                ops = ops.saturating_add(1);
                continue;
            }
            ops = ops.saturating_add(if heal { EDGE_SAMPLES } else { 1 });
            let alpha = if d <= inner {
                1.0
            } else {
                let t = ((1.0 - d) / feather.max(1e-4)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } * opacity;

            // Poisson kernel weights for this point, shared by the three channels
            let mut corr = [0.0f32; 3];
            if heal {
                let rr = r * r;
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
                let s = if heal { (s + 16.0) * corr[c] - 16.0 } else { s };
                let v = buf[k + c] as f32 * (1.0 - alpha) + s * alpha;
                buf[k + c] = v.round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    *work_ops = ops;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smooth horizontal gradient with a dark blemish at (20, 20)
    fn frame(w: usize, h: usize) -> Vec<u16> {
        let mut v = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let base = 8000.0 + x as f32 * 300.0;
                let blemish = ((x as f32 - 20.0).powi(2) + (y as f32 - 20.0).powi(2)).sqrt() < 3.0;
                let p = if blemish { 500.0 } else { base };
                v.extend_from_slice(&[p as u16, (p * 0.8) as u16, (p * 0.6) as u16]);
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
        let f = frame(40, 40);
        assert!(matches!(apply(&f, 40, 40, 3, &[]), Cow::Borrowed(_)));
    }

    #[test]
    fn heal_removes_a_blemish_and_keeps_the_gradient() {
        let (w, h) = (64, 40);
        let f = frame(w, h);
        // The source is 15 px to the right, where the gradient is brighter
        let spot = RetouchSpot {
            x: 20.5 / w as f32,
            y: 20.5 / h as f32,
            source_x: 35.5 / w as f32,
            source_y: 20.5 / h as f32,
            radius: 6.0 / w as f32,
            feather: 0.2,
            ..Default::default()
        };
        let out = apply(&f, w, h, 3, std::slice::from_ref(&spot));
        let expect = 8000.0 + 20.0 * 300.0;
        let got = px(&out, w, 20, 20)[0] as f32;
        assert!((got - expect).abs() < expect * 0.03, "healed {got}, expected about {expect}");

        // Cloning carries the source's brighter values over unchanged
        let clone = RetouchSpot { mode: RetouchMode::Clone, ..spot };
        let out = apply(&f, w, h, 3, &[clone]);
        let got = px(&out, w, 20, 20)[0] as f32;
        let src = 8000.0 + 35.0 * 300.0;
        assert!((got - src).abs() < 30.0, "cloned {got}, expected {src}");
    }

    #[test]
    fn pixels_outside_the_disc_are_untouched() {
        let (w, h) = (64, 40);
        let f = frame(w, h);
        let spot = RetouchSpot { x: 0.3, y: 0.5, source_x: 0.6, source_y: 0.5, radius: 0.05, ..Default::default() };
        let out = apply(&f, w, h, 3, &[spot]);
        let r = 0.05 * w as f32;
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 0.3 * w as f32).powi(2) + (y as f32 - 0.5 * h as f32).powi(2)).sqrt();
                if d >= r + 0.5 {
                    assert_eq!(px(&out, w, x, y), px(&f, w, x, y), "({x}, {y}) changed");
                }
            }
        }
    }

    #[test]
    fn spots_at_the_frame_edge_and_bad_values_are_safe() {
        let (w, h) = (32, 24);
        let f = frame(w, h);
        let spots = [
            RetouchSpot { x: 0.0, y: 1.0, source_x: 1.0, source_y: 0.0, radius: 0.3, ..Default::default() },
            RetouchSpot { x: f32::NAN, ..Default::default() },
            RetouchSpot { radius: 0.0, ..Default::default() },
        ];
        let out = apply(&f, w, h, 3, &spots);
        assert_eq!(out.len(), f.len());
    }

    #[test]
    fn spots_round_trip_through_json() {
        let s = RetouchSpot { mode: RetouchMode::Clone, x: 0.1, ..Default::default() };
        let back: RetouchSpot = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let partial: RetouchSpot = serde_json::from_str(r#"{"x":0.2,"y":0.3}"#).unwrap();
        assert_eq!(partial.mode, RetouchMode::Heal);
        assert_eq!(partial.radius, 0.02);
    }

    #[test]
    fn apply_caps_spots_and_guards_invalid_dims() {
        let (w, h) = (32, 24);
        let mut f = vec![1000u16; w * h * 3];
        // Bright corner at (30, 22) to clone from
        for c in 0..3 {
            f[(22 * w + 30) * 3 + c] = 50000;
        }
        // First MAX_RETOUCH_SPOTS spots touch (2, 2); spots past the cap target (16, 12).
        let mut spots: Vec<RetouchSpot> = (0..MAX_RETOUCH_SPOTS)
            .map(|_| RetouchSpot {
                mode: RetouchMode::Clone,
                x: 2.0 / w as f32,
                y: 2.0 / h as f32,
                source_x: 30.0 / w as f32,
                source_y: 22.0 / h as f32,
                radius: 1.5 / w as f32,
                feather: 0.0,
                opacity: 1.0,
            })
            .collect();
        for _ in 0..50 {
            spots.push(RetouchSpot {
                mode: RetouchMode::Clone,
                x: 16.0 / w as f32,
                y: 12.0 / h as f32,
                source_x: 30.0 / w as f32,
                source_y: 22.0 / h as f32,
                radius: 2.0 / w as f32,
                feather: 0.0,
                opacity: 1.0,
            });
        }
        let out = apply(&f, w, h, 3, &spots);
        assert_eq!(px(&out, w, 16, 12), [1000, 1000, 1000], "spot beyond MAX_RETOUCH_SPOTS must be ignored");

        // Invalid channels, overflow dimensions, short buffers, and extreme finite coords must not panic.
        let one = [RetouchSpot::default()];
        assert!(matches!(apply(&f, w, h, 0, &one), Cow::Borrowed(_)));
        assert!(matches!(apply(&f, w, h, 1, &one), Cow::Borrowed(_)));
        assert!(matches!(apply(&f, w, h, 2, &one), Cow::Borrowed(_)));
        assert!(matches!(apply(&f, usize::MAX, 2, 3, &one), Cow::Borrowed(_)));
        assert!(matches!(apply(&[0u16; 4], w, h, 3, &one), Cow::Borrowed(_)));

        let extreme = [RetouchSpot {
            x: 1e38,
            y: 0.5,
            source_x: -1e38,
            source_y: 0.5,
            radius: 1e38,
            feather: 0.3,
            opacity: 1.0,
            mode: RetouchMode::Heal,
        }];
        let out_ext = apply(&f, w, h, 3, &extreme);
        assert_eq!(out_ext.len(), f.len());
    }

    #[test]
    fn apply_enforces_cumulative_work_budget_on_hostile_heal_spots() {
        let mut hostile = vec![
            RetouchSpot {
                mode: RetouchMode::Heal,
                x: 0.5,
                y: 0.5,
                source_x: 0.25,
                source_y: 0.25,
                radius: 1.0,
                feather: 0.3,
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
