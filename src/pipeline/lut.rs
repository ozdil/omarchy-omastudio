use std::io::{BufRead, BufReader};
use std::path::Path;

/// High-performance 3D Look-Up Table for DaVinci Resolve grading
#[derive(Debug, Clone)]
pub struct Lut3D {
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    pub table: Vec<[f32; 3]>, // size * size * size entries
}

impl Lut3D {
    /// Creates an identity 3D LUT of a given dimension
    pub fn identity(size: usize) -> Self {
        let n = size.max(2);
        let mut table = Vec::with_capacity(n * n * n);
        let step = 1.0 / (n - 1) as f32;

        for b in 0..n {
            let b_val = b as f32 * step;
            for g in 0..n {
                let g_val = g as f32 * step;
                for r in 0..n {
                    let r_val = r as f32 * step;
                    table.push([r_val, g_val, b_val]);
                }
            }
        }

        Self {
            size: n,
            domain_min: [0.0, 0.0, 0.0],
            domain_max: [1.0, 1.0, 1.0],
            table,
        }
    }

    /// Evaluates RGB pixel using fast trilinear interpolation
    #[inline(always)]
    pub fn sample(&self, r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        let n = self.size;
        let expected = n.checked_mul(n).and_then(|v| v.checked_mul(n));
        if n < 2 || expected.is_none_or(|e| self.table.len() < e) {
            return (
                if r.is_finite() { r } else { 0.0 },
                if g.is_finite() { g } else { 0.0 },
                if b.is_finite() { b } else { 0.0 },
            );
        }
        let n_sub_1 = (n - 1) as f32;
        let norm = |v: f32, lo: f32, hi: f32| -> f32 {
            if !v.is_finite() {
                return if v.is_infinite() && v.is_sign_positive() { 1.0 } else { 0.0 };
            }
            let span = hi - lo;
            if !lo.is_finite() || !hi.is_finite() || !span.is_finite() || span <= 0.0 {
                return v.clamp(0.0, 1.0);
            }
            let t = (v - lo) / span;
            if t.is_finite() {
                t.clamp(0.0, 1.0)
            } else if v > hi {
                1.0
            } else {
                0.0
            }
        };

        let r_norm = norm(r, self.domain_min[0], self.domain_max[0]);
        let g_norm = norm(g, self.domain_min[1], self.domain_max[1]);
        let b_norm = norm(b, self.domain_min[2], self.domain_max[2]);

        let rx = r_norm * n_sub_1;
        let gy = g_norm * n_sub_1;
        let bz = b_norm * n_sub_1;

        let r0 = (rx.floor() as usize).min(n - 1);
        let g0 = (gy.floor() as usize).min(n - 1);
        let b0 = (bz.floor() as usize).min(n - 1);

        let r1 = (r0 + 1).min(n - 1);
        let g1 = (g0 + 1).min(n - 1);
        let b1 = (b0 + 1).min(n - 1);

        let fr = rx - r0 as f32;
        let fg = gy - g0 as f32;
        let fb = bz - b0 as f32;

        let idx = |ir: usize, ig: usize, ib: usize| -> usize {
            ib * n * n + ig * n + ir
        };

        let c000 = self.table[idx(r0, g0, b0)];
        let c100 = self.table[idx(r1, g0, b0)];
        let c010 = self.table[idx(r0, g1, b0)];
        let c110 = self.table[idx(r1, g1, b0)];
        let c001 = self.table[idx(r0, g0, b1)];
        let c101 = self.table[idx(r1, g0, b1)];
        let c011 = self.table[idx(r0, g1, b1)];
        let c111 = self.table[idx(r1, g1, b1)];

        // Interpolate along Red
        let c00_r = c000[0] * (1.0 - fr) + c100[0] * fr;
        let c00_g = c000[1] * (1.0 - fr) + c100[1] * fr;
        let c00_b = c000[2] * (1.0 - fr) + c100[2] * fr;

        let c10_r = c010[0] * (1.0 - fr) + c110[0] * fr;
        let c10_g = c010[1] * (1.0 - fr) + c110[1] * fr;
        let c10_b = c010[2] * (1.0 - fr) + c110[2] * fr;

        let c01_r = c001[0] * (1.0 - fr) + c101[0] * fr;
        let c01_g = c001[1] * (1.0 - fr) + c101[1] * fr;
        let c01_b = c001[2] * (1.0 - fr) + c101[2] * fr;

        let c11_r = c011[0] * (1.0 - fr) + c111[0] * fr;
        let c11_g = c011[1] * (1.0 - fr) + c111[1] * fr;
        let c11_b = c011[2] * (1.0 - fr) + c111[2] * fr;

        // Interpolate along Green
        let c0_r = c00_r * (1.0 - fg) + c10_r * fg;
        let c0_g = c00_g * (1.0 - fg) + c10_g * fg;
        let c0_b = c00_b * (1.0 - fg) + c10_b * fg;

        let c1_r = c01_r * (1.0 - fg) + c11_r * fg;
        let c1_g = c01_g * (1.0 - fg) + c11_g * fg;
        let c1_b = c01_b * (1.0 - fg) + c11_b * fg;

        // Interpolate along Blue
        let out_r = c0_r * (1.0 - fb) + c1_r * fb;
        let out_g = c0_g * (1.0 - fb) + c1_g * fb;
        let out_b = c0_b * (1.0 - fb) + c1_b * fb;

        (out_r, out_g, out_b)
    }

    /// Built-in Hollywood Kodak 2383 Film Print Emulation (17^3)
    pub fn kodak_2383() -> Self {
        let mut lut = Self::identity(17);
        for entry in lut.table.iter_mut() {
            let r = entry[0];
            let g = entry[1];
            let b = entry[2];

            // Warm shadow toe, gentle cyan highlight roll-off, film contrast
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let contrast = ((luma - 0.5) * 1.15).tanh() * 0.5 + 0.5;
            let scale = if luma > 0.001 { contrast / luma } else { 1.0 };

            let r_mod = (r * scale * 1.04 + 0.015 * (1.0 - luma)).clamp(0.0, 1.0);
            let g_mod = (g * scale * 0.99 + 0.008 * (1.0 - luma)).clamp(0.0, 1.0);
            let b_mod = (b * scale * 0.93 + 0.035 * luma.powi(2)).clamp(0.0, 1.0);

            *entry = [r_mod, g_mod, b_mod];
        }
        lut
    }

    /// Built-in Teal & Orange Cinema Look (17^3)
    pub fn teal_and_orange() -> Self {
        let mut lut = Self::identity(17);
        for entry in lut.table.iter_mut() {
            let r = entry[0];
            let g = entry[1];
            let b = entry[2];
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;

            // Shadows pushed towards teal, highlights pushed towards warm orange
            let s_weight = (1.0 - luma).powi(2);
            let h_weight = luma.powi(2);

            let r_mod = (r + h_weight * 0.12 - s_weight * 0.05).clamp(0.0, 1.0);
            let g_mod = (g + h_weight * 0.04 + s_weight * 0.03).clamp(0.0, 1.0);
            let b_mod = (b - h_weight * 0.08 + s_weight * 0.14).clamp(0.0, 1.0);

            *entry = [r_mod, g_mod, b_mod];
        }
        lut
    }

    /// Built-in Fuji Eterna 35mm Soft Film Look (17^3)
    pub fn fuji_eterna() -> Self {
        let mut lut = Self::identity(17);
        for entry in lut.table.iter_mut() {
            let r = entry[0];
            let g = entry[1];
            let b = entry[2];
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;

            // Gentle low-contrast cine stock with subdued greens and warm rolloff
            let r_mod = (r * 0.96 + 0.04 * luma).clamp(0.0, 1.0);
            let g_mod = (g * 0.92 + 0.05 * luma).clamp(0.0, 1.0);
            let b_mod = (b * 0.94 + 0.03 * luma).clamp(0.0, 1.0);

            *entry = [r_mod, g_mod, b_mod];
        }
        lut
    }

    /// Built-in Silver Nitrate Monochrome Cinema Look (17^3)
    pub fn silver_nitrate() -> Self {
        let mut lut = Self::identity(17);
        for entry in lut.table.iter_mut() {
            let r = entry[0];
            let g = entry[1];
            let b = entry[2];
            // Spectral panchromatic weighting
            let mono = 0.299 * r + 0.587 * g + 0.114 * b;
            // High-acutance S-curve
            let s_mono = if mono < 0.5 {
                2.0 * mono * mono
            } else {
                1.0 - 2.0 * (1.0 - mono) * (1.0 - mono)
            };
            *entry = [s_mono, s_mono, s_mono];
        }
        lut
    }
}

/// Reads a DaVinci Resolve standard .cube file with strict security boundaries
/// (12 MiB ceiling, symlink rejection via O_NOFOLLOW).
pub fn read_cube_file<P: AsRef<Path>>(path: P) -> Result<Lut3D, String> {
    let p = path.as_ref();

    // Max 12 MiB limit for up to 65^3 cinematic LUT tables
    const MAX_SIZE: usize = 12 * 1024 * 1024;
    let bytes = crate::security::read_secure_file(p, MAX_SIZE).map_err(|e| {
        if e.kind() == std::io::ErrorKind::OutOfMemory {
            format!("LUT file exceeds maximum allowable size ({} MiB)", MAX_SIZE / (1024 * 1024))
        } else if e.raw_os_error() == Some(libc::ELOOP) {
            "Security violation: symlink rejected for LUT file".to_string()
        } else {
            format!("Cannot read LUT file: {}", e)
        }
    })?;
    let reader = BufReader::new(bytes.as_slice());

    let mut size: Option<usize> = None;
    let mut domain_min = [0.0f32; 3];
    let mut domain_max = [1.0f32; 3];
    let mut table = Vec::new();

    for line_res in reader.lines() {
        let line = line_res.map_err(|e| format!("Error reading LUT file: {}", e))?;

        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        if parts[0] == "LUT_1D_SIZE" {
            return Err("1D .cube LUTs (LUT_1D_SIZE) are not supported; expected LUT_3D_SIZE".to_string());
        } else if parts[0] == "LUT_3D_SIZE" {
            if size.is_some() {
                return Err("Duplicate LUT_3D_SIZE header in .cube file".to_string());
            }
            if parts.len() != 2 {
                return Err("Invalid LUT_3D_SIZE header in .cube file".to_string());
            }
            let s: usize = parts[1].parse().map_err(|_| "Invalid LUT_3D_SIZE".to_string())?;
            if !(2..=65).contains(&s) {
                return Err("LUT_3D_SIZE must be between 2 and 65".to_string());
            }
            size = Some(s);
            table.reserve(s * s * s);
        } else if parts[0] == "TITLE" {
            continue;
        } else if parts[0] == "DOMAIN_MIN" {
            if parts.len() != 4 {
                return Err("Invalid DOMAIN_MIN header in .cube file".to_string());
            }
            for (slot, tok) in domain_min.iter_mut().zip(&parts[1..4]) {
                let v: f32 = tok
                    .parse()
                    .map_err(|_| "Invalid float in DOMAIN_MIN header".to_string())?;
                if !v.is_finite() {
                    return Err("Non-finite float detected in DOMAIN_MIN header".to_string());
                }
                *slot = v;
            }
        } else if parts[0] == "DOMAIN_MAX" {
            if parts.len() != 4 {
                return Err("Invalid DOMAIN_MAX header in .cube file".to_string());
            }
            for (slot, tok) in domain_max.iter_mut().zip(&parts[1..4]) {
                let v: f32 = tok
                    .parse()
                    .map_err(|_| "Invalid float in DOMAIN_MAX header".to_string())?;
                if !v.is_finite() {
                    return Err("Non-finite float detected in DOMAIN_MAX header".to_string());
                }
                *slot = v;
            }
        } else if parts.len() == 3 {
            let r: f32 = parts[0]
                .parse()
                .map_err(|_| format!("Malformed numeric row in .cube file: '{trimmed}'"))?;
            let g: f32 = parts[1]
                .parse()
                .map_err(|_| format!("Malformed numeric row in .cube file: '{trimmed}'"))?;
            let b: f32 = parts[2]
                .parse()
                .map_err(|_| format!("Malformed numeric row in .cube file: '{trimmed}'"))?;
            if r.is_finite() && g.is_finite() && b.is_finite() {
                if table.len() >= 65 * 65 * 65 {
                    return Err("LUT table exceeds maximum 65^3 entries".to_string());
                }
                table.push([r, g, b]);
            } else {
                return Err("Non-finite float detected in LUT file".to_string());
            }
        } else {
            return Err(format!("Malformed line in .cube file: '{trimmed}'"));
        }
    }

    let lut_size = size.ok_or_else(|| "Missing LUT_3D_SIZE header in .cube file".to_string())?;
    let expected_elements = lut_size * lut_size * lut_size;
    if table.len() != expected_elements {
        return Err(format!(
            "LUT table size mismatch: expected {} entries, got {}",
            expected_elements,
            table.len()
        ));
    }

    // Mathematical stability: ensure finite non-degenerate domain intervals
    for (&lo, &hi) in domain_min.iter().zip(domain_max.iter()) {
        let span = hi - lo;
        if !(lo.is_finite() && hi.is_finite() && span.is_finite() && span > 0.0) {
            return Err(format!(
                "Invalid LUT domain range: max ({hi}) must be finite and greater than min ({lo})"
            ));
        }
    }

    Ok(Lut3D {
        size: lut_size,
        domain_min,
        domain_max,
        table,
    })
}

/// Applies 3D LUT to a single pixel with mix intensity
#[inline(always)]
pub fn apply_lut_pixel(
    r: f32,
    g: f32,
    b: f32,
    lut: &Lut3D,
    intensity: f32,
) -> (f32, f32, f32) {
    if !intensity.is_finite() || intensity <= 0.001 {
        return (r, g, b);
    }
    let intensity = intensity.clamp(0.0, 1.0);

    let (lut_r, lut_g, lut_b) = lut.sample(r, g, b);
    if intensity >= 0.999 {
        (lut_r, lut_g, lut_b)
    } else {
        (
            r * (1.0 - intensity) + lut_r * intensity,
            g * (1.0 - intensity) + lut_g * intensity,
            b * (1.0 - intensity) + lut_b * intensity,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_cube_file_rejects_symlinks_and_parses_valid_lut() {
        let dir = std::env::temp_dir().join(format!("omastudio_lut_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let real = dir.join("valid.cube");
        let content = "\
LUT_3D_SIZE 2
0.0 0.0 0.0
1.0 0.0 0.0
0.0 1.0 0.0
1.0 1.0 0.0
0.0 0.0 1.0
1.0 0.0 1.0
0.0 1.0 1.0
1.0 1.0 1.0
";
        std::fs::write(&real, content).unwrap();
        let lut = read_cube_file(&real).expect("valid 2x2x2 cube must parse");
        assert_eq!(lut.size, 2);
        assert_eq!(lut.table.len(), 8);

        let link = dir.join("link.cube");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = read_cube_file(&link).expect_err("symlink cube must be rejected");
        assert!(err.contains("symlink"), "unexpected error: {err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_cube_file_rejects_nan_inf_and_overflowing_domains() {
        let dir = std::env::temp_dir().join(format!("omastudio_lut_nan_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let body = "\
0.0 0.0 0.0
1.0 0.0 0.0
0.0 1.0 0.0
1.0 1.0 0.0
0.0 0.0 1.0
1.0 0.0 1.0
0.0 1.0 1.0
1.0 1.0 1.0
";
        let cases = [
            ("nan_min.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MIN NaN 0.0 0.0\n{body}")),
            ("inf_max.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MAX 1.0 inf 1.0\n{body}")),
            ("short_min.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MIN 0.0\n{body}")),
            ("bad_min.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MIN bad 0.0 0.0\n{body}")),
            ("equal_domain.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MIN 0.5 0.0 0.0\nDOMAIN_MAX 0.5 1.0 1.0\n{body}")),
            ("overflow_span.cube", format!("LUT_3D_SIZE 2\nDOMAIN_MIN -3.4e38 0.0 0.0\nDOMAIN_MAX 3.4e38 1.0 1.0\n{body}")),
            ("nan_row.cube", "LUT_3D_SIZE 2\nNaN 0.0 0.0\n1.0 0.0 0.0\n0.0 1.0 0.0\n1.0 1.0 0.0\n0.0 0.0 1.0\n1.0 0.0 1.0\n0.0 1.0 1.0\n1.0 1.0 1.0\n".to_string()),
        ];

        for (name, content) in cases {
            let p = dir.join(name);
            std::fs::write(&p, content).unwrap();
            assert!(read_cube_file(&p).is_err(), "{name} must be rejected");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sample_and_apply_lut_pixel_handle_non_finite_inputs() {
        let lut = Lut3D::identity(2);
        let (r, g, b) = lut.sample(f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
        assert_eq!((r, g, b), (0.0, 1.0, 0.0));

        let bad_domain = Lut3D {
            size: 2,
            domain_min: [f32::NAN; 3],
            domain_max: [1.0; 3],
            table: lut.table.clone(),
        };
        let (r2, g2, b2) = bad_domain.sample(0.25, 0.5, 0.75);
        assert!(r2.is_finite() && g2.is_finite() && b2.is_finite());

        let empty_lut = Lut3D { size: 0, domain_min: [0.0; 3], domain_max: [1.0; 3], table: vec![] };
        assert_eq!(empty_lut.sample(0.5, f32::NAN, 0.25), (0.5, 0.0, 0.25));

        assert_eq!(apply_lut_pixel(0.5, 0.5, 0.5, &lut, f32::NAN), (0.5, 0.5, 0.5));
        assert_eq!(apply_lut_pixel(0.5, 0.5, 0.5, &lut, f32::INFINITY), (0.5, 0.5, 0.5));
    }
}
