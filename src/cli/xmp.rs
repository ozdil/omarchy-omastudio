//! `xmp export|import` CLI subcommands.

use std::path::{Path, PathBuf};

use omastudio_engine::{
    recipe::{Catalog, Recipe},
    xmp,
};

use super::{ResponseWrapper, check_max_positionals, parse_args, print_json, read_recipe_arg};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum XmpCommand {
    Export {
        photo: String,
        recipe: Option<String>,
        out: Option<PathBuf>,
        force: bool,
    },
    Import {
        photo: String,
        from: Option<PathBuf>,
        save: bool,
    },
}

pub(crate) fn parse_command(args: &[String]) -> Result<XmpCommand, String> {
    match args.first().map(String::as_str) {
        Some("export") => {
            let parsed = parse_args(&args[1..], &["--recipe", "--out"], &["--force"])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let photo = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Usage: xmp export <photo> [--recipe JSON|-] [--out F] [--force]")?;
            Ok(XmpCommand::Export {
                photo,
                recipe: parsed.value("--recipe").map(str::to_string),
                out: parsed.value("--out").map(PathBuf::from),
                force: parsed.has("--force"),
            })
        }
        Some("import") => {
            let parsed = parse_args(&args[1..], &["--from"], &["--save"])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let photo = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Usage: xmp import <photo> [--from F] [--save]")?;
            Ok(XmpCommand::Import {
                photo,
                from: parsed.value("--from").map(PathBuf::from),
                save: parsed.has("--save"),
            })
        }
        _ => Err("Usage: xmp export|import <photo>".to_string()),
    }
}

/// `xmp export <photo> [--recipe JSON|-] [--out F] [--force]` and
/// `xmp import <photo> [--from F] [--save]`: XMP sidecars for other editors.
pub fn run(args: &[String]) {
    let result: Result<serde_json::Value, String> = parse_command(args).and_then(|cmd| match cmd {
        XmpCommand::Export {
            photo,
            recipe: given,
            out,
            force,
        } => {
            let path = Path::new(&photo);
            let recipe: Recipe = match &given {
                Some(j) => read_recipe_arg(j)?,
                None => Recipe::load_initial(path),
            };
            let item = Catalog::load().get(&photo).cloned();
            // The editor's recipe carries the rating and flag as they are now; the
            // catalogue only supplies them when exporting from the command line
            let (rating, reject) = match (&given, &item) {
                (None, Some(i)) => (i.rating as i32, i.flag == "reject"),
                _ => (recipe.rating as i32, recipe.flag == "reject"),
            };
            let culling = xmp::Culling {
                rating: if reject { -1 } else { rating },
                label: item.map(|i| i.color_label).unwrap_or_default(),
            };
            let written = xmp::export(path, &recipe, &culling, out.as_deref(), force)?;
            Ok(serde_json::json!({ "path": written }))
        }
        XmpCommand::Import { photo, from, save } => {
            let path = Path::new(&photo);
            let (recipe, culling, source) = xmp::read(path, from.as_deref())?;
            let mut saved = None;
            if save {
                saved = Some(recipe.save_sidecar(path).map_err(|e| e.to_string())?);
                let flag = (culling.rating < 0).then_some("reject");
                let label = (!culling.label.is_empty()).then_some(culling.label.as_str());
                let _ = Catalog::update_culling_indexed(
                    &photo,
                    Some(culling.rating.clamp(0, 5) as u8),
                    flag,
                    label,
                );
            }
            Ok(serde_json::json!({
                "source": source,
                "recipe": recipe,
                "culling": culling,
                "sidecar": saved,
            }))
        }
    });
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => print_json::<()>(&ResponseWrapper::err(e)),
    }
}
