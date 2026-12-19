//! `omastudio-engine mcp`: a Model Context Protocol server on stdin/stdout, so any
//! MCP client (Claude Code, opencode, Codex, Gemini CLI, ...) can use OmaStudio.
//!
//! Messages are newline-delimited JSON-RPC 2.0. Engine tools run this binary's own
//! command line in a child process, so they behave exactly like the CLI and a crash
//! in one call cannot end the server. Window tools talk to the running OmaStudio
//! window through its control socket (`$XDG_RUNTIME_DIR/omastudio/ipc.sock`).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};

use omastudio_engine::recipe::Recipe;
use omastudio_engine::security;

const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_LINE: u64 = 4 << 20;
/// Longest side of images returned to the client
const IMAGE_SIDE: u32 = 1600;
const WINDOW_TIMEOUT: Duration = Duration::from_secs(12);

const INSTRUCTIONS: &str = "OmaStudio is a RAW photo editor for Omarchy Linux. Engine tools \
(inspect_photo, render_preview, export_photo, the Fujifilm and catalog tools) work on files \
directly. Window tools (window_*, open_photo, apply_*) control the OmaStudio window the user \
has open and fail when it is not running. A recipe is OmaStudio's adjustment object: get one \
from window_status, auto_enhance or read_fuji_recipe (field `omastudio`), change fields and \
pass it back. Paths must be absolute.";

/// Reads and drops input up to and including the next newline.
fn skip_line(input: &mut impl BufRead) -> io::Result<()> {
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return Ok(());
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                input.consume(i + 1);
                return Ok(());
            }
            None => {
                let n = buf.len();
                input.consume(n);
            }
        }
    }
}

pub fn run() {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut input).take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // An over-long line: drop the rest of it instead of reading it as more messages
        if line.last() != Some(&b'\n') && line.len() as u64 == MAX_LINE {
            if skip_line(&mut input).is_err() {
                break;
            }
            let response = error(Value::Null, -32600, "Request too large");
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "{response}");
            let _ = out.flush();
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(text) {
            Ok(Value::Array(batch)) => {
                let answers: Vec<Value> = batch.iter().filter_map(handle).collect();
                if answers.is_empty() { None } else { Some(Value::Array(answers)) }
            }
            Ok(message) => handle(&message),
            Err(e) => Some(error(Value::Null, -32700, &format!("Parse error: {e}"))),
        };
        if let Some(response) = response {
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "{response}");
            let _ = out.flush();
        }
    }
}

/// Answers one message; notifications get no answer.
fn handle(message: &Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let id = id?;
    let result = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == requested).unwrap_or(&PROTOCOL_VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "omastudio", "title": "OmaStudio", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(name, &args) {
                Some(Ok(content)) => Ok(json!({ "content": content, "isError": false })),
                Some(Err(e)) => Ok(json!({ "content": [{ "type": "text", "text": e }], "isError": true })),
                None => Err((-32602, format!("Unknown tool: {name}"))),
            }
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, msg)) => error(id, code, &msg),
    })
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn tool(name: &str, description: &str, input: Value, read_only: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input,
        "annotations": { "readOnlyHint": read_only, "destructiveHint": false },
    })
}

fn tools() -> Vec<Value> {
    let path = json!({ "type": "string", "description": "Absolute path of the photo" });
    let recipe = json!({ "type": "object", "description": "OmaStudio recipe; omitted fields keep their defaults" });
    vec![
        tool("inspect_photo", "Metadata (camera, lens, exposure), histogram and scene analysis of a RAW or image file.", schema(json!({ "path": path }), &["path"]), true),
        tool("auto_enhance", "Suggests a recipe for a photo: tone, white balance and contrast from its analysis.", schema(json!({ "path": path }), &["path"]), true),
        tool("render_preview", "Renders a photo with a recipe and returns the preview image and its histogram.", schema(json!({ "path": path, "recipe": recipe }), &["path"]), true),
        tool("export_photo", "Develops a photo at full resolution and writes it to disk. options: format (jpeg, png, tiff, webp, avif, heic, jxl, exr), quality (100 = lossless), bit_depth (8, 10, 12, 16, 32; 0 = best for the format), tiff_compression (none, lzw, deflate), scale_percent, max_dimension, icc_profile (sRGB, DisplayP3, AdobeRGB1998, ProPhotoRGB, Rec2020, ACEScg), rendering_intent, output_dir.",
            schema(json!({ "path": path, "recipe": recipe, "options": { "type": "object" } }), &["path"]), false),
        tool("scan_folder", "Lists the photos OmaStudio can open in a folder.", schema(json!({ "dir": { "type": "string" } }), &["dir"]), true),
        tool("catalog_query", "Searches the photo catalog by rating, flag, camera model or text.",
            schema(json!({ "min_rating": { "type": "integer", "minimum": 0, "maximum": 5 }, "flag": { "type": "string", "enum": ["pick", "reject"] }, "camera_model": { "type": "string" }, "search": { "type": "string" } }), &[]), true),
        tool("set_culling", "Sets a photo's star rating, pick/reject flag or colour label in the catalog.",
            schema(json!({ "path": path, "rating": { "type": "integer", "minimum": 0, "maximum": 5 }, "flag": { "type": "string", "enum": ["pick", "reject", "none"] }, "color_label": { "type": "string" } }), &["path"]), false),
        tool("read_fuji_recipe", "Reads the Fujifilm recipe of a RAF/JPEG, X RAW Studio profile (.FP1/.FP2/.FP3) or recipe text. Field `omastudio` is the matching OmaStudio recipe.", schema(json!({ "path": path }), &["path"]), true),
        tool("list_fuji_recipes", "Lists the recipes in the user's Fujifilm recipe library.", schema(json!({}), &[]), true),
        tool("save_fuji_recipe", "Saves a recipe from a photo, profile or recipe text into the Fujifilm recipe library.",
            schema(json!({ "path": path, "label": { "type": "string" } }), &["path"]), false),
        tool("merge_pixel_shift", "Merges the RAF frames of a Fujifilm GFX Pixel Shift sequence into a linear DNG.",
            schema(json!({ "paths": { "type": "array", "items": { "type": "string" }, "minItems": 2 }, "out": { "type": "string" } }), &["paths"]), false),
        tool("fuji_camera", "Fujifilm camera on USB: `list` connected cameras, `info` about the camera, `presets` reads custom settings C1-C7.",
            schema(json!({ "action": { "type": "string", "enum": ["list", "info", "presets"] } }), &["action"]), true),
        tool("fuji_camera_convert", "Converts a RAF in the connected camera (X RAW Studio protocol), optionally with a recipe file, and writes the camera's JPEG.",
            schema(json!({ "path": path, "recipe_file": { "type": "string" }, "out": { "type": "string" } }), &["path"]), false),
        tool("fuji_camera_write_preset", "Writes a recipe file into a custom setting slot (1-7) of the connected camera. Changes the camera's settings.",
            schema(json!({ "slot": { "type": "integer", "minimum": 1, "maximum": 7 }, "recipe_file": { "type": "string" }, "label": { "type": "string" } }), &["slot", "recipe_file"]), false),
        tool("read_xmp", "Reads the XMP sidecar of a photo (Lightroom, Capture One, darktable) as an OmaStudio recipe with rating and label.", schema(json!({ "path": path }), &["path"]), true),
        tool("write_xmp", "Writes the photo's OmaStudio edit, rating and label as an XMP sidecar for other editors. An XMP from another application is only replaced with force.",
            schema(json!({ "path": path, "recipe": recipe, "force": { "type": "boolean" } }), &["path"]), false),
        tool("gpu_status", "The GPU OmaStudio uses for compute stages (demosaic, point ops, local filters), or why it falls back to the CPU.", schema(json!({}), &[]), true),
        tool("npu_status", "Local AI models: whether ONNX Runtime is installed, its accelerators (NPU, GPU, CPU) and the installed models.", schema(json!({}), &[]), true),
        tool("ai_mask", "Adds a local adjustment layer masked by a local AI model (subject or sky) to the open photo.",
            schema(json!({ "kind": { "type": "string", "enum": ["subject", "sky"] } }), &["kind"]), false),
        tool("window_status", "State of the OmaStudio window: open photo, current recipe, view and theme.", schema(json!({}), &[]), true),
        tool("window_screenshot", "Returns a screenshot of the OmaStudio window.", schema(json!({}), &[]), true),
        tool("open_photo", "Opens a photo in the OmaStudio window.", schema(json!({ "path": path }), &["path"]), false),
        tool("apply_recipe", "Replaces the open photo's adjustments with a recipe.", schema(json!({ "recipe": recipe }), &["recipe"]), false),
        tool("adjust", "Changes exposure (EV) and/or white balance (Kelvin) of the open photo.",
            schema(json!({ "exposure": { "type": "number", "minimum": -5, "maximum": 5 }, "temperature": { "type": "number", "minimum": 2000, "maximum": 50000 } }), &[]), false),
        tool("apply_preset", "Applies one of the looks from the Looks panel to the open photo: Muted, Vivid, Warm portrait, Black and white or Teal and orange.", schema(json!({ "name": { "type": "string" } }), &["name"]), false),
        tool("apply_fuji_recipe", "Applies a recipe from the Fujifilm recipe library (by label or path) to the open photo.", schema(json!({ "name": { "type": "string" } }), &["name"]), false),
        tool("apply_camera_recipe", "Applies the recipe a Fujifilm photo was shot with to the open photo (the open photo's own by default).", schema(json!({ "path": path }), &[]), false),
        tool("set_zoom", "Zooms the window's viewport: a number is photo pixels per screen pixel (1 = 100%), or \"fit\".",
            schema(json!({ "scale": { "type": ["number", "string"] } }), &["scale"]), false),
    ]
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    str_arg(args, key).ok_or_else(|| format!("Missing argument: {key}"))
}

/// A recipe argument checked against the engine's recipe type, as JSON text.
fn recipe_arg(args: &Value) -> Result<Option<String>, String> {
    match args.get("recipe") {
        None | Some(Value::Null) => Ok(None),
        Some(r) => serde_json::from_value::<Recipe>(r.clone())
            .map_err(|e| format!("Invalid recipe: {e}"))
            .and_then(|mut r| {
                r.sanitize_for_local();
                serde_json::to_string(&r).map_err(|e| e.to_string())
            })
            .map(Some),
    }
}

fn text(value: impl std::fmt::Display) -> Vec<Value> {
    vec![json!({ "type": "text", "text": value.to_string() })]
}

#[derive(Debug, PartialEq, Eq)]
struct EngineCliCall {
    argv: Vec<String>,
    stdin: Option<String>,
    timeout: Duration,
}

fn build_engine_tool_cli(name: &str, args: &Value) -> Option<Result<EngineCliCall, String>> {
    let built: Result<EngineCliCall, String> = match name {
        "inspect_photo" => required(args, "path").map(|p| EngineCliCall {
            argv: vec!["inspect".into(), "--".into(), p.into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "auto_enhance" => required(args, "path").map(|p| EngineCliCall {
            argv: vec!["ai-auto".into(), "--".into(), p.into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "export_photo" => (|| {
            let path = required(args, "path")?;
            let mut argv = vec!["export".to_string()];
            let recipe_line = recipe_arg(args)?.map(|mut r| {
                r.push('\n');
                r
            });
            if recipe_line.is_some() {
                argv.extend(["--recipe".into(), "-".into()]);
            }
            if let Some(o) = args.get("options").filter(|o| o.is_object()) {
                argv.extend(["--options".into(), o.to_string()]);
            }
            argv.extend(["--".into(), path.into()]);
            Ok(EngineCliCall {
                argv,
                stdin: recipe_line,
                timeout: ENGINE_LONG_TIMEOUT,
            })
        })(),
        "scan_folder" => required(args, "dir").map(|d| EngineCliCall {
            argv: vec!["scan".into(), "--".into(), d.into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "catalog_query" => {
            let mut argv = vec!["catalog".to_string(), "query".into()];
            if let Some(r) = args.get("min_rating").and_then(Value::as_u64) {
                argv.extend(["--rating".into(), r.to_string()]);
            }
            for (key, flag) in [
                ("flag", "--flag"),
                ("camera_model", "--model"),
                ("search", "--search"),
            ] {
                if let Some(v) = str_arg(args, key) {
                    argv.extend([flag.into(), v.into()]);
                }
            }
            Ok(EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            })
        }
        "set_culling" => (|| {
            let path = required(args, "path")?;
            let mut argv = vec!["catalog".to_string(), "cull".into()];
            if let Some(r) = args.get("rating").and_then(Value::as_u64) {
                argv.extend(["--rating".into(), r.to_string()]);
            }
            for (key, flag) in [("flag", "--flag"), ("color_label", "--color")] {
                if let Some(v) = str_arg(args, key) {
                    argv.extend([flag.into(), v.into()]);
                }
            }
            argv.extend(["--".into(), path.into()]);
            Ok(EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            })
        })(),
        "read_fuji_recipe" => required(args, "path").map(|p| EngineCliCall {
            argv: vec!["fuji-recipe".into(), "--".into(), p.into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "list_fuji_recipes" => Ok(EngineCliCall {
            argv: vec!["fuji-recipe".into(), "list".into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "save_fuji_recipe" => required(args, "path").map(|p| {
            let mut argv = vec!["fuji-recipe".to_string(), "save".into()];
            if let Some(label) = str_arg(args, "label") {
                argv.extend(["--label".into(), label.into()]);
            }
            argv.extend(["--".into(), p.into()]);
            EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            }
        }),
        "merge_pixel_shift" => (|| {
            let paths: Vec<String> = args
                .get("paths")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            if paths.len() < 2 {
                return Err("paths needs at least two RAF files".to_string());
            }
            let mut argv = vec!["fuji-pixel-shift".to_string()];
            if let Some(out) = str_arg(args, "out") {
                argv.extend(["--out".into(), out.into()]);
            }
            argv.push("--".into());
            argv.extend(paths);
            Ok(EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_LONG_TIMEOUT,
            })
        })(),
        "fuji_camera" => match str_arg(args, "action") {
            Some(a @ ("list" | "info" | "presets")) => Ok(EngineCliCall {
                argv: vec!["fuji-camera".into(), a.into()],
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            }),
            _ => Err("action must be list, info or presets".to_string()),
        },
        "fuji_camera_convert" => (|| {
            let path = required(args, "path")?;
            let mut argv = vec!["fuji-camera".to_string(), "convert".into()];
            for (key, flag) in [("recipe_file", "--recipe"), ("out", "--out")] {
                if let Some(v) = str_arg(args, key) {
                    argv.extend([flag.into(), v.into()]);
                }
            }
            argv.extend(["--".into(), path.into()]);
            Ok(EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            })
        })(),
        "fuji_camera_write_preset" => (|| {
            let slot = args
                .get("slot")
                .and_then(Value::as_u64)
                .filter(|s| (1..=7).contains(s))
                .ok_or("slot must be 1-7")?;
            let file = required(args, "recipe_file")?;
            let mut argv = vec!["fuji-camera".to_string(), "write-preset".into()];
            if let Some(label) = str_arg(args, "label") {
                argv.extend(["--label".into(), label.into()]);
            }
            argv.extend(["--".into(), slot.to_string(), file.into()]);
            Ok(EngineCliCall {
                argv,
                stdin: None,
                timeout: ENGINE_TIMEOUT,
            })
        })(),
        "read_xmp" => required(args, "path").map(|p| EngineCliCall {
            argv: vec!["xmp".into(), "import".into(), "--".into(), p.into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "write_xmp" => (|| {
            let path = required(args, "path")?;
            let mut argv = vec!["xmp".to_string(), "export".into()];
            let recipe_line = recipe_arg(args)?.map(|mut r| {
                r.push('\n');
                r
            });
            if recipe_line.is_some() {
                argv.extend(["--recipe".into(), "-".into()]);
            }
            if args.get("force").and_then(Value::as_bool) == Some(true) {
                argv.push("--force".into());
            }
            argv.extend(["--".into(), path.into()]);
            Ok(EngineCliCall {
                argv,
                stdin: recipe_line,
                timeout: ENGINE_TIMEOUT,
            })
        })(),
        "gpu_status" => Ok(EngineCliCall {
            argv: vec!["gpu".into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        "npu_status" => Ok(EngineCliCall {
            argv: vec!["npu".into()],
            stdin: None,
            timeout: ENGINE_TIMEOUT,
        }),
        _ => return None,
    };
    Some(built)
}

fn build_render_preview_cli(args: &Value, out_str: &str) -> Result<EngineCliCall, String> {
    let path = required(args, "path")?;
    let mut argv = vec!["render".to_string(), "--out".into(), out_str.to_string()];
    let recipe_line = recipe_arg(args)?.map(|mut r| {
        r.push('\n');
        r
    });
    if recipe_line.is_some() {
        argv.extend(["--recipe".into(), "-".into()]);
    }
    argv.extend(["--".into(), path.into()]);
    Ok(EngineCliCall {
        argv,
        stdin: recipe_line,
        timeout: ENGINE_TIMEOUT,
    })
}

fn call_tool(name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
    if let Some(built) = build_engine_tool_cli(name, args) {
        return Some(
            built
                .and_then(|c| {
                    engine_with_stdin(&c.argv, c.stdin.as_deref().map(str::as_bytes), c.timeout)
                })
                .map(text),
        );
    }
    let result = match name {
        "render_preview" => render_preview(args),
        "ai_mask" => required(args, "kind").and_then(|k| window("aiMask", vec![k.into()])).map(text),
        "window_status" => window("getStatus", vec![]).map(text),
        "window_screenshot" => window_screenshot(),
        "open_photo" => required(args, "path").and_then(|p| window("openPhoto", vec![p.into()])).map(text),
        "apply_recipe" => recipe_arg(args)
            .and_then(|r| r.ok_or_else(|| "Missing argument: recipe".to_string()))
            .and_then(|r| window("applyRecipe", vec![r.into()]))
            .map(text),
        "adjust" => (|| {
            let mut done = Vec::new();
            if let Some(ev) = args.get("exposure").and_then(Value::as_f64) {
                window("setExposure", vec![ev.into()])?;
                done.push(format!("exposure {ev:+} EV"));
            }
            if let Some(k) = args.get("temperature").and_then(Value::as_f64) {
                window("setWarmth", vec![k.into()])?;
                done.push(format!("white balance {k} K"));
            }
            if done.is_empty() {
                return Err("Give exposure and/or temperature".to_string());
            }
            Ok(text(format!("Set {}", done.join(", "))))
        })(),
        "apply_preset" => required(args, "name").and_then(|n| window("applyPreset", vec![n.into()])).map(text),
        "apply_fuji_recipe" => required(args, "name").and_then(|n| window("applyFujiRecipe", vec![n.into()])).map(text),
        "apply_camera_recipe" => window("applyCameraRecipe", vec![str_arg(args, "path").unwrap_or("").into()]).map(text),
        "set_zoom" => match args.get("scale") {
            Some(s @ (Value::Number(_) | Value::String(_))) => window("setZoom", vec![s.clone()]).map(text),
            _ => Err("scale must be a number or \"fit\"".to_string()),
        },
        _ => return None,
    };
    Some(result)
}

const ENGINE_TIMEOUT: Duration = Duration::from_secs(120);
const ENGINE_LONG_TIMEOUT: Duration = Duration::from_secs(300);

fn engine_with_stdin<S: AsRef<str>>(args: &[S], stdin_data: Option<&[u8]>, timeout: Duration) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot find omastudio-engine: {e}"))?;
    let mut cmd = security::secure_command_os(exe.as_os_str());
    cmd.args(args.iter().map(AsRef::as_ref));
    if stdin_data.is_none() {
        cmd.stdin(Stdio::null());
    }
    let (exit_code, stdout_bytes, _stderr_bytes) = security::run_bounded_command_with_stdin(cmd, timeout, stdin_data)
        .map_err(|e| format!("Cannot run omastudio-engine: {e}"))?;
    let stdout = String::from_utf8_lossy(&stdout_bytes);
    let answer: Value = serde_json::from_str(stdout.trim()).map_err(|_| {
        let first = stdout.lines().next().unwrap_or("").trim();
        if first.is_empty() { format!("omastudio-engine exited with code {exit_code}") } else { first.to_string() }
    })?;
    if answer.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(answer.get("error").and_then(Value::as_str).unwrap_or("Command failed").to_string());
    }
    let data = answer.get("data").cloned().unwrap_or(answer);
    Ok(serde_json::to_string_pretty(&data).unwrap_or_default())
}

fn render_preview(args: &Value) -> Result<Vec<Value>, String> {
    let preview_dir = security::get_secure_preview_dir();
    security::ensure_secure_dir(&preview_dir).map_err(|e| e.to_string())?;
    let (guard, _file) = security::TempFileGuard::create_in_dir(&preview_dir, "omastudio_mcp", ".ppm", 0o600)
        .map_err(|e| e.to_string())?;
    let out_str = guard.path().to_string_lossy().into_owned();
    let call = build_render_preview_cli(args, &out_str)?;
    let summary = engine_with_stdin(&call.argv, call.stdin.as_deref().map(str::as_bytes), call.timeout)?;
    let image = image_content(guard.path())?;
    drop(guard);
    // Clipping figures as text; the image path is a temporary file and the
    // histogram bins are visible in the image anyway
    let data: Value = serde_json::from_str(&summary).unwrap_or(Value::Null);
    let clipping = json!({
        "shadow_clipping_percent": data["histogram"]["shadow_clipping_percent"],
        "highlight_clipping_percent": data["histogram"]["highlight_clipping_percent"],
    });
    let mut content = vec![image];
    content.extend(text(clipping));
    Ok(content)
}

/// Encodes an image file as JPEG content, at most IMAGE_SIDE pixels on the long side.
fn image_content(path: &Path) -> Result<Value, String> {
    use std::os::unix::fs::OpenOptionsExt;

    const MAX_MCP_IMAGE_FILE_BYTES: u64 = 64 << 20;
    const MAX_MCP_IMAGE_ALLOC_BYTES: u64 = 32 << 20;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("Cannot stat {}: {e}", path.display()))?;
    if !meta.file_type().is_file() || meta.len() > MAX_MCP_IMAGE_FILE_BYTES {
        return Err(format!("Cannot read {}: invalid or oversized image file", path.display()));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(MAX_MCP_IMAGE_ALLOC_BYTES);
    let mut reader = image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    reader.limits(limits);
    let img = reader.decode().map_err(|e| format!("Cannot decode {}: {e}", path.display()))?;
    let img = if img.width().max(img.height()) > IMAGE_SIDE { img.thumbnail(IMAGE_SIDE, IMAGE_SIDE) } else { img };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88)
        .encode_image(&img.to_rgb8())
        .map_err(|e| e.to_string())?;
    Ok(json!({ "type": "image", "data": base64(&jpeg), "mimeType": "image/jpeg" }))
}

fn base64(bytes: &[u8]) -> String {
    omastudio_engine::util::base64::encode(bytes)
}

fn socket_path() -> PathBuf {
    omastudio_engine::paths::app_runtime_dir().join("ipc.sock")
}

/// Calls a method of the running window (same protocol as `omastudio ipc`).
fn window(method: &str, args: Vec<Value>) -> Result<String, String> {
    let mut stream = UnixStream::connect(socket_path())
        .map_err(|_| "The OmaStudio window is not running. Start it with `omastudio`.".to_string())?;
    stream.set_read_timeout(Some(WINDOW_TIMEOUT)).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
    let request = json!({ "method": method, "args": args });
    stream.write_all(format!("{request}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream.take(MAX_LINE)).read_line(&mut reply).map_err(|e| e.to_string())?;
    if !reply.ends_with('\n') && reply.len() as u64 >= MAX_LINE {
        return Err("Error: window reply exceeded maximum line length".to_string());
    }
    let reply = reply.trim_end().to_string();
    if reply.starts_with("Error:") {
        return Err(reply);
    }
    // Pretty-print JSON answers, pass plain text through
    Ok(serde_json::from_str::<Value>(&reply)
        .ok()
        .filter(|v| v.is_object() || v.is_array())
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or(reply))
}

fn window_screenshot() -> Result<Vec<Value>, String> {
    let preview_dir = security::get_secure_preview_dir();
    security::ensure_secure_dir(&preview_dir).map_err(|e| e.to_string())?;
    let (guard, _file) = security::TempFileGuard::create_in_dir(&preview_dir, "omastudio_mcp_window", ".png", 0o600)
        .map_err(|e| e.to_string())?;
    // The window answers once the file is written, or with an error when it can't
    // draw (a hidden workspace)
    window("screenshot", vec![guard.path().to_string_lossy().into_owned().into()])?;
    let image = image_content(guard.path()).map_err(|_| "The window did not save a screenshot".to_string())?;
    drop(guard);
    Ok(vec![image])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_line_drops_the_rest_of_an_over_long_line() {
        let data = vec![b'x'; 100_000].into_iter().chain(b"\n{\"next\":1}\n".iter().copied()).collect::<Vec<u8>>();
        // A small buffer, so the newline is several fill_buf calls away
        let mut input = BufReader::with_capacity(4096, &data[..]);
        skip_line(&mut input).unwrap();
        let mut rest = String::new();
        input.read_line(&mut rest).unwrap();
        assert_eq!(rest, "{\"next\":1}\n");
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn initialize_and_list() {
        let init = handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        let unknown = handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } })).unwrap();
        assert_eq!(unknown["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
        assert!(handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let list = handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
        let missing = handle(&json!({ "jsonrpc": "2.0", "id": 4, "method": "nope" })).unwrap();
        assert_eq!(missing["error"]["code"], -32601);
        let bad = handle(&json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "apply_recipe", "arguments": { "recipe": { "exposure": "bright" } } } })).unwrap();
        assert_eq!(bad["result"]["isError"], true);
    }

    #[test]
    fn o13_o14_mcp_engine_cli_builders_place_flags_before_dashdash_and_roundtrip_cli_parsers() {
        use crate::cli::{self, catalog, fuji, xmp};

        // 1. Verify all 18 engine tools generate expected -- boundaries
        assert_eq!(
            build_engine_tool_cli("inspect_photo", &json!({"path": "-p.raf"})).unwrap().unwrap().argv,
            vec!["inspect", "--", "-p.raf"]
        );
        assert_eq!(
            build_engine_tool_cli("auto_enhance", &json!({"path": "-p.raf"})).unwrap().unwrap().argv,
            vec!["ai-auto", "--", "-p.raf"]
        );
        assert_eq!(
            build_engine_tool_cli("scan_folder", &json!({"dir": "--Archive"})).unwrap().unwrap().argv,
            vec!["scan", "--", "--Archive"]
        );
        assert_eq!(
            build_engine_tool_cli("catalog_query", &json!({"min_rating": 4, "flag": "pick", "camera_model": "GFX", "search": "--rating"})).unwrap().unwrap().argv,
            vec!["catalog", "query", "--rating", "4", "--flag", "pick", "--model", "GFX", "--search", "--rating"]
        );
        assert_eq!(
            build_engine_tool_cli("list_fuji_recipes", &json!({})).unwrap().unwrap().argv,
            vec!["fuji-recipe", "list"]
        );
        assert_eq!(
            build_engine_tool_cli("save_fuji_recipe", &json!({"path": "-p.raf", "label": "--device"})).unwrap().unwrap().argv,
            vec!["fuji-recipe", "save", "--label", "--device", "--", "-p.raf"]
        );
        assert_eq!(
            build_engine_tool_cli("fuji_camera", &json!({"action": "presets"})).unwrap().unwrap().argv,
            vec!["fuji-camera", "presets"]
        );
        assert_eq!(
            build_engine_tool_cli("gpu_status", &json!({})).unwrap().unwrap().argv,
            vec!["gpu"]
        );
        assert_eq!(
            build_engine_tool_cli("npu_status", &json!({})).unwrap().unwrap().argv,
            vec!["npu"]
        );

        // 2. End-to-end round-trip through crate::cli parsers with adversarial flag-colliding paths
        let read_xmp = build_engine_tool_cli("read_xmp", &json!({"path": "--save"})).unwrap().unwrap();
        assert_eq!(read_xmp.argv[0], "xmp");
        assert_eq!(
            xmp::parse_command(&read_xmp.argv[1..]).unwrap(),
            xmp::XmpCommand::Import { photo: "--save".into(), from: None, save: false }
        );

        let write_xmp = build_engine_tool_cli("write_xmp", &json!({"path": "--force", "force": false})).unwrap().unwrap();
        assert_eq!(
            xmp::parse_command(&write_xmp.argv[1..]).unwrap(),
            xmp::XmpCommand::Export { photo: "--force".into(), recipe: None, out: None, force: false }
        );

        let ps = build_engine_tool_cli("merge_pixel_shift", &json!({"paths": ["--out", "b.raf"]})).unwrap().unwrap();
        assert_eq!(ps.argv[0], "fuji-pixel-shift");
        assert_eq!(
            fuji::parse_pixel_shift_command(&ps.argv[1..]).unwrap(),
            (vec![PathBuf::from("--out"), PathBuf::from("b.raf")], None)
        );

        for sub_name in ["list", "save"] {
            let rd = build_engine_tool_cli("read_fuji_recipe", &json!({"path": sub_name})).unwrap().unwrap();
            assert_eq!(rd.argv[0], "fuji-recipe");
            assert_eq!(
                fuji::parse_recipe_command(&rd.argv[1..]).unwrap(),
                fuji::FujiRecipeCommand::Read {
                    path: sub_name.into(),
                    label: None,
                    device: None,
                }
            );
        }

        let cull = build_engine_tool_cli(
            "set_culling",
            &json!({"path": "--rating", "rating": 5, "color_label": "--flag"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(cull.argv[0], "catalog");
        assert_eq!(
            catalog::parse_command(&cull.argv[1..]).unwrap(),
            catalog::CatalogCommand::Cull {
                path: "--rating".into(),
                rating: Some(5),
                flag: None,
                color: Some("--flag".into()),
            }
        );

        let render = build_render_preview_cli(
            &json!({"path": "--out", "recipe": {"exposure": 0.5}}),
            "/tmp/preview.ppm",
        )
        .unwrap();
        assert_eq!(render.argv[0], "render");
        assert!(render.stdin.is_some());
        let parsed_render = cli::parse_render_args(&render.argv[1..]).unwrap();
        assert_eq!(parsed_render.raw_path, "--out");
        assert_eq!(parsed_render.recipe_arg.as_deref(), Some("-"));
        assert_eq!(parsed_render.out_path.as_deref(), Some("/tmp/preview.ppm"));

        let exp = build_engine_tool_cli(
            "export_photo",
            &json!({"path": "--options", "options": {"format": "jpeg"}}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(exp.argv[0], "export");
        let parsed_exp = cli::parse_export_args(&exp.argv[1..]).unwrap();
        assert_eq!(parsed_exp.raw_path, "--options");
        assert_eq!(parsed_exp.options.format, "jpeg");

        let conv = build_engine_tool_cli(
            "fuji_camera_convert",
            &json!({"path": "--recipe", "recipe_file": "--out", "out": "x.jpg"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(conv.argv[0], "fuji-camera");
        assert_eq!(
            fuji::parse_camera_command(&conv.argv[1..]).unwrap(),
            fuji::FujiCameraCommand::Convert {
                raf_path: "--recipe".into(),
                recipe: Some("--out".into()),
                out: Some("x.jpg".into()),
            }
        );

        let wp = build_engine_tool_cli(
            "fuji_camera_write_preset",
            &json!({"slot": 2, "recipe_file": "--label", "label": "L"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(wp.argv[0], "fuji-camera");
        assert_eq!(
            fuji::parse_camera_command(&wp.argv[1..]).unwrap(),
            fuji::FujiCameraCommand::WritePreset {
                slot: 2,
                src: "--label".into(),
                label: Some("L".into()),
            }
        );
    }
}
