use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaskShape {
    LinearGradient {
        start_x: f32, // 0.0 to 1.0 (normalized image coords)
        start_y: f32,
        end_x: f32,
        end_y: f32,
    },
    RadialGradient {
        center_x: f32, // 0.0 to 1.0
        center_y: f32,
        radius_x: f32, // 0.0 to 1.0
        radius_y: f32,
        feather: f32,  // 0.0 to 1.0 (Default: 0.5)
    },
    LumaRange {
        min_luma: f32, // 0.0 to 1.0
        max_luma: f32, // 0.0 to 1.0
        falloff: f32,  // 0.0 to 0.5
    },
    /// A painted or AI-generated mask: a grayscale image in [`masks_dir`], stretched
    /// over the whole frame
    Bitmap {
        path: String,
    },
    /// Brush strokes painted on the frame. Sizes are in frame widths; `aspect` is the
    /// frame's height / width, so strokes stay round.
    Brush {
        strokes: Vec<BrushStroke>,
        aspect: f32,
        #[serde(skip)]
        cache: BrushCache,
    },
    /// Colours near a target colour (display-encoded RGB), compared in OKLab.
    /// `range` and `feather` run 0..1 over a distance of 0..0.3 in OKLab.
    ColorRange {
        r: f32,
        g: f32,
        b: f32,
        range: f32,
        feather: f32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BrushStroke {
    /// Centre line in normalised frame coordinates
    pub points: Vec<[f32; 2]>,
    /// Radius in frame widths
    pub size: f32,
    /// Soft edge as a share of the radius (0 hard .. 1 fully soft)
    pub feather: f32,
    /// Strength of one stroke (0..1)
    pub flow: f32,
    /// Removes paint instead of adding it
    pub erase: bool,
}

impl Default for BrushStroke {
    fn default() -> Self {
        Self { points: Vec::new(), size: 0.05, feather: 0.5, flow: 1.0, erase: false }
    }
}

struct CachedBrush {
    bitmap: Arc<MaskBitmap>,
    cell_ops: usize,
}

/// The rasterised strokes of a brush mask, built on first use for each recipe.
#[derive(Default)]
pub struct BrushCache(OnceLock<CachedBrush>);

impl BrushCache {
    fn get_or_rasterize(
        &self,
        strokes: &[BrushStroke],
        aspect: f32,
        remaining_ops: usize,
    ) -> &CachedBrush {
        self.0.get_or_init(|| {
            let (bitmap, cell_ops) = rasterize_brush_with_budget(strokes, aspect, remaining_ops);
            CachedBrush { bitmap: Arc::new(bitmap), cell_ops }
        })
    }
}

impl Clone for BrushCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for BrushCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for BrushCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BrushCache")
    }
}

/// How a component combines with the mask built so far.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MaskMode {
    #[default]
    Add,
    Subtract,
    Intersect,
}

/// A further shape that adds to, subtracts from or intersects a layer's mask.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MaskComponent {
    pub mode: MaskMode,
    pub invert: bool,
    pub shape: MaskShape,
}

impl Default for MaskComponent {
    fn default() -> Self {
        Self { mode: MaskMode::Add, invert: false, shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.1 } }
    }
}

/// Longest edge of a rasterised brush mask grid; the shorter edge follows the frame's aspect.
const BRUSH_GRID: usize = 1024;
/// Maximum brush strokes rasterized per brush mask (also enforced in XMP sanitization).
pub const MAX_BRUSH_STROKES: usize = 256;
/// Maximum vertices rasterized per brush stroke (also enforced in XMP sanitization).
pub const MAX_POINTS_PER_STROKE: usize = 4096;
/// Maximum cumulative grid-cell evaluations per brush mask rasterization.
pub const MAX_BRUSH_CELL_OPS: usize = 4_000_000;
/// Maximum non-empty brush masks rasterized across an entire recipe (layers + components).
pub const MAX_BRUSH_MASKS_PER_RECIPE: usize = 16;
/// Maximum cumulative brush rasterization cell evaluations across an entire recipe.
pub const MAX_RECIPE_BRUSH_CELL_OPS: usize = 16_000_000;
/// Maximum adjustment layers applied per recipe.
pub const MAX_LAYERS: usize = 64;
/// Maximum mask components combined per adjustment layer.
pub const MAX_MASK_COMPONENTS: usize = 32;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
fn rasterize_brush(strokes: &[BrushStroke], aspect: f32) -> MaskBitmap {
    rasterize_brush_with_budget(strokes, aspect, MAX_BRUSH_CELL_OPS).0
}

/// Paints the strokes into a grid: painting adds coverage (a + (1 - a) * s), erasing
/// removes it (a * (1 - s)), stroke by stroke in order, bounded by `budget` cell ops.
fn rasterize_brush_with_budget(strokes: &[BrushStroke], aspect: f32, budget: usize) -> (MaskBitmap, usize) {
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect.clamp(0.05, 20.0) } else { 1.0 };
    let (w, h) = if aspect >= 1.0 {
        (
            ((BRUSH_GRID as f32 / aspect).round() as usize).clamp(8, BRUSH_GRID),
            BRUSH_GRID,
        )
    } else {
        (
            BRUSH_GRID,
            ((BRUSH_GRID as f32 * aspect).round() as usize).clamp(8, BRUSH_GRID),
        )
    };
    let limit = budget.min(MAX_BRUSH_CELL_OPS);
    let mut mask = vec![0.0f32; w * h];
    let mut cover = vec![0.0f32; w * h];
    // Charge baseline grid initialization/finalization cost so repeated small brushes count toward the budget.
    let mut cell_ops: usize = (w * h) / 8;
    let inv_w = 1.0 / w as f64;
    let inv_h_aspect = f64::from(aspect) / h as f64;
    for stroke in strokes.iter().take(MAX_BRUSH_STROKES) {
        if cell_ops >= limit {
            break;
        }
        if !stroke.size.is_finite()
            || stroke.size <= 0.0
            || !stroke.flow.is_finite()
            || stroke.flow <= 0.0
        {
            continue;
        }
        // Bound iteration BEFORE filtering so millions of NaN points cannot DoS.
        let mut pts: Vec<[f32; 2]> = stroke
            .points
            .iter()
            .take(MAX_POINTS_PER_STROKE)
            .copied()
            .filter(|p| p[0].is_finite() && p[1].is_finite() && (p[1] * aspect).is_finite())
            .collect();
        pts.dedup();
        if pts.is_empty() {
            continue;
        }
        let radius = stroke.size.clamp(0.001, 1.0);
        let feather = if stroke.feather.is_finite() { stroke.feather.clamp(0.0, 1.0) } else { 0.5 };
        let inner = radius * (1.0 - feather);
        let flow = stroke.flow.clamp(0.0, 1.0);
        // Bounding box in grid cells; x in frame widths, y in frame heights
        let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for p in &pts {
            x0 = x0.min(p[0]);
            x1 = x1.max(p[0]);
            y0 = y0.min(p[1]);
            y1 = y1.max(p[1]);
        }
        let gx0 = (((x0 - radius) * w as f32).floor().max(0.0) as usize).min(w);
        let gx1 = (((x1 + radius) * w as f32).ceil().max(0.0) as usize).min(w);
        let gy0 = (((y0 - radius / aspect) * h as f32).floor().max(0.0) as usize).min(h);
        let gy1 = (((y1 + radius / aspect) * h as f32).ceil().max(0.0) as usize).min(h);
        if gx0 >= gx1 || gy0 >= gy1 {
            continue;
        }
        // Charge bbox clear + blend overhead so large L-shaped strokes cannot bypass the budget.
        let bbox_cells = (gx1 - gx0).saturating_mul(gy1 - gy0);
        cell_ops = cell_ops.saturating_add(bbox_cells.div_ceil(2));
        if cell_ops >= limit {
            break;
        }
        for gy in gy0..gy1 {
            cover[gy * w + gx0..gy * w + gx1].fill(0.0);
        }
        let radius64 = f64::from(radius);
        let radius_sq = radius64 * radius64;
        let inner64 = f64::from(inner);
        let inner_sq = inner64 * inner64;
        let inv_feather = 1.0 / (radius - inner).max(1e-6);
        let seg_count = if pts.len() == 1 { 1 } else { pts.len() - 1 };
        let mut budget_exhausted = false;
        let mut did_paint = false;
        // Distance in frame widths from each cell to each segment
        'segments: for si in 0..seg_count {
            let (a, b) = if pts.len() == 1 { (pts[0], pts[0]) } else { (pts[si], pts[si + 1]) };
            let (ax, ay, bx, by) = (a[0], a[1] * aspect, b[0], b[1] * aspect);
            if ![ax, ay, bx, by].iter().all(|v| v.is_finite()) {
                continue;
            }
            let sx0 = (((ax.min(bx) - radius) * w as f32).floor().max(gx0 as f32) as usize).min(gx1);
            let sx1 = (((ax.max(bx) + radius) * w as f32).ceil().max(0.0) as usize).min(gx1);
            let sy0 = (((ay.min(by) - radius) / aspect * h as f32).floor().max(gy0 as f32) as usize).min(gy1);
            let sy1 = (((ay.max(by) + radius) / aspect * h as f32).ceil().max(0.0) as usize).min(gy1);
            if sx0 >= sx1 || sy0 >= sy1 {
                continue;
            }
            // Use f64 for segment projection so extreme finite f32 coords never overflow len_sq to Inf.
            let (ax64, ay64) = (f64::from(ax), f64::from(ay));
            let (dx64, dy64) = (f64::from(bx) - ax64, f64::from(by) - ay64);
            let len_sq = dx64 * dx64 + dy64 * dy64;
            let inv_len_sq = if len_sq > 0.0 && len_sq.is_finite() {
                let inv = 1.0 / len_sq;
                if inv.is_finite() { inv } else { 0.0 }
            } else {
                0.0
            };
            let row_w = sx1 - sx0;
            for gy in sy0..sy1 {
                if cell_ops >= limit {
                    budget_exhausted = true;
                    break 'segments;
                }
                cell_ops = cell_ops.saturating_add(row_w);
                did_paint = true;
                let py = (gy as f64 + 0.5) * inv_h_aspect;
                let py_ay = py - ay64;
                let py_dy = py_ay * dy64;
                let row_off = gy * w;
                for (dx_idx, c) in cover[row_off + sx0..row_off + sx1].iter_mut().enumerate() {
                    if *c >= 1.0 {
                        continue;
                    }
                    let px = ((sx0 + dx_idx) as f64 + 0.5) * inv_w;
                    let px_ax = px - ax64;
                    let t = if inv_len_sq > 0.0 {
                        let raw = (px_ax * dx64 + py_dy) * inv_len_sq;
                        if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 }
                    } else {
                        0.0
                    };
                    let (qx, qy) = (px_ax - t * dx64, py_ay - t * dy64);
                    let d_sq = qx * qx + qy * qy;
                    if !d_sq.is_finite() || d_sq >= radius_sq {
                        continue;
                    }
                    let a_val = if d_sq <= inner_sq {
                        1.0
                    } else {
                        let d = d_sq.sqrt() as f32;
                        smoothstep((radius - d) * inv_feather)
                    };
                    if a_val > *c {
                        *c = a_val;
                    }
                }
            }
        }
        if did_paint {
            for gy in gy0..gy1 {
                let row_off = gy * w;
                let m_row = &mut mask[row_off + gx0..row_off + gx1];
                let c_row = &cover[row_off + gx0..row_off + gx1];
                if stroke.erase {
                    for (m, &c) in m_row.iter_mut().zip(c_row) {
                        if c > 0.0 {
                            *m *= 1.0 - c * flow;
                        }
                    }
                } else {
                    for (m, &c) in m_row.iter_mut().zip(c_row) {
                        if c > 0.0 {
                            *m += (1.0 - *m) * (c * flow);
                        }
                    }
                }
            }
        }
        if budget_exhausted {
            break;
        }
    }
    (
        MaskBitmap {
            width: w,
            height: h,
            data: mask
                .iter()
                .map(|&v| {
                    if !v.is_finite() || v <= 0.0 {
                        0
                    } else if v >= 1.0 {
                        255
                    } else {
                        (v * 255.0).round() as u8
                    }
                })
                .collect(),
        },
        cell_ops,
    )
}

/// Display-encoded RGB to OKLab using the active transfer curve.
fn oklab_with_transfer(r: f32, g: f32, b: f32, transfer: &crate::pipeline::transfer::Transfer) -> [f32; 3] {
    let (r, g, b) = (transfer.decode(r.max(0.0)), transfer.decode(g.max(0.0)), transfer.decode(b.max(0.0)));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Display-encoded sRGB to OKLab (decoded with a 2.2 power).
fn oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lin = |v: f32| v.max(0.0).powf(2.2);
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Where mask images live; a Bitmap path outside it is ignored.
pub fn masks_dir() -> PathBuf {
    crate::paths::app_data_dir().join("masks")
}

pub struct MaskBitmap {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) data: Vec<u8>,
}

impl MaskBitmap {
    /// Bilinear weight at normalised frame coordinates
    fn sample(&self, u: f32, v: f32) -> f32 {
        if self.width == 0
            || self.height == 0
            || self.width.checked_mul(self.height).is_none_or(|n| self.data.len() < n)
        {
            return 0.0;
        }
        let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let x = (u * (self.width - 1) as f32).max(0.0);
        let y = (v * (self.height - 1) as f32).max(0.0);
        let (x0, y0) = ((x as usize).min(self.width - 1), (y as usize).min(self.height - 1));
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = ((x - x0 as f32).clamp(0.0, 1.0), (y - y0 as f32).clamp(0.0, 1.0));
        let at = |x: usize, y: usize| self.data[y * self.width + x] as f32;
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
        (top + (bottom - top) * fy) / 255.0
    }
}

fn is_valid_mask_bitmap_path_in(path: &str, root: &Path) -> bool {
    if path.is_empty() || path.contains('\0') {
        return false;
    }
    let file = Path::new(path);
    if !file.is_absolute()
        || file.components().any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(file) else {
        return false;
    };
    if !meta.is_file() {
        // `symlink_metadata().is_file()` is false for symlinks, dirs, FIFOs, devices.
        return false;
    }
    let Ok(dir) = std::fs::canonicalize(root) else {
        return false;
    };
    std::fs::canonicalize(file)
        .ok()
        .is_some_and(|canon| canon.starts_with(&dir))
}

/// Returns true iff `path` is an existing regular (non-symlink) file whose
/// canonical location lies strictly inside canonical [`masks_dir`], with no NUL
/// or `..` traversal components.
pub(crate) fn is_valid_mask_bitmap_path(path: &str) -> bool {
    is_valid_mask_bitmap_path_in(path, &masks_dir())
}

fn load_bitmap(path: &str) -> Option<Arc<MaskBitmap>> {
    if !is_valid_mask_bitmap_path(path) {
        return None;
    }
    let file = Path::new(path);
    let bytes = crate::security::read_secure_file(file, 256 << 20).ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    let img = reader.decode().ok()?.to_luma8();
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    Some(Arc::new(MaskBitmap { width: img.width() as usize, height: img.height() as usize, data: img.into_raw() }))
}

const MASK_CACHE_MAX_BYTES: usize = 128 << 20;
const MASK_CACHE_MAX_ENTRIES: usize = 256;

struct MaskCacheEntry {
    bitmap: Option<Arc<MaskBitmap>>,
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct MaskCache {
    entries: HashMap<String, MaskCacheEntry>,
    total_bytes: usize,
    clock: u64,
}

impl MaskCache {
    fn get(&mut self, path: &str) -> Option<Option<Arc<MaskBitmap>>> {
        let entry = self.entries.get_mut(path)?;
        self.clock = self.clock.wrapping_add(1);
        entry.last_used = self.clock;
        Some(entry.bitmap.clone())
    }

    fn insert(&mut self, path: String, bitmap: Option<Arc<MaskBitmap>>) {
        let bytes = bitmap.as_ref().map(|b| b.data.len()).unwrap_or(0);
        if bytes > MASK_CACHE_MAX_BYTES {
            // Too large for cache budget: still returned to caller, not pinned globally.
            return;
        }
        if let Some(old) = self.entries.remove(&path) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        self.clock = self.clock.wrapping_add(1);
        let ts = self.clock;
        self.entries.insert(path.clone(), MaskCacheEntry { bitmap, bytes, last_used: ts });
        self.total_bytes = self.total_bytes.saturating_add(bytes);

        while self.total_bytes > MASK_CACHE_MAX_BYTES || self.entries.len() > MASK_CACHE_MAX_ENTRIES {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| k.as_str() != path.as_str())
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }
    }
}

enum ThreadCachedMask {
    Present(std::sync::Weak<MaskBitmap>),
    Missing,
}

/// Mask images cached in a 128 MiB byte-budgeted LRU (mask files are never rewritten:
/// a new mask gets a new name); a per-thread Weak slot avoids the lock per pixel
/// without retaining evicted bitmaps across worker threads.
fn bitmap(path: &str) -> Option<Arc<MaskBitmap>> {
    thread_local! {
        static LAST: RefCell<Option<(String, ThreadCachedMask)>> = const { RefCell::new(None) };
    }
    LAST.with(|last| {
        if let Some((p, entry)) = last.borrow().as_ref()
            && p == path
        {
            match entry {
                ThreadCachedMask::Present(w) => {
                    if let Some(arc) = w.upgrade() {
                        return Some(arc);
                    }
                }
                ThreadCachedMask::Missing => return None,
            }
        }
        static CACHE: OnceLock<Mutex<MaskCache>> = OnceLock::new();
        let cache = CACHE.get_or_init(Default::default);
        let cached = cache.lock().unwrap_or_else(|e| e.into_inner()).get(path);
        let loaded = match cached {
            Some(hit) => hit,
            None => {
                // Perform disk read + PNG decode outside the global lock.
                let fresh = load_bitmap(path);
                let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                guard.insert(path.to_string(), fresh.clone());
                fresh
            }
        };
        let tls_entry = match &loaded {
            Some(arc) => ThreadCachedMask::Present(Arc::downgrade(arc)),
            None => ThreadCachedMask::Missing,
        };
        *last.borrow_mut() = Some((path.to_string(), tls_entry));
        loaded
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AdjustmentLayer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub invert: bool,
    pub opacity: f32, // 0.0 to 1.0
    pub shape: MaskShape,
    /// Further shapes added to, subtracted from or intersected with `shape`
    pub components: Vec<MaskComponent>,

    // Targeted Adjustments applied through this mask
    pub exposure: f32,   // -5.0 to +5.0 EV
    pub contrast: f32,   // -100.0 to +100.0
    pub highlights: f32, // -100.0 to +100.0
    pub shadows: f32,    // -100.0 to +100.0
    pub whites: f32,     // -100.0 to +100.0
    pub blacks: f32,     // -100.0 to +100.0
    pub saturation: f32, // -100.0 to +100.0
    pub tint_r: f32,     // -1.0 to 1.0
    pub tint_g: f32,     // -1.0 to 1.0
    pub tint_b: f32,     // -1.0 to 1.0
}

impl Default for AdjustmentLayer {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "New Layer".to_string(),
            enabled: true,
            invert: false,
            opacity: 1.0,
            shape: MaskShape::LinearGradient {
                start_x: 0.5,
                start_y: 0.0,
                end_x: 0.5,
                end_y: 0.5,
            },
            components: Vec::new(),
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            saturation: 0.0,
            tint_r: 0.0,
            tint_g: 0.0,
            tint_b: 0.0,
        }
    }
}

/// The image behind a bitmap or brush shape, as `shape_weight` samples it; None for
/// the other shapes, a bitmap that can't be loaded, an empty brush, or once the
/// recipe-wide brush rasterization budget is exhausted.
pub(crate) fn shape_bitmap_with_budget(
    shape: &MaskShape,
    brush_masks_used: &mut usize,
    brush_ops_used: &mut usize,
) -> Option<Arc<MaskBitmap>> {
    match shape {
        MaskShape::Bitmap { path } => bitmap(path),
        MaskShape::Brush { strokes, aspect, cache } if !strokes.is_empty() => {
            if *brush_masks_used >= MAX_BRUSH_MASKS_PER_RECIPE
                || *brush_ops_used >= MAX_RECIPE_BRUSH_CELL_OPS
            {
                return None;
            }
            *brush_masks_used += 1;
            let remaining = MAX_RECIPE_BRUSH_CELL_OPS.saturating_sub(*brush_ops_used);
            let entry = cache.get_or_rasterize(strokes, *aspect, remaining);
            *brush_ops_used = brush_ops_used.saturating_add(entry.cell_ops);
            Some(Arc::clone(&entry.bitmap))
        }
        _ => None,
    }
}

/// [`oklab`] for the GPU layers stage, which takes a colour range's target colour
/// ready converted.
pub(crate) fn oklab_of(r: f32, g: f32, b: f32) -> [f32; 3] {
    oklab(r, g, b)
}

/// Evaluates mask weight (0.0 to 1.0) for a given pixel at normalized coordinates (u, v) and RGB luminance
#[inline]
pub fn sample_mask_weight(
    shape: &MaskShape,
    invert: bool,
    opacity: f32,
    u: f32,
    v: f32,
    luma: f32,
) -> f32 {
    let raw_weight = shape_weight(shape, u, v, (luma, luma, luma));
    let w = if invert { 1.0 - raw_weight } else { raw_weight };
    if opacity.is_finite() && w.is_finite() { (w * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0) } else { 0.0 }
}

/// A layer's mask at one pixel: the main shape combined with each component in
/// order, then the layer's invert and opacity.
#[inline]
pub fn layer_mask_weight(layer: &AdjustmentLayer, u: f32, v: f32, rgb: (f32, f32, f32)) -> f32 {
    let mut brush_masks_used = 0usize;
    let mut brush_ops_used = 0usize;
    layer_mask_weight_with_budget(layer, u, v, rgb, &DISPLAY, &mut brush_masks_used, &mut brush_ops_used)
}

#[inline]
fn layer_mask_weight_with_budget(
    layer: &AdjustmentLayer,
    u: f32,
    v: f32,
    rgb: (f32, f32, f32),
    transfer: &crate::pipeline::transfer::Transfer,
    brush_masks_used: &mut usize,
    brush_ops_used: &mut usize,
) -> f32 {
    let mut w = shape_weight_with_budget(&layer.shape, u, v, rgb, transfer, brush_masks_used, brush_ops_used);
    for c in layer.components.iter().take(MAX_MASK_COMPONENTS) {
        let cw = shape_weight_with_budget(&c.shape, u, v, rgb, transfer, brush_masks_used, brush_ops_used);
        let cw = if c.invert { 1.0 - cw } else { cw };
        w = match c.mode {
            MaskMode::Add => w.max(cw),
            MaskMode::Subtract => w * (1.0 - cw),
            MaskMode::Intersect => w * cw,
        };
    }
    let w = if layer.invert { 1.0 - w } else { w };
    if layer.opacity.is_finite() && w.is_finite() { (w * layer.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0) } else { 0.0 }
}

/// The weight of one shape (0..1) at normalised frame coordinates for a pixel colour.
#[inline]
pub fn shape_weight(shape: &MaskShape, u: f32, v: f32, rgb: (f32, f32, f32)) -> f32 {
    let mut brush_masks_used = 0usize;
    let mut brush_ops_used = 0usize;
    shape_weight_with_budget(shape, u, v, rgb, &DISPLAY, &mut brush_masks_used, &mut brush_ops_used)
}

#[inline]
fn shape_weight_with_budget(
    shape: &MaskShape,
    u: f32,
    v: f32,
    rgb: (f32, f32, f32),
    transfer: &crate::pipeline::transfer::Transfer,
    brush_masks_used: &mut usize,
    brush_ops_used: &mut usize,
) -> f32 {
    let luma = 0.2126 * rgb.0 + 0.7152 * rgb.1 + 0.0722 * rgb.2;
    match shape {
        MaskShape::LinearGradient { start_x, start_y, end_x, end_y } => {
            if ![*start_x, *start_y, *end_x, *end_y, u, v].iter().all(|x| x.is_finite()) {
                return 0.0;
            }
            let dx = end_x - start_x;
            let dy = end_y - start_y;
            let len_sq = dx * dx + dy * dy;
            if !len_sq.is_finite() {
                0.0
            } else if len_sq <= 1e-6 {
                1.0
            } else {
                let px = u - start_x;
                let py = v - start_y;
                let proj = (px * dx + py * dy) / len_sq;
                if !proj.is_finite() {
                    return 0.0;
                }
                // Raised-cosine / smoothstep transition along the vector
                let clamped = proj.clamp(0.0, 1.0);
                clamped * clamped * (3.0 - 2.0 * clamped)
            }
        }
        MaskShape::RadialGradient { center_x, center_y, radius_x, radius_y, feather } => {
            if ![*center_x, *center_y, *radius_x, *radius_y, *feather, u, v].iter().all(|x| x.is_finite()) {
                return 0.0;
            }
            let rx = radius_x.max(1e-4);
            let ry = radius_y.max(1e-4);
            let f = feather.clamp(0.01, 1.0);

            let nx = (u - center_x) / rx;
            let ny = (v - center_y) / ry;
            let dist = (nx * nx + ny * ny).sqrt();

            if !dist.is_finite() || dist >= 1.0 {
                0.0
            } else if dist <= (1.0 - f) {
                1.0
            } else {
                // Smooth falloff in the feathered margin
                let t = (1.0 - dist) / f;
                t * t * (3.0 - 2.0 * t)
            }
        }
        MaskShape::LumaRange { min_luma, max_luma, falloff } => {
            if ![*min_luma, *max_luma, *falloff, luma].iter().all(|x| x.is_finite()) {
                return 0.0;
            }
            let f = falloff.clamp(0.001, 0.5);
            let min_in = (min_luma - f).max(0.0);
            let max_in = (max_luma + f).min(1.0);

            if luma < min_in || luma > max_in {
                0.0
            } else if luma >= *min_luma && luma <= *max_luma {
                1.0
            } else if luma < *min_luma {
                let t = (luma - min_in) / f;
                t * t * (3.0 - 2.0 * t)
            } else {
                let t = (max_in - luma) / f;
                t * t * (3.0 - 2.0 * t)
            }
        }
        MaskShape::Bitmap { path } => bitmap(path).map(|m| m.sample(u, v)).unwrap_or(0.0),
        MaskShape::Brush { strokes, aspect, cache } => {
            if strokes.is_empty()
                || *brush_masks_used >= MAX_BRUSH_MASKS_PER_RECIPE
                || *brush_ops_used >= MAX_RECIPE_BRUSH_CELL_OPS
            {
                0.0
            } else {
                *brush_masks_used += 1;
                let remaining = MAX_RECIPE_BRUSH_CELL_OPS.saturating_sub(*brush_ops_used);
                let entry = cache.get_or_rasterize(strokes, *aspect, remaining);
                *brush_ops_used = brush_ops_used.saturating_add(entry.cell_ops);
                entry.bitmap.sample(u, v)
            }
        }
        MaskShape::ColorRange { r, g, b, range, feather } => {
            if ![*r, *g, *b, *range, *feather, rgb.0, rgb.1, rgb.2].iter().all(|x| x.is_finite()) {
                return 0.0;
            }
            let t = oklab(*r, *g, *b);
            let p = oklab_with_transfer(rgb.0, rgb.1, rgb.2, transfer);
            // Lightness counts half as much as hue and chroma
            let d = (0.5 * (p[0] - t[0]).powi(2) + (p[1] - t[1]).powi(2) + (p[2] - t[2]).powi(2)).sqrt();
            if !d.is_finite() {
                return 0.0;
            }
            let inner = range.clamp(0.0, 1.0) * 0.3;
            let soft = feather.clamp(0.0, 1.0) * 0.3;
            if d <= inner {
                1.0
            } else if soft <= 1e-6 {
                0.0
            } else {
                smoothstep(1.0 - (d - inner) / soft)
            }
        }
    }
}

static DISPLAY: std::sync::LazyLock<crate::pipeline::transfer::Transfer> =
    std::sync::LazyLock::new(crate::pipeline::transfer::Transfer::srgb);

/// Middle grey (18 % reflectance) on the display-encoded scale the layers work on.
const MID_GREY: f32 = 0.41;

#[inline]
fn finite_or(v: f32, default: f32) -> f32 {
    if v.is_finite() { v } else { default }
}

/// Applies active adjustment layers to a display-encoded RGB pixel (0.0..1.0) using sRGB transfer.
#[inline]
pub fn apply_layers_pixel(
    r: f32,
    g: f32,
    b: f32,
    layers: &[AdjustmentLayer],
    u: f32,
    v: f32,
) -> (f32, f32, f32) {
    apply_layers_pixel_with_transfer(r, g, b, layers, u, v, &DISPLAY)
}

/// Applies active adjustment layers using the active display `transfer` curve.
#[inline]
pub fn apply_layers_pixel_with_transfer(
    mut r: f32,
    mut g: f32,
    mut b: f32,
    layers: &[AdjustmentLayer],
    u: f32,
    v: f32,
    transfer: &crate::pipeline::transfer::Transfer,
) -> (f32, f32, f32) {
    r = finite_or(r, 0.0);
    g = finite_or(g, 0.0);
    b = finite_or(b, 0.0);
    if layers.is_empty() {
        return (r, g, b);
    }

    let mut brush_masks_used = 0usize;
    let mut brush_ops_used = 0usize;
    for layer in layers.iter().take(MAX_LAYERS) {
        if !layer.enabled || !layer.opacity.is_finite() || layer.opacity <= 1e-4 {
            continue;
        }

        let weight = layer_mask_weight_with_budget(
            layer,
            u,
            v,
            (r, g, b),
            transfer,
            &mut brush_masks_used,
            &mut brush_ops_used,
        );
        if !weight.is_finite() || weight <= 1e-4 {
            continue;
        }

        let exposure = finite_or(layer.exposure, 0.0).clamp(-5.0, 5.0);
        let highlights = finite_or(layer.highlights, 0.0).clamp(-100.0, 100.0);
        let shadows = finite_or(layer.shadows, 0.0).clamp(-100.0, 100.0);
        let whites = finite_or(layer.whites, 0.0).clamp(-100.0, 100.0);
        let blacks = finite_or(layer.blacks, 0.0).clamp(-100.0, 100.0);
        let contrast = finite_or(layer.contrast, 0.0).clamp(-100.0, 100.0);
        let saturation = finite_or(layer.saturation, 0.0).clamp(-100.0, 100.0);
        let tint_r = finite_or(layer.tint_r, 0.0).clamp(-1.0, 1.0);
        let tint_g = finite_or(layer.tint_g, 0.0).clamp(-1.0, 1.0);
        let tint_b = finite_or(layer.tint_b, 0.0).clamp(-1.0, 1.0);

        // Layer exposure acts on light: the values here are display-encoded, so they
        // are decoded, scaled by 2^EV and encoded again
        let (mut lr, mut lg, mut lb) = if exposure.abs() > 1e-4 {
            let exp_mul = 2.0f32.powf(exposure * weight);
            let nr = transfer.encode(transfer.decode(r) * exp_mul);
            let ng = transfer.encode(transfer.decode(g) * exp_mul);
            let nb = transfer.encode(transfer.decode(b) * exp_mul);
            (
                if nr.is_finite() { nr } else { r },
                if ng.is_finite() { ng } else { g },
                if nb.is_finite() { nb } else { b },
            )
        } else {
            (r, g, b)
        };

        // Layer highlights, shadows, whites and blacks: the global tone controls'
        // luminance zones, applied as a shift that keeps the colour
        if highlights != 0.0 || shadows != 0.0 || whites != 0.0 || blacks != 0.0 {
            let l_raw = 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
            let l = if l_raw.is_finite() { l_raw.max(0.0) } else { 1.0 };
            let mut shift = 0.0;
            let h = ((l - 0.35).max(0.0) / 0.65).min(1.0);
            shift += highlights / 100.0 * h * h * (3.0 - 2.0 * h) * 0.35;
            let fall = (1.0 - (l / 0.60).min(1.0)).powi(2);
            shift += shadows / 100.0 * fall * (l / (l + 0.03)) * 0.35;
            shift += whites / 100.0 * (((l - 0.60).max(0.0) / 0.40).min(1.0)).powi(2) * 0.25;
            shift += blacks / 100.0 * (((0.30 - l).max(0.0) / 0.30).min(1.0)).powi(2) * 0.20;
            lr += shift * weight;
            lg += shift * weight;
            lb += shift * weight;
        }

        // Layer contrast around middle grey (0.18 linear is about 0.41 encoded)
        if contrast.abs() > 1e-3 {
            let c_factor = 1.0 + (contrast / 100.0) * weight;
            lr = MID_GREY + (lr - MID_GREY) * c_factor;
            lg = MID_GREY + (lg - MID_GREY) * c_factor;
            lb = MID_GREY + (lb - MID_GREY) * c_factor;
        }

        // Layer saturation
        if saturation.abs() > 1e-3 {
            let sat_mul = 1.0 + (saturation / 100.0) * weight;
            let l = 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
            if l.is_finite() {
                lr = l + (lr - l) * sat_mul;
                lg = l + (lg - l) * sat_mul;
                lb = l + (lb - l) * sat_mul;
            }
        }

        // Layer tint
        if tint_r.abs() > 1e-4 || tint_g.abs() > 1e-4 || tint_b.abs() > 1e-4 {
            lr += tint_r * weight * 0.2;
            lg += tint_g * weight * 0.2;
            lb += tint_b * weight * 0.2;
        }

        r = if lr.is_finite() { lr.max(0.0) } else { r.max(0.0) };
        g = if lg.is_finite() { lg.max(0.0) } else { g.max(0.0) };
        b = if lb.is_finite() { lb.max(0.0) } else { b.max(0.0) };
    }

    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_mask_is_sampled_bilinearly() {
        // 2x2: black left column, white right column
        let m = MaskBitmap { width: 2, height: 2, data: vec![0, 255, 0, 255] };
        assert!(m.sample(0.0, 0.0).abs() < 1e-6);
        assert!((m.sample(1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((m.sample(0.5, 0.3) - 0.5).abs() < 1e-3);
        // Coordinates outside the frame clamp to the edge
        assert!((m.sample(2.0, -1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn bitmap_outside_masks_dir_is_ignored() {
        let shape = MaskShape::Bitmap { path: "/etc/hostname".into() };
        assert_eq!(sample_mask_weight(&shape, false, 1.0, 0.5, 0.5, 0.5), 0.0);
    }

    #[test]
    fn test_linear_gradient_interpolation() {
        let shape = MaskShape::LinearGradient {
            start_x: 0.0,
            start_y: 0.0,
            end_x: 1.0,
            end_y: 0.0,
        };

        let w_start = sample_mask_weight(&shape, false, 1.0, 0.0, 0.5, 0.5);
        let w_mid = sample_mask_weight(&shape, false, 1.0, 0.5, 0.5, 0.5);
        let w_end = sample_mask_weight(&shape, false, 1.0, 1.0, 0.5, 0.5);

        assert!((w_start - 0.0).abs() < 1e-3);
        assert!((w_mid - 0.5).abs() < 1e-2);
        assert!((w_end - 1.0).abs() < 1e-3);
    }

    #[test]
    fn test_radial_gradient_bounds() {
        let shape = MaskShape::RadialGradient {
            center_x: 0.5,
            center_y: 0.5,
            radius_x: 0.2,
            radius_y: 0.2,
            feather: 0.5,
        };

        let w_center = sample_mask_weight(&shape, false, 1.0, 0.5, 0.5, 0.5);
        let w_outside = sample_mask_weight(&shape, false, 1.0, 0.9, 0.9, 0.5);

        assert!((w_center - 1.0).abs() < 1e-3);
        assert_eq!(w_outside, 0.0);
    }

    /// +1 EV on a layer doubles the light, which follows the IEC 61966-2.1 sRGB display curve.
    #[test]
    fn layer_exposure_is_one_stop_per_ev() {
        let layer = AdjustmentLayer {
            shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.01 },
            exposure: 1.0,
            ..Default::default()
        };
        let t = crate::pipeline::transfer::Transfer::srgb();
        let enc = t.encode(0.1);
        let (r, _, _) = apply_layers_pixel(enc, enc, enc, &[layer], 0.5, 0.5);
        let linear = t.decode(r);
        assert!((linear / 0.1 - 2.0).abs() < 0.08, "{linear}");
    }

    #[test]
    fn layer_tone_zones_apply() {
        let layer = AdjustmentLayer {
            shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.01 },
            shadows: 60.0,
            ..Default::default()
        };
        let (r, g, b) = apply_layers_pixel(0.1, 0.1, 0.1, &[layer], 0.5, 0.5);
        assert!(r > 0.12 && (r - g).abs() < 1e-6 && (g - b).abs() < 1e-6);
    }

    fn brush(strokes: Vec<BrushStroke>) -> MaskShape {
        MaskShape::Brush { strokes, aspect: 1.0, cache: BrushCache::default() }
    }

    #[test]
    fn brush_paints_and_erases() {
        let paint = BrushStroke { points: vec![[0.2, 0.5], [0.8, 0.5]], size: 0.1, feather: 0.0, ..Default::default() };
        let shape = brush(vec![paint.clone()]);
        let rgb = (0.5, 0.5, 0.5);
        assert!(shape_weight(&shape, 0.5, 0.5, rgb) > 0.99);
        assert!(shape_weight(&shape, 0.2, 0.55, rgb) > 0.99);
        assert!(shape_weight(&shape, 0.5, 0.8, rgb) < 0.01);
        let erase = BrushStroke { points: vec![[0.5, 0.5]], size: 0.05, feather: 0.0, erase: true, ..Default::default() };
        let shape = brush(vec![paint.clone(), erase]);
        assert!(shape_weight(&shape, 0.5, 0.5, rgb) < 0.01);
        assert!(shape_weight(&shape, 0.3, 0.5, rgb) > 0.99);
        // Half flow paints half; a soft edge falls off towards the radius
        let shape = brush(vec![BrushStroke { flow: 0.5, ..paint.clone() }]);
        assert!((shape_weight(&shape, 0.5, 0.5, rgb) - 0.5).abs() < 0.01);
        let shape = brush(vec![BrushStroke { feather: 1.0, ..paint }]);
        let edge = shape_weight(&shape, 0.5, 0.57, rgb);
        assert!(edge > 0.0 && edge < 0.5, "{edge}");
    }

    #[test]
    fn brush_survives_a_json_round_trip() {
        let layer = AdjustmentLayer { shape: brush(vec![BrushStroke { points: vec![[0.5, 0.5]], ..Default::default() }]), ..Default::default() };
        let json = serde_json::to_string(&layer).unwrap();
        assert!(!json.contains("cache"));
        let back: AdjustmentLayer = serde_json::from_str(&json).unwrap();
        assert_eq!(back, layer);
    }

    #[test]
    fn colour_range_selects_near_colours() {
        let shape = MaskShape::ColorRange { r: 0.2, g: 0.4, b: 0.8, range: 0.2, feather: 0.2 };
        assert!(shape_weight(&shape, 0.5, 0.5, (0.2, 0.4, 0.8)) > 0.99);
        assert!(shape_weight(&shape, 0.5, 0.5, (0.22, 0.42, 0.78)) > 0.99);
        assert!(shape_weight(&shape, 0.5, 0.5, (0.8, 0.4, 0.2)) < 0.01);
    }

    #[test]
    fn components_add_subtract_and_intersect() {
        let left = MaskShape::LinearGradient { start_x: 0.6, start_y: 0.0, end_x: 0.4, end_y: 0.0 };
        let centre = MaskShape::RadialGradient { center_x: 0.5, center_y: 0.5, radius_x: 0.2, radius_y: 0.2, feather: 0.01 };
        let rgb = (0.5, 0.5, 0.5);
        let mut layer = AdjustmentLayer { shape: left, ..Default::default() };
        assert!(layer_mask_weight(&layer, 0.1, 0.5, rgb) > 0.99);
        assert!(layer_mask_weight(&layer, 0.9, 0.5, rgb) < 0.01);
        layer.components = vec![MaskComponent { mode: MaskMode::Add, invert: false, shape: centre.clone() }];
        assert!(layer_mask_weight(&layer, 0.65, 0.5, rgb) > 0.99);
        layer.components[0].mode = MaskMode::Subtract;
        assert!(layer_mask_weight(&layer, 0.35, 0.5, rgb) < 0.01);
        assert!(layer_mask_weight(&layer, 0.1, 0.5, rgb) > 0.99);
        layer.components[0].mode = MaskMode::Intersect;
        assert!(layer_mask_weight(&layer, 0.35, 0.5, rgb) > 0.99);
        assert!(layer_mask_weight(&layer, 0.1, 0.5, rgb) < 0.01);
        // The layer's invert applies to the combined mask
        layer.invert = true;
        assert!(layer_mask_weight(&layer, 0.1, 0.5, rgb) > 0.99);
    }

    #[test]
    fn test_luma_range_mask() {
        let shape = MaskShape::LumaRange {
            min_luma: 0.6,
            max_luma: 1.0,
            falloff: 0.1,
        };

        let w_shadow = sample_mask_weight(&shape, false, 1.0, 0.5, 0.5, 0.2);
        let w_highlight = sample_mask_weight(&shape, false, 1.0, 0.5, 0.5, 0.8);

        assert_eq!(w_shadow, 0.0);
        assert!((w_highlight - 1.0).abs() < 1e-3);
    }

    #[test]
    fn mask_cache_enforces_byte_budget_lru_and_drops_weak_refs() {
        let mut cache = MaskCache::default();
        let big1 = Arc::new(MaskBitmap { width: 1, height: 70 << 20, data: vec![1u8; 70 << 20] });
        let big2 = Arc::new(MaskBitmap { width: 1, height: 70 << 20, data: vec![2u8; 70 << 20] });
        let weak1 = Arc::downgrade(&big1);
        cache.insert("mask1.png".into(), Some(big1));
        assert!(cache.total_bytes <= MASK_CACHE_MAX_BYTES);
        cache.insert("mask2.png".into(), Some(big2));
        assert!(cache.total_bytes <= MASK_CACHE_MAX_BYTES);
        assert!(cache.get("mask1.png").is_none(), "LRU entry should be evicted once budget exceeds 128 MiB");
        assert!(weak1.upgrade().is_none(), "evicted bitmap must be released without strong retention");
        assert!(cache.get("mask2.png").is_some());
    }

    #[test]
    fn legacy_layer_json_with_clarity_deserializes_cleanly() {
        let legacy = r#"{"id":"l1","name":"Sky","enabled":true,"invert":false,"opacity":0.8,"exposure":0.5,"clarity":25.0}"#;
        let layer: AdjustmentLayer = serde_json::from_str(legacy).expect("legacy clarity field should be ignored");
        assert_eq!(layer.id, "l1");
        assert_eq!(layer.exposure, 0.5);
    }

    #[test]
    fn rasterize_brush_caps_strokes_points_size_and_rejects_non_finite() {
        // Non-finite and extreme parameters must complete cleanly without NaN or panic.
        let bad_strokes = vec![
            BrushStroke { points: vec![[0.5, 0.5]], size: f32::INFINITY, flow: 1.0, feather: 0.5, erase: false },
            BrushStroke { points: vec![[0.5, 0.5]], size: f32::NAN, flow: 1.0, feather: 0.5, erase: false },
            BrushStroke { points: vec![[0.5, 0.5]], size: -1.0, flow: 1.0, feather: 0.5, erase: false },
            BrushStroke { points: vec![[0.5, 0.5]], size: 1e9, flow: 1.0, feather: f32::NAN, erase: false },
            BrushStroke { points: vec![[0.5, 0.5]], size: 0.1, flow: f32::NAN, feather: 0.5, erase: false },
            BrushStroke {
                points: vec![[f32::NAN, 0.5], [-1e38, 0.5], [1e38, 0.5]],
                size: 0.05,
                flow: 1.0,
                feather: 0.5,
                erase: false,
            },
        ];
        let bm = rasterize_brush(&bad_strokes, f32::NAN);
        assert_eq!(bm.width, BRUSH_GRID);
        assert!(bm.sample(0.5, 0.5).is_finite());

        // Enforce MAX_BRUSH_STROKES: stroke #256 (the 257th) paints [0.9, 0.9] and must be ignored.
        let mut many_strokes: Vec<BrushStroke> = (0..MAX_BRUSH_STROKES)
            .map(|_| BrushStroke { points: vec![[0.1, 0.1]], size: 0.01, feather: 0.0, flow: 1.0, erase: false })
            .collect();
        for _ in 0..50 {
            many_strokes.push(BrushStroke { points: vec![[0.9, 0.9]], size: 0.05, feather: 0.0, flow: 1.0, erase: false });
        }
        let capped_strokes = rasterize_brush(&many_strokes, 1.0);
        assert!(capped_strokes.sample(0.1, 0.1) > 0.99);
        assert_eq!(capped_strokes.sample(0.9, 0.9), 0.0);

        // Enforce MAX_POINTS_PER_STROKE: points after index 4095 jump to [0.9, 0.9] and must be ignored.
        let mut pts = vec![[0.1, 0.1]; MAX_POINTS_PER_STROKE];
        pts.extend(std::iter::repeat_n([0.9, 0.9], 500));
        let capped_pts = rasterize_brush(
            &[BrushStroke { points: pts, size: 0.02, feather: 0.0, flow: 1.0, erase: false }],
            1.0,
        );
        assert!(capped_pts.sample(0.1, 0.1) > 0.99);
        assert_eq!(capped_pts.sample(0.9, 0.9), 0.0);

        // Zero-dim / short-data MaskBitmap and non-finite (u, v) / shape params never panic or yield NaN.
        let empty = MaskBitmap { width: 0, height: 0, data: vec![] };
        assert_eq!(empty.sample(0.5, 0.5), 0.0);
        let short = MaskBitmap { width: 4, height: 4, data: vec![255; 3] };
        assert_eq!(short.sample(0.5, 0.5), 0.0);
        let non_finite_sample = capped_pts.sample(f32::NAN, f32::INFINITY);
        assert!(non_finite_sample.is_finite() && (0.0..=1.0).contains(&non_finite_sample));

        let nan_shapes = [
            MaskShape::LinearGradient { start_x: f32::NAN, start_y: 0.0, end_x: 1.0, end_y: 0.0 },
            MaskShape::RadialGradient { center_x: 0.5, center_y: 0.5, radius_x: f32::INFINITY, radius_y: 0.2, feather: f32::NAN },
            MaskShape::LumaRange { min_luma: f32::NAN, max_luma: 1.0, falloff: 0.1 },
            MaskShape::ColorRange { r: f32::NAN, g: 0.5, b: 0.5, range: 0.2, feather: 0.2 },
        ];
        for s in &nan_shapes {
            let w = shape_weight(s, 0.5, 0.5, (0.5, 0.5, 0.5));
            assert_eq!(w, 0.0);
        }

        // Enforce MAX_LAYERS and MAX_MASK_COMPONENTS caps.
        let mut layer = AdjustmentLayer {
            shape: MaskShape::LumaRange { min_luma: 0.9, max_luma: 1.0, falloff: 0.0 },
            components: (0..MAX_MASK_COMPONENTS)
                .map(|_| MaskComponent {
                    mode: MaskMode::Add,
                    invert: false,
                    shape: MaskShape::LumaRange { min_luma: 0.9, max_luma: 1.0, falloff: 0.0 },
                })
                .collect(),
            ..Default::default()
        };
        // Component at index MAX_MASK_COMPONENTS would match luma 0.5, but must be ignored.
        layer.components.push(MaskComponent {
            mode: MaskMode::Add,
            invert: false,
            shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.0 },
        });
        assert_eq!(layer_mask_weight(&layer, 0.5, 0.5, (0.5, 0.5, 0.5)), 0.0);

        let mut layers: Vec<AdjustmentLayer> = (0..MAX_LAYERS)
            .map(|_| AdjustmentLayer { enabled: false, ..Default::default() })
            .collect();
        layers.push(AdjustmentLayer {
            enabled: true,
            opacity: 1.0,
            exposure: 2.0,
            shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.01 },
            ..Default::default()
        });
        let (r, g, b) = apply_layers_pixel(0.4, 0.4, 0.4, &layers, 0.5, 0.5);
        assert_eq!((r, g, b), (0.4, 0.4, 0.4));
    }

    #[test]
    fn is_valid_mask_bitmap_path_rejects_traversal_symlinks_and_foreign_paths() {
        let base = std::env::temp_dir().join(format!("omastudio_mask_valid_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("masks");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let good = root.join("ok.png");
        let foreign = outside.join("secret.png");
        let link = root.join("link.png");
        std::fs::write(&good, b"png").unwrap();
        std::fs::write(&foreign, b"secret").unwrap();
        std::os::unix::fs::symlink(&foreign, &link).unwrap();

        assert!(is_valid_mask_bitmap_path_in(good.to_str().unwrap(), &root));
        assert!(!is_valid_mask_bitmap_path_in(foreign.to_str().unwrap(), &root));
        assert!(!is_valid_mask_bitmap_path_in(link.to_str().unwrap(), &root));
        assert!(!is_valid_mask_bitmap_path_in("", &root));
        assert!(!is_valid_mask_bitmap_path_in("relative/ok.png", &root));
        let traversal = format!("{}/../outside/secret.png", root.display());
        assert!(!is_valid_mask_bitmap_path_in(&traversal, &root));
        let with_nul = format!("{}\0", good.display());
        assert!(!is_valid_mask_bitmap_path_in(&with_nul, &root));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rasterize_brush_enforces_cell_op_budget_on_adversarial_strokes() {
        // Case A: 46 KB sanitized XMP attack — 1 stroke x 4,096 alternating [0,0],[1,1] points,
        // size=1.0, feather=1.0, aspect=20.0. Must complete rapidly and flush partial paint cleanly.
        let alternating: Vec<[f32; 2]> = (0..MAX_POINTS_PER_STROKE)
            .map(|i| if i % 2 == 0 { [0.0, 0.0] } else { [1.0, 1.0] })
            .collect();
        let t0 = std::time::Instant::now();
        let bm_a = rasterize_brush(
            &[BrushStroke { points: alternating, size: 1.0, feather: 1.0, flow: 1.0, erase: false }],
            20.0,
        );
        assert!(t0.elapsed().as_secs_f32() < 5.0, "Case A exceeded budget: {:?}", t0.elapsed());
        let wa = bm_a.sample(0.0, 0.0);
        assert!(wa.is_finite() && wa > 0.0, "partial stroke flush must preserve painted coverage: {wa}");

        // Case B: 5,000 huge strokes (size=1e9, aspect=1e9).
        let huge_strokes = vec![
            BrushStroke { points: vec![[0.0, 0.0], [1.0, 1.0]], size: 1e9, feather: 0.5, flow: 1.0, erase: false };
            5_000
        ];
        let t1 = std::time::Instant::now();
        let bm_b = rasterize_brush(&huge_strokes, 1e9);
        assert!(t1.elapsed().as_secs_f32() < 5.0, "Case B exceeded budget: {:?}", t1.elapsed());
        let wb = bm_b.sample(0.5, 0.5);
        assert!(wb.is_finite() && (0.0..=1.0).contains(&wb));

        // Case C: 256 L-shaped strokes spanning full canvas bbox with tiny radius (tests bbox budget).
        let l_strokes = vec![
            BrushStroke {
                points: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
                size: 0.001,
                feather: 0.5,
                flow: 1.0,
                erase: false,
            };
            MAX_BRUSH_STROKES
        ];
        let t2 = std::time::Instant::now();
        let bm_c = rasterize_brush(&l_strokes, 20.0);
        assert!(t2.elapsed().as_secs_f32() < 5.0, "Case C exceeded budget: {:?}", t2.elapsed());
        assert!(bm_c.sample(0.0, 0.0).is_finite());

        // Case D: aspect-overflow coordinates (p[1] * aspect overflows f32) must be filtered out cleanly.
        let overflow_strokes = vec![
            BrushStroke {
                points: vec![[-1e38, -1e38], [1e38, 1e38]],
                size: 0.5,
                feather: 0.5,
                flow: 1.0,
                erase: false,
            };
            MAX_BRUSH_STROKES
        ];
        let bm_d = rasterize_brush(&overflow_strokes, 20.0);
        assert_eq!(bm_d.sample(0.5, 0.5), 0.0);

        // Case E: Normal multi-stroke human brush mask on a 3:2 frame stays 100% unaffected.
        let normal_strokes: Vec<BrushStroke> = (0..10)
            .map(|i| {
                let y = 0.08 + i as f32 * 0.09;
                let pts: Vec<[f32; 2]> = (0..20).map(|j| [0.1 + j as f32 * 0.04, y]).collect();
                BrushStroke { points: pts, size: 0.025, feather: 0.3, flow: 1.0, erase: false }
            })
            .collect();
        let bm_normal = rasterize_brush(&normal_strokes, 2.0 / 3.0);
        // First and last (10th) stroke must both paint full coverage.
        assert!(bm_normal.sample(0.5, 0.08) > 0.99);
        assert!(bm_normal.sample(0.5, 0.08 + 9.0 * 0.09) > 0.99);
        assert_eq!(bm_normal.sample(0.01, 0.5), 0.0);
    }

    #[test]
    fn apply_layers_pixel_guards_non_finite_sliders_and_inputs() {
        let base_layer = AdjustmentLayer {
            enabled: true,
            opacity: 1.0,
            shape: MaskShape::LumaRange { min_luma: 0.0, max_luma: 1.0, falloff: 0.01 },
            ..Default::default()
        };
        let bad_vals = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 1e38, -1e38];
        for v in bad_vals {
            let variants = [
                AdjustmentLayer { opacity: v, ..base_layer.clone() },
                AdjustmentLayer { exposure: v, ..base_layer.clone() },
                AdjustmentLayer { contrast: v, ..base_layer.clone() },
                AdjustmentLayer { highlights: v, ..base_layer.clone() },
                AdjustmentLayer { shadows: v, ..base_layer.clone() },
                AdjustmentLayer { whites: v, ..base_layer.clone() },
                AdjustmentLayer { blacks: v, ..base_layer.clone() },
                AdjustmentLayer { saturation: v, ..base_layer.clone() },
                AdjustmentLayer { tint_r: v, ..base_layer.clone() },
                AdjustmentLayer { tint_g: v, ..base_layer.clone() },
                AdjustmentLayer { tint_b: v, ..base_layer.clone() },
            ];
            for layer in &variants {
                let (r, g, b) = apply_layers_pixel(0.5, 0.5, 0.5, std::slice::from_ref(layer), 0.5, 0.5);
                assert!(
                    r.is_finite() && g.is_finite() && b.is_finite() && r >= 0.0 && g >= 0.0 && b >= 0.0,
                    "non-finite output ({r}, {g}, {b}) for slider val {v}"
                );
            }
        }

        // Non-finite and f32::MAX inputs with both empty and active layers stay strictly finite.
        let (r0, g0, b0) = apply_layers_pixel(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, &[], 0.5, 0.5);
        assert!(r0.is_finite() && g0.is_finite() && b0.is_finite());

        let strong = AdjustmentLayer {
            enabled: true,
            opacity: 1.0,
            exposure: 5.0,
            contrast: 100.0,
            highlights: 100.0,
            shadows: 100.0,
            saturation: 100.0,
            tint_r: 1.0,
            shape: MaskShape::LinearGradient { start_x: 0.0, start_y: 0.0, end_x: 1.0, end_y: 0.0 },
            ..Default::default()
        };
        for px in [
            (f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
            (f32::MAX, f32::MAX, f32::MAX),
        ] {
            let (r, g, b) = apply_layers_pixel(px.0, px.1, px.2, std::slice::from_ref(&strong), 0.5, 0.5);
            assert!(r.is_finite() && g.is_finite() && b.is_finite(), "got ({r}, {g}, {b}) for {px:?}");
        }
    }

    #[test]
    fn mask_bitmap_sample_clamps_f32_rounding_edge_at_16m() {
        let wide = MaskBitmap { width: 16_777_220, height: 1, data: vec![200u8; 16_777_220] };
        assert!((wide.sample(1.0, 0.0) - 200.0 / 255.0).abs() < 1e-4);

        let tall = MaskBitmap { width: 1, height: 16_777_220, data: vec![200u8; 16_777_220] };
        assert!((tall.sample(0.0, 1.0) - 200.0 / 255.0).abs() < 1e-4);
    }

    #[test]
    fn rasterize_brush_caps_longest_edge_and_preserves_portrait_circle_geometry() {
        let dot = vec![BrushStroke {
            points: vec![[0.5, 0.5]],
            size: 0.1,
            feather: 0.0,
            flow: 1.0,
            erase: false,
        }];
        // Symmetric 3:2 landscape (aspect = 2/3) vs 2:3 portrait (aspect = 3/2).
        let bm_land = rasterize_brush(&dot, 2.0 / 3.0);
        let bm_port = rasterize_brush(&dot, 3.0 / 2.0);
        assert_eq!((bm_land.width, bm_land.height), (BRUSH_GRID, 683));
        assert_eq!((bm_port.width, bm_port.height), (683, BRUSH_GRID));

        // Tall portrait aspect = 2.0: w = 512, h = 1024; radius 0.1 in frame widths spans
        // +-0.10 in u and +-0.05 in v (because v * aspect = 0.05 * 2.0 = 0.10).
        let bm_tall = rasterize_brush(&dot, 2.0);
        assert_eq!((bm_tall.width, bm_tall.height), (512, BRUSH_GRID));
        assert!(bm_tall.sample(0.58, 0.5) > 0.99, "inside horizontally");
        assert!(bm_tall.sample(0.5, 0.54) > 0.99, "inside vertically");
        assert!(bm_tall.sample(0.62, 0.5) < 0.01, "outside horizontally");
        assert!(bm_tall.sample(0.5, 0.56) < 0.01, "outside vertically");

        // Extreme narrow/wide aspects never exceed BRUSH_GRID on either edge.
        let bm_narrow = rasterize_brush(&dot, 20.0);
        assert_eq!((bm_narrow.width, bm_narrow.height), (51, BRUSH_GRID));
        assert_eq!(bm_narrow.data.len(), 51 * BRUSH_GRID);
        let bm_wide = rasterize_brush(&dot, 0.05);
        assert_eq!((bm_wide.width, bm_wide.height), (BRUSH_GRID, 51));
        assert_eq!(bm_wide.data.len(), BRUSH_GRID * 51);
    }

    #[test]
    fn apply_layers_pixel_caps_recipe_wide_brush_count_and_cell_ops() {
        let count_initialized = |layers: &[AdjustmentLayer]| -> usize {
            layers
                .iter()
                .flat_map(|l| {
                    std::iter::once(&l.shape).chain(l.components.iter().map(|c| &c.shape))
                })
                .filter(|s| matches!(s, MaskShape::Brush { cache, .. } if cache.0.get().is_some()))
                .count()
        };

        // 1. Memory-bomb: 64 layers x 33 1-point brushes at aspect=20.0 (2,112 brushes).
        let make_mem_brush = || MaskShape::Brush {
            strokes: vec![BrushStroke {
                points: vec![[0.5, 0.5]],
                size: 0.001,
                feather: 0.5,
                flow: 1.0,
                erase: false,
            }],
            aspect: 20.0,
            cache: BrushCache::default(),
        };
        let mem_layers: Vec<AdjustmentLayer> = (0..MAX_LAYERS)
            .map(|_| AdjustmentLayer {
                enabled: true,
                opacity: 1.0,
                exposure: 0.5,
                shape: make_mem_brush(),
                components: (0..MAX_MASK_COMPONENTS)
                    .map(|_| MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: make_mem_brush(),
                    })
                    .collect(),
                ..Default::default()
            })
            .collect();
        let t0 = std::time::Instant::now();
        let (r, g, b) = apply_layers_pixel(0.5, 0.5, 0.5, &mem_layers, 0.5, 0.5);
        assert!(t0.elapsed().as_secs_f32() < 5.0, "64x33 mem bomb took {:?}", t0.elapsed());
        assert!(r.is_finite() && g.is_finite() && b.is_finite());
        assert_eq!(
            count_initialized(&mem_layers),
            MAX_BRUSH_MASKS_PER_RECIPE,
            "excess brush masks past MAX_BRUSH_MASKS_PER_RECIPE must never initialize"
        );

        // 2. CPU-bomb: 64 layers x 33 alternating full-canvas 5-point brushes at aspect=20.0.
        let make_cpu_brush = || MaskShape::Brush {
            strokes: vec![BrushStroke {
                points: vec![[0.0, 0.0], [1.0, 1.0], [0.0, 0.0], [1.0, 1.0], [0.0, 0.0]],
                size: 1.0,
                feather: 1.0,
                flow: 1.0,
                erase: false,
            }],
            aspect: 20.0,
            cache: BrushCache::default(),
        };
        let cpu_layers: Vec<AdjustmentLayer> = (0..MAX_LAYERS)
            .map(|_| AdjustmentLayer {
                enabled: true,
                opacity: 1.0,
                exposure: 0.5,
                shape: make_cpu_brush(),
                components: (0..MAX_MASK_COMPONENTS)
                    .map(|_| MaskComponent {
                        mode: MaskMode::Add,
                        invert: false,
                        shape: make_cpu_brush(),
                    })
                    .collect(),
                ..Default::default()
            })
            .collect();
        let t1 = std::time::Instant::now();
        let (r2, g2, b2) = apply_layers_pixel(0.5, 0.5, 0.5, &cpu_layers, 0.5, 0.5);
        assert!(t1.elapsed().as_secs_f32() < 5.0, "64x33 CPU bomb took {:?}", t1.elapsed());
        assert!(r2.is_finite() && g2.is_finite() && b2.is_finite());
        assert!(count_initialized(&cpu_layers) <= MAX_BRUSH_MASKS_PER_RECIPE);

        // 3. Direct layer_mask_weight call on a single layer with 33 brush components caps at 16.
        let single_layer = AdjustmentLayer {
            enabled: true,
            opacity: 1.0,
            shape: make_mem_brush(),
            components: (0..MAX_MASK_COMPONENTS)
                .map(|_| MaskComponent {
                    mode: MaskMode::Add,
                    invert: false,
                    shape: make_mem_brush(),
                })
                .collect(),
            ..Default::default()
        };
        let w = layer_mask_weight(&single_layer, 0.5, 0.5, (0.5, 0.5, 0.5));
        assert!(w.is_finite() && (0.0..=1.0).contains(&w));
        assert_eq!(count_initialized(std::slice::from_ref(&single_layer)), MAX_BRUSH_MASKS_PER_RECIPE);
    }
}
