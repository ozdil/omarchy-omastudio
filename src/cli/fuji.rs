//! Fujifilm CLI commands (`fuji-recipe`, `fuji-camera`, `fuji-pixel-shift`, `fuji-compat`, `fuji-calibrate`).

use std::path::{Path, PathBuf};

use omastudio_engine::{fuji, ptp, recipe::Recipe, security};
use serde::Serialize;

use super::{ResponseWrapper, check_max_positionals, parse_args, parse_no_args, print_json};

#[derive(Serialize)]
pub struct FujiRecipeResult {
    #[serde(flatten)]
    pub profile: fuji::fp1::Profile,
    pub omastudio: Recipe,
}

impl FujiRecipeResult {
    pub fn new(profile: fuji::fp1::Profile) -> Self {
        let omastudio = profile.recipe.to_recipe_for_photo(true);
        Self { profile, omastudio }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FujiRecipeCommand {
    List,
    Save {
        path: String,
        label: Option<String>,
        device: Option<String>,
    },
    Export {
        src: String,
        out: String,
        label: Option<String>,
        device: Option<String>,
    },
    Read {
        path: String,
        label: Option<String>,
        device: Option<String>,
    },
}

pub(crate) fn parse_recipe_command(args: &[String]) -> Result<FujiRecipeCommand, String> {
    match args.first().map(String::as_str) {
        None => Err(
            "Usage: fuji-recipe <raf|jpg|fp1|txt> | list | save <file> | export <file> <out.fp1>"
                .to_string(),
        ),
        Some("list") => {
            parse_no_args(&args[1..])?;
            Ok(FujiRecipeCommand::List)
        }
        Some("save") => {
            let parsed = parse_args(&args[1..], &["--label", "--device"], &[])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let path = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Missing recipe source file")?;
            Ok(FujiRecipeCommand::Save {
                path,
                label: parsed.value("--label").map(str::to_string),
                device: parsed.value("--device").map(str::to_string),
            })
        }
        Some("export") => {
            let parsed = parse_args(&args[1..], &["--label", "--device"], &[])?;
            if parsed.positionals.len() != 2 {
                return Err(
                    "Usage: fuji-recipe export <file> <out.fp1> [--label L] [--device D]"
                        .to_string(),
                );
            }
            Ok(FujiRecipeCommand::Export {
                src: parsed.positionals[0].clone(),
                out: parsed.positionals[1].clone(),
                label: parsed.value("--label").map(str::to_string),
                device: parsed.value("--device").map(str::to_string),
            })
        }
        Some(_) => {
            let parsed = parse_args(args, &["--label", "--device"], &[])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let path = parsed.positionals.first().cloned().ok_or(
                "Usage: fuji-recipe <raf|jpg|fp1|txt> | list | save <file> | export <file> <out.fp1>",
            )?;
            Ok(FujiRecipeCommand::Read {
                path,
                label: parsed.value("--label").map(str::to_string),
                device: parsed.value("--device").map(str::to_string),
            })
        }
    }
}

fn import_profile(
    path: &str,
    label: Option<String>,
    device: Option<String>,
) -> Result<fuji::fp1::Profile, String> {
    let mut profile = fuji::library::import(Path::new(path))?;
    if let Some(label) = label {
        profile.label = label;
    }
    if let Some(device) = device {
        profile.device = device;
    }
    Ok(profile)
}

/// `fuji-recipe <file>`, `fuji-recipe list`, `fuji-recipe save <file> [--label L]`,
/// `fuji-recipe export <file> <out.fp1> [--label L] [--device D]`.
pub fn run_recipe(args: &[String]) {
    let result: Result<serde_json::Value, String> =
        parse_recipe_command(args).and_then(|cmd| match cmd {
            FujiRecipeCommand::List => serde_json::to_value(
                fuji::library::list()
                    .into_iter()
                    .map(|e| serde_json::json!({ "path": e.path, "recipe": FujiRecipeResult::new(e.profile) }))
                    .collect::<Vec<_>>(),
            )
            .map_err(|e| e.to_string()),
            FujiRecipeCommand::Save { path, label, device } => import_profile(&path, label, device)
                .and_then(|p| fuji::library::save(&p))
                .map(|saved| serde_json::json!({ "path": saved })),
            FujiRecipeCommand::Export {
                src,
                out,
                label,
                device,
            } => import_profile(&src, label, device)
                .and_then(|p| fuji::library::export(&p, Path::new(&out)))
                .map(|_| serde_json::json!({ "path": out })),
            FujiRecipeCommand::Read { path, label, device } => import_profile(&path, label, device)
                .and_then(|p| serde_json::to_value(FujiRecipeResult::new(p)).map_err(|e| e.to_string())),
        });
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FujiCameraCommand {
    List,
    Info,
    Presets,
    Convert {
        raf_path: String,
        recipe: Option<String>,
        out: Option<String>,
    },
    WritePreset {
        slot: u8,
        src: String,
        label: Option<String>,
    },
}

pub(crate) fn parse_camera_command(args: &[String]) -> Result<FujiCameraCommand, String> {
    match args.first().map(String::as_str) {
        None => Ok(FujiCameraCommand::Info),
        Some("list") => {
            parse_no_args(&args[1..])?;
            Ok(FujiCameraCommand::List)
        }
        Some("info") => {
            parse_no_args(&args[1..])?;
            Ok(FujiCameraCommand::Info)
        }
        Some("presets") => {
            parse_no_args(&args[1..])?;
            Ok(FujiCameraCommand::Presets)
        }
        Some("convert") => {
            let parsed = parse_args(&args[1..], &["--recipe", "--out"], &[])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let raf_path = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Missing RAF file")?;
            Ok(FujiCameraCommand::Convert {
                raf_path,
                recipe: parsed.value("--recipe").map(str::to_string),
                out: parsed.value("--out").map(str::to_string),
            })
        }
        Some("write-preset") => {
            let parsed = parse_args(&args[1..], &["--label"], &[])?;
            check_max_positionals(&parsed.positionals, 2)?;
            let slot: u8 = parsed
                .positionals
                .first()
                .and_then(|s| s.strip_prefix(['C', 'c']).unwrap_or(s).parse::<u8>().ok())
                .filter(|n| (1..=7).contains(n))
                .ok_or("Slot must be 1-7 (or C1-C7)")?;
            let src = parsed
                .positionals
                .get(1)
                .cloned()
                .ok_or("Missing recipe file")?;
            Ok(FujiCameraCommand::WritePreset {
                slot,
                src,
                label: parsed.value("--label").map(str::to_string),
            })
        }
        Some(other) => Err(format!("Unknown fuji-camera command: {other}")),
    }
}

/// `fuji-camera list | info | presets | convert <raf> [--recipe <file>] [--out <jpg>] |
/// write-preset <slot> <file> [--label L]`: Fujifilm cameras on USB.
pub fn run_camera(args: &[String]) {
    use fuji::ptp::Camera;
    let result: Result<serde_json::Value, String> = (|| {
        let cmd = parse_camera_command(args)?;
        if matches!(cmd, FujiCameraCommand::List) {
            let cams = ptp::usb::list_cameras(Some(fuji::ptp::VENDOR_ID)).map_err(|e| e.to_string())?;
            return serde_json::to_value(cams).map_err(|e| e.to_string());
        }
        let mut cam = Camera::connect().map_err(|e| e.to_string())?;
        let out = match cmd {
            FujiCameraCommand::List => unreachable!(),
            FujiCameraCommand::Info => {
                Ok(serde_json::json!({ "device": cam.info, "raw_conversion": cam.can_convert() }))
            }
            FujiCameraCommand::Presets => cam.presets().map_err(|e| e.to_string()).map(|presets| {
                presets
                    .into_iter()
                    .map(|p| {
                        let omastudio = p.recipe.to_recipe_for_photo(true);
                        serde_json::json!({ "slot": p.slot, "name": p.name, "recipe": p.recipe, "omastudio": omastudio })
                    })
                    .collect()
            }),
            FujiCameraCommand::Convert {
                raf_path,
                recipe,
                out,
            } => {
                let raf = security::read_secure_file(Path::new(&raf_path), 1024 * 1024 * 1024)
                    .map_err(|e| format!("Cannot read {}: {}", raf_path, e))?;
                let recipe = match recipe {
                    Some(f) => Some(fuji::library::import(Path::new(&f))?.recipe),
                    None => None,
                };
                let out_path = out.unwrap_or_else(|| {
                    Path::new(&raf_path).with_extension("camera.jpg").to_string_lossy().into_owned()
                });
                let jpeg = cam.convert_raf(&raf, recipe.as_ref()).map_err(|e| e.to_string())?;
                security::atomic_write_user(Path::new(&out_path), &jpeg)
                    .map_err(|e| format!("Cannot write {}: {}", out_path, e))?;
                Ok(serde_json::json!({ "path": out_path, "bytes": jpeg.len() }))
            }
            FujiCameraCommand::WritePreset { slot, src, label } => {
                let profile = fuji::library::import(Path::new(&src))?;
                let name = label.unwrap_or(profile.label);
                cam.write_preset(slot, &name, &profile.recipe)
                    .map_err(|e| e.to_string())
                    .map(|refused| serde_json::json!({ "slot": slot, "name": name, "refused_properties": refused }))
            }
        };
        cam.close();
        out
    })();
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}

pub(crate) fn parse_pixel_shift_command(args: &[String]) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
    let parsed = parse_args(args, &["--out"], &[])?;
    if parsed.positionals.len() < 2 {
        return Err("Usage: fuji-pixel-shift <raf>... [--out <file.dng>]".to_string());
    }
    let out = parsed.value("--out").map(PathBuf::from);
    Ok((
        parsed.positionals.into_iter().map(PathBuf::from).collect(),
        out,
    ))
}

pub fn run_pixel_shift(args: &[String]) {
    let (paths, out) = match parse_pixel_shift_command(args) {
        Ok(v) => v,
        Err(e) => {
            print_json::<()>(&ResponseWrapper::err(e));
            return;
        }
    };
    let out = out.unwrap_or_else(|| {
        let stem = paths[0].file_stem().and_then(|s| s.to_str()).unwrap_or("pixelshift");
        paths[0].with_file_name(format!("{stem}_pixelshift.dng"))
    });
    if out.exists() {
        print_json::<()>(&ResponseWrapper::err(format!("{} already exists", out.display())));
        return;
    }
    match fuji::pixel_shift::combine(&paths, &out) {
        Ok(report) => print_json(&ResponseWrapper::ok(report)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}

pub(crate) fn parse_compat_command(args: &[String]) -> Result<(Vec<PathBuf>, bool), String> {
    let parsed = parse_args(args, &[], &["--full"])?;
    if parsed.positionals.is_empty() {
        return Err("Usage: fuji-compat <raf>... [--full]".to_string());
    }
    let full = parsed.has("--full");
    Ok((
        parsed.positionals.into_iter().map(PathBuf::from).collect(),
        full,
    ))
}

pub fn run_compat(args: &[String]) {
    let (paths, full) = match parse_compat_command(args) {
        Ok(v) => v,
        Err(e) => {
            print_json::<()>(&ResponseWrapper::err(e));
            return;
        }
    };
    print_json(&ResponseWrapper::ok(fuji::compat::check_all(&paths, full)));
}

pub(crate) fn parse_calibrate_command(args: &[String]) -> Result<(Vec<PathBuf>, bool, bool), String> {
    let parsed = parse_args(args, &[], &["--any", "--dry-run"])?;
    if parsed.positionals.is_empty() {
        return Err("Usage: fuji-calibrate <raf>... [--any] [--dry-run]".to_string());
    }
    let any = parsed.has("--any");
    let write = !parsed.has("--dry-run");
    Ok((
        parsed.positionals.into_iter().map(PathBuf::from).collect(),
        any,
        write,
    ))
}

pub fn run_calibrate(args: &[String]) {
    let (paths, any, write) = match parse_calibrate_command(args) {
        Ok(v) => v,
        Err(e) => {
            print_json::<()>(&ResponseWrapper::err(e));
            return;
        }
    };
    let (reports, skipped) = fuji::calibrate::calibrate(&paths, any, write);
    print_json(&ResponseWrapper::ok(serde_json::json!({ "calibrated": reports, "skipped": skipped })));
}
