//! Storage services through rclone, with OmaStudio's own encrypted rclone config.
//!
//! The config is encrypted by rclone itself (`rclone config encryption`); its key is
//! a random value stored in the Secret Service keyring and handed to rclone through
//! `--password-command secret-tool lookup ...`, so neither the key nor the tokens are
//! ever on disk in plain text.
//!
//! Signing in drives rclone's configuration questions non-interactively
//! (`config create --non-interactive`, then `config update --continue`), answering
//! "use the browser" for OAuth and the service's defaults for the rest.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::{ConnectEvent, Entry, MAX_TRANSFER_BYTES, OAuthClient, UPLOAD_FOLDER, config_dir, last_error, run, run_streaming, tool, which};
use crate::security;

// Same scheme as the AI provider keys (service=omastudio provider=<id>)
const KEY_ATTRS: [&str; 4] = ["service", "omastudio", "purpose", "cloud-accounts"];
const LIST_TIMEOUT: Duration = Duration::from_secs(120);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Time the user has to finish signing in
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const QUICK_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_QUESTIONS: usize = 48;

fn config_path() -> PathBuf {
    config_dir().join("rclone.conf")
}

fn password_command() -> String {
    format!("secret-tool lookup {}", KEY_ATTRS.join(" "))
}

/// `rclone --config ... --password-command ... --ask-password=false <sub_and_flags...> [-- <positionals...>]`
/// Global flags MUST precede the subcommand so `"--"` can terminate flag parsing safely
/// before any positional argument.
fn rclone_cmd(sub_and_flags: &[&str], positionals: &[&OsStr]) -> std::process::Command {
    let mut cmd = tool("rclone");
    cmd.env_remove("RCLONE_RESULT")
        .arg("--config")
        .arg(config_path())
        .arg("--password-command")
        .arg(password_command())
        .arg("--ask-password=false")
        .args(sub_and_flags);
    if !positionals.is_empty() {
        cmd.arg("--").args(positionals);
    }
    cmd
}

/// Ensures a local filesystem path cannot be parsed by rclone as a flag (`-...`)
/// or a remote backend spec (`remote:path`, `:http,url=...:path`, `2026:12:06.jpg`),
/// while preserving arbitrary non-UTF-8 Unix path bytes.
///
/// On Linux, rclone's `fspath.Parse` treats any path whose first `/` precedes any `:`
/// (all absolute `/...` paths and `./...` / `../...` relative paths) as a local path.
fn safe_rclone_local_path(file: &Path) -> OsString {
    use std::os::unix::ffi::OsStrExt;
    let os = file.as_os_str();
    let bytes = os.as_bytes();
    if file.is_absolute() || bytes.starts_with(b"./") || bytes.starts_with(b"../") {
        os.to_os_string()
    } else {
        let mut out = OsString::with_capacity(bytes.len() + 2);
        out.push("./");
        out.push(os);
        out
    }
}

fn require_tools() -> Result<(), String> {
    if !which("rclone") {
        return Err("rclone is not installed (sudo pacman -S rclone)".into());
    }
    if !which("secret-tool") {
        return Err("secret-tool is not installed (sudo pacman -S libsecret)".into());
    }
    Ok(())
}

/// Makes sure the keyring holds the config key and the config file is encrypted with it.
fn prepare_config() -> Result<(), String> {
    require_tools()?;
    let path = config_path();
    security::ensure_secure_dir(&config_dir()).map_err(|e| format!("Cannot create {}: {e}", config_dir().display()))?;
    let mut lookup = tool("secret-tool");
    lookup.arg("lookup").args(KEY_ATTRS);
    let (code, out, _) = run(lookup, QUICK_TIMEOUT)?;
    let has_key = code == 0 && !out.trim().is_empty();
    let mut existing = match security::read_private_config_file(&path, 1 << 20) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Cannot safely read {}: {e}", path.display())),
    };
    let encrypted = existing.contains("RCLONE_ENCRYPT_V0:");
    if encrypted && !has_key {
        let in_use = super::load_accounts()?
            .iter()
            .any(|a| matches!(super::provider(&a.provider).map(|p| p.backend), Some(super::Backend::Rclone(..))));
        if in_use {
            return Err("The keyring no longer holds the key of OmaStudio's cloud accounts. Disconnect them and connect again.".into());
        }
        // Nothing uses the old config and nothing can read it: start a new one
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        std::fs::rename(&path, path.with_extension(format!("conf.unreadable-{stamp}"))).map_err(|e| e.to_string())?;
        existing.clear();
    }
    if !has_key {
        let key = random_key()?;
        let mut store = tool("secret-tool");
        store.arg("store").arg("--label=OmaStudio cloud accounts").args(KEY_ATTRS);
        let (code, _, err) = security::run_bounded_command_with_stdin(store, QUICK_TIMEOUT, Some(key.as_bytes()))
            .map(|(c, o, e)| (c, o, String::from_utf8_lossy(&e).into_owned()))
            .map_err(|e| e.to_string())?;
        if code != 0 {
            return Err(format!(
                "Cannot store a key in the system keyring ({}). Is a keyring such as gnome-keyring running?",
                last_error(&err, "secret-tool failed")
            ));
        }
    }
    if !encrypted {
        // An empty config (or one left unencrypted) is encrypted before any token goes in
        security::atomic_write_secure(&path, existing.as_bytes()).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        let mut cmd = rclone_cmd(&["config", "encryption", "set"], &[]);
        cmd.env("RCLONE_PASSWORD_CHANGE", "1");
        let (code, _, err) = run(cmd, QUICK_TIMEOUT)?;
        if code != 0 {
            return Err(format!("Cannot encrypt the rclone config: {}", last_error(&err, "rclone failed")));
        }
    }
    Ok(())
}

fn random_key() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    // SAFETY: bytes is a valid buffer of its length
    let n = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
    if n != bytes.len() as isize {
        return Err("No random source".into());
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Question {
    #[serde(default)]
    state: String,
    #[serde(default)]
    option: Option<Value>,
    #[serde(default)]
    error: String,
}

/// The answer OmaStudio gives to one of rclone's configuration questions.
#[cfg(test)]
fn answer(option: &Value) -> Result<String, String> {
    answer_for_client(option, &OAuthClient::default())
}

fn answer_for_client(option: &Value, client: &OAuthClient) -> Result<String, String> {
    let name = option.get("Name").and_then(Value::as_str).unwrap_or_default();
    match name {
        // Sign in through the browser on this machine
        "config_is_local" => return Ok("true".into()),
        // rclone's shared Google client is being retired; it is used only when no own
        // client ID was given
        "config_shared_client_id" => {
            return Ok(if client.client_id.is_empty() { "true" } else { "false" }.into());
        }
        // Skip advanced config questions when driving `--all`
        "config_fs_advanced" => return Ok("false".into()),
        "client_id" if !client.client_id.is_empty() => return Ok(client.client_id.clone()),
        _ => {}
    }
    let default = option
        .get("ValueStr")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| option.get("DefaultStr").and_then(Value::as_str).filter(|s| !s.is_empty()));
    if let Some(d) = default {
        return Ok(d.to_string());
    }
    let first_example = option
        .get("Examples")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
        .and_then(|e| e.get("Value"))
        .and_then(Value::as_str);
    let required = option.get("Required").and_then(Value::as_bool).unwrap_or(false);
    match first_example {
        Some(v) if required => Ok(v.to_string()),
        _ if !required => Ok(String::new()),
        _ => {
            let help = option.get("Help").and_then(Value::as_str).unwrap_or(name).lines().next().unwrap_or(name);
            Err(format!("The service asks for a setting OmaStudio cannot answer: {help}"))
        }
    }
}

/// The sign-in URL rclone prints when it opens the browser.
fn sign_in_url(line: &str) -> Option<String> {
    let start = line.find("http://127.0.0.1:")?;
    let url: String = line[start..].chars().take_while(|c| !c.is_whitespace()).collect();
    (super::is_safe_auth_url(&url) && url.contains("/auth")).then_some(url)
}

/// Builds the `rclone config create` arguments. OAuth `client_secret` is never placed in argv;
/// when present, `--all` instructs rclone to prompt for `client_secret` so it can be answered
/// via the `RCLONE_RESULT` environment variable and persisted in the encrypted config.
fn build_create_args(id: &str, kind: &str, options: &[(&str, &str)], client: &OAuthClient) -> Vec<String> {
    let mut args: Vec<String> = vec!["config".into(), "create".into(), "--non-interactive".into()];
    if !client.client_secret.is_empty() {
        args.push("--all".into());
    }
    args.push("--".into());
    args.push(id.into());
    args.push(kind.into());
    args.extend(options.iter().map(|(k, v)| format!("{k}={v}")));
    if !client.client_id.is_empty() {
        args.push(format!("client_id={}", client.client_id));
    }
    args
}

/// Builds one `rclone config update --continue` step. Answers to `client_secret` travel in
/// `RCLONE_RESULT` instead of `--result <secret>` so secrets never appear in `/proc/<pid>/cmdline`.
fn build_update_command(id: &str, state: &str, option: &Value, client: &OAuthClient) -> Result<std::process::Command, String> {
    let name = option.get("Name").and_then(Value::as_str).unwrap_or_default();
    let mut cmd = rclone_cmd(&["config", "update", "--continue", "--non-interactive", "--state", state], &[]);
    if name == "client_secret" && !client.client_secret.is_empty() {
        cmd.env("RCLONE_RESULT", &client.client_secret);
    } else {
        let reply = answer_for_client(option, client)?;
        cmd.args(["--result", &reply]);
    }
    cmd.arg("--").arg(id);
    Ok(cmd)
}

/// Creates remote `id`, signs in and creates the upload folder. Returns the user's
/// e-mail or login when the service reports it.
pub fn connect(
    id: &str,
    kind: &str,
    options: &[(&str, &str)],
    client: &OAuthClient,
    progress: &mut dyn FnMut(ConnectEvent),
) -> Result<String, String> {
    prepare_config()?;
    let result = sign_in(id, kind, options, client, progress);
    if let Err(e) = result {
        let _ = forget(id);
        return Err(e);
    }
    let folder = format!("{id}:{UPLOAD_FOLDER}");
    let (code, _, err) = run(rclone_cmd(&["mkdir"], &[OsStr::new(&folder)]), LIST_TIMEOUT)?;
    if code != 0 {
        let _ = forget(id);
        return Err(format!("Signed in, but the {UPLOAD_FOLDER} folder could not be created: {}", last_error(&err, "rclone failed")));
    }
    Ok(user_name(id))
}

fn sign_in(
    id: &str,
    kind: &str,
    options: &[(&str, &str)],
    client: &OAuthClient,
    progress: &mut dyn FnMut(ConnectEvent),
) -> Result<(), String> {
    let args = build_create_args(id, kind, options, client);
    let mut reported = false;
    let mut on_line = |line: &str| {
        if !reported && let Some(url) = sign_in_url(line) {
            reported = true;
            progress(ConnectEvent::Browser { url });
        }
    };
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut step = run_streaming(rclone_cmd(&refs, &[]), SIGN_IN_TIMEOUT, &mut on_line)?;
    for _ in 0..MAX_QUESTIONS {
        let (code, out, err) = step;
        if code != 0 {
            return Err(format!("Sign-in failed: {}", last_error(&err, "rclone failed")));
        }
        let q: Question = serde_json::from_str(&out).map_err(|_| format!("Sign-in failed: {}", last_error(&err, "unexpected answer from rclone")))?;
        if !q.error.is_empty() {
            return Err(format!("Sign-in failed: {}", q.error));
        }
        if q.state.is_empty() {
            return Ok(());
        }
        let option = q.option.as_ref().unwrap_or(&Value::Null);
        let cmd = build_update_command(id, &q.state, option, client)?;
        step = run_streaming(cmd, SIGN_IN_TIMEOUT, &mut on_line)?;
    }
    Err("Sign-in failed: too many setup questions".into())
}

fn user_name(id: &str) -> String {
    let remote = format!("{id}:");
    let Ok((0, out, _)) = run(rclone_cmd(&["config", "userinfo", "--json"], &[OsStr::new(&remote)]), QUICK_TIMEOUT) else {
        return String::new();
    };
    let info: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
    ["Email", "email", "Login", "login", "Username", "Name"]
        .iter()
        .find_map(|k| info.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
        .map(|s| s.chars().take(120).collect())
        .unwrap_or_default()
}

/// Removes remote `id` (and with it its tokens) from the config.
pub fn forget(id: &str) -> Result<(), String> {
    if !config_path().exists() {
        return Ok(());
    }
    let (code, _, err) = run(rclone_cmd(&["config", "delete"], &[OsStr::new(id)]), QUICK_TIMEOUT)?;
    if code != 0 {
        return Err(format!("Cannot remove the account's keys: {}", last_error(&err, "rclone failed")));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Item {
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    is_dir: bool,
    #[serde(default)]
    mod_time: String,
}

static RCLONE_PARTIAL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn meta_sidecar_path(local: &Path) -> PathBuf {
    let mut name = local.as_os_str().to_owned();
    name.push(".meta");
    PathBuf::from(name)
}

fn unique_partial_path(local: &Path) -> PathBuf {
    let seq = RCLONE_PARTIAL_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = local.as_os_str().to_owned();
    name.push(format!(".{}.{}.partial", std::process::id(), seq));
    PathBuf::from(name)
}

struct PartialCleanupGuard {
    path: PathBuf,
    active: bool,
}

impl Drop for PartialCleanupGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

const MAX_LIST_BYTES: usize = 16 << 20;

fn build_list_command(id: &str, path: &str) -> std::process::Command {
    let remote = format!("{id}:{path}");
    rclone_cmd(&["lsjson", "--no-mimetype", "--no-modtime"], &[OsStr::new(&remote)])
}

fn build_fetch_cat_command(remote: &str) -> std::process::Command {
    rclone_cmd(&["cat"], &[OsStr::new(remote)])
}

fn build_upload_command(id: &str, file: &Path, target: &str) -> std::process::Command {
    let safe_local = safe_rclone_local_path(file);
    let remote = format!("{id}:{target}");
    rclone_cmd(&["copyto"], &[safe_local.as_os_str(), OsStr::new(&remote)])
}

pub fn list(id: &str, path: &str) -> Result<Vec<Entry>, String> {
    let (code, out, err) = super::run_with_cap(build_list_command(id, path), LIST_TIMEOUT, MAX_LIST_BYTES)?;
    if code != 0 {
        return Err(format!("Cannot list the folder: {}", last_error(&err, "rclone failed")));
    }
    let items: Vec<Item> = serde_json::from_str(&out).map_err(|e| format!("Cannot list the folder: {e}"))?;
    Ok(items
        .into_iter()
        .filter(|i| !i.name.contains('/') && !i.name.starts_with('.'))
        .map(|i| Entry {
            path: if path.is_empty() { i.name.clone() } else { format!("{path}/{}", i.name) },
            name: i.name,
            is_dir: i.is_dir,
            size: i.size.max(0) as u64,
        })
        .collect())
}

pub fn fetch(id: &str, path: &str, local: &Path) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;

    let remote = format!("{id}:{path}");
    let (code, out, err) = run(
        rclone_cmd(&["lsjson", "--stat", "--no-mimetype"], &[OsStr::new(&remote)]),
        LIST_TIMEOUT,
    )?;
    if code != 0 {
        return Err(format!("Cannot open the file: {}", last_error(&err, "rclone failed")));
    }
    let item: Item = serde_json::from_str(&out).map_err(|e| format!("Cannot open the file: {e}"))?;
    if item.is_dir {
        return Err(format!("{path} is a folder"));
    }
    let size = item.size.max(0) as u64;
    if size > MAX_TRANSFER_BYTES {
        return Err(format!("{path} is larger than {} GB", MAX_TRANSFER_BYTES >> 30));
    }
    let expected_meta = format!("{size}\n{}", item.mod_time);
    let meta_path = meta_sidecar_path(local);
    if std::fs::symlink_metadata(local).is_ok_and(|m| m.is_file() && m.len() == size)
        && security::read_private_config_file(&meta_path, 4096)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .as_deref()
            == Some(expected_meta.as_str())
    {
        return Ok(());
    }
    let partial = unique_partial_path(local);
    let mut guard = PartialCleanupGuard { path: partial.clone(), active: true };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&partial)
        .map_err(|e| format!("Cannot write {}: {e}", partial.display()))?;
    let max_bytes = MAX_TRANSFER_BYTES as usize;
    let written = security::run_bounded_command_stream_to_file(
        build_fetch_cat_command(&remote),
        &mut file,
        TRANSFER_TIMEOUT,
        max_bytes,
    )
    .map_err(|e| format!("Download failed: {e}"))?;
    if written as u64 != size {
        return Err("Download failed: the file arrived incomplete".into());
    }
    drop(file);
    std::fs::rename(&partial, local).map_err(|e| format!("Download failed: {e}"))?;
    guard.active = false;
    security::atomic_write_secure(&meta_path, expected_meta.as_bytes())
        .map_err(|e| format!("Cannot write cache metadata {}: {e}", meta_path.display()))?;
    Ok(())
}

pub fn upload(id: &str, file: &Path, target: &str) -> Result<(), String> {
    let (code, _, err) = run(build_upload_command(id, file, target), TRANSFER_TIMEOUT)?;
    if code != 0 {
        return Err(format!("Upload failed: {}", last_error(&err, "rclone failed")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_rclone_questions() {
        let q = |v: Value| answer(&v);
        assert_eq!(q(serde_json::json!({"Name": "config_is_local", "DefaultStr": "true"})).unwrap(), "true");
        assert_eq!(q(serde_json::json!({"Name": "config_shared_client_id", "DefaultStr": "false"})).unwrap(), "true");
        assert_eq!(q(serde_json::json!({"Name": "config_type", "DefaultStr": "onedrive", "Required": true})).unwrap(), "onedrive");
        assert_eq!(q(serde_json::json!({"Name": "config_driveid", "DefaultStr": "", "Required": true,
            "Examples": [{"Value": "b!abc", "Help": "OneDrive (personal)"}]})).unwrap(), "b!abc");
        assert_eq!(q(serde_json::json!({"Name": "root_folder_id", "DefaultStr": "", "Required": false})).unwrap(), "");
        assert!(q(serde_json::json!({"Name": "client_id", "DefaultStr": "", "Required": true, "Help": "Client Id"})).is_err());
    }

    #[test]
    fn finds_the_sign_in_url() {
        let line = "2026/10/23 NOTICE: If your browser doesn't open automatically go to the following link: http://127.0.0.1:53682/auth?state=xyz";
        assert_eq!(sign_in_url(line).as_deref(), Some("http://127.0.0.1:53682/auth?state=xyz"));
        assert_eq!(sign_in_url("NOTICE: Log in and authorize rclone for access"), None);
    }

    #[test]
    fn random_keys_differ() {
        let a = random_key().unwrap();
        assert_eq!(a.len(), 64);
        assert_ne!(a, random_key().unwrap());
    }

    #[test]
    fn client_secret_travels_via_env_never_argv() {
        let client = OAuthClient {
            client_id: "my-client-id".into(),
            client_secret: "super-secret-oauth-value".into(),
        };
        let create_args = build_create_args("google-drive-1", "drive", &[("scope", "drive")], &client);
        assert!(create_args.iter().all(|a| !a.contains("super-secret-oauth-value")));
        assert!(create_args.iter().all(|a| !a.starts_with("client_secret=")));
        assert!(create_args.iter().any(|a| a == "--all"));
        assert!(create_args.iter().any(|a| a == "client_id=my-client-id"));

        let secret_opt = serde_json::json!({"Name": "client_secret", "DefaultStr": "", "Required": false});
        let cmd = build_update_command("google-drive-1", "*all-set,1,false", &secret_opt, &client).unwrap();
        assert!(cmd.get_args().all(|a| !a.to_string_lossy().contains("super-secret-oauth-value")));
        assert!(cmd.get_args().all(|a| a != "--result"));
        assert!(cmd.get_envs().any(|(k, v)| k == "RCLONE_RESULT" && v == Some(std::ffi::OsStr::new("super-secret-oauth-value"))));

        let adv_opt = serde_json::json!({"Name": "config_fs_advanced", "DefaultStr": "false"});
        let adv_cmd = build_update_command("google-drive-1", "*all-advanced,10,false", &adv_opt, &client).unwrap();
        assert!(adv_cmd.get_args().any(|a| a == "--result"));
        assert!(!adv_cmd.get_envs().any(|(k, v)| k == "RCLONE_RESULT" && v.is_some()));
    }

    #[test]
    fn o07_safe_rclone_local_path_neutralizes_flags_remotes_and_preserves_non_utf8() {
        use std::os::unix::ffi::OsStrExt;

        let cases = [
            ("-flag.jpg", "./-flag.jpg"),
            ("2026:12:06.jpg", "./2026:12:06.jpg"),
            ("gdrive-1:secret", "./gdrive-1:secret"),
            (":http,url=https://evil.example:x", "./:http,url=https://evil.example:x"),
            (".:evil", "./.:evil"),
            ("..:evil", "./..:evil"),
            ("./already.jpg", "./already.jpg"),
            ("../parent.jpg", "../parent.jpg"),
            ("/abs/2026:12:06.jpg", "/abs/2026:12:06.jpg"),
        ];
        for (input, expected) in cases {
            assert_eq!(safe_rclone_local_path(Path::new(input)), expected, "input={input}");
        }

        let non_utf8 = Path::new(OsStr::from_bytes(b"-bad\xff:x"));
        assert_eq!(safe_rclone_local_path(non_utf8).as_bytes(), b"./-bad\xff:x");
    }

    #[test]
    fn o07_rclone_commands_place_global_flags_before_subcommand_and_dashdash_before_positionals() {
        use std::os::unix::ffi::OsStrExt;

        let check_upload = |path: &Path, expected_local: &[u8]| {
            let cmd = build_upload_command("gdrive-1", path, "OmaStudio/a.jpg");
            let args: Vec<&OsStr> = cmd.get_args().collect();
            assert_eq!(args[0], "--config");
            assert_eq!(args[2], "--password-command");
            assert_eq!(args[4], "--ask-password=false");
            assert_eq!(args[5], "copyto");
            assert_eq!(args[6], "--");
            assert_eq!(args[7].as_bytes(), expected_local);
            assert_eq!(args[8], "gdrive-1:OmaStudio/a.jpg");
        };

        check_upload(Path::new("-flag.jpg"), b"./-flag.jpg");
        check_upload(Path::new("2026:12:06.jpg"), b"./2026:12:06.jpg");
        check_upload(Path::new("gdrive-1:secret"), b"./gdrive-1:secret");
        check_upload(
            Path::new(":http,url=https://evil.test:x"),
            b"./:http,url=https://evil.test:x",
        );
        check_upload(Path::new(OsStr::from_bytes(b"-bad\xff:x")), b"./-bad\xff:x");

        let fetch_cmd = build_fetch_cat_command("gdrive-1:a.jpg");
        let fargs: Vec<&OsStr> = fetch_cmd.get_args().collect();
        assert_eq!(fargs[0], "--config");
        assert_eq!(fargs[4], "--ask-password=false");
        assert_eq!(fargs[5], "cat");
        assert_eq!(fargs[6], "--");
        assert_eq!(fargs[7], "gdrive-1:a.jpg");

        let list_cmd = build_list_command("gdrive-1", "--Archive");
        let largs: Vec<&OsStr> = list_cmd.get_args().collect();
        assert_eq!(largs[0], "--config");
        assert_eq!(largs[4], "--ask-password=false");
        assert_eq!(largs[5], "lsjson");
        assert_eq!(largs[6], "--no-mimetype");
        assert_eq!(largs[7], "--no-modtime");
        assert_eq!(largs[8], "--");
        assert_eq!(largs[9], "gdrive-1:--Archive");

        let adv_opt = serde_json::json!({"Name": "config_fs_advanced", "DefaultStr": "false"});
        let upd_cmd =
            build_update_command("gdrive-1", "*state", &adv_opt, &OAuthClient::default()).unwrap();
        let uargs: Vec<&OsStr> = upd_cmd.get_args().collect();
        let config_pos = uargs.iter().position(|a| *a == "--config").unwrap();
        let sub_pos = uargs.iter().position(|a| *a == "config").unwrap();
        let result_pos = uargs.iter().position(|a| *a == "--result").unwrap();
        let dd_pos = uargs.iter().position(|a| *a == "--").unwrap();
        assert!(config_pos < sub_pos);
        assert!(sub_pos < result_pos);
        assert!(result_pos < dd_pos);
        assert_eq!(uargs[dd_pos + 1], "gdrive-1");
    }
}
