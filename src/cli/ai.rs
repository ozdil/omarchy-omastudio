//! AI edit assistant and ONNX Runtime mask segmentation CLI commands (`ai`, `ai-mask`).

use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use omastudio_engine::{
    ai::{assistant, provider},
    ml, pipeline,
    raw::RawImage,
    recipe::Recipe,
    security,
};

use super::inspect::render_file;
use super::{
    ResponseWrapper, check_max_positionals, parse_args, parse_last_value, parse_no_args,
    print_json, read_recipe_arg,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AiCommand {
    Providers,
    Local,
    Key {
        provider: &'static provider::Provider,
        delete: bool,
    },
    Use {
        choice: provider::Choice,
    },
    Edit {
        photo: String,
        prompt: String,
        recipe: Option<String>,
        provider_id: Option<String>,
        model: Option<String>,
    },
}

fn lookup_provider(id: Option<&String>) -> Result<&'static provider::Provider, String> {
    let id = id.ok_or(
        "Missing provider: anthropic, openai, openrouter, gemini, omarchy, omarchy-local, ollama or lmstudio",
    )?;
    provider::find(id).ok_or_else(|| format!("Unknown provider {id}"))
}

pub(crate) fn parse_command(args: &[String]) -> Result<AiCommand, String> {
    match args.first().map(String::as_str) {
        None => Ok(AiCommand::Providers),
        Some("providers") => {
            parse_no_args(&args[1..])?;
            Ok(AiCommand::Providers)
        }
        Some("local") => {
            parse_no_args(&args[1..])?;
            Ok(AiCommand::Local)
        }
        Some("key") => {
            let parsed = parse_args(&args[1..], &[], &["--delete"])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let provider = lookup_provider(parsed.positionals.first())?;
            Ok(AiCommand::Key {
                provider,
                delete: parsed.has("--delete"),
            })
        }
        Some("use") => {
            let parsed = parse_args(&args[1..], &["--endpoint"], &[])?;
            check_max_positionals(&parsed.positionals, 2)?;
            let provider = lookup_provider(parsed.positionals.first())?;
            let model = parsed.positionals.get(1).cloned().unwrap_or_default();
            let endpoint = parse_last_value(&parsed, "--endpoint", |raw| {
                let trimmed = raw.trim();
                provider::checked_endpoint(trimmed)?;
                Ok(trimmed.to_string())
            })?;
            Ok(AiCommand::Use {
                choice: provider::Choice {
                    provider: provider.id.to_string(),
                    model,
                    endpoint,
                },
            })
        }
        Some("edit") => {
            let parsed = parse_args(
                &args[1..],
                &["--prompt", "--recipe", "--provider", "--model"],
                &[],
            )?;
            check_max_positionals(&parsed.positionals, 1)?;
            let photo = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Usage: ai edit <photo> [--prompt P] [--recipe JSON|-]")?;
            Ok(AiCommand::Edit {
                photo,
                prompt: parsed.value("--prompt").unwrap_or("").to_string(),
                recipe: parsed.value("--recipe").map(str::to_string),
                provider_id: parsed.value("--provider").map(str::to_string),
                model: parsed.value("--model").map(str::to_string),
            })
        }
        Some(other) => Err(format!("Unknown ai command: {other}")),
    }
}

fn create_secure_preview_temp(
    dir: &Path,
    prefix: &str,
    suffix: &str,
) -> Result<(security::TempFileGuard, std::fs::File), String> {
    security::ensure_secure_dir(dir).map_err(|e| e.to_string())?;
    security::TempFileGuard::create_in_dir(dir, prefix, suffix, 0o600).map_err(|e| e.to_string())
}

/// Segments the photo with a local model and stores the mask for a Bitmap layer.
pub fn run_mask(photo: &str, kind: &str, model: Option<String>) -> Result<serde_json::Value, String> {
    if !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || kind.is_empty() {
        return Err("Invalid mask kind".to_string());
    }
    const MAX_MODEL_BYTES: u64 = 1 << 30;
    let model = model.map(PathBuf::from).unwrap_or_else(|| ml::models_dir().join(format!("{kind}.onnx")));
    if !model.is_file() {
        return Err(format!(
            "No {kind} model: put an ONNX segmentation model at {} (for example U2-Net, IS-Net or BiRefNet)",
            model.display()
        ));
    }
    security::verify_safe_file(&model)
        .map_err(|e| format!("Invalid model file {}: {e}", model.display()))?;
    let model_len = std::fs::metadata(&model)
        .map_err(|e| format!("Cannot inspect model {}: {e}", model.display()))?
        .len();
    if model_len > MAX_MODEL_BYTES {
        return Err(format!("Model {} exceeds maximum allowed size (1 GiB)", model.display()));
    }
    // The neutral development of the whole frame, which Bitmap layers are mapped onto
    let (guard, _file) =
        create_secure_preview_temp(&security::get_secure_preview_dir(), "omastudio_mask", ".ppm")?;
    let rendered = render_file(photo, &Recipe::default(), 0.0, &guard.path().to_string_lossy());
    let image = rendered.and_then(|_| image::open(guard.path()).map_err(|e| e.to_string()));
    drop(guard);
    let image = image?.to_rgb8();
    let mask = ml::segment(&model, &image)?;

    let dir = pipeline::layers::masks_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = Path::new(photo).file_stem().and_then(|s| s.to_str()).unwrap_or("photo");
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let out = dir.join(format!("{stem}-{kind}-{stamp}.png"));
    let gray = image::GrayImage::from_raw(mask.width, mask.height, mask.data).ok_or("Mask size mismatch")?;
    let mut png = Vec::new();
    gray.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    security::atomic_write_user(&out, &png).map_err(|e| format!("Cannot write {}: {e}", out.display()))?;
    Ok(serde_json::json!({
        "path": out,
        "kind": kind,
        "width": mask.width,
        "height": mask.height,
        "provider": mask.provider,
        "model": model,
    }))
}

/// `ai providers | local | key <provider> [--delete] | use <provider> [model] [--endpoint URL] |
/// edit <photo> [--prompt P] [--recipe JSON|-] [--provider X] [--model M]`.
pub fn run(args: &[String]) {
    let result: Result<serde_json::Value, String> = parse_command(args).and_then(|cmd| match cmd {
        AiCommand::Providers => Ok(serde_json::json!({
            "providers": provider::status(),
            "choice": provider::load_choice(),
        })),
        AiCommand::Local => {
            provider::connect_local().and_then(|c| serde_json::to_value(&c).map_err(|e| e.to_string()))
        }
        AiCommand::Key { provider: p, delete } => {
            if delete {
                return provider::delete_key(p)
                    .map(|_| serde_json::json!({ "provider": p.id, "stored": false }));
            }
            // The key comes on stdin so it never shows up in the process list
            let mut key = String::new();
            io::Read::take(io::stdin().lock(), 4096)
                .read_line(&mut key)
                .map_err(|e| e.to_string())?;
            provider::store_key(p, &key)
                .map(|_| serde_json::json!({ "provider": p.id, "stored": true }))
        }
        AiCommand::Use { mut choice } => {
            if choice.provider == "omarchy" && choice.model.trim().is_empty() {
                choice.model = omastudio_engine::ai::agent::default_agent().unwrap_or_default();
            }
            provider::save_choice(&choice)
                .and_then(|_| serde_json::to_value(&choice).map_err(|e| e.to_string()))
        }
        AiCommand::Edit {
            photo,
            prompt,
            recipe,
            provider_id,
            model,
        } => ai_edit(&photo, &prompt, recipe, provider_id, model),
    });
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}

/// Shows the photo, as developed with `recipe`, to the chosen model and applies its edit.
fn ai_edit(
    photo: &str,
    prompt: &str,
    recipe: Option<String>,
    provider_id: Option<String>,
    model: Option<String>,
) -> Result<serde_json::Value, String> {
    let current: Recipe = match recipe {
        Some(r) => read_recipe_arg(&r)?,
        None => Recipe::default(),
    };
    let target = provider::resolve(provider_id.as_deref(), model.as_deref())?;

    let (guard, _file) =
        create_secure_preview_temp(&security::get_secure_preview_dir(), "omastudio_ai", ".ppm")?;
    let rendered = render_file(photo, &current, 0.0, &guard.path().to_string_lossy());
    let image = rendered
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|_| image::open(guard.path()).map_err(|e| e.to_string()));
    drop(guard);
    let (rendered, image) = (rendered?, image?);
    let image = image.thumbnail(1280, 1280).to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&image)
        .map_err(|e| e.to_string())?;

    let meta = RawImage::open(photo).ok().and_then(|r| r.get_metadata().ok());
    let camera = match meta {
        Some(m) => serde_json::json!({
            "camera": format!("{} {}", m.make, m.model).trim(),
            "lens": m.lens,
            "iso": m.iso,
            "shutter_s": m.shutter,
            "aperture": m.aperture,
            "focal_length_mm": m.focal_length,
            "shadow_clipping_percent": rendered.histogram.shadow_clipping_percent,
            "highlight_clipping_percent": rendered.histogram.highlight_clipping_percent,
        }),
        None => serde_json::json!({}),
    };
    let answer = provider::ask_json(
        &target,
        assistant::SYSTEM,
        &jpeg,
        &assistant::request_text(prompt, &current, &camera),
        &assistant::schema(),
    )?;
    let (recipe, explanation) = assistant::merge(&current, &answer);
    Ok(serde_json::json!({
        "recipe": recipe,
        "explanation": explanation,
        "provider": target.provider.id,
        "model": target.model,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d11_create_secure_preview_temp_enforces_secure_dir_and_0600_file() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!(
            "omastudio_cli_ai_d11_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let target_dir = base.join("target_dir");
        std::fs::create_dir_all(&target_dir).unwrap();
        let sym_dir = base.join("sym_dir");
        std::os::unix::fs::symlink(&target_dir, &sym_dir).unwrap();

        // 1. Symlinked preview directory must fail closed and leave target untouched
        assert!(create_secure_preview_temp(&sym_dir, "omastudio_ai", ".ppm").is_err());
        assert_eq!(std::fs::read_dir(&target_dir).unwrap().count(), 0);

        // 2. Real directory with loose mode 0755 is tightened to 0700 and file is 0600 & unlinked on drop
        let loose_dir = base.join("loose_dir");
        std::fs::create_dir(&loose_dir).unwrap();
        std::fs::set_permissions(&loose_dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        let created_path = {
            let (guard, _file) =
                create_secure_preview_temp(&loose_dir, "omastudio_ai", ".ppm").unwrap();
            let dir_mode = std::fs::symlink_metadata(&loose_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
            let file_meta = std::fs::symlink_metadata(guard.path()).unwrap();
            assert!(!file_meta.file_type().is_symlink());
            assert_eq!(file_meta.permissions().mode() & 0o777, 0o600);
            guard.path().to_path_buf()
        };
        assert!(!created_path.exists(), "TempFileGuard must unlink preview temp on drop");

        let _ = std::fs::remove_dir_all(&base);
    }
}
