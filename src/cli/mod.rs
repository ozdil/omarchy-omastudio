//! Command-line dispatcher and shared JSON response/stdin helpers for `omastudio-engine`.

pub mod ai;
pub mod catalog;
pub mod cloud;
pub mod fuji;
pub mod inspect;
pub mod medium_format;
pub mod xmp;

use std::io::{self, BufRead, Write};

use omastudio_engine::{
    export::{ExportOptions, export_photo},
    gpu, icc, ml, pipeline, raw,
    recipe::Recipe,
    security,
};
use serde::Serialize;

use crate::{bench, daemon, mcp, theme};
use crate::daemon::protocol::ExportResult;

#[derive(Serialize)]
pub struct ResponseWrapper<T: Serialize> {
    pub success: bool,
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo_path: Option<String>,
    pub data: Option<T>,
    pub error: Option<String>,
}

impl<T: Serialize> ResponseWrapper<T> {
    pub fn ok(data: T) -> Self {
        Self {
            success: true,
            action: None,
            request_id: None,
            photo_path: None,
            data: Some(data),
            error: None,
        }
    }

    pub fn ok_action(action: &str, data: T) -> Self {
        Self {
            success: true,
            action: Some(action.to_string()),
            request_id: None,
            photo_path: None,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            action: None,
            request_id: None,
            photo_path: None,
            data: None,
            error: Some(msg.into()),
        }
    }

    pub fn err_action(action: &str, msg: impl Into<String>) -> Self {
        Self {
            success: false,
            action: Some(action.to_string()),
            request_id: None,
            photo_path: None,
            data: None,
            error: Some(msg.into()),
        }
    }

    pub fn with_context(mut self, request_id: Option<u64>, photo_path: Option<String>) -> Self {
        self.request_id = request_id;
        self.photo_path = photo_path;
        self
    }
}

/// One line from stdin, at most `limit` bytes, without the newline.
pub fn read_stdin_line(limit: u64) -> Result<String, String> {
    let mut buf = Vec::new();
    io::Read::take(io::stdin().lock(), limit + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > limit {
        return Err(format!("longer than {limit} bytes"));
    }
    String::from_utf8(buf)
        .map(|s| s.trim_end().to_string())
        .map_err(|_| "not valid UTF-8".to_string())
}

/// Parses a `--recipe` value: `"-"` reads one JSON line from stdin (avoiding Linux's 128 KiB
/// single-argv ceiling on recipes with brush strokes); anything else is parsed inline.
pub fn read_recipe_arg(arg: &str) -> Result<Recipe, String> {
    let text = if arg == "-" {
        read_stdin_line(16 << 20).map_err(|e| format!("Cannot read the recipe from stdin: {e}"))?
    } else {
        arg.to_string()
    };
    serde_json::from_str::<Recipe>(&text).map_err(|e| format!("Invalid recipe: {e}"))
}

pub fn print_json<T: Serialize>(resp: &ResponseWrapper<T>) {
    if let Ok(json) = serde_json::to_string(resp) {
        print_line(&json);
    }
}

/// Writes one output line. The app may close while a long command (a cloud
/// sign-in) still runs; with nobody reading, exit quietly instead of panicking.
pub fn print_line(line: &str) {
    let mut out = io::stdout().lock();
    if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
        std::process::exit(0);
    }
}

/// Result of single-pass sequential CLI argument parsing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedArgs {
    /// `(flag, value)` pairs in the order they appeared before `"--"`.
    values: Vec<(String, String)>,
    /// Boolean flags encountered before `"--"`.
    bools: Vec<String>,
    /// Positional arguments (both before and after `"--"`).
    pub positionals: Vec<String>,
}

impl ParsedArgs {
    /// Returns the last value supplied for `flag` (standard CLI last-flag-wins semantics).
    pub fn value(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| k == flag)
            .map(|(_, v)| v.as_str())
    }

    /// Iterates over all values supplied for `flag` in command-line order.
    pub fn values<'a>(&'a self, flag: &'a str) -> impl Iterator<Item = &'a str> {
        self.values
            .iter()
            .filter(move |(k, _)| k == flag)
            .map(|(_, v)| v.as_str())
    }

    /// Returns `true` if boolean `flag` was passed before `"--"`.
    pub fn has(&self, flag: &str) -> bool {
        self.bools.iter().any(|k| k == flag)
    }
}

/// Single-pass sequential parser supporting:
/// - Both `<flags> -- <positionals>` and `<positionals> <flags>`
/// - Exact `"--"` option terminator (everything after `"--"` is strictly positional)
/// - Valued flags consuming `args[i + 1]` (`i += 2`) regardless of leading `-`/`--`
/// - `--flag=value` for known valued flags (rejecting `--bool=value`)
/// - Strict rejection of missing flag values and unknown `-...`/`--...` options before `"--"`
pub fn parse_args(
    args: &[String],
    valued_flags: &[&str],
    bool_flags: &[&str],
) -> Result<ParsedArgs, String> {
    parse_args_with_rejected(args, valued_flags, bool_flags, &[])
}

pub fn parse_args_with_rejected(
    args: &[String],
    valued_flags: &[&str],
    bool_flags: &[&str],
    rejected_flags: &[(&str, &str)],
) -> Result<ParsedArgs, String> {
    let mut parsed = ParsedArgs::default();
    let mut after_dd = false;
    let mut i = 0;
    while i < args.len() {
        let tok = &args[i];
        if after_dd {
            parsed.positionals.push(tok.clone());
            i += 1;
            continue;
        }
        if tok == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if let Some((_, msg)) = rejected_flags
            .iter()
            .find(|(name, _)| tok == name || tok.strip_prefix(*name).is_some_and(|rest| rest.starts_with('=')))
        {
            return Err((*msg).to_string());
        }
        if valued_flags.contains(&tok.as_str()) {
            let Some(val) = args.get(i + 1) else {
                return Err(format!("Missing value for option {tok}"));
            };
            parsed.values.push((tok.clone(), val.clone()));
            i += 2;
            continue;
        }
        if bool_flags.contains(&tok.as_str()) {
            parsed.bools.push(tok.clone());
            i += 1;
            continue;
        }
        if let Some((flag_name, val)) = tok.split_once('=') {
            if valued_flags.contains(&flag_name) {
                parsed.values.push((flag_name.to_string(), val.to_string()));
                i += 1;
                continue;
            }
            if bool_flags.contains(&flag_name) {
                return Err(format!("Option {flag_name} does not take a value"));
            }
        }
        if tok.starts_with('-') && tok.len() > 1 {
            return Err(format!("Unknown option: {tok}"));
        }
        parsed.positionals.push(tok.clone());
        i += 1;
    }
    Ok(parsed)
}

/// Parses arguments for zero-flag subcommands (`inspect`, `ai-auto`, `ai-jev`, `ai-social`,
/// `scan`, `cameras`, `cloud list|fetch|upload|disconnect`, `medium-format info`).
/// Strips the first `"--"` option terminator (if any) so `cmd -- <pos...>`,
/// `cmd <pos0> -- <pos1...>`, and bare `cmd --Archive` / `cmd -weird.raf` all work.
pub fn parse_positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut seen_dd = false;
    for arg in args {
        if !seen_dd && arg == "--" {
            seen_dd = true;
            continue;
        }
        out.push(arg.clone());
    }
    out
}

/// Validates every occurrence of `flag` in `parsed` with `parse`, returning the last parsed value.
/// Prevents an earlier invalid value (e.g. `--rating abc --rating 4`) from being silently swallowed.
pub fn parse_last_value<T>(
    parsed: &ParsedArgs,
    flag: &str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let mut last = None;
    for raw in parsed.values(flag) {
        last = Some(parse(raw)?);
    }
    Ok(last)
}

/// Rejects unexpected trailing positional arguments beyond `max`.
pub fn check_max_positionals(positionals: &[String], max: usize) -> Result<(), String> {
    if let Some(extra) = positionals.get(max) {
        return Err(format!("Unexpected argument: {extra}"));
    }
    Ok(())
}

/// Parses a finite `f32` strictly within `min..=max` (rejects NaN, ±Inf, non-numeric, out-of-range).
pub fn parse_f32_in_range(flag: &str, raw: &str, min: f32, max: f32) -> Result<f32, String> {
    let v: f32 = raw.parse().map_err(|_| {
        format!("Invalid {flag} value '{raw}': expected a number between {min} and {max}")
    })?;
    if !v.is_finite() || !(min..=max).contains(&v) {
        return Err(format!(
            "Invalid {flag} value '{raw}': must be a finite number between {min} and {max}"
        ));
    }
    Ok(v)
}

/// Parses a finite strictly positive `f32` (`> 0.0`) (rejects NaN, ±Inf, 0, negative, non-numeric).
pub fn parse_positive_f32(flag: &str, raw: &str) -> Result<f32, String> {
    let v: f32 = raw
        .parse()
        .map_err(|_| format!("Invalid {flag} value '{raw}': expected a positive number"))?;
    if !v.is_finite() || v <= 0.0 {
        return Err(format!(
            "Invalid {flag} value '{raw}': must be a finite number greater than 0"
        ));
    }
    Ok(v)
}

/// Parses a `u8` strictly within `min..=max`.
pub fn parse_u8_in_range(flag: &str, raw: &str, min: u8, max: u8) -> Result<u8, String> {
    let v: u8 = raw.parse().map_err(|_| {
        format!("Invalid {flag} value '{raw}': expected an integer between {min} and {max}")
    })?;
    if !(min..=max).contains(&v) {
        return Err(format!(
            "Invalid {flag} value '{raw}': must be between {min} and {max}"
        ));
    }
    Ok(v)
}

/// Parses a `usize` with lower bound `min`.
pub fn parse_usize_min(flag: &str, raw: &str, min: usize) -> Result<usize, String> {
    let v: usize = raw
        .parse()
        .map_err(|_| format!("Invalid {flag} value '{raw}': expected an integer >= {min}"))?;
    if v < min {
        return Err(format!("Invalid {flag} value '{raw}': must be >= {min}"));
    }
    Ok(v)
}

/// Rejects any flags or positional arguments on zero-arg subcommands.
pub fn parse_no_args(args: &[String]) -> Result<(), String> {
    let parsed = parse_args(args, &[], &[])?;
    check_max_positionals(&parsed.positionals, 0)
}

#[derive(Debug, PartialEq)]
pub(crate) struct RenderArgs {
    pub raw_path: String,
    pub recipe_arg: Option<String>,
    pub split: f32,
    pub out_path: Option<String>,
}

pub(crate) fn parse_render_args(args: &[String]) -> Result<RenderArgs, String> {
    let parsed = parse_args(args, &["--recipe", "--split", "--out"], &[])?;
    check_max_positionals(&parsed.positionals, 1)?;
    let raw_path = parsed
        .positionals
        .first()
        .cloned()
        .ok_or("Missing RAW file path")?;
    let split =
        parse_last_value(&parsed, "--split", |v| parse_f32_in_range("--split", v, 0.0, 1.0))?
            .unwrap_or(0.0);
    Ok(RenderArgs {
        raw_path,
        recipe_arg: parsed.value("--recipe").map(str::to_string),
        split,
        out_path: parsed.value("--out").map(str::to_string),
    })
}

#[derive(Debug)]
pub(crate) struct ExportArgs {
    pub raw_path: String,
    pub recipe_arg: Option<String>,
    pub options: ExportOptions,
}

pub(crate) fn parse_export_args(args: &[String]) -> Result<ExportArgs, String> {
    let parsed = parse_args(args, &["--recipe", "--options"], &[])?;
    check_max_positionals(&parsed.positionals, 1)?;
    let raw_path = parsed
        .positionals
        .first()
        .cloned()
        .ok_or("Missing RAW file path")?;
    let options = parse_last_value(&parsed, "--options", |o| {
        serde_json::from_str::<ExportOptions>(o)
            .map_err(|e| format!("Invalid export options: {e}"))
    })?
    .unwrap_or_default();
    Ok(ExportArgs {
        raw_path,
        recipe_arg: parsed.value("--recipe").map(str::to_string),
        options,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BenchArgs {
    pub photo: Option<String>,
    pub runs: usize,
}

pub(crate) fn parse_bench_args(args: &[String]) -> Result<BenchArgs, String> {
    let parsed = parse_args(args, &["--runs"], &[])?;
    check_max_positionals(&parsed.positionals, 1)?;
    let runs = parse_last_value(&parsed, "--runs", |v| parse_usize_min("--runs", v, 1))?
        .unwrap_or(5);
    Ok(BenchArgs {
        photo: parsed.positionals.first().cloned(),
        runs,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AiMaskArgs {
    pub photo: String,
    pub kind: String,
    pub model: Option<String>,
}

pub(crate) fn parse_ai_mask_args(args: &[String]) -> Result<AiMaskArgs, String> {
    let parsed = parse_args(args, &["--kind", "--model"], &[])?;
    check_max_positionals(&parsed.positionals, 1)?;
    let photo = parsed
        .positionals
        .first()
        .cloned()
        .ok_or("Usage: ai-mask <photo> [--kind subject|sky] [--model file.onnx]")?;
    Ok(AiMaskArgs {
        photo,
        kind: parsed.value("--kind").unwrap_or("subject").to_string(),
        model: parsed.value("--model").map(str::to_string),
    })
}

pub(crate) fn parse_single_raw_path(args: &[String]) -> Result<String, String> {
    let pos = parse_positionals(args);
    check_max_positionals(&pos, 1)?;
    pos.into_iter().next().ok_or_else(|| "Missing RAW file path".to_string())
}

pub(crate) fn parse_ai_social_args(args: &[String]) -> Result<(String, String), String> {
    let pos = parse_positionals(args);
    check_max_positionals(&pos, 2)?;
    let raw_path = pos
        .first()
        .cloned()
        .ok_or_else(|| "Missing RAW file path".to_string())?;
    let platform = pos.get(1).cloned().unwrap_or_else(|| "ig".to_string());
    Ok((raw_path, platform))
}

pub(crate) fn parse_scan_args(args: &[String]) -> Result<String, String> {
    let pos = parse_positionals(args);
    check_max_positionals(&pos, 1)?;
    Ok(pos.into_iter().next().unwrap_or_else(|| ".".to_string()))
}

pub(crate) fn parse_cameras_args(args: &[String]) -> Result<Option<String>, String> {
    let pos = parse_positionals(args);
    check_max_positionals(&pos, 1)?;
    Ok(pos.into_iter().next().map(|f| f.to_lowercase()))
}

pub fn dispatch(args: &[String]) {
    if args.len() < 2 {
        eprintln!(
            "OmaStudio Engine v{}: The Complete Medium Format RAW Editor for Omarchy",
            env!("CARGO_PKG_VERSION")
        );
        eprintln!("Usage: omastudio-engine <command> [arguments]");
        eprintln!("Commands:");
        eprintln!("  inspect <raw_file>");
        eprintln!("  render <raw_file> [--recipe <json|->] [--split <0.0-1.0>] [--out <dest>]");
        eprintln!("  ai-auto <raw_file>");
        eprintln!("  ai-jev <raw_file>");
        eprintln!("  export <raw_file> [--recipe <json|->] [--options <json>]");
        eprintln!("  catalog list");
        eprintln!("  catalog query [--rating <0-5>] [--flag <pick|reject>] [--search <str>]");
        eprintln!("  catalog cull <path> [--rating <0-5>] [--flag <pick|reject>]");
        eprintln!("  fuji-recipe <raf|jpg|fp1|txt> | list | save <file> | export <file> <out.fp1>");
        eprintln!("  fuji-camera list | info | presets | convert <raf> | write-preset <slot> <recipe>");
        eprintln!("  scan [folder]");
        eprintln!("  daemon");
        return;
    }

    match args[1].as_str() {
        "inspect" => match parse_single_raw_path(&args[2..]) {
            Ok(path) => match inspect::inspect_file(&path) {
                Ok(res) => print_json(&ResponseWrapper::ok(res)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "render" => {
            let parsed = match parse_render_args(&args[2..]) {
                Ok(p) => p,
                Err(e) => {
                    print_json::<()>(&ResponseWrapper::err(e));
                    return;
                }
            };
            let recipe = match parsed.recipe_arg {
                Some(r) => match read_recipe_arg(&r) {
                    Ok(rec) => rec,
                    Err(e) => {
                        print_json::<()>(&ResponseWrapper::err(e));
                        return;
                    }
                },
                None => Recipe::default(),
            };
            let out_path = parsed.out_path.unwrap_or_else(|| {
                security::get_secure_preview_dir()
                    .join("omastudio_preview.ppm")
                    .to_string_lossy()
                    .to_string()
            });
            match inspect::render_file(&parsed.raw_path, &recipe, parsed.split, &out_path) {
                Ok(res) => print_json(&ResponseWrapper::ok(res)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            }
        }
        "ai-auto" => match parse_single_raw_path(&args[2..]) {
            Ok(path) => match inspect::run_ai_auto(&path) {
                Ok(res) => print_json(&ResponseWrapper::ok(res)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "ai-jev" => match parse_single_raw_path(&args[2..]) {
            Ok(path) => match inspect::run_ai_jev(&path) {
                Ok(res) => print_json(&ResponseWrapper::ok(res)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "ai-social" => match parse_ai_social_args(&args[2..]) {
            Ok((path, platform)) => match inspect::run_ai_social(&path, &platform) {
                Ok(res) => print_json(&ResponseWrapper::ok(res)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "export" => {
            let parsed = match parse_export_args(&args[2..]) {
                Ok(p) => p,
                Err(e) => {
                    print_json::<()>(&ResponseWrapper::err(e));
                    return;
                }
            };
            let recipe = match parsed.recipe_arg {
                Some(r) => match read_recipe_arg(&r) {
                    Ok(rec) => rec,
                    Err(e) => {
                        print_json::<()>(&ResponseWrapper::err(e));
                        return;
                    }
                },
                None => Recipe::default(),
            };
            match export_photo(&parsed.raw_path, &recipe, &parsed.options) {
                Ok(dest) => print_json(&ResponseWrapper::ok(ExportResult {
                    exported_path: dest.to_string_lossy().to_string(),
                })),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            }
        }
        "catalog" => catalog::run(&args[2..]),
        "fuji-recipe" => fuji::run_recipe(&args[2..]),
        "fuji-camera" => fuji::run_camera(&args[2..]),
        "fuji-pixel-shift" => fuji::run_pixel_shift(&args[2..]),
        "fuji-compat" => fuji::run_compat(&args[2..]),
        "fuji-calibrate" => fuji::run_calibrate(&args[2..]),
        "medium-format" => medium_format::run(&args[2..]),
        "icc" => {
            if args.len() < 3 {
                print_json(&ResponseWrapper::ok(icc::list_icc_profiles()));
            } else if args[2] == "list" {
                match parse_no_args(&args[3..]) {
                    Ok(()) => print_json(&ResponseWrapper::ok(icc::list_icc_profiles())),
                    Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
                }
            } else {
                print_json::<()>(&ResponseWrapper::err("Unknown icc subcommand"));
            }
        }
        "scan" => match parse_scan_args(&args[2..]) {
            Ok(dir) => match inspect::scan_directory(&dir) {
                Ok(items) => print_json(&ResponseWrapper::ok(items)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "dag" => inspect::run_dag(),
        "cameras" => match parse_cameras_args(&args[2..]) {
            Ok(filter) => {
                let cameras: Vec<String> = raw::supported_cameras()
                    .into_iter()
                    .filter(|c| filter.as_ref().is_none_or(|f| c.to_lowercase().contains(f)))
                    .collect();
                print_json(&ResponseWrapper::ok(cameras));
            }
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "status" | "--status" => inspect::run_status(),
        "gpu" => print_json(&ResponseWrapper::ok(gpu::status())),
        "bench" => match parse_bench_args(&args[2..]) {
            Ok(b) => match bench::run(b.photo.as_deref(), b.runs) {
                Ok(v) => print_json(&ResponseWrapper::ok(v)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            },
            Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
        },
        "mcp" => mcp::run(),
        "ai" => ai::run(&args[2..]),
        "xmp" => xmp::run(&args[2..]),
        "cloud" => cloud::run(&args[2..]),
        "npu" => print_json(&ResponseWrapper::ok(ml::status())),
        "ai-mask" => {
            let result = parse_ai_mask_args(&args[2..])
                .and_then(|m| ai::run_mask(&m.photo, &m.kind, m.model));
            match result {
                Ok(v) => print_json(&ResponseWrapper::ok(v)),
                Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
            }
        }
        "version" | "--version" | "-v" => {
            println!("omastudio-engine v{}", env!("CARGO_PKG_VERSION"));
        }
        "help" | "--help" | "-h" => print_help(),
        "theme" => print_json(&ResponseWrapper::ok(theme::read_theme_info())),
        "daemon" => {
            // The daemon serves the editor's viewport; exports go through export_photo
            pipeline::set_interactive(true);
            daemon::run();
        }
        cmd => {
            print_json::<()>(&ResponseWrapper::err(format!("Unknown command: {}", cmd)));
        }
    }
}

fn print_help() {
    println!(
        "OmaStudio Engine v{} - Professional Photo RAW Engine for Omarchy Linux",
        env!("CARGO_PKG_VERSION")
    );
    println!("\nUsage: omastudio-engine <command> [arguments]\n");
    println!("Commands for Omarchy Agents & CLI:");
    println!("  status                                Output engine and feature status as JSON");
    println!("  cameras [FILTER]                      List cameras the RAW decoder supports");
    println!("  inspect <raw_file>                    Parse EXIF, dynamic range, AI scene classification, histogram");
    println!("  ai-auto <raw_file>                    Calculate optimal tone, white balance, and contrast via AI");
    println!("  ai-jev <raw_file>                     Auto, refined by a configured decision model when one is set up");
    println!("  ai-social <raw_file> [platform]       Calculate social media crop & OLED recipe (ig, story, x, ig_square, fb, yt)");
    println!("  render <raw_file> [options]           Process RAW image to preview PPM/PNG/JPG");
    println!("  export <raw_file> [options]           High-res demosaic & export (jpg, png, tif, webp, avif, heic, jxl, exr)");
    println!("  fuji-recipe <raf|jpg|fp1|txt>         Read a Fujifilm recipe from a photo, X RAW Studio profile or recipe text");
    println!("  fuji-recipe list                      List the recipes saved in $XDG_DATA_HOME/omastudio/fuji-recipes");
    println!("  fuji-recipe save <file> [--label L]   Save a recipe into the library as .FP1");
    println!("  fuji-recipe export <file> <out.fp1>   Write a recipe as an X RAW Studio profile [--label L] [--device X-T30]");
    println!("  fuji-camera list|info|presets         Fujifilm cameras on USB (PTP mode) and their C1-C7 settings");
    println!("  fuji-camera convert <raf> [--recipe F] [--out J]  Convert a RAF in the camera (X RAW Studio protocol)");
    println!("  fuji-camera write-preset <C1-C7> <recipe> [--label L]  Store a recipe in a custom setting slot");
    println!("  fuji-calibrate <raf>... [--any]       Measure film simulation LUTs from your RAFs' camera JPEGs");
    println!("  fuji-compat <raf>... [--full]         Sensor, settings and camera-JPEG match report per file");
    println!("  fuji-pixel-shift <raf>... [--out F]   Merge a GFX Pixel Shift sequence into a linear DNG");
    println!("  medium-format info|lcc-create|multishot|tether  Medium format diagnostics, flat-field LCC and 4-shot merge");
    println!("  ai providers                          AI providers, stored keys and local servers (Omarchy Local, Ollama, LM Studio)");
    println!("  ai local                              Connect to a local AI (Omarchy AI, Omarchy Local, Ollama, LM Studio)");
    println!("  ai key <provider> [--delete]          Store the API key read from stdin in the Secret Service");
    println!("  ai use <provider> [model]             Choose the provider and model for the edit assistant");
    println!("  ai edit <photo> [--prompt P] [--recipe JSON|-]  Let the chosen model edit the photo");
    println!("  xmp export <photo> [--out F] [--force] Write the edit, rating and label as an XMP sidecar");
    println!("  xmp import <photo> [--from F] [--save] Read an XMP sidecar from Lightroom, Capture One, darktable");
    println!("  cloud status                          Cloud services, the tools they need and connected accounts");
    println!("  cloud connect <service>               Sign in in the browser (google-drive, onedrive, dropbox, github, ...)");
    println!("  cloud list <account> [path]           Folders and photos in a connected account");
    println!("  cloud fetch <account> <path>          Download a photo into the cache and print its local path");
    println!("  cloud upload <account> <file> [dir]   Upload a file (default: the account's OmaStudio folder)");
    println!("  cloud disconnect <account>            Forget an account and its keys");
    println!("  npu                                   ONNX Runtime and the NPU/GPU/CPU it can use for local models");
    println!("  ai-mask <photo> [--kind subject|sky]  Segment the photo with a local model into a mask layer image");
    println!("  mcp                                   Model Context Protocol server on stdin/stdout for AI agents");
    println!("  gpu                                   GPU compute pipeline status (OMASTUDIO_GPU=off uses the CPU)");
    println!("  bench [photo] [--runs N]              Time the preview pipeline stage by stage");
    println!("  icc list                              List all detected system and bundled ICC color profiles");
    println!("  scan [dir]                            Scan local folder for supported RAW photos");
    println!("  catalog                               Retrieve or query persistent SQLite photo catalog database");
    println!("  dag                                   Inspect banded wgpu/WGSL pipeline status (deprecated alias)");
    println!("  daemon                                Start persistent JSON-over-stdin processing daemon");
    println!("  theme                                 Display current Omarchy system theme and colors");
    println!("  version                               Print engine version");
    println!("  help                                  Show this help reference");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn shared_parser_handles_flags_dashdash_equals_and_errors() {
        // Both <flags> -- <positionals> and <positionals> <flags>
        let p1 = parse_args(&sv(&["--out", "a.jpg", "--force", "--", "-in.raf"]), &["--out"], &["--force"]).unwrap();
        assert_eq!(p1.value("--out"), Some("a.jpg"));
        assert!(p1.has("--force"));
        assert_eq!(p1.positionals, sv(&["-in.raf"]));

        let p2 = parse_args(&sv(&["in.raf", "--out=b.jpg", "--force"]), &["--out"], &["--force"]).unwrap();
        assert_eq!(p2.value("--out"), Some("b.jpg"));
        assert!(p2.has("--force"));
        assert_eq!(p2.positionals, sv(&["in.raf"]));

        // Repeated valued flags: last wins, but parse_last_value validates every occurrence
        let p3 = parse_args(&sv(&["--rating", "abc", "--rating", "4"]), &["--rating"], &[]).unwrap();
        assert_eq!(p3.value("--rating"), Some("4"));
        assert!(parse_last_value(&p3, "--rating", |v| parse_u8_in_range("--rating", v, 0, 5)).is_err());

        // Reject --bool=value, --unknown, -o, missing value
        assert!(parse_args(&sv(&["--force=true"]), &[], &["--force"]).is_err());
        assert!(parse_args(&sv(&["--unknown=1"]), &["--out"], &[]).is_err());
        assert!(parse_args(&sv(&["--unknown"]), &["--out"], &[]).is_err());
        assert!(parse_args(&sv(&["-o", "x"]), &["--out"], &[]).is_err());
        assert!(parse_args(&sv(&["a.raf", "--out"]), &["--out"], &[]).is_err());

        // Double -- preserves second "--" as positional
        let p4 = parse_args(&sv(&["--", "--", "-o", "a.raf"]), &["--out"], &[]).unwrap();
        assert_eq!(p4.positionals, sv(&["--", "-o", "a.raf"]));

        // parse_positionals strips ONLY first "--" anywhere
        assert_eq!(parse_positionals(&sv(&["acc", "--Archive"])), sv(&["acc", "--Archive"]));
        assert_eq!(parse_positionals(&sv(&["--", "acc", "--Archive"])), sv(&["acc", "--Archive"]));
        assert_eq!(parse_positionals(&sv(&["acc", "--", "--f.jpg", "--Dest"])), sv(&["acc", "--f.jpg", "--Dest"]));
        assert_eq!(parse_positionals(&sv(&["--", "-weird.raf"])), sv(&["-weird.raf"]));
        assert_eq!(parse_positionals(&sv(&["-weird.raf"])), sv(&["-weird.raf"]));
        assert_eq!(parse_positionals(&sv(&["--", "--"])), sv(&["--"]));
    }

    #[test]
    fn o13_flag_value_collisions_are_eliminated_across_all_cli_modules() {
        // ai edit --prompt --recipe --recipe -
        for args in [
            sv(&["edit", "a.raf", "--prompt", "--recipe", "--recipe", "-"]),
            sv(&["edit", "--prompt", "--recipe", "--recipe", "-", "--", "a.raf"]),
        ] {
            assert_eq!(
                ai::parse_command(&args).unwrap(),
                ai::AiCommand::Edit {
                    photo: "a.raf".into(),
                    prompt: "--recipe".into(),
                    recipe: Some("-".into()),
                    provider_id: None,
                    model: None,
                }
            );
        }

        // xmp import --from --save and xmp import -- --save
        assert_eq!(
            xmp::parse_command(&sv(&["import", "a.raf", "--from", "--save"])).unwrap(),
            xmp::XmpCommand::Import {
                photo: "a.raf".into(),
                from: Some(PathBuf::from("--save")),
                save: false,
            }
        );
        assert_eq!(
            xmp::parse_command(&sv(&["import", "--", "--save"])).unwrap(),
            xmp::XmpCommand::Import {
                photo: "--save".into(),
                from: None,
                save: false,
            }
        );

        // xmp export --out --force (and positional --force after --)
        assert_eq!(
            xmp::parse_command(&sv(&["export", "a.raf", "--out", "--force"])).unwrap(),
            xmp::XmpCommand::Export {
                photo: "a.raf".into(),
                recipe: None,
                out: Some(PathBuf::from("--force")),
                force: false,
            }
        );
        assert_eq!(
            xmp::parse_command(&sv(&["export", "--out", "--force", "--", "--force"])).unwrap(),
            xmp::XmpCommand::Export {
                photo: "--force".into(),
                recipe: None,
                out: Some(PathBuf::from("--force")),
                force: false,
            }
        );

        // cloud connect --client-id / --client-secret 7-case matrix
        assert_eq!(
            cloud::parse_command(&sv(&["connect", "--client-id", "--client-secret-stdin", "--", "gdrive"])).unwrap(),
            cloud::CloudCommand::Connect {
                service: "gdrive".into(),
                client_id: "--client-secret-stdin".into(),
                client_secret_stdin: false,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["connect", "--client-id", "--client-secret", "--", "gdrive"])).unwrap(),
            cloud::CloudCommand::Connect {
                service: "gdrive".into(),
                client_id: "--client-secret".into(),
                client_secret_stdin: false,
            }
        );
        for bad in [
            sv(&["connect", "gdrive", "--client-secret"]),
            sv(&["connect", "gdrive", "--client-secret", "secret"]),
            sv(&["connect", "gdrive", "--client-secret=secret"]),
        ] {
            let err = cloud::parse_command(&bad).err().unwrap();
            assert!(err.contains("disallowed"), "expected disallowed error for {bad:?}, got {err}");
        }
        assert_eq!(
            cloud::parse_command(&sv(&["connect", "--", "--client-secret"])).unwrap(),
            cloud::CloudCommand::Connect {
                service: "--client-secret".into(),
                client_id: String::new(),
                client_secret_stdin: false,
            }
        );

        // fuji-pixel-shift -- --out b.raf
        assert_eq!(
            fuji::parse_pixel_shift_command(&sv(&["--", "--out", "b.raf"])).unwrap(),
            (vec![PathBuf::from("--out"), PathBuf::from("b.raf")], None)
        );
        assert_eq!(
            fuji::parse_pixel_shift_command(&sv(&["--out", "merged.dng", "--", "--out", "b.raf"])).unwrap(),
            (
                vec![PathBuf::from("--out"), PathBuf::from("b.raf")],
                Some(PathBuf::from("merged.dng"))
            )
        );

        // medium-format lcc-create white.iiq --out --lensfun
        assert_eq!(
            medium_format::parse_command(&sv(&["lcc-create", "white.iiq", "--out", "--lensfun"])).unwrap(),
            medium_format::MediumFormatCommand::LccCreate {
                path: PathBuf::from("white.iiq"),
                out: Some(PathBuf::from("--lensfun")),
                lensfun: false,
                maker: None,
                model: None,
                mount: None,
                crop: 1.0,
            }
        );

        // ai-mask --kind --model --model m.onnx -- photo.raf
        assert_eq!(
            parse_ai_mask_args(&sv(&["--kind", "--model", "--model", "m.onnx", "--", "photo.raf"])).unwrap(),
            AiMaskArgs {
                photo: "photo.raf".into(),
                kind: "--model".into(),
                model: Some("m.onnx".into()),
            }
        );
    }

    #[test]
    fn o14_qml_contract_and_zero_flag_dash_dash_paths_work_in_canonical_and_legacy_forms() {
        // Zero-flag cloud commands (with & without --, including mid-position --)
        assert_eq!(
            cloud::parse_command(&sv(&["list", "acc", "--Archive"])).unwrap(),
            cloud::CloudCommand::List { account: "acc".into(), path: "--Archive".into() }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["list", "--", "acc", "--Archive"])).unwrap(),
            cloud::CloudCommand::List { account: "acc".into(), path: "--Archive".into() }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["fetch", "acc", "--IMG.RAF"])).unwrap(),
            cloud::CloudCommand::Fetch { account: "acc".into(), path: "--IMG.RAF".into() }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["fetch", "--", "acc", "--IMG.RAF"])).unwrap(),
            cloud::CloudCommand::Fetch { account: "acc".into(), path: "--IMG.RAF".into() }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["upload", "acc", "photo.jpg", "--Favorites"])).unwrap(),
            cloud::CloudCommand::Upload {
                account: "acc".into(),
                file: "photo.jpg".into(),
                dir: Some("--Favorites".into()),
                allow_public: false,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["upload", "acc", "--", "--f.jpg", "--Dest"])).unwrap(),
            cloud::CloudCommand::Upload {
                account: "acc".into(),
                file: "--f.jpg".into(),
                dir: Some("--Dest".into()),
                allow_public: false,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["upload", "--", "acc", "--f.jpg", "--Dest"])).unwrap(),
            cloud::CloudCommand::Upload {
                account: "acc".into(),
                file: "--f.jpg".into(),
                dir: Some("--Dest".into()),
                allow_public: false,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["upload", "--allow-public", "--", "acc", "photo.jpg", "owner/repo"])).unwrap(),
            cloud::CloudCommand::Upload {
                account: "acc".into(),
                file: "photo.jpg".into(),
                dir: Some("owner/repo".into()),
                allow_public: true,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["upload", "--", "acc", "photo.jpg", "--allow-public"])).unwrap(),
            cloud::CloudCommand::Upload {
                account: "acc".into(),
                file: "photo.jpg".into(),
                dir: Some("--allow-public".into()),
                allow_public: false,
            }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["disconnect", "--acct"])).unwrap(),
            cloud::CloudCommand::Disconnect { account: "--acct".into() }
        );
        assert_eq!(
            cloud::parse_command(&sv(&["disconnect", "--", "--acct"])).unwrap(),
            cloud::CloudCommand::Disconnect { account: "--acct".into() }
        );

        // Zero-flag top-level & medium-format commands
        assert_eq!(parse_single_raw_path(&sv(&["-weird.raf"])).unwrap(), "-weird.raf");
        assert_eq!(parse_single_raw_path(&sv(&["--", "-weird.raf"])).unwrap(), "-weird.raf");
        assert_eq!(parse_single_raw_path(&sv(&["--IMG.RAF"])).unwrap(), "--IMG.RAF");
        assert_eq!(parse_ai_social_args(&sv(&["--", "-weird.raf", "story"])).unwrap(), ("-weird.raf".into(), "story".into()));
        assert_eq!(parse_scan_args(&sv(&["--", "--Archive"])).unwrap(), "--Archive");
        assert_eq!(parse_cameras_args(&sv(&["--", "-GFX"])).unwrap(), Some("-gfx".into()));
        assert_eq!(
            medium_format::parse_command(&sv(&["info", "--", "--IMG.3FR"])).unwrap(),
            medium_format::MediumFormatCommand::Info { path: PathBuf::from("--IMG.3FR") }
        );

        // All remaining QML contract rows (canonical <flags> -- <pos> AND legacy <pos> <flags>)
        assert_eq!(
            xmp::parse_command(&sv(&["import", "--", "-p.raf"])).unwrap(),
            xmp::XmpCommand::Import { photo: "-p.raf".into(), from: None, save: false }
        );
        assert_eq!(
            xmp::parse_command(&sv(&["export", "--recipe", "-", "--force", "--", "-p.raf"])).unwrap(),
            xmp::XmpCommand::Export { photo: "-p.raf".into(), recipe: Some("-".into()), out: None, force: true }
        );
        assert_eq!(
            xmp::parse_command(&sv(&["export", "p.raf", "--recipe", "-", "--force"])).unwrap(),
            xmp::XmpCommand::Export { photo: "p.raf".into(), recipe: Some("-".into()), out: None, force: true }
        );
        assert_eq!(
            catalog::parse_command(&sv(&["query", "--search", "--rating"])).unwrap(),
            catalog::CatalogCommand::Query {
                min_rating: None,
                flag: None,
                search_query: Some("--rating".into()),
                camera_model: None,
            }
        );
        let exp_canon = parse_export_args(&sv(&["--recipe", "-", "--options", r#"{"format":"png"}"#, "--", "-p.raf"])).unwrap();
        assert_eq!(exp_canon.raw_path, "-p.raf");
        assert_eq!(exp_canon.recipe_arg.as_deref(), Some("-"));
        assert_eq!(exp_canon.options.format, "png");
        let exp_legacy = parse_export_args(&sv(&["p.raf", "--recipe", "-", "--options", r#"{"format":"png"}"#])).unwrap();
        assert_eq!(exp_legacy.raw_path, "p.raf");
        assert_eq!(
            ai::parse_command(&sv(&["use", "--", "omarchy"])).unwrap(),
            ai::AiCommand::Use {
                choice: omastudio_engine::ai::provider::Choice {
                    provider: "omarchy".into(),
                    model: String::new(),
                    endpoint: None,
                }
            }
        );
        assert_eq!(
            ai::parse_command(&sv(&["key", "--", "anthropic"])).unwrap(),
            ai::AiCommand::Key {
                provider: omastudio_engine::ai::provider::find("anthropic").unwrap(),
                delete: false,
            }
        );
        assert_eq!(
            ai::parse_command(&sv(&["use", "--", "openai", "gpt-4o"])).unwrap(),
            ai::AiCommand::Use {
                choice: omastudio_engine::ai::provider::Choice {
                    provider: "openai".into(),
                    model: "gpt-4o".into(),
                    endpoint: None,
                }
            }
        );
        assert_eq!(
            parse_ai_mask_args(&sv(&["--kind", "sky", "--", "-p.raf"])).unwrap(),
            AiMaskArgs { photo: "-p.raf".into(), kind: "sky".into(), model: None }
        );
        assert_eq!(
            parse_ai_mask_args(&sv(&["p.raf", "--kind", "sky"])).unwrap(),
            AiMaskArgs { photo: "p.raf".into(), kind: "sky".into(), model: None }
        );

        // fuji-recipe direct-file vs subcommand (including 21st MainWindow.qml:840 site)
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["--", "photo.raf"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "photo.raf".into(), label: None, device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["--", "list"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "list".into(), label: None, device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["--", "save"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "save".into(), label: None, device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["--", "-weird.raf"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "-weird.raf".into(), label: None, device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["--label", "L", "--", "photo.raf"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "photo.raf".into(), label: Some("L".into()), device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["photo.raf", "--label", "L"])).unwrap(),
            fuji::FujiRecipeCommand::Read { path: "photo.raf".into(), label: Some("L".into()), device: None }
        );
        assert_eq!(
            fuji::parse_recipe_command(&sv(&["save", "--", "-photo.raf"])).unwrap(),
            fuji::FujiRecipeCommand::Save { path: "-photo.raf".into(), label: None, device: None }
        );
        assert!(fuji::parse_recipe_command(&sv(&["--"])).is_err());

        // fuji-camera convert & write-preset canonical + legacy
        assert_eq!(
            fuji::parse_camera_command(&sv(&["convert", "--recipe", "r.fp1", "--", "-p.raf"])).unwrap(),
            fuji::FujiCameraCommand::Convert {
                raf_path: "-p.raf".into(),
                recipe: Some("r.fp1".into()),
                out: None,
            }
        );
        assert_eq!(
            fuji::parse_camera_command(&sv(&["convert", "p.raf", "--recipe", "r.fp1"])).unwrap(),
            fuji::FujiCameraCommand::Convert {
                raf_path: "p.raf".into(),
                recipe: Some("r.fp1".into()),
                out: None,
            }
        );
        assert_eq!(
            fuji::parse_camera_command(&sv(&["write-preset", "--", "C3", "-r.fp1"])).unwrap(),
            fuji::FujiCameraCommand::WritePreset { slot: 3, src: "-r.fp1".into(), label: None }
        );
    }

    #[test]
    fn d10_strict_numeric_flag_and_endpoint_validation_rejects_bad_inputs() {
        // render --split
        for bad in ["abc", "-0.1", "1.1", "NaN", "inf", "-inf"] {
            assert!(parse_render_args(&sv(&["a.raf", "--split", bad])).is_err(), "split={bad}");
        }
        for ok in ["0.0", "0.5", "1.0"] {
            assert!(parse_render_args(&sv(&["a.raf", "--split", ok])).is_ok(), "split={ok}");
        }
        assert!(parse_render_args(&sv(&["a.raf", "--recpie", "{}"])).is_err());
        assert!(parse_render_args(&sv(&["a.raf", "--out"])).is_err());

        // export
        assert!(parse_export_args(&sv(&["a.raf", "--unknown", "1"])).is_err());
        assert!(parse_export_args(&sv(&["a.raf", "-o", "out"])).is_err());
        assert!(parse_export_args(&sv(&["a.raf", "--recipe"])).is_err());
        assert!(parse_export_args(&sv(&["a.raf", "extra.raf"])).is_err());

        // catalog query & cull
        for bad in ["abc", "-1", "6"] {
            assert!(catalog::parse_command(&sv(&["query", "--rating", bad])).is_err());
            assert!(catalog::parse_command(&sv(&["cull", "a.raf", "--rating", bad])).is_err());
        }
        for ok in ["0", "5"] {
            assert!(catalog::parse_command(&sv(&["query", "--rating", ok])).is_ok());
            assert!(catalog::parse_command(&sv(&["cull", "a.raf", "--rating", ok])).is_ok());
        }
        assert!(catalog::parse_command(&sv(&["query", "--ratng", "4"])).is_err());
        assert!(catalog::parse_command(&sv(&["query", "stray"])).is_err());
        assert!(catalog::parse_command(&sv(&["cull", "a.raf", "--unknown"])).is_err());
        assert!(catalog::parse_command(&sv(&["cull", "a.raf", "--rating"])).is_err());
        assert_eq!(
            catalog::parse_command(&sv(&["cull", "--rating", "5", "--flag", "pick", "--", "--photo.raf"])).unwrap(),
            catalog::CatalogCommand::Cull {
                path: "--photo.raf".into(),
                rating: Some(5),
                flag: Some("pick".into()),
                color: None,
            }
        );

        // bench --runs
        for bad in ["0", "-1", "abc"] {
            assert!(parse_bench_args(&sv(&["--runs", bad])).is_err());
        }
        assert!(parse_bench_args(&sv(&["--unknown"])).is_err());
        assert_eq!(
            parse_bench_args(&sv(&["--runs", "3", "--", "-photo.raf"])).unwrap(),
            BenchArgs { photo: Some("-photo.raf".into()), runs: 3 }
        );

        // medium-format lcc-create --crop (validated even without --lensfun!)
        for bad in ["0", "-1", "NaN", "inf", "abc"] {
            assert!(medium_format::parse_command(&sv(&["lcc-create", "w.iiq", "--crop", bad])).is_err());
        }
        assert!(medium_format::parse_command(&sv(&["lcc-create", "w.iiq", "--crop", "0.79"])).is_ok());
        assert!(medium_format::parse_command(&sv(&["tether", "iso", "notanumber", "--experimental"])).is_err());
        assert!(medium_format::parse_command(&sv(&["tether", "unknown"])).is_err());

        // fuji-camera write-preset slot validation (no USB required)
        for bad in ["0", "8", "CCC1", "abc"] {
            assert!(fuji::parse_camera_command(&sv(&["write-preset", bad, "r.fp1"])).is_err());
        }
        for (raw, expected) in [("1", 1), ("7", 7), ("C1", 1), ("c7", 7)] {
            assert_eq!(
                fuji::parse_camera_command(&sv(&["write-preset", raw, "r.fp1"])).unwrap(),
                fuji::FujiCameraCommand::WritePreset {
                    slot: expected,
                    src: "r.fp1".into(),
                    label: None,
                }
            );
        }

        // ai use --endpoint validation via checked_endpoint
        for bad in [
            "http://example.com/v1",
            "https://user:pass@example.com/v1",
            "ftp://example.com/v1",
            "",
            "   ",
        ] {
            assert!(
                ai::parse_command(&sv(&["use", "openai", "gpt-4o", "--endpoint", bad])).is_err(),
                "endpoint={bad:?} must be rejected"
            );
        }
        assert!(
            ai::parse_command(&sv(&["use", "openai", "gpt-4o", "--endpoint", "https://api.example.com/v1/chat/completions"]))
                .is_ok()
        );
        assert!(
            ai::parse_command(&sv(&["use", "ollama", "qwen", "--endpoint", "http://127.0.0.1:8080/v1/chat/completions"]))
                .is_ok()
        );
    }
}
