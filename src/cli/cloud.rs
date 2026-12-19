//! Cloud storage CLI commands (`cloud status|connect|list|fetch|upload|disconnect`).

use std::path::Path;

use omastudio_engine::{
    cloud,
    raw::{self, RawImage},
};

use super::inspect::thumbnail_path_for;
use super::{
    ResponseWrapper, check_max_positionals, parse_args_with_rejected, parse_no_args,
    parse_positionals, print_json, print_line, read_stdin_line,
};

const CLIENT_SECRET_ERR: &str = "Passing --client-secret on the command line is disallowed; use --client-secret-stdin and supply the secret on stdin";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloudCommand {
    Status,
    Connect {
        service: String,
        client_id: String,
        client_secret_stdin: bool,
    },
    Disconnect {
        account: String,
    },
    List {
        account: String,
        path: String,
    },
    Fetch {
        account: String,
        path: String,
    },
    Upload {
        account: String,
        file: String,
        dir: Option<String>,
        allow_public: bool,
    },
}

pub(crate) fn parse_command(args: &[String]) -> Result<CloudCommand, String> {
    match args.first().map(String::as_str) {
        None => Ok(CloudCommand::Status),
        Some("status") => {
            parse_no_args(&args[1..])?;
            Ok(CloudCommand::Status)
        }
        Some("connect") => {
            let parsed = parse_args_with_rejected(
                &args[1..],
                &["--client-id"],
                &["--client-secret-stdin"],
                &[("--client-secret", CLIENT_SECRET_ERR)],
            )?;
            check_max_positionals(&parsed.positionals, 1)?;
            let service = parsed
                .positionals
                .first()
                .cloned()
                .ok_or("Usage: cloud connect <service>")?;
            Ok(CloudCommand::Connect {
                service,
                client_id: parsed.value("--client-id").unwrap_or_default().to_string(),
                client_secret_stdin: parsed.has("--client-secret-stdin"),
            })
        }
        Some("disconnect") => {
            let pos = parse_positionals(&args[1..]);
            check_max_positionals(&pos, 1)?;
            let account = pos
                .first()
                .cloned()
                .ok_or("Usage: cloud disconnect <account>")?;
            Ok(CloudCommand::Disconnect { account })
        }
        Some("list") => {
            let pos = parse_positionals(&args[1..]);
            check_max_positionals(&pos, 2)?;
            let account = pos
                .first()
                .cloned()
                .ok_or("Usage: cloud list <account> [path]")?;
            let path = pos.get(1).cloned().unwrap_or_default();
            Ok(CloudCommand::List { account, path })
        }
        Some("fetch") => {
            let pos = parse_positionals(&args[1..]);
            check_max_positionals(&pos, 2)?;
            if pos.len() < 2 {
                return Err("Usage: cloud fetch <account> <path>".to_string());
            }
            Ok(CloudCommand::Fetch {
                account: pos[0].clone(),
                path: pos[1].clone(),
            })
        }
        Some("upload") => {
            let mut allow_public = false;
            let mut saw_dd = false;
            let mut rest = Vec::with_capacity(args.len().saturating_sub(1));
            for tok in &args[1..] {
                if !saw_dd && tok == "--" {
                    saw_dd = true;
                    rest.push(tok.clone());
                } else if !saw_dd && tok == "--allow-public" {
                    allow_public = true;
                } else {
                    rest.push(tok.clone());
                }
            }
            let pos = parse_positionals(&rest);
            check_max_positionals(&pos, 3)?;
            if pos.len() < 2 {
                return Err("Usage: cloud upload [--allow-public] <account> <file> [dir]".to_string());
            }
            Ok(CloudCommand::Upload {
                account: pos[0].clone(),
                file: pos[1].clone(),
                dir: pos.get(2).cloned(),
                allow_public,
            })
        }
        Some(other) => Err(format!("Unknown cloud command: {other}")),
    }
}

pub fn run(args: &[String]) {
    let result: Result<serde_json::Value, String> = parse_command(args).and_then(|cmd| match cmd {
        CloudCommand::Status => serde_json::to_value(cloud::status()).map_err(|e| e.to_string()),
        CloudCommand::Connect {
            service,
            client_id,
            client_secret_stdin,
        } => {
            let client_secret = if client_secret_stdin {
                read_stdin_line(4096)
                    .map_err(|e| format!("Cannot read client secret from stdin: {e}"))?
            } else {
                String::new()
            };
            let client = cloud::OAuthClient {
                client_id,
                client_secret,
            };
            let account = cloud::connect(&service, &client, &mut |event| {
                if let Ok(line) = serde_json::to_string(&event) {
                    print_line(&line);
                }
            })?;
            serde_json::to_value(account).map_err(|e| e.to_string())
        }
        CloudCommand::Disconnect { account } => {
            cloud::disconnect(&account)?;
            Ok(serde_json::json!({ "disconnected": true }))
        }
        CloudCommand::List { account, path } => {
            let items: Vec<serde_json::Value> = cloud::list(&account, &path)?
                .into_iter()
                .filter(|e| {
                    e.is_dir
                        || Path::new(&e.name)
                            .extension()
                            .and_then(|x| x.to_str())
                            .is_some_and(|x| raw::is_supported_extension(&x.to_lowercase()))
                })
                .map(|e| {
                    let local = if e.is_dir {
                        None
                    } else {
                        cloud::cached_path(&account, &e.path).ok()
                    };
                    let thumbnail = local
                        .as_ref()
                        .filter(|p| p.is_file())
                        .map(|p| thumbnail_path_for(p))
                        .filter(|t| t.is_file())
                        .map(|t| t.to_string_lossy().to_string())
                        .unwrap_or_default();
                    serde_json::json!({
                        "name": e.name,
                        "path": local.map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| e.path.clone()),
                        "remote_path": e.path,
                        "is_dir": e.is_dir,
                        "is_remote": !e.is_dir,
                        "size": e.size,
                        "thumbnail": thumbnail,
                    })
                })
                .collect();
            Ok(serde_json::json!({ "account": account, "path": cloud::clean_path(&path)?, "items": items }))
        }
        CloudCommand::Fetch { account, path } => {
            let local = cloud::fetch(&account, &path)?;
            let thumb = thumbnail_path_for(&local);
            if !thumb.exists()
                && let Ok(raw) = RawImage::open(&local)
            {
                let _ = raw.extract_thumbnail(&thumb);
            }
            let thumbnail = if thumb.is_file() {
                thumb.to_string_lossy().to_string()
            } else {
                String::new()
            };
            Ok(serde_json::json!({ "local_path": local, "thumbnail": thumbnail }))
        }
        CloudCommand::Upload {
            account,
            file,
            dir,
            allow_public,
        } => {
            let remote = cloud::upload(&account, Path::new(&file), dir.as_deref(), allow_public)?;
            Ok(serde_json::json!({ "remote_path": remote }))
        }
    });
    match result {
        Ok(v) => print_json(&ResponseWrapper::ok(v)),
        Err(e) => {
            print_json::<()>(&ResponseWrapper::err(e));
            std::process::exit(1);
        }
    }
}
