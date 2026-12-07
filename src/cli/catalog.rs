//! `catalog list|query|cull` CLI subcommands backed by SQLite (WAL).

use omastudio_engine::recipe::{Catalog, CatalogFilter};

use super::{
    ResponseWrapper, check_max_positionals, parse_args, parse_last_value, parse_no_args,
    parse_u8_in_range, print_json,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CatalogCommand {
    List,
    Query {
        min_rating: Option<u8>,
        flag: Option<String>,
        search_query: Option<String>,
        camera_model: Option<String>,
    },
    Cull {
        path: String,
        rating: Option<u8>,
        flag: Option<String>,
        color: Option<String>,
    },
}

pub(crate) fn parse_command(args: &[String]) -> Result<CatalogCommand, String> {
    match args.first().map(String::as_str) {
        None => Ok(CatalogCommand::List),
        Some("list") => {
            parse_no_args(&args[1..])?;
            Ok(CatalogCommand::List)
        }
        Some("query") => {
            let parsed = parse_args(&args[1..], &["--rating", "--flag", "--search", "--model"], &[])?;
            check_max_positionals(&parsed.positionals, 0)?;
            let min_rating =
                parse_last_value(&parsed, "--rating", |v| parse_u8_in_range("--rating", v, 0, 5))?;
            Ok(CatalogCommand::Query {
                min_rating,
                flag: parsed.value("--flag").map(str::to_string),
                search_query: parsed.value("--search").map(str::to_string),
                camera_model: parsed.value("--model").map(str::to_string),
            })
        }
        Some("cull") => {
            let parsed = parse_args(&args[1..], &["--rating", "--flag", "--color"], &[])?;
            check_max_positionals(&parsed.positionals, 1)?;
            let path = parsed.positionals.first().cloned().ok_or(
                "Usage: catalog cull <path> [--rating <0-5>] [--flag <pick|reject>] [--color <label>]",
            )?;
            let rating =
                parse_last_value(&parsed, "--rating", |v| parse_u8_in_range("--rating", v, 0, 5))?;
            Ok(CatalogCommand::Cull {
                path,
                rating,
                flag: parsed.value("--flag").map(str::to_string),
                color: parsed.value("--color").map(str::to_string),
            })
        }
        Some(_) => Err("Unknown catalog subcommand: list, query, cull".to_string()),
    }
}

pub fn run(args: &[String]) {
    let cmd = match parse_command(args) {
        Ok(c) => c,
        Err(e) => {
            print_json::<()>(&ResponseWrapper::err(e));
            return;
        }
    };
    match cmd {
        CatalogCommand::List => {
            // Entries of photos that are offline stay in the database, but are not listed
            let cat = Catalog::load();
            let listed = Catalog {
                version: cat.version,
                items: cat.present_items(),
                unreadable: false,
            };
            print_json(&ResponseWrapper::ok(listed));
        }
        CatalogCommand::Query {
            min_rating,
            flag,
            search_query,
            camera_model,
        } => {
            let filter = CatalogFilter {
                min_rating,
                flag,
                search_query,
                camera_model,
                ..CatalogFilter::default()
            };
            match Catalog::query_indexed(&filter) {
                Ok(results) => print_json(&ResponseWrapper::ok(results)),
                Err(_) => {
                    let cat = Catalog::load();
                    let results = cat.filter_items(&filter);
                    print_json(&ResponseWrapper::ok(results));
                }
            }
        }
        CatalogCommand::Cull {
            path,
            rating,
            flag,
            color,
        } => {
            match Catalog::update_culling_indexed(&path, rating, flag.as_deref(), color.as_deref()) {
                Ok(true) => print_json(&ResponseWrapper::ok("Culling metadata saved")),
                Ok(false) => print_json::<()>(&ResponseWrapper::err("Item not found in catalog")),
                Err(e) => print_json::<()>(&ResponseWrapper::err(format!("Cannot write the catalogue: {e}"))),
            }
        }
    }
}
