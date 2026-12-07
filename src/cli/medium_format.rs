//! Medium-format CLI commands (`medium-format info|lcc-create|multishot|tether`).

use std::path::{Path, PathBuf};

use omastudio_engine::{
    export, icc,
    medium_format::{MediumFormatInfo, hblm, lens, multishot},
    paths, pipeline,
    raw::{self, RawImage},
    security,
};

use super::{
    ResponseWrapper, check_max_positionals, parse_args, parse_last_value, parse_positionals,
    parse_positive_f32, print_json,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TetherCommand {
    List,
    Info,
    Iso(Option<u32>),
    Capture,
}

#[derive(Debug, PartialEq)]
pub(crate) enum MediumFormatCommand {
    Info {
        path: PathBuf,
    },
    LccCreate {
        path: PathBuf,
        out: Option<PathBuf>,
        lensfun: bool,
        maker: Option<String>,
        model: Option<String>,
        mount: Option<String>,
        crop: f32,
    },
    Multishot {
        frames: [PathBuf; 4],
        out: String,
    },
    Tether(TetherCommand),
}

pub(crate) fn parse_command(args: &[String]) -> Result<MediumFormatCommand, String> {
    match args.first().map(String::as_str).unwrap_or("") {
        "info" => {
            let pos = parse_positionals(&args[1..]);
            check_max_positionals(&pos, 1)?;
            let path = pos.first().cloned().ok_or("Missing RAW file")?;
            Ok(MediumFormatCommand::Info {
                path: PathBuf::from(path),
            })
        }
        "lcc-create" => {
            let parsed = parse_args(
                &args[1..],
                &["--out", "--maker", "--model", "--mount", "--crop"],
                &["--lensfun"],
            )?;
            check_max_positionals(&parsed.positionals, 1)?;
            let path = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Usage: medium-format lcc-create <white raw> [--out lcc.json] [--lensfun]")?;
            let crop =
                parse_last_value(&parsed, "--crop", |v| parse_positive_f32("--crop", v))?
                    .unwrap_or(1.0);
            Ok(MediumFormatCommand::LccCreate {
                path: PathBuf::from(path),
                out: parsed.value("--out").map(PathBuf::from),
                lensfun: parsed.has("--lensfun"),
                maker: parsed.value("--maker").map(str::to_string),
                model: parsed.value("--model").map(str::to_string),
                mount: parsed.value("--mount").map(str::to_string),
                crop,
            })
        }
        "multishot" => {
            let parsed = parse_args(&args[1..], &["--out"], &[])?;
            if parsed.positionals.len() != 4 {
                return Err(
                    "Usage: medium-format multishot <frame1> <frame2> <frame3> <frame4> --out merged.tif"
                        .into(),
                );
            }
            let out = parsed.value("--out").ok_or("Missing --out")?.to_string();
            let frames = [
                PathBuf::from(&parsed.positionals[0]),
                PathBuf::from(&parsed.positionals[1]),
                PathBuf::from(&parsed.positionals[2]),
                PathBuf::from(&parsed.positionals[3]),
            ];
            Ok(MediumFormatCommand::Multishot { frames, out })
        }
        "tether" => {
            let parsed = parse_args(&args[1..], &[], &["--experimental"])?;
            let experimental = parsed.has("--experimental");
            let sub = parsed.positionals.first().map(String::as_str).unwrap_or("list");
            const EXP_ERR: &str = "Hasselblad tethering is experimental and untested on cameras; add --experimental to use it";
            match sub {
                "list" => {
                    check_max_positionals(&parsed.positionals, 1)?;
                    Ok(MediumFormatCommand::Tether(TetherCommand::List))
                }
                "info" => {
                    check_max_positionals(&parsed.positionals, 1)?;
                    if !experimental {
                        return Err(EXP_ERR.into());
                    }
                    Ok(MediumFormatCommand::Tether(TetherCommand::Info))
                }
                "capture" => {
                    check_max_positionals(&parsed.positionals, 1)?;
                    if !experimental {
                        return Err(EXP_ERR.into());
                    }
                    Ok(MediumFormatCommand::Tether(TetherCommand::Capture))
                }
                "iso" => {
                    check_max_positionals(&parsed.positionals, 2)?;
                    let iso = match parsed.positionals.get(1) {
                        Some(v) => Some(v.parse::<u32>().map_err(|_| "ISO must be a number")?),
                        None => None,
                    };
                    if !experimental {
                        return Err(EXP_ERR.into());
                    }
                    Ok(MediumFormatCommand::Tether(TetherCommand::Iso(iso)))
                }
                other => Err(format!(
                    "Unknown tether command: {} (list, info, iso, capture)",
                    other
                )),
            }
        }
        other => Err(format!(
            "Unknown medium-format command: {:?} (info, lcc-create, multishot, tether)",
            other
        )),
    }
}

pub fn run(args: &[String]) {
    let result: Result<serde_json::Value, String> = parse_command(args).and_then(|cmd| match cmd {
        MediumFormatCommand::Info { path } => {
            let info = MediumFormatInfo::read(&path)
                .ok_or("No Hasselblad or Phase One maker data in this file")?;
            let meta = RawImage::open(&path).and_then(|r| r.get_metadata()).ok();
            let profile = meta
                .as_ref()
                .and_then(|m| lens::find_profile(lens::profiles(), &m.lens))
                .map(|p| format!("{} {}", p.maker, p.model));
            Ok(serde_json::json!({
                "info": info,
                "lens_profile": profile,
                "flat_field": lens::flat_field_for(&path).map(|f| f.source),
            }))
        }
        // A shot of an evenly lit white target (LCC card or diffuser) through the
        // same lens, aperture and shift as the shoot
        MediumFormatCommand::LccCreate {
            path,
            out,
            lensfun: write_lensfun,
            maker,
            model,
            mount,
            crop,
        } => {
            lens::suspend_corrections();
            let raw = RawImage::open(&path)?;
            let buf = raw.process_custom(false, 0, 16)?;
            let (w, h) = (buf.width as usize, buf.height as usize);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            lens::FlatField::check_exposure(buf.as_slice_u16())?;
            let flat =
                lens::FlatField::from_linear(buf.as_slice_u16(), w, h, raw.developed_flip(), &name)
                    .ok_or("Image too small or too dark for a flat field")?;
            let out = out.unwrap_or_else(|| path.with_file_name("lcc.json"));
            flat.save(&out)?;
            let k = flat.fit_vignetting();
            let mut lensfun = None;
            if write_lensfun {
                let meta = raw.get_metadata()?;
                let model = model.unwrap_or(meta.lens.clone());
                let xml = lens::lensfun_xml(
                    &maker.unwrap_or(meta.make.clone()),
                    &model,
                    &mount.unwrap_or_default(),
                    crop,
                    meta.focal_length,
                    meta.aperture,
                    k,
                );
                let dir = paths::app_data_dir().join("lenses");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let file = dir.join(format!(
                    "{}.xml",
                    model
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect::<String>()
                ));
                security::atomic_write_user(&file, xml.as_bytes())
                    .map_err(|e| format!("Cannot write {}: {}", file.display(), e))?;
                lensfun = Some(file.to_string_lossy().into_owned());
            }
            Ok(serde_json::json!({ "flat_field": out, "vignetting_pa": k, "lensfun_profile": lensfun }))
        }
        MediumFormatCommand::Multishot { frames, out } => {
            let raws = frames
                .iter()
                .map(RawImage::open)
                .collect::<Result<Vec<_>, _>>()?;
            let cfa_frames = raws
                .iter()
                .map(|r| r.cfa_frame().ok_or("Frame is not a Bayer raw"))
                .collect::<Result<Vec<_>, _>>()?;
            let (rgb, w, h) = multishot::merge_raw_frames(&cfa_frames, raw::OutputColorSpace::Srgb)
                .map_err(|e| e.to_string())?;
            let tf = pipeline::transfer::Transfer::srgb();
            let encoded: Vec<u16> = rgb
                .iter()
                .map(|&v| (tf.encode(v as f32 / 65535.0) * 65535.0).round() as u16)
                .collect();
            let icc_bytes = icc::builtin_profile(raw::OutputColorSpace::Srgb).icc().ok();
            let parts = export::tiff_writer::build(
                w as u32,
                h as u32,
                export::tiff_writer::Samples::U16(&encoded),
                export::tiff_writer::Codec::Deflate,
                icc_bytes.as_deref(),
                None,
            )?;
            security::atomic_write_user_parts(Path::new(&out), &parts.slices())
                .map_err(|e| format!("Cannot write {}: {}", out, e))?;
            Ok(serde_json::json!({ "path": out, "width": w, "height": h }))
        }
        MediumFormatCommand::Tether(TetherCommand::List) => {
            serde_json::to_value(hblm::list_devices().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        }
        MediumFormatCommand::Tether(tether_cmd) => {
            let mut cam = hblm::Camera::open().map_err(|e| e.to_string())?;
            let e = |e: hblm::Error| e.to_string();
            match tether_cmd {
                TetherCommand::List => unreachable!(),
                TetherCommand::Info => {
                    let (farm, suc) = cam.firmware().map_err(e)?;
                    Ok(serde_json::json!({
                        "firmware": farm,
                        "controller_firmware": suc,
                        "iso": cam.iso().ok(),
                        "exposures_left": cam.exposures_left().ok(),
                    }))
                }
                TetherCommand::Iso(Some(iso)) => {
                    cam.set_iso(iso).map_err(e)?;
                    Ok(serde_json::json!({ "iso": iso }))
                }
                TetherCommand::Iso(None) => Ok(serde_json::json!({ "iso": cam.iso().map_err(e)? })),
                TetherCommand::Capture => {
                    cam.capture().map_err(e)?;
                    Ok(serde_json::json!({ "captured": true }))
                }
            }
        }
    });
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}
