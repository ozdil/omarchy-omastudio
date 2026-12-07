use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Histogram and scope counts for part of an 8-bit image.
struct ScopeCounts {
    red: Vec<u32>,
    green: Vec<u32>,
    blue: Vec<u32>,
    luma: Vec<u32>,
    shadow_clips: u32,
    highlight_clips: u32,
    wf: Vec<u32>,
    par_r: Vec<u32>,
    par_g: Vec<u32>,
    par_b: Vec<u32>,
    vec: Vec<u32>,
}

impl ScopeCounts {
    fn new() -> Self {
        Self {
            red: vec![0; 256],
            green: vec![0; 256],
            blue: vec![0; 256],
            luma: vec![0; 256],
            shadow_clips: 0,
            highlight_clips: 0,
            wf: vec![0; 64 * 32],
            par_r: vec![0; 32 * 32],
            par_g: vec![0; 32 * 32],
            par_b: vec![0; 32 * 32],
            vec: vec![0; 48 * 48],
        }
    }

    #[inline]
    fn add(&mut self, r: u8, g: u8, b: u8, wx: usize, px: usize) {
        let y = ((0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) as u32).min(255) as u8;
        self.red[r as usize] += 1;
        self.green[g as usize] += 1;
        self.blue[b as usize] += 1;
        self.luma[y as usize] += 1;

        // Same rule as the clipping overlay: any channel at the top, every channel at the bottom
        if r >= 254 || g >= 254 || b >= 254 {
            self.highlight_clips += 1;
        } else if r <= 1 && g <= 1 && b <= 1 {
            self.shadow_clips += 1;
        }

        // Waveform Luma (64 cols x 32 rows, 0 IRE at bottom, 100 IRE at top)
        let wy = 31usize.saturating_sub((y as usize * 31) / 255);
        self.wf[wy * 64 + wx] += 1;

        // RGB Parade (32 cols x 32 rows, 0 at bottom, 255 at top)
        let ry = 31usize.saturating_sub((r as usize * 31) / 255);
        let gy = 31usize.saturating_sub((g as usize * 31) / 255);
        let by = 31usize.saturating_sub((b as usize * 31) / 255);
        self.par_r[ry * 32 + px] += 1;
        self.par_g[gy * 32 + px] += 1;
        self.par_b[by * 32 + px] += 1;

        // Vectorscope (48 x 48 UV / CbCr grid, +Cr Red at top)
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let cb = -0.1146 * rf - 0.3854 * gf + 0.5000 * bf;
        let cr = 0.5000 * rf - 0.4542 * gf - 0.0458 * bf;
        let u = ((cb + 0.5) * 47.0).clamp(0.0, 47.0) as usize;
        let v = (47.0 - (cr + 0.5) * 47.0).clamp(0.0, 47.0) as usize;
        self.vec[v * 48 + u] += 1;
    }

    fn merge(mut self, other: Self) -> Self {
        let add = |a: &mut Vec<u32>, b: &[u32]| a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
        add(&mut self.red, &other.red);
        add(&mut self.green, &other.green);
        add(&mut self.blue, &other.blue);
        add(&mut self.luma, &other.luma);
        add(&mut self.wf, &other.wf);
        add(&mut self.par_r, &other.par_r);
        add(&mut self.par_g, &other.par_g);
        add(&mut self.par_b, &other.par_b);
        add(&mut self.vec, &other.vec);
        self.shadow_clips += other.shadow_clips;
        self.highlight_clips += other.highlight_clips;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistogramData {
    pub red: Vec<u32>,
    pub green: Vec<u32>,
    pub blue: Vec<u32>,
    pub luma: Vec<u32>,
    pub max_count: u32,
    pub shadow_clipping_percent: f32,
    pub highlight_clipping_percent: f32,

    // DaVinci Resolve Video Scopes (Normalized 0..255 glow intensity)
    #[serde(default)]
    pub waveform_luma: Vec<u8>, // 64 cols x 32 rows flat array
    #[serde(default)]
    pub parade_r: Vec<u8>,      // 32 cols x 32 rows
    #[serde(default)]
    pub parade_g: Vec<u8>,      // 32 cols x 32 rows
    #[serde(default)]
    pub parade_b: Vec<u8>,      // 32 cols x 32 rows
    #[serde(default)]
    pub vectorscope: Vec<u8>,   // 48 x 48 UV / CbCr chromaticity grid
}

impl Default for HistogramData {
    fn default() -> Self {
        Self {
            red: vec![0; 256],
            green: vec![0; 256],
            blue: vec![0; 256],
            luma: vec![0; 256],
            max_count: 1,
            shadow_clipping_percent: 0.0,
            highlight_clipping_percent: 0.0,
            waveform_luma: vec![0; 64 * 32],
            parade_r: vec![0; 32 * 32],
            parade_g: vec![0; 32 * 32],
            parade_b: vec![0; 32 * 32],
            vectorscope: vec![0; 48 * 48],
        }
    }
}

pub fn compute_histogram(rgb_buffer: &[u8], channels: usize) -> HistogramData {
    if channels < 3 || rgb_buffer.len() < channels {
        return HistogramData::default();
    }
    let total_pixels = rgb_buffer.len() / channels;
    let w = (total_pixels as f64).sqrt().round().max(1.0) as usize;
    let h = total_pixels.div_ceil(w);
    compute_histogram_with_dimensions(rgb_buffer, w, h, channels)
}

pub fn compute_histogram_with_dimensions(
    rgb_buffer: &[u8],
    width: usize,
    height: usize,
    channels: usize,
) -> HistogramData {
    if width == 0 || height == 0 || channels < 3 || rgb_buffer.len() < channels {
        return HistogramData::default();
    }
    let Some(row_stride) = width.checked_mul(channels) else {
        return HistogramData::default();
    };
    let total_pixels = rgb_buffer.len() / channels;
    // Waveform and parade columns depend only on x; bound allocation to actual pixel count.
    let col_len = width.min(total_pixels);
    let width_u64 = width as u64;
    let wf_col: Vec<usize> = (0..col_len)
        .map(|x| (((x as u64) * 64) / width_u64).min(63) as usize)
        .collect();
    let par_col: Vec<usize> = (0..col_len)
        .map(|x| (((x as u64) * 32) / width_u64).min(31) as usize)
        .collect();

    // Rows are counted in parallel and the partial counts added up
    let acc = rgb_buffer
        .par_chunks(row_stride)
        .fold(ScopeCounts::new, |mut acc, row| {
            for (x, chunk) in row.chunks_exact(channels).enumerate() {
                acc.add(chunk[0], chunk[1], chunk[2], wf_col[x], par_col[x]);
            }
            acc
        })
        .reduce(ScopeCounts::new, ScopeCounts::merge);
    histogram_from_counts(acc, total_pixels)
}

/// Words of the GPU's histogram and scope counts: red, green, blue and luma (256
/// each), shadow and highlight clips, vectorscope (48 x 48), waveform (64 x 32) and
/// the red, green and blue parade (32 x 32 each), in that order.
pub const SCOPE_WORDS: usize = 8450;

/// [`HistogramData`] from counts laid out as [`SCOPE_WORDS`] says, for `total_pixels`.
pub fn histogram_from_scope_words(words: &[u32], total_pixels: usize) -> HistogramData {
    if words.len() < SCOPE_WORDS {
        return HistogramData::default();
    }
    let take = |at: usize, len: usize| words[at..at + len].to_vec();
    let acc = ScopeCounts {
        red: take(0, 256),
        green: take(256, 256),
        blue: take(512, 256),
        luma: take(768, 256),
        shadow_clips: words[1024],
        highlight_clips: words[1025],
        vec: take(1026, 48 * 48),
        wf: take(3330, 64 * 32),
        par_r: take(5378, 32 * 32),
        par_g: take(6402, 32 * 32),
        par_b: take(7426, 32 * 32),
    };
    histogram_from_counts(acc, total_pixels)
}

fn histogram_from_counts(acc: ScopeCounts, total_pixels: usize) -> HistogramData {
    let ScopeCounts { red, green, blue, luma, shadow_clips, highlight_clips, wf: wf_counts, par_r: par_r_counts, par_g: par_g_counts, par_b: par_b_counts, vec: vec_counts } = acc;

    // Determine max peak excluding absolute 0 and 255 spikes
    let mut max_count = 1;
    for i in 1..255 {
        max_count = max_count
            .max(red[i])
            .max(green[i])
            .max(blue[i])
            .max(luma[i]);
    }

    let shadow_percent = if total_pixels > 0 {
        (shadow_clips as f32 / total_pixels as f32) * 100.0
    } else {
        0.0
    };

    let highlight_percent = if total_pixels > 0 {
        (highlight_clips as f32 / total_pixels as f32) * 100.0
    } else {
        0.0
    };

    // Normalize scope counts using soft square-root curve (analog phosphor response)
    let normalize_counts = |counts: &[u32]| -> Vec<u8> {
        let max_val = *counts.iter().max().unwrap_or(&1).max(&1) as f32;
        counts
            .iter()
            .map(|&c| {
                if c == 0 {
                    0u8
                } else {
                    ((c as f32 / max_val).sqrt() * 255.0).clamp(1.0, 255.0) as u8
                }
            })
            .collect()
    };

    let waveform_luma = normalize_counts(&wf_counts);
    let parade_r = normalize_counts(&par_r_counts);
    let parade_g = normalize_counts(&par_g_counts);
    let parade_b = normalize_counts(&par_b_counts);
    let vectorscope = normalize_counts(&vec_counts);

    HistogramData {
        red,
        green,
        blue,
        luma,
        max_count,
        shadow_clipping_percent: shadow_percent,
        highlight_clipping_percent: highlight_percent,
        waveform_luma,
        parade_r,
        parade_g,
        parade_b,
        vectorscope,
    }
}

pub fn compute_histogram_16(rgb_buffer: &[u16], channels: usize) -> HistogramData {
    if channels < 3 || rgb_buffer.len() < channels {
        return HistogramData::default();
    }
    let total_pixels = rgb_buffer.len() / channels;
    let w = (total_pixels as f64).sqrt().round().max(1.0) as usize;
    let h = total_pixels.div_ceil(w);
    compute_histogram_16_with_dimensions(rgb_buffer, w, h, channels)
}

pub fn compute_histogram_16_with_dimensions(
    rgb_buffer: &[u16],
    width: usize,
    height: usize,
    channels: usize,
) -> HistogramData {
    if width == 0 || height == 0 || channels < 3 || rgb_buffer.len() < channels {
        return HistogramData::default();
    }
    let Some(row_stride) = width.checked_mul(channels) else {
        return HistogramData::default();
    };
    let total_pixels = rgb_buffer.len() / channels;
    let col_len = width.min(total_pixels);
    let width_u64 = width as u64;
    let wf_col: Vec<usize> = (0..col_len)
        .map(|x| (((x as u64) * 64) / width_u64).min(63) as usize)
        .collect();
    let par_col: Vec<usize> = (0..col_len)
        .map(|x| (((x as u64) * 32) / width_u64).min(31) as usize)
        .collect();
    // The 8-bit scopes of the 16-bit values, rows counted in parallel
    let acc = rgb_buffer
        .par_chunks(row_stride)
        .fold(ScopeCounts::new, |mut acc, row| {
            for (x, chunk) in row.chunks_exact(channels).enumerate() {
                acc.add((chunk[0] >> 8) as u8, (chunk[1] >> 8) as u8, (chunk[2] >> 8) as u8, wf_col[x], par_col[x]);
            }
            acc
        })
        .reduce(ScopeCounts::new, ScopeCounts::merge);
    histogram_from_counts(acc, total_pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_apis_guard_zero_dims_low_channels_overflow_and_short_words() {
        for ch in [0usize, 1, 2] {
            let h8 = compute_histogram(&[10, 20, 30, 40], ch);
            assert_eq!(h8.max_count, 1);
            assert_eq!(h8.luma.iter().sum::<u32>(), 0);

            let h8d = compute_histogram_with_dimensions(&[10, 20, 30, 40], 1, 1, ch);
            assert_eq!(h8d.luma.iter().sum::<u32>(), 0);

            let h16 = compute_histogram_16(&[1000, 2000, 3000, 4000], ch);
            assert_eq!(h16.luma.iter().sum::<u32>(), 0);

            let h16d = compute_histogram_16_with_dimensions(&[1000, 2000, 3000, 4000], 1, 1, ch);
            assert_eq!(h16d.luma.iter().sum::<u32>(), 0);
        }

        assert_eq!(compute_histogram(&[], 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_16(&[], 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_with_dimensions(&[1, 2, 3], 0, 1, 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_with_dimensions(&[1, 2, 3], 1, 0, 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_with_dimensions(&[1, 2, 3], usize::MAX, 1, 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_16_with_dimensions(&[1, 2, 3], 0, 1, 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_16_with_dimensions(&[1, 2, 3], 1, 0, 3).luma.iter().sum::<u32>(), 0);
        assert_eq!(compute_histogram_16_with_dimensions(&[1, 2, 3], usize::MAX, 1, 3).luma.iter().sum::<u32>(), 0);

        // Huge declared width with tiny buffer must not allocate gigabytes or overflow x * 64.
        let h_wide = compute_histogram_with_dimensions(&[10, 20, 30], 1_000_000_000, 1, 3);
        assert_eq!(h_wide.red[10], 1);
        let h_wide16 = compute_histogram_16_with_dimensions(&[10 << 8, 20 << 8, 30 << 8], 1_000_000_000, 1, 3);
        assert_eq!(h_wide16.red[10], 1);

        // Short scope words slices must return default without panicking.
        assert_eq!(histogram_from_scope_words(&[], 100).luma.iter().sum::<u32>(), 0);
        assert_eq!(histogram_from_scope_words(&vec![0u32; SCOPE_WORDS - 1], 100).luma.iter().sum::<u32>(), 0);
    }
}
