#![allow(clippy::excessive_precision)]
/// Calculates RGB multipliers for a given color temperature in Kelvin (2000K - 12000K)
/// and Tint (-100 to +100)
pub fn kelvin_to_rgb_multipliers(kelvin: f32, tint: f32) -> (f32, f32, f32) {
    let kelvin = if kelvin.is_finite() { kelvin } else { 5500.0 };
    let tint = if tint.is_finite() { tint.clamp(-100.0, 100.0) } else { 0.0 };
    let temp = (kelvin / 100.0).clamp(20.0, 120.0);

    // Tanner-Helland Planckian approximation
    let red = if temp <= 66.0 {
        255.0
    } else {
        let r = temp - 60.0;
        329.698727446 * r.powf(-0.1332047592)
    };

    let green = if temp <= 66.0 {
        let g = temp;
        99.4708025861 * g.ln() - 161.1195681661
    } else {
        let g = temp - 60.0;
        288.1221695283 * g.powf(-0.0755148492)
    };

    let blue = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        let b = temp - 10.0;
        138.5177312231 * b.ln() - 305.0447927307
    };

    // Reference neutral Daylight (5500K - default neutral Recipe setting)
    let ref_r = 255.0;
    let ref_g = 237.5;
    let ref_b = 222.2;

    let mut mul_r = (ref_r / red.max(1.0)).clamp(0.4, 2.8);
    let mut mul_g = (ref_g / green.max(1.0)).clamp(0.4, 2.5);
    let mut mul_b = (ref_b / blue.max(1.0)).clamp(0.4, 3.2);

    // Apply Tint: positive = magenta (boost R & B, reduce G), negative = green
    let tint_factor = tint / 100.0;
    mul_g *= 1.0 - (tint_factor * 0.25);
    mul_r *= 1.0 + (tint_factor * 0.12);
    mul_b *= 1.0 + (tint_factor * 0.12);

    (mul_r, mul_g, mul_b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_inf_and_extreme_tint_yield_strictly_positive_finite_multipliers() {
        for (k, t) in [
            (f32::NAN, 1000.0),
            (f32::INFINITY, f32::NAN),
            (f32::NEG_INFINITY, f32::NEG_INFINITY),
            (5500.0, 500.0),
            (5500.0, -1000.0),
            (f32::NAN, f32::NAN),
        ] {
            let (r, g, b) = kelvin_to_rgb_multipliers(k, t);
            assert!(
                r.is_finite() && r > 0.0 && g.is_finite() && g > 0.0 && b.is_finite() && b > 0.0,
                "invalid multipliers for ({k}, {t}): ({r}, {g}, {b})"
            );
        }
        assert_eq!(kelvin_to_rgb_multipliers(f32::NAN, f32::NAN), kelvin_to_rgb_multipliers(5500.0, 0.0));
        assert_eq!(kelvin_to_rgb_multipliers(5500.0, 500.0), kelvin_to_rgb_multipliers(5500.0, 100.0));
        assert_eq!(kelvin_to_rgb_multipliers(5500.0, -1000.0), kelvin_to_rgb_multipliers(5500.0, -100.0));
    }
}
