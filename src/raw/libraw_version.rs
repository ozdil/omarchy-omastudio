//! Pure LibRaw pkg-config version parsing and build policy evaluation.
//! Shared by `build.rs` (via `#[path = "src/raw/libraw_version.rs"]`) and
//! unit-tested via `#[cfg(test)] mod libraw_version;` in `src/raw/mod.rs`.

pub const RECOMMENDED_MIN_LIBRAW: (u32, u32, u32) = (0, 22, 4);

pub fn env_flag_enabled(val: Option<&str>) -> bool {
    val.is_some_and(|raw| {
        let v = raw.trim();
        v == "1" || v.eq_ignore_ascii_case("true")
    })
}

pub fn min_libraw_version(allow_legacy: bool) -> &'static str {
    if allow_legacy { "0.20" } else { "0.22" }
}

/// Parses pkg-config version strings like `"0.21.2"`, `"0.22.0-Beta1"`, `"0.22.4"`,
/// `"0.22.4+arch1"`, `"0.22"` into `(major, minor, patch, is_prerelease)`.
pub fn parse_libraw_version(version: &str) -> Option<(u32, u32, u32, bool)> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_build = match trimmed.split_once('+') {
        Some((core, build)) => {
            if build.is_empty() {
                return None;
            }
            core
        }
        None => trimmed,
    };
    let (core, is_prerelease) = match without_build.split_once('-') {
        Some((c, pre)) => {
            if pre.is_empty() {
                return None;
            }
            (c, true)
        }
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: u32 = match parts.next() {
        Some(p) => p.parse().ok()?,
        None => 0,
    };
    if parts.any(|extra| extra.parse::<u32>().is_err()) {
        return None;
    }
    Some((major, minor, patch, is_prerelease))
}

/// True when `version` is `< 0.22.4` (including pre-releases of `0.22.4` and malformed strings).
pub fn version_needs_cve_warning(version: &str) -> bool {
    match parse_libraw_version(version) {
        Some((maj, min, pat, is_pre)) => {
            let ver = (maj, min, pat);
            ver < RECOMMENDED_MIN_LIBRAW || (ver == RECOMMENDED_MIN_LIBRAW && is_pre)
        }
        None => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibRawPolicyDecision {
    pub warnings: Vec<String>,
}

pub fn evaluate_libraw_selection(
    version: &str,
    is_reentrant: bool,
    allow_non_reentrant: bool,
    allow_legacy: bool,
) -> Result<LibRawPolicyDecision, String> {
    let mut warnings = Vec::new();
    if !is_reentrant {
        if !allow_non_reentrant {
            return Err(
                "Non-reentrant libraw is disallowed by default; install libraw_r or set \
                 OMASTUDIO_ALLOW_NON_REENTRANT_LIBRAW=1 to opt in explicitly"
                    .to_string(),
            );
        }
        warnings.push(format!(
            "Building against non-reentrant libraw {version} (OMASTUDIO_ALLOW_NON_REENTRANT_LIBRAW=1); \
             concurrent RAW decoding requires libraw_r for thread safety"
        ));
    }
    if version_needs_cve_warning(version) {
        let kind = if allow_legacy
            && parse_libraw_version(version).is_some_and(|(maj, min, _, _)| (maj, min) < (0, 22))
        {
            "legacy LibRaw"
        } else {
            "LibRaw"
        };
        warnings.push(format!(
            "Building against {kind} {version} (recommended >= 0.22.4 for CVE-2026-135177 and modern camera support)"
        ));
    }
    Ok(LibRawPolicyDecision { warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_malformed_pkg_config_versions() {
        assert_eq!(parse_libraw_version("0.21.2"), Some((0, 21, 2, false)));
        assert_eq!(parse_libraw_version("0.22"), Some((0, 22, 0, false)));
        assert_eq!(parse_libraw_version("0.22.0-Beta1"), Some((0, 22, 0, true)));
        assert_eq!(parse_libraw_version("0.22.3"), Some((0, 22, 3, false)));
        assert_eq!(parse_libraw_version("0.22.4"), Some((0, 22, 4, false)));
        assert_eq!(parse_libraw_version("0.22.4+arch1"), Some((0, 22, 4, false)));
        assert_eq!(parse_libraw_version("0.22.4-rc1"), Some((0, 22, 4, true)));
        assert_eq!(parse_libraw_version("0.23.0"), Some((0, 23, 0, false)));
        assert_eq!(parse_libraw_version("1.0.0"), Some((1, 0, 0, false)));
        assert_eq!(parse_libraw_version(""), None);
        assert_eq!(parse_libraw_version("abc"), None);
        assert_eq!(parse_libraw_version("0.22.foo"), None);
        assert_eq!(parse_libraw_version("0.22.4.foo"), None);
        assert_eq!(parse_libraw_version("0.22.4-"), None);
        assert_eq!(parse_libraw_version("0.22.4+"), None);
        assert_eq!(parse_libraw_version("0.22.4-+arch1"), None);
    }

    #[test]
    fn warns_on_all_versions_below_0_22_4_and_not_at_or_above() {
        for v in [
            "0.20.2",
            "0.21.2",
            "0.22.0",
            "0.22.0-Beta1",
            "0.22.3",
            "0.22.4-rc1",
            "0.22.4-",
            "0.22.4+",
            "0.22.4-+arch1",
            "",
            "malformed",
        ] {
            assert!(version_needs_cve_warning(v), "expected CVE warning for {v:?}");
        }
        for v in ["0.22.4", "0.22.4+arch1", "0.22.5", "0.22.10", "0.23.0", "0.23.0-Beta1", "1.0.0"] {
            assert!(!version_needs_cve_warning(v), "unexpected CVE warning for {v:?}");
        }
    }

    #[test]
    fn policy_rejects_non_reentrant_by_default_and_warns_when_opted_in() {
        assert!(evaluate_libraw_selection("0.22.4", false, false, false).is_err());

        let opted_clean = evaluate_libraw_selection("0.22.4", false, true, false).unwrap();
        assert_eq!(opted_clean.warnings.len(), 1);
        assert!(opted_clean.warnings[0].contains("non-reentrant"));

        let opted_old = evaluate_libraw_selection("0.22.3", false, true, false).unwrap();
        assert_eq!(opted_old.warnings.len(), 2);
        assert!(opted_old.warnings[0].contains("non-reentrant"));
        assert!(opted_old.warnings[1].contains("0.22.4"));

        let r_0223 = evaluate_libraw_selection("0.22.3", true, false, false).unwrap();
        assert_eq!(r_0223.warnings.len(), 1);
        assert!(r_0223.warnings[0].contains("CVE-2026-135177"));

        let legacy_0212 = evaluate_libraw_selection("0.21.2", true, false, true).unwrap();
        assert_eq!(legacy_0212.warnings.len(), 1);
        assert!(legacy_0212.warnings[0].contains("legacy LibRaw"));
        assert!(legacy_0212.warnings[0].contains("0.22.4"));

        let modern = evaluate_libraw_selection("0.22.4", true, false, false).unwrap();
        assert!(modern.warnings.is_empty());
    }

    #[test]
    fn env_flag_and_min_version_helpers() {
        for truthy in ["1", "true", "TRUE", " 1 ", " True "] {
            assert!(env_flag_enabled(Some(truthy)));
        }
        for falsy in [Some("0"), Some("false"), Some(""), Some("yes"), None] {
            assert!(!env_flag_enabled(falsy));
        }
        assert_eq!(min_libraw_version(true), "0.20");
        assert_eq!(min_libraw_version(false), "0.22");
    }
}
