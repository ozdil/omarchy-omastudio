//! Interface language: the choice stored in `~/.config/omastudio/language`, else the
//! language picked in Omarchy (Setup > Language, `omarchy language <code>`), else the
//! system locale, matched against the translations compiled into the binary.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Codes of the compiled translations (`app/i18n/qml_<code>.ts`), set by build.rs.
pub const AVAILABLE: &str = env!("OMASTUDIO_LANGUAGES");

const MAX_BYTES: u64 = 64;
const MAX_REGION_BYTES: u64 = 4096;
const MAX_FORMAT_LOCALE_LEN: usize = 64;

pub fn available() -> impl Iterator<Item = &'static str> {
    AVAILABLE.split(',').filter(|c| !c.is_empty())
}

fn config_dir_with(xdg_config_home: Option<&str>, home: &str) -> Option<PathBuf> {
    let dir = crate::host::resolve_xdg_dir(xdg_config_home, home, ".config");
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}

fn config_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    config_dir_with(std::env::var("XDG_CONFIG_HOME").ok().as_deref(), &home)
}

fn config_file() -> Option<PathBuf> {
    Some(config_dir()?.join("omastudio").join("language"))
}

/// Where Omarchy keeps the desktop language: `OMARCHY_LANGUAGE_FILE`, else
/// `$XDG_CONFIG_HOME/omarchy/language` (the same lookup as `omarchy-language`).
pub fn omarchy_file() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("OMARCHY_LANGUAGE_FILE").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    Some(config_dir()?.join("omarchy").join("language"))
}

/// Testable resolver for Omarchy's region formats file:
/// `${XDG_CONFIG_HOME:-$HOME/.config}/uwsm/env.d/51-omarchy-region`.
pub(crate) fn omarchy_region_file_with(xdg_config_home: Option<&str>, home: &str) -> Option<PathBuf> {
    Some(config_dir_with(xdg_config_home, home)?.join("uwsm").join("env.d").join("51-omarchy-region"))
}

/// Where Omarchy keeps region formats (`Setup > Region > Formats`):
/// `${XDG_CONFIG_HOME:-$HOME/.config}/uwsm/env.d/51-omarchy-region`.
pub fn omarchy_region_file() -> Option<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    omarchy_region_file_with(std::env::var("XDG_CONFIG_HOME").ok().as_deref(), &home)
}

/// The language picked in Omarchy, when it has a translation here. The file holds one
/// code from `omarchy language list` ("tr", "pt", "pt-BR", "zh-TW", "no").
pub fn omarchy() -> Option<String> {
    let path = omarchy_file()?;
    let text = read_regular_bounded(&path, MAX_BYTES)?;
    omarchy_code(&text)
}

fn omarchy_code(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let code = text.lines().next()?.trim();
    best_match(code)
}

/// The language the user picked in the application ("" when it follows the system).
pub fn stored() -> String {
    let Some(path) = config_file() else { return String::new() };
    // Regular file of a few bytes; symlinks are rejected via O_NOFOLLOW
    match crate::host::read_private_file_bounded(&path, MAX_BYTES) {
        Ok(text) => best_match(text.trim()).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Stores the user's pick; "" removes it so the system language applies again.
pub fn store(code: &str) -> std::io::Result<()> {
    let Some(path) = config_file() else { return Ok(()) };
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other("refusing to write through a symlink"));
    }
    if code.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    crate::host::write_private_file_atomic(&path, format!("{code}\n").as_bytes())
}

/// The system language: Omarchy's own language setting, which the desktop applies at
/// once while LANG only follows at the next login; else the usual locale variables,
/// else the locale configured in `~/.config/locale.conf` or `/etc/locale.conf`, for
/// sessions started without LANG. The launcher passes the user's own locale as
/// `OMASTUDIO_SYSTEM_LANG`, since it runs the application under a fixed C locale.
pub fn system() -> String {
    if let Some(code) = omarchy() {
        return code;
    }
    let vars = ["OMASTUDIO_SYSTEM_LANG", "LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"];
    for var in vars {
        let Ok(value) = std::env::var(var) else { continue };
        if let Some(code) = from_list(&value) {
            return code;
        }
    }
    let user_conf = config_file().and_then(|f| f.parent().and_then(|d| d.parent()).map(|c| c.join("locale.conf")));
    for path in user_conf.into_iter().chain([PathBuf::from("/etc/locale.conf")]) {
        if let Some(code) = read_locale_conf(&path) {
            return code;
        }
    }
    "en".to_string()
}

/// LANGUAGE is a priority list such as "tr:en"
fn from_list(value: &str) -> Option<String> {
    value.split(':').find_map(best_match)
}

/// Opens `path` without blocking on FIFOs (`O_NONBLOCK`), verifies the open descriptor
/// is a regular file, and reads at most `max_bytes`.
fn read_regular_bounded(path: &Path, max_bytes: u64) -> Option<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// `KEY=value` lines as written by localectl; LANGUAGE, LC_MESSAGES, then LANG.
fn read_locale_conf(path: &Path) -> Option<String> {
    let text = read_regular_bounded(path, 4096)?;
    locale_from_conf(&text)
}

fn locale_from_conf(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines()
            .filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
            .next_back()
            .map(|v| v.trim().trim_matches(['"', '\''].as_ref()).to_string())
    };
    ["LANGUAGE", "LC_MESSAGES", "LANG"].iter().find_map(|k| value(k).and_then(|v| from_list(&v)))
}

/// Regional format locale for dates/times/numbers (`Setup > Region > Formats`):
/// reads Omarchy's `51-omarchy-region` (`LC_TIME`, else `LC_NUMERIC`), then falls
/// back to `OMASTUDIO_FORMAT_LOCALE`, `LC_TIME`, `LC_NUMERIC`, or `""` (use UI language).
#[allow(dead_code)]
pub fn format_locale() -> String {
    format_locale_with_state(false).0
}

/// Resolves the regional format locale along with whether `51-omarchy-region` has
/// governed this session. Once a valid `51-omarchy-region` has been observed, deleting
/// or clearing the file (`omarchy region formats default`) reverts to `""` (UI language)
/// instead of resurrecting stale startup environment variables.
pub(crate) fn format_locale_with_state(saw_region_file: bool) -> (String, bool) {
    let region_path = omarchy_region_file();
    let env_format = std::env::var("OMASTUDIO_FORMAT_LOCALE").ok();
    let env_time = std::env::var("LC_TIME").ok();
    let env_numeric = std::env::var("LC_NUMERIC").ok();
    format_locale_for_refresh(
        region_path.as_deref(),
        saw_region_file,
        env_format.as_deref(),
        env_time.as_deref(),
        env_numeric.as_deref(),
    )
}

pub(crate) fn format_locale_for_refresh(
    region_file: Option<&Path>,
    saw_region_file: bool,
    omastudio_format_locale: Option<&str>,
    lc_time: Option<&str>,
    lc_numeric: Option<&str>,
) -> (String, bool) {
    if let Some(code) = region_file.and_then(read_region_file) {
        return (code, true);
    }
    if saw_region_file {
        return (String::new(), true);
    }
    (env_format_locale(omastudio_format_locale, lc_time, lc_numeric), false)
}

#[allow(dead_code)]
pub(crate) fn format_locale_in(
    region_file: Option<&Path>,
    omastudio_format_locale: Option<&str>,
    lc_time: Option<&str>,
    lc_numeric: Option<&str>,
) -> String {
    format_locale_for_refresh(region_file, false, omastudio_format_locale, lc_time, lc_numeric).0
}

fn env_format_locale(
    omastudio_format_locale: Option<&str>,
    lc_time: Option<&str>,
    lc_numeric: Option<&str>,
) -> String {
    for candidate in [omastudio_format_locale, lc_time, lc_numeric] {
        if let Some(code) = candidate.and_then(normalize_format_locale) {
            return code;
        }
    }
    String::new()
}

fn read_region_file(path: &Path) -> Option<String> {
    let text = crate::host::read_private_file_bounded(path, MAX_REGION_BYTES).ok()?;
    parse_region_env(&text)
}

/// Parses Omarchy's `51-omarchy-region` env.d file (`export LC_TIME=...`, `export LC_NUMERIC=...`,
/// or bare `LC_TIME=...`/`LC_NUMERIC=...`). Uses last-assignment-wins per key and prefers
/// `LC_TIME` over `LC_NUMERIC`.
fn parse_region_env(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lc_time: Option<String> = None;
    let mut lc_numeric: Option<String> = None;
    for line in text.lines() {
        let Some((key, raw_val)) = parse_region_assignment(line) else {
            continue;
        };
        let normalized = extract_env_value(raw_val).and_then(normalize_format_locale);
        match key {
            "LC_TIME" => lc_time = normalized,
            "LC_NUMERIC" => lc_numeric = normalized,
            _ => {}
        }
    }
    lc_time.or(lc_numeric)
}

fn parse_region_assignment(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let rest = if let Some(after_export) = trimmed.strip_prefix("export") {
        let after_ws = after_export.trim_start_matches([' ', '\t']);
        // Require at least one ASCII space/tab after `export` (rejects `exportLC_TIME=...`).
        if after_ws.len() == after_export.len() {
            return None;
        }
        after_ws
    } else {
        trimmed
    };
    let (key, raw_val) = rest.split_once('=')?;
    if !matches!(key, "LC_TIME" | "LC_NUMERIC") {
        return None;
    }
    Some((key, raw_val))
}

fn extract_env_value(raw_val: &str) -> Option<&str> {
    let bytes = raw_val.as_bytes();
    if let Some(&quote @ (b'"' | b'\'')) = bytes.first() {
        let rest = &raw_val[1..];
        let close = rest.find(quote as char)?;
        let val = &rest[..close];
        let tail = &rest[close + 1..];
        let tail_trimmed = tail.trim_start_matches([' ', '\t']);
        if tail_trimmed.is_empty() || (tail_trimmed.starts_with('#') && tail_trimmed.len() < tail.len()) {
            return Some(val);
        }
        return None;
    }
    // Unquoted value: strip inline `# comment` only at pos 0 or when preceded by ASCII space/tab.
    let comment_pos = bytes
        .iter()
        .enumerate()
        .position(|(idx, &b)| b == b'#' && (idx == 0 || matches!(bytes[idx - 1], b' ' | b'\t')));
    let value = match comment_pos {
        Some(pos) => &raw_val[..pos],
        None => raw_val,
    };
    Some(value.trim_end_matches([' ', '\t']))
}

fn is_iso_script(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_iso_region(s: &str) -> bool {
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
        || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
}

fn title_case_ascii(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    out.push(first.to_ascii_uppercase());
    for c in chars {
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Validates and normalizes a POSIX or BCP-47 locale identifier for `QLocale` formatting
/// (`en_GB.UTF-8` -> `en_GB`, `sr-Latn-RS` -> `sr_Latn_RS`, `de_DE.UTF-8@euro` -> `de_DE`).
/// Rejects `C`/`POSIX`, control chars, shell metacharacters, poisoned suffixes, and >64 bytes.
fn normalize_format_locale(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_FORMAT_LOCALE_LEN {
        return None;
    }
    if !raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'@')) {
        return None;
    }
    let before_modifier = if let Some((head, modifier)) = raw.split_once('@') {
        if modifier.is_empty() || !modifier.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
            return None;
        }
        head
    } else {
        raw
    };
    let base = if let Some((head, charset)) = before_modifier.split_once('.') {
        if charset.is_empty() || !charset.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
            return None;
        }
        head
    } else {
        before_modifier
    };
    let parts: Vec<&str> = base.split(['_', '-']).collect();
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let lang_raw = parts[0];
    if lang_raw.eq_ignore_ascii_case("c") || lang_raw.eq_ignore_ascii_case("posix") {
        return None;
    }
    if !(2..=3).contains(&lang_raw.len()) || !lang_raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let lang = lang_raw.to_ascii_lowercase();
    match parts.as_slice() {
        [_] => Some(lang),
        [_, second] => {
            if is_iso_script(second) {
                Some(format!("{lang}_{}", title_case_ascii(second)))
            } else if is_iso_region(second) {
                Some(format!("{lang}_{}", second.to_ascii_uppercase()))
            } else {
                None
            }
        }
        [_, script, region] => {
            if is_iso_script(script) && is_iso_region(region) {
                Some(format!("{lang}_{}_{}", title_case_ascii(script), region.to_ascii_uppercase()))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The language the interface starts in.
pub fn effective() -> String {
    let picked = stored();
    if picked.is_empty() { system() } else { picked }
}

/// Maps a locale name ("tr_TR.UTF-8", "pt-PT", "zh_HK", "tl_PH", "sr-Latn")
/// to an available compiled translation.
pub fn best_match(locale: &str) -> Option<String> {
    let name = locale.trim().split(['.', '@']).next().unwrap_or("").replace('-', "_");
    let mut parts = name.split('_');
    let raw_lang = parts.next().unwrap_or("").to_ascii_lowercase();
    if raw_lang.is_empty()
        || raw_lang == "c"
        || raw_lang == "posix"
        || !raw_lang.chars().all(|c| c.is_ascii_lowercase())
    {
        return None;
    }
    // Omarchy names Norwegian Bokmål "no"; Tagalog ("tl") maps to Filipino ("fil").
    let lang = match raw_lang.as_str() {
        "no" => "nb",
        "tl" => "fil",
        other => other,
    };
    let rest: Vec<String> = parts.map(|p| p.to_ascii_uppercase()).collect();
    // Skip optional 4-letter ISO 15924 script subtag (e.g. "pt-Latn-BR" -> region "BR").
    let region = match rest.as_slice() {
        [first, second, ..] if first.len() == 4 && first.bytes().all(|b| b.is_ascii_alphabetic()) => second.as_str(),
        [first, ..] => first.as_str(),
        [] => "",
    };
    let exact = if region.is_empty() { lang.to_string() } else { format!("{lang}_{region}") };
    if let Some(code) = available().find(|c| *c == exact) {
        return Some(code.to_string());
    }
    // Traditional Chinese for Hong Kong, Macau, Taiwan, or Hant script; Simplified otherwise.
    if lang == "zh" {
        let traditional = rest.iter().any(|p| matches!(p.as_str(), "TW" | "HK" | "MO" | "HANT"));
        let want = if traditional { "zh_TW" } else { "zh_CN" };
        return available().find(|c| *c == want).map(str::to_string);
    }
    if let Some(code) = available().find(|c| *c == lang) {
        return Some(code.to_string());
    }
    // Another region of the same language when no base catalog exists.
    available().find(|c| c.split('_').next() == Some(lang)).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_locale_names() {
        assert_eq!(best_match("tr_TR.UTF-8").as_deref(), Some("tr"));
        assert_eq!(best_match(" tr ").as_deref(), Some("tr"));
        assert_eq!(best_match("en_US.UTF-8").as_deref(), Some("en"));
        assert_eq!(best_match("de-AT").as_deref(), Some("de"));
        assert_eq!(best_match("pt").as_deref(), Some("pt"));
        assert_eq!(best_match("pt_PT").as_deref(), Some("pt"));
        assert_eq!(best_match("pt-PT").as_deref(), Some("pt"));
        assert_eq!(best_match("pt_PT.UTF-8").as_deref(), Some("pt"));
        assert_eq!(best_match("pt_BR").as_deref(), Some("pt_BR"));
        assert_eq!(best_match("pt-BR").as_deref(), Some("pt_BR"));
        assert_eq!(best_match("pt_BR.UTF-8").as_deref(), Some("pt_BR"));
        assert_eq!(best_match("pt-Latn-BR").as_deref(), Some("pt_BR"));
        assert_eq!(best_match("zh_HK.UTF-8").as_deref(), Some("zh_TW"));
        assert_eq!(best_match("zh_SG").as_deref(), Some("zh_CN"));
        assert_eq!(best_match("C.UTF-8"), None);
        assert_eq!(best_match("POSIX"), None);
        assert_eq!(best_match(""), None);
        assert_eq!(best_match("xx_YY"), None);
    }

    #[test]
    fn reads_locale_conf() {
        assert_eq!(locale_from_conf("LANG=tr_TR.UTF-8\nLC_TIME=en_GB.UTF-8\n").as_deref(), Some("tr"));
        assert_eq!(locale_from_conf("LANG=\"de_DE.UTF-8\"\nLC_MESSAGES=fr_FR.UTF-8\n").as_deref(), Some("fr"));
        assert_eq!(locale_from_conf("LANG=C.UTF-8\n"), None);
        assert_eq!(locale_from_conf("# nothing\n"), None);
    }

    #[test]
    fn reads_omarchy_language_codes() {
        assert_eq!(omarchy_code("tr\n").as_deref(), Some("tr"));
        assert_eq!(omarchy_code("pt-BR").as_deref(), Some("pt_BR"));
        assert_eq!(omarchy_code("pt\n").as_deref(), Some("pt"));
        assert_eq!(omarchy_code("zh-TW\n").as_deref(), Some("zh_TW"));
        assert_eq!(omarchy_code("es-MX").as_deref(), Some("es"));
        assert_eq!(omarchy_code("no").as_deref(), Some("nb"));
        assert_eq!(omarchy_code("sw").as_deref(), Some("sw"));
        assert_eq!(omarchy_code(""), None);
        assert_eq!(omarchy_code("xx"), None);
    }

    #[test]
    fn english_is_always_available() {
        assert!(available().any(|c| c == "en"));
    }

    #[test]
    fn all_fifty_omarchy_v46_codes_resolve() {
        assert_eq!(available().count(), 50);
        let upstream_codes = [
            ("ar", "ar"),
            ("bg", "bg"),
            ("bn", "bn"),
            ("ca", "ca"),
            ("cs", "cs"),
            ("da", "da"),
            ("de", "de"),
            ("el", "el"),
            ("en", "en"),
            ("es-MX", "es"),
            ("et", "et"),
            ("fa", "fa"),
            ("fi", "fi"),
            ("fil", "fil"),
            ("fr", "fr"),
            ("ga", "ga"),
            ("he", "he"),
            ("hi", "hi"),
            ("hr", "hr"),
            ("hu", "hu"),
            ("id", "id"),
            ("is", "is"),
            ("it", "it"),
            ("ja", "ja"),
            ("ko", "ko"),
            ("lt", "lt"),
            ("lv", "lv"),
            ("ms", "ms"),
            ("nl", "nl"),
            ("no", "nb"),
            ("pl", "pl"),
            ("pt", "pt"),
            ("pt-BR", "pt_BR"),
            ("ro", "ro"),
            ("ru", "ru"),
            ("si", "si"),
            ("sk", "sk"),
            ("sl", "sl"),
            ("sr", "sr"),
            ("sv", "sv"),
            ("sw", "sw"),
            ("ta", "ta"),
            ("th", "th"),
            ("tr", "tr"),
            ("uk", "uk"),
            ("ur", "ur"),
            ("uz", "uz"),
            ("vi", "vi"),
            ("zh-CN", "zh_CN"),
            ("zh-TW", "zh_TW"),
        ];
        assert_eq!(upstream_codes.len(), 50);
        for (omarchy_in, expected) in upstream_codes {
            assert_eq!(
                omarchy_code(&format!("{omarchy_in}\n")).as_deref(),
                Some(expected),
                "omarchy_code({omarchy_in:?}) mismatch"
            );
            assert_eq!(best_match(omarchy_in).as_deref(), Some(expected), "best_match({omarchy_in:?}) mismatch");
        }
        for unknown in ["xx", "xx_YY", "", "   ", "C", "C.UTF-8", "POSIX"] {
            assert_eq!(omarchy_code(unknown), None, "omarchy_code({unknown:?}) should be None");
            assert_eq!(best_match(unknown), None, "best_match({unknown:?}) should be None");
        }
    }

    #[test]
    fn matches_tagalog_serbian_urdu_norwegian_chinese_variants() {
        for tagalog in ["tl", "tl_PH", "tl-PH", "tl_PH.UTF-8", "fil", "fil_PH", "fil-PH"] {
            assert_eq!(best_match(tagalog).as_deref(), Some("fil"), "tagalog/filipino variant {tagalog:?}");
        }
        for norwegian in ["no", "no_NO", "no-NO", "no_NO.UTF-8", "nb", "nb_NO"] {
            assert_eq!(best_match(norwegian).as_deref(), Some("nb"), "norwegian variant {norwegian:?}");
        }
        for serbian in [
            "sr",
            "sr_RS",
            "sr_RS.UTF-8",
            "sr-Cyrl",
            "sr-Latn",
            "sr-Cyrl-RS",
            "sr-Latn-RS",
            "sr_RS@latin",
            "sr_RS.UTF-8@latin",
        ] {
            assert_eq!(best_match(serbian).as_deref(), Some("sr"), "serbian variant {serbian:?}");
        }
        for urdu in ["ur", "ur_PK", "ur-PK", "ur_PK.UTF-8"] {
            assert_eq!(best_match(urdu).as_deref(), Some("ur"), "urdu variant {urdu:?}");
        }
        for zh_tw in ["zh-TW", "zh_TW", "zh_HK.UTF-8", "zh_MO", "zh-Hant", "zh-hant-tw", "zh-HANT-HK"] {
            assert_eq!(best_match(zh_tw).as_deref(), Some("zh_TW"), "zh_TW variant {zh_tw:?}");
        }
        for zh_cn in ["zh-CN", "zh_CN", "zh-Hans-CN", "zh_SG", "zh"] {
            assert_eq!(best_match(zh_cn).as_deref(), Some("zh_CN"), "zh_CN variant {zh_cn:?}");
        }
    }

    #[test]
    fn normalizes_format_locales_and_rejects_malicious_inputs() {
        for (raw, expected) in [
            ("en_US.UTF-8", "en_US"),
            ("en_GB.UTF-8", "en_GB"),
            ("en_DK.UTF-8", "en_DK"),
            ("en_IE.UTF-8", "en_IE"),
            ("en_AU.UTF-8", "en_AU"),
            ("en_CA.UTF-8", "en_CA"),
            ("en_GB.utf8", "en_GB"),
            ("de_DE@euro", "de_DE"),
            ("sr_RS@latin", "sr_RS"),
            ("de_DE.UTF-8@euro", "de_DE"),
            ("en-GB", "en_GB"),
            ("sr-Latn-RS", "sr_Latn_RS"),
            ("sr-LATN-rs", "sr_Latn_RS"),
            ("es-419", "es_419"),
            ("ca-AD", "ca_AD"),
            ("ta-LK", "ta_LK"),
            ("fil-PH", "fil_PH"),
            ("pt-PT", "pt_PT"),
            ("ur-PK", "ur_PK"),
            ("uz-UZ", "uz_UZ"),
            ("pt", "pt"),
            ("sr-Cyrl", "sr_Cyrl"),
        ] {
            assert_eq!(normalize_format_locale(raw).as_deref(), Some(expected), "failed for {raw:?}");
        }

        let overlong = format!("en_GB.{}", "A".repeat(60));
        assert!(overlong.len() > MAX_FORMAT_LOCALE_LEN);
        assert_eq!(normalize_format_locale(&overlong), None);

        for rejected in [
            "",
            "C",
            "c",
            "C.UTF-8",
            "POSIX",
            "POSIX.UTF-8",
            "en_GB\0",
            "en_GB\n",
            "en_GB\r",
            "en_GB\t",
            " en_GB",
            "en_GB ",
            "en_GB;id",
            "en_GB|id",
            "en_GB&id",
            "en_GB>out",
            "en_GB<in",
            "$(id)",
            "`id`",
            "en_GB/etc",
            "en_GB\\etc",
            "en_GB.$(id)",
            "en_GB@euro;id",
            "de_DE@euro.UTF-8",
            "en_GB.",
            "en_GB@",
            "en_GB.UTF.8",
            "en_GB@a@b",
            "en__GB",
            "en--GB",
            "_en_GB",
            "en_GB_",
            "a_BB",
            "abcd_EF",
            "en_US_GB",
            "en_Latn_US_extra",
            "en_12",
            "en_USA",
        ] {
            assert_eq!(normalize_format_locale(rejected), None, "should reject {rejected:?}");
        }
    }

    #[test]
    fn parses_51_omarchy_region_env_format() {
        let upstream = "\
# How dates, times, numbers and units are written, set by omarchy-region-formats (Setup > Region > Formats).
export LC_TIME=en_GB.UTF-8
export LC_NUMERIC=en_GB.UTF-8
export LC_MONETARY=en_GB.UTF-8
export LC_MEASUREMENT=en_GB.UTF-8
export LC_PAPER=en_GB.UTF-8
";
        assert_eq!(parse_region_env(upstream).as_deref(), Some("en_GB"));

        // UTF-8 BOM, CRLF, tabs, quotes, inline comments.
        assert_eq!(parse_region_env("\u{feff}export\tLC_TIME=\"en_DK.UTF-8\" # Danish\r\n").as_deref(), Some("en_DK"));
        assert_eq!(parse_region_env("LC_TIME='de_DE.UTF-8@euro'  # comment\n").as_deref(), Some("de_DE"));
        assert_eq!(parse_region_env("LC_TIME=tr_TR.UTF-8   # trailing comment\n").as_deref(), Some("tr_TR"));

        // LC_TIME preferred over LC_NUMERIC; falls back to LC_NUMERIC when LC_TIME missing/empty/C.
        assert_eq!(parse_region_env("export LC_NUMERIC=de_DE.UTF-8\nexport LC_TIME=en_GB.UTF-8\n").as_deref(), Some("en_GB"));
        assert_eq!(parse_region_env("export LC_NUMERIC=fr_FR.UTF-8\n").as_deref(), Some("fr_FR"));
        assert_eq!(parse_region_env("export LC_TIME=\"\"\nexport LC_NUMERIC=en_AU.UTF-8\n").as_deref(), Some("en_AU"));
        assert_eq!(parse_region_env("export LC_TIME=C.UTF-8\nexport LC_NUMERIC=en_CA.UTF-8\n").as_deref(), Some("en_CA"));

        // Last-assignment-wins (later empty/invalid overrides earlier valid assignment).
        assert_eq!(
            parse_region_env("export LC_TIME=en_US.UTF-8\nexport LC_TIME=en_IE.UTF-8\n").as_deref(),
            Some("en_IE")
        );
        assert_eq!(parse_region_env("export LC_TIME=en_US.UTF-8\nexport LC_TIME=\"\"\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=en_US.UTF-8\nexport LC_TIME=\n"), None);

        // Reject malformed export syntax, mismatched quotes, and trailing junk after quote.
        assert_eq!(parse_region_env("exportLC_TIME=en_GB.UTF-8\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=\"en_GB.UTF-8'\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=\"en_GB.UTF-8\";id\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=\"en_GB.UTF-8\" extra\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=\"en_GB.UTF-8\"#junk\n"), None);
        assert_eq!(parse_region_env("export LC_TIME=en_GB.UTF-8#junk\n"), None);
        assert_eq!(parse_region_env("# only comments\nexport LC_PAPER=en_GB.UTF-8\n"), None);
    }

    #[test]
    fn format_locale_in_precedence_and_security() {
        let base = std::env::temp_dir().join(format!("omastudio-region-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let region = base.join("51-omarchy-region");
        std::fs::write(&region, "export LC_TIME=en_GB.UTF-8\nexport LC_NUMERIC=de_DE.UTF-8\n").unwrap();

        // Precedence: 51-omarchy-region > OMASTUDIO_FORMAT_LOCALE > LC_TIME > LC_NUMERIC > "".
        assert_eq!(
            format_locale_in(Some(&region), Some("fr_FR.UTF-8"), Some("es_ES.UTF-8"), Some("it_IT.UTF-8")),
            "en_GB"
        );
        let missing = base.join("missing");
        assert_eq!(
            format_locale_in(Some(&missing), Some("fr_FR.UTF-8"), Some("es_ES.UTF-8"), Some("it_IT.UTF-8")),
            "fr_FR"
        );
        assert_eq!(format_locale_in(Some(&missing), Some("C.UTF-8"), Some("es_ES.UTF-8"), Some("it_IT.UTF-8")), "es_ES");
        assert_eq!(format_locale_in(Some(&missing), Some("en_GB;id"), None, Some("it_IT.UTF-8")), "it_IT");
        assert_eq!(format_locale_in(None, None, Some("POSIX"), Some("C")), "");

        // Symlink rejection (ELOOP — must never read target).
        let link = base.join("symlink-region");
        std::os::unix::fs::symlink(&region, &link).unwrap();
        assert_eq!(format_locale_in(Some(&link), Some("ja_JP.UTF-8"), None, None), "ja_JP");
        assert_eq!(format_locale_in(Some(&link), None, None, None), "");

        // FIFO rejection (O_NONBLOCK — returns immediately without hanging).
        let fifo = base.join("fifo-region");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: `c_fifo` is a valid NUL-terminated C string path inside our private test dir.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(format_locale_in(Some(&fifo), Some("ko_KR.UTF-8"), None, None), "ko_KR");

        // Directory rejection.
        assert_eq!(format_locale_in(Some(&base), Some("sv_SE.UTF-8"), None, None), "sv_SE");

        // Parent traversal (`..`) rejection.
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let traversal = sub.join("../51-omarchy-region");
        assert_eq!(format_locale_in(Some(&traversal), Some("nb_NO.UTF-8"), None, None), "nb_NO");

        // Oversized (> 4096 bytes) rejection.
        let huge = base.join("huge-region");
        let mut big = String::from("export LC_TIME=de_DE.UTF-8\n# ");
        big.push_str(&"x".repeat(MAX_REGION_BYTES as usize));
        std::fs::write(&huge, big).unwrap();
        assert_eq!(format_locale_in(Some(&huge), Some("pl_PL.UTF-8"), None, None), "pl_PL");

        // Malformed / injection content rejection.
        let evil = base.join("evil-region");
        std::fs::write(&evil, "export LC_TIME=en_GB.$(id)\nexport LC_NUMERIC=\"fr_FR\";id\n").unwrap();
        assert_eq!(format_locale_in(Some(&evil), Some("fi_FI.UTF-8"), None, None), "fi_FI");

        // Invalid UTF-8 file rejection.
        let bad_utf8 = base.join("bad-utf8-region");
        std::fs::write(&bad_utf8, [0xffu8, 0xfe, 0x00]).unwrap();
        assert_eq!(format_locale_in(Some(&bad_utf8), Some("da_DK.UTF-8"), None, None), "da_DK");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn format_locale_for_refresh_handles_live_deletion_and_env_fallback_lifecycle() {
        let base = std::env::temp_dir().join(format!("omastudio-region-refresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let region = base.join("51-omarchy-region");
        let stale_env = Some("en_GB.UTF-8");

        // 1. Omarchy session: startup with 51-omarchy-region + matching launch env ->
        // edit -> delete (`omarchy region formats default`) -> recreate -> delete again.
        std::fs::write(&region, "export LC_TIME=en_GB.UTF-8\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&region), false, stale_env, stale_env, stale_env);
        assert_eq!((loc.as_str(), saw), ("en_GB", true));

        std::fs::write(&region, "export LC_TIME=en_DK.UTF-8\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&region), saw, stale_env, stale_env, stale_env);
        assert_eq!((loc.as_str(), saw), ("en_DK", true));

        std::fs::remove_file(&region).unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&region), saw, stale_env, stale_env, stale_env);
        assert_eq!((loc.as_str(), saw), ("", true));

        std::fs::write(&region, "export LC_TIME=de_DE.UTF-8\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&region), saw, stale_env, stale_env, stale_env);
        assert_eq!((loc.as_str(), saw), ("de_DE", true));

        std::fs::remove_file(&region).unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&region), saw, stale_env, stale_env, stale_env);
        assert_eq!((loc.as_str(), saw), ("", true));

        // 2. Non-Omarchy session: startup without 51-omarchy-region honors env fallback,
        // keeps env across refreshes while missing, then hands off when file is created/deleted.
        let non_omarchy = base.join("non-omarchy-region");
        let (loc, saw) = format_locale_for_refresh(Some(&non_omarchy), false, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("en_GB", false));

        let (loc, saw) = format_locale_for_refresh(Some(&non_omarchy), saw, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("en_GB", false));

        std::fs::write(&non_omarchy, "export LC_TIME=fr_FR.UTF-8\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&non_omarchy), saw, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("fr_FR", true));

        std::fs::remove_file(&non_omarchy).unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&non_omarchy), saw, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("", true));

        // 3. Clearing an active 51-omarchy-region to empty LC_TIME must revert to "" (no stale env).
        let cleared = base.join("cleared-region");
        std::fs::write(&cleared, "export LC_TIME=en_GB.UTF-8\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&cleared), false, stale_env, stale_env, None);
        assert_eq!((loc.as_str(), saw), ("en_GB", true));

        std::fs::write(&cleared, "export LC_TIME=\"\"\n").unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&cleared), saw, stale_env, stale_env, None);
        assert_eq!((loc.as_str(), saw), ("", true));

        // 4. Startup with symlink or FIFO keeps saw_region_file = false and falls back safely to env.
        let real_target = base.join("real-target");
        std::fs::write(&real_target, "export LC_TIME=pt_PT.UTF-8\n").unwrap();
        let link = base.join("symlink-region");
        std::os::unix::fs::symlink(&real_target, &link).unwrap();
        let (loc, saw) = format_locale_for_refresh(Some(&link), false, Some("ja_JP.UTF-8"), None, None);
        assert_eq!((loc.as_str(), saw), ("ja_JP", false));

        let fifo = base.join("fifo-region");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: `c_fifo` is a valid NUL-terminated path inside our private test directory.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let (loc, saw) = format_locale_for_refresh(Some(&fifo), false, Some("ko_KR.UTF-8"), None, None);
        assert_eq!((loc.as_str(), saw), ("ko_KR", false));

        // Once saw_region_file is true, replacing the file with a symlink/FIFO fails closed to "".
        let (loc, saw) = format_locale_for_refresh(Some(&link), true, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("", true));
        let (loc, saw) = format_locale_for_refresh(Some(&fifo), true, stale_env, None, None);
        assert_eq!((loc.as_str(), saw), ("", true));

        let _ = std::fs::remove_dir_all(&base);
    }
}
