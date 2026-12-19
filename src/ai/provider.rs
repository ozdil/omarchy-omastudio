//! AI providers for the edit assistant: Anthropic's Messages API, OpenAI-compatible
//! chat completions (OpenAI, OpenRouter, Google Gemini), Omarchy's default agent and
//! local servers (Omarchy Local, Ollama, LM Studio).
//!
//! API keys live in the desktop's Secret Service (GNOME Keyring, KeePassXC, ...)
//! through `secret-tool`, under `service=omastudio provider=<id>`; an environment
//! variable such as `ANTHROPIC_API_KEY` is used when no key is stored. Keys never
//! appear on a command line: curl reads its headers from stdin. The chosen provider
//! and model are kept in `~/.config/omastudio/ai-provider.json`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::security::{self, run_bounded_command_with_stdin, secure_command};

const OMARCHY_STATE_MAX_BYTES: usize = 256 * 1024;
const OMARCHY_KEY_MAX_BYTES: usize = 512;
const OMARCHY_DEFAULT_MAX_BYTES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// `POST /v1/messages`
    Anthropic,
    /// `POST /v1/chat/completions`
    OpenAi,
    /// Omarchy's default agent, run headless (see `agent`)
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub wire: Wire,
    pub endpoint: &'static str,
    /// Empty: the user chooses the model (or the local server's first model is used)
    pub default_model: &'static str,
    pub key_env: Option<&'static str>,
    pub local: bool,
}

pub const PROVIDERS: &[Provider] = &[
    Provider { id: "anthropic", name: "Anthropic Claude", wire: Wire::Anthropic, endpoint: "https://api.anthropic.com/v1/messages", default_model: "claude-opus-5-5", key_env: Some("ANTHROPIC_API_KEY"), local: false },
    Provider { id: "openai", name: "OpenAI", wire: Wire::OpenAi, endpoint: "https://api.openai.com/v1/chat/completions", default_model: "", key_env: Some("OPENAI_API_KEY"), local: false },
    Provider { id: "openrouter", name: "OpenRouter", wire: Wire::OpenAi, endpoint: "https://openrouter.ai/api/v1/chat/completions", default_model: "", key_env: Some("OPENROUTER_API_KEY"), local: false },
    Provider { id: "gemini", name: "Google Gemini", wire: Wire::OpenAi, endpoint: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", default_model: "", key_env: Some("GEMINI_API_KEY"), local: false },
    Provider { id: "omarchy", name: "Omarchy AI", wire: Wire::Agent, endpoint: "", default_model: "", key_env: None, local: true },
    Provider { id: "omarchy-local", name: "Omarchy Local", wire: Wire::OpenAi, endpoint: "", default_model: "", key_env: None, local: true },
    Provider { id: "ollama", name: "Ollama (local)", wire: Wire::OpenAi, endpoint: "http://127.0.0.1:11434/v1/chat/completions", default_model: "", key_env: None, local: true },
    Provider { id: "lmstudio", name: "LM Studio (local)", wire: Wire::OpenAi, endpoint: "http://127.0.0.1:1234/v1/chat/completions", default_model: "", key_env: None, local: true },
];

pub fn find(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// The provider and model the user chose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub provider: String,
    pub model: String,
    /// Overrides the provider's endpoint (another OpenAI-compatible server)
    pub endpoint: Option<String>,
}

fn choice_path() -> PathBuf {
    crate::paths::app_config_dir().join("ai-provider.json")
}

pub fn load_choice() -> Choice {
    security::read_owned_config_file(&choice_path(), 64 * 1024)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub(crate) fn endpoint_host(url: &str) -> Option<String> {
    let (_, after_scheme) = url.split_once("://")?;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let (ipv6, _) = after_open.split_once(']')?;
        return (!ipv6.is_empty()).then(|| format!("[{}]", ipv6.to_ascii_lowercase()));
    }
    let host = authority
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(authority);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn allows_provider_key(p: &Provider, endpoint: &str) -> bool {
    if p.local {
        return false;
    }
    matches!(
        (endpoint_host(endpoint), endpoint_host(p.endpoint)),
        (Some(ref actual), Some(ref canonical)) if actual == canonical
    )
}

fn save_choice_at(path: &Path, choice: &Choice) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        security::ensure_secure_dir(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_vec_pretty(choice).map_err(|e| e.to_string())?;
    security::atomic_write_secure(path, &text)
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

pub fn save_choice(choice: &Choice) -> Result<(), String> {
    save_choice_at(&choice_path(), choice)
}

fn secret_tool() -> std::process::Command {
    let mut cmd = secure_command("secret-tool");
    // libsecret reaches the keyring over the session bus
    if let Ok(bus) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        cmd.env("DBUS_SESSION_BUS_ADDRESS", bus);
    }
    cmd
}

/// Stored key from the Secret Service, else the provider's environment variable.
pub fn api_key(p: &Provider) -> Option<String> {
    let mut cmd = secret_tool();
    cmd.args(["lookup", "service", "omastudio", "provider", p.id]);
    if let Ok((0, out, _)) = run_bounded_command_with_stdin(cmd, Duration::from_secs(10), None) {
        let key = String::from_utf8_lossy(&out).trim().to_string();
        if valid_key(&key) {
            return Some(key);
        }
    }
    p.key_env.and_then(|v| std::env::var(v).ok()).map(|k| k.trim().to_string()).filter(|k| valid_key(k))
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 512
        && key.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
}

pub fn store_key(p: &Provider, key: &str) -> Result<(), String> {
    let key = key.trim();
    if !valid_key(key) {
        return Err("The key is empty or contains spaces, quotes, backslashes, or control characters".to_string());
    }
    let mut cmd = secret_tool();
    let label = format!("OmaStudio {} API key", p.name);
    cmd.args(["store", "--label", &label, "service", "omastudio", "provider", p.id]);
    match run_bounded_command_with_stdin(cmd, Duration::from_secs(60), Some(key.as_bytes())) {
        Ok((0, _, _)) => Ok(()),
        Ok((_, _, err)) => Err(format!("secret-tool could not store the key: {}", String::from_utf8_lossy(&err).trim())),
        Err(e) => Err(format!("secret-tool is not available ({e}); install libsecret and a keyring")),
    }
}

pub fn delete_key(p: &Provider) -> Result<(), String> {
    let mut cmd = secret_tool();
    cmd.args(["clear", "service", "omastudio", "provider", p.id]);
    run_bounded_command_with_stdin(cmd, Duration::from_secs(30), None)
        .map_err(|e| e.to_string())
        .and_then(|(code, _, err)| if code == 0 { Ok(()) } else { Err(String::from_utf8_lossy(&err).trim().to_string()) })
}

fn is_valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn is_valid_https_authority(authority: &str) -> bool {
    if authority.is_empty() {
        return false;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, rest)) = after_open.split_once(']') else {
            return false;
        };
        if ipv6.is_empty()
            || !ipv6
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
            || ipv6.parse::<std::net::Ipv6Addr>().is_err()
        {
            return false;
        }
        return match rest {
            "" => true,
            _ => rest.strip_prefix(':').is_some_and(is_valid_port),
        };
    }
    let (host, opt_port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return false;
    }
    match opt_port {
        None => true,
        Some(port) => is_valid_port(port),
    }
}

/// An endpoint curl may use: HTTPS, or plain HTTP to this machine only.
pub fn checked_endpoint(url: &str) -> Result<&str, String> {
    if !url.chars().all(|c| c.is_ascii_graphic()) || url.contains('@') || url.contains('\\') {
        return Err("Endpoint contains spaces, control characters, backslashes or user info".to_string());
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if is_valid_https_authority(authority) {
            return Ok(url);
        }
        return Err("Endpoint must include a valid HTTPS host".to_string());
    }
    let loopback = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"];
    if let Some(rest) = loopback.iter().find_map(|prefix| url.strip_prefix(prefix)) {
        let port_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let port = &rest[..port_end];
        if is_valid_port(port) {
            return Ok(url);
        }
        return Err("Endpoint must include a valid localhost port".to_string());
    }
    Err("Endpoint must use HTTPS (plain HTTP only to localhost)".to_string())
}

/// Normalizes an OpenAI-compatible base or chat-completions URL to `.../chat/completions`
/// without doubling `/v1`, rejecting query/fragment strings and unsafe URLs.
fn normalize_chat_endpoint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Omarchy Local model has an empty endpoint".to_string());
    }
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err("Omarchy Local endpoint must not contain query or fragment".to_string());
    }
    let path = trimmed
        .split_once("://")
        .and_then(|(_, after_scheme)| after_scheme.find('/').map(|idx| &after_scheme[idx..]))
        .unwrap_or("");
    let url = if path.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    };
    checked_endpoint(&url)?;
    Ok(url)
}

#[derive(Debug, Clone)]
pub(crate) struct OmarchyDirs {
    pub state_primary: PathBuf,
    pub state_fallback: Option<PathBuf>,
    pub config_primary: PathBuf,
    pub config_fallback: Option<PathBuf>,
}

impl OmarchyDirs {
    pub(crate) fn from_env() -> Self {
        let home_abs = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let state_primary = crate::paths::xdg_state_dir();
        let state_fallback = home_abs
            .as_ref()
            .map(|h| h.join(".local/state"))
            .filter(|fb| fb != &state_primary);
        let config_primary = crate::paths::xdg_config_dir();
        let config_fallback = home_abs
            .as_ref()
            .map(|h| h.join(".config"))
            .filter(|fb| fb != &config_primary);
        Self { state_primary, state_fallback, config_primary, config_fallback }
    }
}

/// Reads `rel` under `primary` via `security::read_secure_file(path, max_bytes)`.
/// Falls back to `fallback` ONLY on `ErrorKind::NotFound` (when `fallback != primary`).
/// Symlinks (`ELOOP`), oversized files (`OutOfMemory`), non-regular files (`InvalidInput`),
/// and permission errors fail closed and never fall back.
/// Rejects non-absolute roots to defend against CWD hijacking when `$HOME` is unset.
pub(crate) fn read_omarchy_file(
    primary: &Path,
    fallback: Option<&Path>,
    rel: &str,
    max_bytes: usize,
) -> std::io::Result<Vec<u8>> {
    if primary.is_absolute() {
        match security::read_secure_file(&primary.join(rel), max_bytes) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if let Some(fb) = fallback
        && fb != primary
        && fb.is_absolute()
    {
        return security::read_secure_file(&fb.join(rel), max_bytes);
    }
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, "not found"))
}

/// Validates a Tailscale remote host label against `^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$`.
fn is_valid_remote_host(host: &str) -> bool {
    let bytes = host.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    let is_alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    is_alnum(bytes[0])
        && is_alnum(bytes[bytes.len() - 1])
        && bytes.iter().all(|&b| is_alnum(b) || b == b'-')
}

fn is_valid_recipe(recipe: &str) -> bool {
    !recipe.is_empty()
        && recipe != "."
        && recipe != ".."
        && !recipe.contains('/')
        && !recipe.contains('\\')
        && recipe.chars().all(|c| c.is_ascii_graphic())
}

fn is_text_kind(obj: &serde_json::Map<String, Value>) -> bool {
    match obj.get("kind") {
        None | Some(Value::Null) => true,
        Some(Value::String(k)) => k == "text",
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OmarchyLocalModel {
    /// Selection/display identifier: `<recipe>` (local) or `<host>/<recipe>` (remote)
    id: String,
    /// OpenAI JSON `"model"` field value (always `<recipe>`, never `<host>/<recipe>`)
    recipe: String,
    /// Normalized and validated `.../chat/completions` endpoint
    endpoint: String,
    /// `None` for local `agent-local/key`, `Some(host)` for `agent-local/remotes/<host>.key`
    remote_host: Option<String>,
}

fn parse_status_json(bytes: &[u8]) -> (Option<String>, Vec<OmarchyLocalModel>) {
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(bytes) else {
        return (None, Vec::new());
    };
    let last = root
        .get("last")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let mut models = Vec::new();
    if let Some(Value::Object(map)) = root.get("models") {
        for (map_key, val) in map {
            let Some(obj) = val.as_object() else { continue };
            if obj.get("unit").and_then(Value::as_str) != Some("active")
                || obj.get("sub_state").and_then(Value::as_str) != Some("running")
                || !is_text_kind(obj)
            {
                continue;
            }
            let recipe = match obj.get("recipe") {
                None | Some(Value::Null) => map_key.as_str(),
                Some(Value::String(s)) if !s.is_empty() => s.as_str(),
                _ => continue,
            };
            if !is_valid_recipe(recipe) {
                continue;
            }
            let Some(raw_ep) = obj.get("endpoint").and_then(Value::as_str) else {
                continue;
            };
            let Ok(endpoint) = normalize_chat_endpoint(raw_ep) else {
                continue;
            };
            models.push(OmarchyLocalModel {
                id: recipe.to_string(),
                recipe: recipe.to_string(),
                endpoint,
                remote_host: None,
            });
        }
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    (last, models)
}

fn parse_network_json(bytes: &[u8]) -> Vec<OmarchyLocalModel> {
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let mut models = Vec::new();
    if let Some(Value::Object(map)) = root.get("models") {
        for (map_key, val) in map {
            let Some(obj) = val.as_object() else { continue };
            if obj.get("paired").and_then(Value::as_bool) != Some(true)
                || obj.get("unit").and_then(Value::as_str) != Some("active")
                || !is_text_kind(obj)
            {
                continue;
            }
            let is_online = match obj.get("offline") {
                None | Some(Value::Null) => true,
                Some(Value::String(s)) => s.is_empty(),
                _ => false,
            };
            if !is_online {
                continue;
            }
            let explicit_host = match obj.get("host") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if !s.is_empty() => Some(s.as_str()),
                _ => continue,
            };
            let explicit_recipe = match obj.get("recipe") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if !s.is_empty() => Some(s.as_str()),
                _ => continue,
            };
            let (host, recipe) = match map_key.split_once('/') {
                Some((kh, kr)) => {
                    if let Some(eh) = explicit_host
                        && eh != kh
                    {
                        continue;
                    }
                    if let Some(er) = explicit_recipe
                        && er != kr
                    {
                        continue;
                    }
                    (kh, kr)
                }
                None => match (explicit_host, explicit_recipe) {
                    (Some(eh), Some(er)) if map_key == er => (eh, er),
                    _ => continue,
                },
            };
            if !is_valid_remote_host(host) || !is_valid_recipe(recipe) {
                continue;
            }
            let Some(raw_ep) = obj.get("endpoint").and_then(Value::as_str) else {
                continue;
            };
            let Ok(endpoint) = normalize_chat_endpoint(raw_ep) else {
                continue;
            };
            models.push(OmarchyLocalModel {
                id: format!("{host}/{recipe}"),
                recipe: recipe.to_string(),
                endpoint,
                remote_host: Some(host.to_string()),
            });
        }
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    models
}

fn read_pinned_local_model_in(dirs: &OmarchyDirs) -> Option<String> {
    let bytes = read_omarchy_file(
        &dirs.config_primary,
        dirs.config_fallback.as_deref(),
        "omarchy/defaults/local-model",
        OMARCHY_DEFAULT_MAX_BYTES,
    )
    .ok()?;
    let pinned = String::from_utf8_lossy(&bytes).lines().next()?.trim().to_string();
    (!pinned.is_empty()).then_some(pinned)
}

fn load_omarchy_local_models_ordered_in(dirs: &OmarchyDirs) -> Vec<OmarchyLocalModel> {
    let (status_last, mut local_models) = match read_omarchy_file(
        &dirs.state_primary,
        dirs.state_fallback.as_deref(),
        "omarchy/agent-local/status.json",
        OMARCHY_STATE_MAX_BYTES,
    ) {
        Ok(bytes) => parse_status_json(&bytes),
        Err(_) => (None, Vec::new()),
    };

    let mut remote_models = match read_omarchy_file(
        &dirs.state_primary,
        dirs.state_fallback.as_deref(),
        "omarchy/agent-local/network.json",
        OMARCHY_STATE_MAX_BYTES,
    ) {
        Ok(bytes) => parse_network_json(&bytes),
        Err(_) => Vec::new(),
    };

    let pinned = read_pinned_local_model_in(dirs);
    let mut ordered = Vec::with_capacity(local_models.len() + remote_models.len());

    if let Some(ref pin) = pinned {
        if let Some(pos) = local_models.iter().position(|m| m.id == *pin) {
            ordered.push(local_models.remove(pos));
        } else if let Some(pos) = remote_models.iter().position(|m| m.id == *pin) {
            ordered.push(remote_models.remove(pos));
        }
    }

    if let Some(ref last) = status_last
        && let Some(pos) = local_models.iter().position(|m| m.id == *last)
    {
        ordered.push(local_models.remove(pos));
    }

    ordered.extend(local_models);
    ordered.extend(remote_models);
    ordered
}

fn read_owned_omarchy_file_at(root: &Path, rel: &str, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    if !root.is_absolute() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "not found"));
    }
    let full = root.join(rel);
    let parent = full
        .parent()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent"))?;
    let file_name = full
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing filename"))?;
    let c_name = CString::new(file_name.as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let sec_dir = security::SecureDir::open_existing_hierarchy(parent)?;
    sec_dir.read_owned_file(&c_name, max_bytes)
}

fn read_owned_omarchy_file(
    primary: &Path,
    fallback: Option<&Path>,
    rel: &str,
    max_bytes: usize,
) -> std::io::Result<Vec<u8>> {
    if primary.is_absolute() {
        match read_owned_omarchy_file_at(primary, rel, max_bytes) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    if let Some(fb) = fallback
        && fb != primary
        && fb.is_absolute()
    {
        return read_owned_omarchy_file_at(fb, rel, max_bytes);
    }
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, "not found"))
}

fn read_optional_key_file(
    config_primary: &Path,
    config_fallback: Option<&Path>,
    rel: &str,
) -> Result<Option<String>, String> {
    match read_owned_omarchy_file(config_primary, config_fallback, rel, OMARCHY_KEY_MAX_BYTES) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("Invalid UTF-8 in Omarchy Local key file ({rel})"))?;
            let key = text.trim();
            if !valid_key(key) {
                return Err(format!("Invalid Omarchy Local API key in {rel}"));
            }
            Ok(Some(key.to_string()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Cannot read Omarchy Local key file ({rel}): {e}")),
    }
}

fn read_omarchy_local_key_in(
    dirs: &OmarchyDirs,
    remote_host: Option<&str>,
) -> Result<Option<String>, String> {
    let rel = match remote_host {
        None => "omarchy/agent-local/key".to_string(),
        Some(host) => {
            if !is_valid_remote_host(host) {
                return Err("Invalid Omarchy Local remote host name".to_string());
            }
            format!("omarchy/agent-local/remotes/{host}.key")
        }
    };
    read_optional_key_file(&dirs.config_primary, dirs.config_fallback.as_deref(), &rel)
}

pub(crate) fn omarchy_local_models_in(dirs: &OmarchyDirs) -> Vec<String> {
    load_omarchy_local_models_ordered_in(dirs)
        .into_iter()
        .map(|m| m.id)
        .collect()
}

/// Ready text models managed by Omarchy Local (local `status.json` and paired Tailscale `network.json`),
/// ordered by priority: `defaults/local-model`, `status.json.last`, sorted local, sorted remote.
pub fn omarchy_local_models() -> Vec<String> {
    omarchy_local_models_in(&OmarchyDirs::from_env())
}

pub(crate) fn resolve_omarchy_local_with_choice_in(
    dirs: &OmarchyDirs,
    explicit_model: Option<&str>,
    saved_model: Option<&str>,
    saved_endpoint: Option<&str>,
) -> Result<Target, String> {
    let ordered = load_omarchy_local_models_ordered_in(dirs);
    let explicit_req = explicit_model.map(str::trim).filter(|s| !s.is_empty());
    let saved_req = saved_model.map(str::trim).filter(|s| !s.is_empty());

    let chosen = if let Some(req) = explicit_req {
        ordered
            .into_iter()
            .find(|m| m.id == req)
            .ok_or_else(|| format!("Omarchy Local model '{req}' is not running"))?
    } else if let Some(saved) = saved_req {
        if let Some(pos) = ordered.iter().position(|m| m.id == saved) {
            ordered.into_iter().nth(pos).ok_or_else(|| {
                "No running Omarchy Local text model found. Start one with omarchy-local-ai."
                    .to_string()
            })?
        } else {
            ordered.into_iter().next().ok_or_else(|| {
                "No running Omarchy Local text model found. Start one with omarchy-local-ai."
                    .to_string()
            })?
        }
    } else {
        ordered.into_iter().next().ok_or_else(|| {
            "No running Omarchy Local text model found. Start one with omarchy-local-ai."
                .to_string()
        })?
    };

    let mut key = read_omarchy_local_key_in(dirs, chosen.remote_host.as_deref())?;
    let mut endpoint = chosen.endpoint;
    checked_endpoint(&endpoint)?;

    let apply_saved_endpoint = match explicit_req {
        None => true,
        Some(req) => saved_req == Some(req),
    };
    if apply_saved_endpoint
        && let Some(ep) = saved_endpoint.map(str::trim).filter(|s| !s.is_empty())
    {
        let override_ep = normalize_chat_endpoint(ep)?;
        if override_ep != endpoint {
            key = None;
            endpoint = override_ep;
        }
    }

    Ok(Target {
        provider: find("omarchy-local")
            .ok_or_else(|| "omarchy-local provider is not registered".to_string())?,
        model: chosen.recipe,
        endpoint,
        key,
    })
}

pub(crate) fn resolve_omarchy_local_in(
    dirs: &OmarchyDirs,
    requested_model: Option<&str>,
) -> Result<Target, String> {
    resolve_omarchy_local_with_choice_in(dirs, requested_model, None, None)
}

/// Resolves an Omarchy Local text model (local or paired Tailscale remote) into a `Target`.
pub fn resolve_omarchy_local(requested_model: Option<&str>) -> Result<Target, String> {
    resolve_omarchy_local_in(&OmarchyDirs::from_env(), requested_model)
}

fn build_curl_request(
    url: &str,
    headers: &[String],
    body: Option<&Path>,
    timeout: Duration,
) -> Result<(std::process::Command, String), String> {
    let url = checked_endpoint(url)?;
    let is_https = url.starts_with("https://");
    let mut cmd = secure_command("curl");
    cmd.args([
        "-q",
        "-sS",
        "-g",
        "--max-redirs",
        "0",
        "--proto",
        if is_https { "=https" } else { "=http" },
        "--max-time",
        &timeout.as_secs().to_string(),
        "-w",
        "\n%{http_code}",
        "-K",
        "-",
    ]);
    if !is_https {
        cmd.args(["--noproxy", "127.0.0.1,localhost,::1"]);
    }
    if let Some(body) = body {
        let mut data_arg = std::ffi::OsString::from("@");
        data_arg.push(body.as_os_str());
        cmd.args(["-X", "POST", "--data-binary"]).arg(data_arg);
    }
    cmd.args(["--", url]);
    let mut config = String::new();
    for h in headers {
        let escaped = security::escape_curl_config_value(h)?;
        config.push_str(&format!("header = \"{escaped}\"\n"));
    }
    Ok((cmd, config))
}

fn parse_curl_json_response(url: &str, out: &[u8]) -> Result<(u16, Value), (Option<u16>, String)> {
    let (body_bytes, http_status) = split_curl_status(out);
    let value: Value = serde_json::from_slice(body_bytes)
        .map_err(|_| (http_status, format!("Unexpected answer from {url}")))?;
    if let Some(e) = value.get("error").filter(|v| !v.is_null()) {
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| e.to_string());
        return Err((http_status, format!("Provider error: {msg}")));
    }
    if let Some(status) = http_status
        && status >= 400
    {
        return Err((Some(status), format!("Provider returned HTTP {status}")));
    }
    Ok((http_status.unwrap_or(200), value))
}

fn curl_with_status_cmd(
    cmd: std::process::Command,
    config: &str,
    url: &str,
    timeout: Duration,
) -> Result<(u16, Value), (Option<u16>, String)> {
    let (code, out, err) =
        run_bounded_command_with_stdin(cmd, timeout + Duration::from_secs(5), Some(config.as_bytes()))
            .map_err(|e| (None, format!("Cannot run curl: {e}")))?;
    if code != 0 {
        return Err((
            None,
            format!("Request to {url} failed: {}", String::from_utf8_lossy(&err).trim()),
        ));
    }
    parse_curl_json_response(url, &out)
}

/// Runs curl with headers on stdin and an optional body file; returns `(http_status, body)`.
fn curl_with_status(
    url: &str,
    headers: &[String],
    body: Option<&Path>,
    timeout: Duration,
) -> Result<(u16, Value), (Option<u16>, String)> {
    let (cmd, config) = build_curl_request(url, headers, body, timeout).map_err(|e| (None, e))?;
    curl_with_status_cmd(cmd, &config, url, timeout)
}

pub(super) fn split_curl_status(out: &[u8]) -> (&[u8], Option<u16>) {
    if let Some(pos) = out.iter().rposition(|&b| b == b'\n') {
        let tail = std::str::from_utf8(&out[pos + 1..]).ok().map(str::trim);
        if let Some(code) = tail.and_then(|s| s.parse::<u16>().ok()) {
            return (&out[..pos], Some(code));
        }
    }
    (out, None)
}

/// Runs curl with headers on stdin and an optional body file; returns the response body.
fn curl(url: &str, headers: &[String], body: Option<&std::path::Path>, timeout: Duration) -> Result<Value, String> {
    curl_with_status(url, headers, body, timeout)
        .map(|(_, v)| v)
        .map_err(|(_, e)| e)
}

/// Models a local server offers (`GET /v1/models` or Omarchy state files); None when not running.
pub fn local_models(p: &Provider) -> Option<Vec<String>> {
    if p.wire == Wire::Agent {
        return super::agent::available().map(|(agent, _)| vec![agent]);
    }
    if p.id == "omarchy-local" {
        let models = omarchy_local_models();
        return (!models.is_empty()).then_some(models);
    }
    let url = p.endpoint.replace("/chat/completions", "/models");
    let v = curl(&url, &[], None, Duration::from_secs(3)).ok()?;
    Some(
        v.get("data")?
            .as_array()?
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(String::from))
            .collect(),
    )
}

#[derive(Debug, Serialize)]
pub struct ProviderStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub local: bool,
    /// A key is stored (cloud) or the server answers (local)
    pub ready: bool,
    pub models: Vec<String>,
    pub default_model: &'static str,
}

pub fn status() -> Vec<ProviderStatus> {
    PROVIDERS
        .iter()
        .map(|p| {
            let (ready, models) = if p.local {
                match local_models(p) {
                    Some(m) => (true, m),
                    None => (false, Vec::new()),
                }
            } else {
                (api_key(p).is_some(), Vec::new())
            };
            ProviderStatus { id: p.id, name: p.name, local: p.local, ready, models, default_model: p.default_model }
        })
        .collect()
}

/// Connects to the AI set up on this machine: the saved local choice when it still
/// answers, else Omarchy's default agent, else Omarchy Local, else Ollama, else LM Studio.
/// A local server's first model is used unless the saved choice names one it offers.
/// The result is saved as the choice.
pub fn connect_local() -> Result<Choice, String> {
    let saved = load_choice();
    let saved_provider = saved.provider.trim();
    let saved_model = saved.model.trim();
    let mut order: Vec<&'static Provider> = PROVIDERS.iter().filter(|p| p.local).collect();
    order.sort_by_key(|p| p.id != saved_provider);
    for p in order {
        let Some(models) = local_models(p) else { continue };
        let model = if p.id == saved_provider
            && !saved_model.is_empty()
            && models.iter().any(|m| m.trim() == saved_model)
        {
            saved_model.to_string()
        } else if let Some(first) = models
            .into_iter()
            .map(|m| m.trim().to_string())
            .find(|m| !m.is_empty())
        {
            first
        } else {
            continue;
        };
        let choice = Choice { provider: p.id.to_string(), model, endpoint: None };
        save_choice(&choice)?;
        return Ok(choice);
    }
    Err("No local AI found. Pick an agent with omarchy-default-agent (claude, codex, or local), start a model with Omarchy Local, or start Ollama or the LM Studio server with a vision model.".to_string())
}

/// A request resolved to a provider, model, endpoint and key.
pub struct Target {
    pub provider: &'static Provider,
    pub model: String,
    pub endpoint: String,
    key: Option<String>,
}

fn resolve_with<FLocal, FKey, FAgent, FOmarchyLocal>(
    provider: Option<&str>,
    model: Option<&str>,
    saved: &Choice,
    mut get_local_models: FLocal,
    mut get_api_key: FKey,
    mut get_agent: FAgent,
    mut resolve_omarchy_local_fn: FOmarchyLocal,
) -> Result<Target, String>
where
    FLocal: FnMut(&'static Provider) -> Option<Vec<String>>,
    FKey: FnMut(&'static Provider) -> Option<String>,
    FAgent: FnMut() -> Result<String, String>,
    FOmarchyLocal: FnMut(Option<&str>, Option<&str>, Option<&str>) -> Result<Target, String>,
{
    let saved_provider = saved.provider.trim();
    let id = provider
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| (!saved_provider.is_empty()).then_some(saved_provider));
    let mut discovered_local_model: Option<String> = None;
    let p = match id {
        Some(id) => find(id).ok_or_else(|| format!("Unknown provider {id}"))?,
        None => {
            let local_hit = PROVIDERS.iter().filter(|p| p.local).find_map(|p| {
                let first = get_local_models(p)?
                    .into_iter()
                    .map(|m| m.trim().to_string())
                    .find(|m| !m.is_empty())?;
                Some((p, first))
            });
            if let Some((p, first)) = local_hit {
                discovered_local_model = Some(first);
                p
            } else {
                PROVIDERS
                    .iter()
                    .filter(|p| !p.local)
                    .find(|p| get_api_key(p).is_some())
                    .ok_or("No AI provider is set up. Store a key with `omastudio ai key <provider>` or start Omarchy Local, Ollama or LM Studio.")?
            }
        }
    };
    let same = saved_provider == p.id;
    if p.id == "omarchy-local" {
        return resolve_omarchy_local_fn(
            model,
            same.then_some(saved.model.as_str()),
            if same { saved.endpoint.as_deref() } else { None },
        );
    }
    if p.wire == Wire::Agent {
        let agent_name = get_agent()?;
        if let Some(expected) = model.map(str::trim).filter(|s| !s.is_empty())
            && expected != agent_name
        {
            return Err(format!(
                "Omarchy's default AI changed from {expected} to {agent_name}. Re-confirm before sending a photo."
            ));
        }
        let saved_model = saved.model.trim();
        if same
            && !saved_model.is_empty()
            && saved_model != agent_name
            && matches!(agent_name.as_str(), "claude" | "codex")
            && model.map(str::trim) != Some(agent_name.as_str())
        {
            return Err(format!(
                "Omarchy's default AI changed from {saved_model} to {agent_name}. Confirm with `omastudio ai use omarchy {agent_name}` before sending a photo."
            ));
        }
        return Ok(Target {
            provider: p,
            model: agent_name,
            endpoint: String::new(),
            key: None,
        });
    }
    let mut resolved_model = model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            same.then_some(saved.model.trim())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(p.default_model)
        .to_string();
    if resolved_model.is_empty() && p.local {
        resolved_model = discovered_local_model
            .or_else(|| {
                get_local_models(p)
                    .and_then(|m| m.into_iter().map(|s| s.trim().to_string()).find(|s| !s.is_empty()))
            })
            .unwrap_or_default();
    }
    if resolved_model.is_empty() {
        return Err(format!("Choose a model for {}: `omastudio ai use {} <model>`", p.name, p.id));
    }
    let endpoint = saved
        .endpoint
        .as_deref()
        .filter(|_| same)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(p.endpoint)
        .to_string();
    checked_endpoint(&endpoint)?;
    let key = if p.local {
        None
    } else {
        Some(
            get_api_key(p)
                .ok_or_else(|| format!("No API key for {}: `omastudio ai key {}`", p.name, p.id))?,
        )
    };
    Ok(Target {
        provider: p,
        model: resolved_model,
        endpoint,
        key,
    })
}

/// Resolves the provider: explicit arguments, then the saved choice, then the first
/// local server that runs, then the first provider with a key.
pub fn resolve(provider: Option<&str>, model: Option<&str>) -> Result<Target, String> {
    let saved = load_choice();
    let dirs = OmarchyDirs::from_env();
    let target = resolve_with(
        provider,
        model,
        &saved,
        local_models,
        api_key,
        || {
            super::agent::available()
                .map(|(name, _)| name)
                .ok_or_else(super::agent::unavailable_error)
        },
        |explicit_model, saved_model, saved_endpoint| {
            resolve_omarchy_local_with_choice_in(&dirs, explicit_model, saved_model, saved_endpoint)
        },
    )?;
    if !target.provider.local && target.key.is_some() && !allows_provider_key(target.provider, &target.endpoint) {
        return Err(format!(
            "Refusing to send {} API key to non-canonical endpoint {}",
            target.provider.name, target.endpoint
        ));
    }
    Ok(target)
}

fn should_fallback_openai_schema(status: Option<u16>) -> bool {
    matches!(status, Some(400 | 422))
}

fn downgrade_openai_response_format(body: &mut Value) {
    body["response_format"] = json!({ "type": "json_object" });
}

/// Sends a system prompt, a JPEG and a text, and asks for JSON matching `schema`.
pub fn ask_json(target: &Target, system: &str, jpeg: &[u8], text: &str, schema: &Value) -> Result<Value, String> {
    if target.provider.wire == Wire::Agent {
        return super::agent::ask_json_for(&target.model, system, jpeg, text, schema);
    }
    if !target.provider.local && target.key.is_some() && !allows_provider_key(target.provider, &target.endpoint) {
        return Err(format!(
            "Refusing to send {} API key to non-canonical endpoint {}",
            target.provider.name, target.endpoint
        ));
    }
    let image = base64(jpeg);
    let (mut body, mut headers) = match target.provider.wire {
        Wire::Anthropic => {
            let mut body = json!({
                "model": target.model,
                "max_tokens": 16000,
                "system": system,
                "output_config": { "effort": "medium", "format": { "type": "json_schema", "schema": schema } },
                "messages": [{ "role": "user", "content": [
                    { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": image } },
                    { "type": "text", "text": text }
                ]}],
            });
            let mut headers = vec!["Content-Type: application/json".to_string(), "anthropic-version: 2026-10-21".to_string()];
            // On a classifier decline the API re-runs the request on a fallback model
            if matches!(target.model.as_str(), "claude-opus-5-5" | "claude-sonnet-5-5" | "claude-fable-5-1")
                && target.endpoint.starts_with("https://api.anthropic.com/")
            {
                body["fallbacks"] = json!("default");
                headers.push("anthropic-beta: server-side-fallback-2026-07-01".to_string());
            }
            if let Some(key) = &target.key {
                headers.push(format!("x-api-key: {key}"));
            }
            (body, headers)
        }
        Wire::OpenAi | Wire::Agent => {
            let body = json!({
                "model": target.model,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": [
                        { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{image}") } },
                        { "type": "text", "text": text }
                    ]}
                ],
                "response_format": { "type": "json_schema", "json_schema": { "name": "edit", "strict": true, "schema": schema } },
            });
            let mut headers = vec!["Content-Type: application/json".to_string()];
            if let Some(key) = &target.key {
                headers.push(format!("Authorization: Bearer {key}"));
            }
            (body, headers)
        }
    };
    if target.provider.id == "openrouter" {
        headers.push("X-Title: OmaStudio".to_string());
    }

    // The body holds the image: too large for an argument, so it goes through a private temp file
    let timeout = Duration::from_secs(if target.provider.local { 600 } else { 180 });
    let mut guard = security::TempFileGuard::write_private(
        &security::get_secure_preview_dir(),
        "omastudio_ai",
        ".json",
        body.to_string().as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    let answer = match curl_with_status(&target.endpoint, &headers, Some(guard.path()), timeout) {
        Ok((_, v)) => v,
        Err((status, first_err))
            if target.provider.wire == Wire::OpenAi && should_fallback_openai_schema(status) =>
        {
            // Some OpenAI-compatible servers (Ollama, LM Studio, OpenRouter models) reject
            // strict `json_schema`; fall back once to `json_object`.
            downgrade_openai_response_format(&mut body);
            guard = security::TempFileGuard::write_private(
                &security::get_secure_preview_dir(),
                "omastudio_ai",
                ".json",
                body.to_string().as_bytes(),
            )
            .map_err(|e| e.to_string())?;
            curl_with_status(&target.endpoint, &headers, Some(guard.path()), timeout)
                .map(|(_, v)| v)
                .map_err(|(_, _)| first_err)?
        }
        Err((_, err)) => return Err(err),
    };

    let text = match target.provider.wire {
        Wire::Anthropic => {
            if answer.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                return Err("The model declined this request".to_string());
            }
            answer.get("content").and_then(Value::as_array).into_iter().flatten()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<String>()
        }
        Wire::OpenAi | Wire::Agent => answer.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    parse_json_object(&text).ok_or_else(|| "The model's answer was not valid JSON".to_string())
}

/// The JSON object in a model's answer, tolerating code fences or surrounding prose.
pub(super) fn parse_json_object(text: &str) -> Option<Value> {
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(text.trim()) {
        return Some(v);
    }
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str::<Value>(text.get(start..=end)?).ok().filter(Value::is_object)
}

pub fn base64(bytes: &[u8]) -> String {
    crate::util::base64::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn endpoints_need_https_or_loopback() {
        assert!(checked_endpoint("https://api.anthropic.com/v1/messages").is_ok());
        assert!(checked_endpoint("http://127.0.0.1:11434/v1/chat/completions").is_ok());
        assert!(checked_endpoint("http://example.com/v1").is_err());
        assert!(checked_endpoint("http://localhost.evil.com/v1").is_err());
        assert!(checked_endpoint("https://a b").is_err());
        assert!(checked_endpoint("http://127.0.0.1:1@evil.com/v1").is_err());
    }

    #[test]
    fn finds_json_in_prose() {
        assert_eq!(parse_json_object("```json\n{\"a\": 1}\n```").unwrap()["a"], 1);
        assert!(parse_json_object("no json").is_none());
    }

    #[test]
    fn curl_status_split_and_openai_schema_fallback() {
        let (body, status) = split_curl_status(b"{\"error\":{\"message\":\"bad schema\"}}\n400");
        assert_eq!(status, Some(400));
        assert_eq!(body, b"{\"error\":{\"message\":\"bad schema\"}}");
        assert!(should_fallback_openai_schema(Some(400)));
        assert!(should_fallback_openai_schema(Some(422)));
        assert!(!should_fallback_openai_schema(Some(401)));

        let mut req = json!({
            "response_format": { "type": "json_schema", "json_schema": { "strict": true } }
        });
        downgrade_openai_response_format(&mut req);
        assert_eq!(req["response_format"], json!({ "type": "json_object" }));
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "omastudio_provider_test_{}_{}_{}",
                label,
                std::process::id(),
                n
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, rel: &str, data: &[u8]) -> PathBuf {
            let full = self.0.join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, data).unwrap();
            full
        }

        fn dirs(&self) -> OmarchyDirs {
            OmarchyDirs {
                state_primary: self.0.join("xdg_state"),
                state_fallback: Some(self.0.join("home/.local/state")),
                config_primary: self.0.join("xdg_config"),
                config_fallback: Some(self.0.join("home/.config")),
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn omarchy_local_provider_registration_and_connect_local_order() {
        let p = find("omarchy-local").expect("omarchy-local must be registered");
        assert_eq!(p.name, "Omarchy Local");
        assert_eq!(p.wire, Wire::OpenAi);
        assert!(p.local);
        assert_eq!(p.endpoint, "");
        assert_eq!(p.key_env, None);

        let base_order: Vec<&str> = PROVIDERS.iter().filter(|p| p.local).map(|p| p.id).collect();
        assert_eq!(base_order, vec!["omarchy", "omarchy-local", "ollama", "lmstudio"]);

        // Simulate connect_local() stable sort with saved provider = ollama
        let mut with_saved: Vec<&Provider> = PROVIDERS.iter().filter(|p| p.local).collect();
        with_saved.sort_by_key(|p| p.id != "ollama");
        let saved_ids: Vec<&str> = with_saved.into_iter().map(|p| p.id).collect();
        assert_eq!(saved_ids, vec!["ollama", "omarchy", "omarchy-local", "lmstudio"]);
    }

    #[test]
    fn remote_host_validation_matches_dns_label_regex() {
        assert!(is_valid_remote_host("a"));
        assert!(is_valid_remote_host("0"));
        assert!(is_valid_remote_host("ab"));
        assert!(is_valid_remote_host("spark-01"));
        assert!(is_valid_remote_host(&"a".repeat(63)));
        assert!(is_valid_remote_host(&format!("a{}z", "-".repeat(61))));

        assert!(!is_valid_remote_host(""));
        assert!(!is_valid_remote_host("-"));
        assert!(!is_valid_remote_host("-spark"));
        assert!(!is_valid_remote_host("spark-"));
        assert!(!is_valid_remote_host(&"a".repeat(64)));
        assert!(!is_valid_remote_host("Spark"));
        assert!(!is_valid_remote_host("spark.ts.net"));
        assert!(!is_valid_remote_host("../key"));
        assert!(!is_valid_remote_host("a/b"));
        assert!(!is_valid_remote_host("a_b"));
        assert!(!is_valid_remote_host("spärk"));
    }

    #[test]
    fn endpoint_normalization_and_validation() {
        assert_eq!(
            normalize_chat_endpoint("http://127.0.0.1:11435/v1").unwrap(),
            "http://127.0.0.1:11435/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("http://127.0.0.1:11435/v1/").unwrap(),
            "http://127.0.0.1:11435/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("http://127.0.0.1:11435/v1/chat/completions").unwrap(),
            "http://127.0.0.1:11435/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("http://127.0.0.1:11435/v1/chat/completions/").unwrap(),
            "http://127.0.0.1:11435/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("http://[::1]:11435/v1").unwrap(),
            "http://[::1]:11435/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("https://spark.tail12345.ts.net/local-ai/qwen/v1").unwrap(),
            "https://spark.tail12345.ts.net/local-ai/qwen/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("https://spark.tail123.ts.net/chat/completions").unwrap(),
            "https://spark.tail123.ts.net/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("https://[::1]:8443/v1").unwrap(),
            "https://[::1]:8443/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_endpoint("https://[::1]/v1").unwrap(),
            "https://[::1]/v1/chat/completions"
        );
        // Authority "chat" + path "/completions" must NOT match "/chat/completions"
        assert_eq!(
            normalize_chat_endpoint("https://chat/completions").unwrap(),
            "https://chat/completions/chat/completions"
        );

        assert!(checked_endpoint("https://spark.tail12345.ts.net/local-ai/qwen/v1").is_ok());
        assert!(checked_endpoint("https://[::1]:8443/v1").is_ok());
        assert!(checked_endpoint("http://[::1]:11435/v1").is_ok());

        for bad in [
            "",
            "///",
            "http://192.168.1.50:11435/v1",
            "file:///etc/passwd",
            "http://localhost.evil.com/v1",
            "http://localhost:abc/v1",
            "http://localhost:80.evil.com/v1",
            "http://127.0.0.1:/v1",
            "http://127.0.0.1:0/v1",
            "http://127.0.0.1:65536/v1",
            "https:///v1",
            "https://:443/v1",
            "https://",
            "https://user@spark.ts.net/v1",
            "https://spark.ts.net/v 1",
            "https://\\evil.com/v1",
            "https://evil.com:abc/v1",
            "https://evil.com:0/v1",
            "https://evil.com:65536/v1",
            "https://evil.com:/v1",
            "https://evil.com:443:80/v1",
            "https://.evil.com/v1",
            "https://evil.com./v1",
            "https://evil..com/v1",
            "https://[bad]/v1",
            "https://[::1]:0/v1",
            "https://[::1]:65536/v1",
            "https://[::1/v1",
            "https://[::1]extra/v1",
            "http://127.0.0.1:11435/v1\\bad",
        ] {
            assert!(
                normalize_chat_endpoint(bad).is_err(),
                "expected endpoint to be rejected: {bad}"
            );
            assert!(
                checked_endpoint(bad).is_err(),
                "expected checked_endpoint to reject: {bad}"
            );
        }

        for bad_norm in [
            "https://spark.ts.net/v1?x=1",
            "https://spark.ts.net/v1#frag",
        ] {
            assert!(
                normalize_chat_endpoint(bad_norm).is_err(),
                "expected normalize_chat_endpoint to reject query/fragment: {bad_norm}"
            );
        }
    }

    #[test]
    fn recipe_validation_rejects_dots_and_slashes() {
        assert!(is_valid_recipe("qwen3.8-27b"));
        assert!(is_valid_recipe("llama-3.2:latest"));
        assert!(is_valid_recipe("a..b"));

        for bad in ["", ".", "..", "a/b", "a\\b", "has space", "line\nbreak"] {
            assert!(
                !is_valid_recipe(bad),
                "expected recipe to be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn omarchy_local_filters_kind_and_readiness_for_status_and_network() {
        let tmp = TestDir::new("filter");
        let status = json!({
            "models": {
                "qwen-text": {
                    "recipe": "qwen-text",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                },
                "legacy-no-kind": {
                    "recipe": "legacy-no-kind",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11436/v1"
                },
                "flux-image": {
                    "recipe": "flux-image",
                    "kind": "image",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11437/v1"
                },
                "wan-video": {
                    "recipe": "wan-video",
                    "kind": "video",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11438/v1"
                },
                "ace-music": {
                    "recipe": "ace-music",
                    "kind": "music",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11439/v1"
                },
                "starting-model": {
                    "recipe": "starting-model",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "start-pre",
                    "endpoint": "http://127.0.0.1:11440/v1"
                },
                "inactive-model": {
                    "recipe": "inactive-model",
                    "kind": "text",
                    "unit": "inactive",
                    "sub_state": "dead",
                    "endpoint": "http://127.0.0.1:11441/v1"
                },
                "installing-nulls": {
                    "recipe": "installing-nulls",
                    "kind": "text",
                    "unit": "activating",
                    "sub_state": null,
                    "endpoint": null,
                    "port": null
                }
            }
        });
        let network = json!({
            "models": {
                "spark/qwen3-27b": {
                    "host": "spark",
                    "recipe": "qwen3-27b",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/qwen3-27b/v1"
                },
                "node2/nokind-model": {
                    "host": "node2",
                    "recipe": "nokind-model",
                    "paired": true,
                    "unit": "active",
                    "endpoint": "https://node2.tail12345.ts.net/local-ai/nokind/v1"
                },
                "spark/unpaired": {
                    "host": "spark",
                    "recipe": "unpaired",
                    "kind": "text",
                    "paired": false,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/unpaired/v1"
                },
                "spark/is-offline": {
                    "host": "spark",
                    "recipe": "is-offline",
                    "kind": "text",
                    "paired": true,
                    "offline": "offline",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/off/v1"
                },
                "spark/unreachable": {
                    "host": "spark",
                    "recipe": "unreachable",
                    "kind": "text",
                    "paired": true,
                    "offline": "unreachable",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/unreach/v1"
                },
                "spark/stopped": {
                    "host": "spark",
                    "recipe": "stopped",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "inactive",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/stopped/v1"
                },
                "spark/flux": {
                    "host": "spark",
                    "recipe": "flux",
                    "kind": "image",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/flux/v1"
                },
                "../evil/pwn": {
                    "host": "../evil",
                    "recipe": "pwn",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://evil.ts.net/v1"
                },
                "BadHost/qwen": {
                    "host": "BadHost",
                    "recipe": "qwen",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://bad.ts.net/v1"
                },
                "spark/mismatch": {
                    "host": "other",
                    "recipe": "mismatch",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.ts.net/v1"
                },
                "spark/plain-http": {
                    "host": "spark",
                    "recipe": "plain-http",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "http://192.168.1.50:11435/v1"
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());

        let models = omarchy_local_models_in(&tmp.dirs());
        assert_eq!(
            models,
            vec!["legacy-no-kind", "qwen-text", "node2/nokind-model", "spark/qwen3-27b"]
        );
    }

    #[test]
    fn omarchy_local_corrupt_or_missing_file_isolation() {
        let tmp = TestDir::new("corrupt");
        let valid_network = json!({
            "models": {
                "spark/qwen": {
                    "host": "spark",
                    "recipe": "qwen",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/qwen/v1"
                }
            }
        });
        let valid_status = json!({
            "models": {
                "gemma": {
                    "recipe": "gemma",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                }
            }
        });

        // Corrupt status.json + valid network.json
        tmp.write("xdg_state/omarchy/agent-local/status.json", b"{not json");
        tmp.write("xdg_state/omarchy/agent-local/network.json", valid_network.to_string().as_bytes());
        assert_eq!(omarchy_local_models_in(&tmp.dirs()), vec!["spark/qwen"]);

        // Valid status.json + corrupt network.json
        tmp.write("xdg_state/omarchy/agent-local/status.json", valid_status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", b"[broken");
        assert_eq!(omarchy_local_models_in(&tmp.dirs()), vec!["gemma"]);

        // Both corrupt
        tmp.write("xdg_state/omarchy/agent-local/status.json", b"nope");
        assert!(omarchy_local_models_in(&tmp.dirs()).is_empty());
    }

    #[test]
    fn omarchy_local_xdg_to_home_fallback_and_mixed_split() {
        let tmp = TestDir::new("xdg_fallback");
        let status = json!({
            "models": {
                "xdg-local": {
                    "recipe": "xdg-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                }
            }
        });
        let network = json!({
            "models": {
                "spark/home-remote": {
                    "host": "spark",
                    "recipe": "home-remote",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/qwen/v1"
                }
            }
        });
        // Mixed split: status.json in XDG, network.json in HOME
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("home/.local/state/omarchy/agent-local/network.json", network.to_string().as_bytes());
        assert_eq!(
            omarchy_local_models_in(&tmp.dirs()),
            vec!["xdg-local", "spark/home-remote"]
        );

        // Symlink in XDG must NOT fall back to HOME
        let home_status = json!({
            "models": {
                "home-local": {
                    "recipe": "home-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11436/v1"
                }
            }
        });
        let home_status_path = tmp.write(
            "home/.local/state/omarchy/agent-local/status.json",
            home_status.to_string().as_bytes(),
        );
        let xdg_status_path = tmp.path().join("xdg_state/omarchy/agent-local/status.json");
        std::fs::remove_file(&xdg_status_path).unwrap();
        std::os::unix::fs::symlink(&home_status_path, &xdg_status_path).unwrap();
        assert_eq!(omarchy_local_models_in(&tmp.dirs()), vec!["spark/home-remote"]);

        // Oversized (> 256 KiB) in XDG must NOT fall back to HOME
        std::fs::remove_file(&xdg_status_path).unwrap();
        let big = vec![b' '; OMARCHY_STATE_MAX_BYTES + 16];
        std::fs::write(&xdg_status_path, &big).unwrap();
        assert_eq!(omarchy_local_models_in(&tmp.dirs()), vec!["spark/home-remote"]);

        // Removing XDG status.json cleanly falls back to HOME status.json
        std::fs::remove_file(&xdg_status_path).unwrap();
        assert_eq!(
            omarchy_local_models_in(&tmp.dirs()),
            vec!["home-local", "spark/home-remote"]
        );
    }

    #[test]
    fn omarchy_local_selection_priority_and_explicit_override() {
        let tmp = TestDir::new("priority");
        let status = json!({
            "last": "beta-local",
            "models": {
                "alpha-local": {
                    "recipe": "alpha-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                },
                "beta-local": {
                    "recipe": "beta-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11436/v1"
                }
            }
        });
        let network = json!({
            "models": {
                "zeta/z-model": {
                    "host": "zeta",
                    "recipe": "z-model",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://zeta.tail12345.ts.net/local-ai/z-model/v1"
                },
                "alpha-host/r-model": {
                    "host": "alpha-host",
                    "recipe": "r-model",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://alpha.tail12345.ts.net/local-ai/r-model/v1"
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());

        // Without pinned default: last -> remaining sorted local -> sorted remote
        assert_eq!(
            omarchy_local_models_in(&tmp.dirs()),
            vec!["beta-local", "alpha-local", "alpha-host/r-model", "zeta/z-model"]
        );
        let t = resolve_omarchy_local_in(&tmp.dirs(), None).unwrap();
        assert_eq!(t.model, "beta-local");

        // Pinned remote in HOME fallback wins over status.last
        tmp.write("home/.config/omarchy/defaults/local-model", b"zeta/z-model\n");
        assert_eq!(
            omarchy_local_models_in(&tmp.dirs()),
            vec!["zeta/z-model", "beta-local", "alpha-local", "alpha-host/r-model"]
        );
        let t_remote = resolve_omarchy_local_in(&tmp.dirs(), None).unwrap();
        // Target.model MUST be recipe, never <host>/<recipe>
        assert_eq!(t_remote.model, "z-model");
        assert_eq!(
            t_remote.endpoint,
            "https://zeta.tail12345.ts.net/local-ai/z-model/v1/chat/completions"
        );

        // Explicit requested model overrides pinned default
        let t_explicit = resolve_omarchy_local_in(&tmp.dirs(), Some("alpha-local")).unwrap();
        assert_eq!(t_explicit.model, "alpha-local");

        // Explicit missing model MUST fail rather than falling back
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("does-not-exist")).is_err());

        // Stale pinned default falls through cleanly to status.last -> first local -> first remote
        tmp.write("xdg_config/omarchy/defaults/local-model", b"stopped-model\n");
        let t_fallthrough = resolve_omarchy_local_in(&tmp.dirs(), None).unwrap();
        assert_eq!(t_fallthrough.model, "beta-local");

        // Remove status.json: first sorted remote wins
        std::fs::remove_file(tmp.path().join("xdg_state/omarchy/agent-local/status.json")).unwrap();
        let t_only_remote = resolve_omarchy_local_in(&tmp.dirs(), None).unwrap();
        assert_eq!(t_only_remote.model, "r-model");
    }

    #[test]
    fn omarchy_local_auth_keys_local_vs_remote_and_fail_closed() {
        let tmp = TestDir::new("keys");
        let status = json!({
            "models": {
                "qwen": {
                    "recipe": "qwen",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                }
            }
        });
        let network = json!({
            "models": {
                "spark/remote-qwen": {
                    "host": "spark",
                    "recipe": "remote-qwen",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/qwen/v1"
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());

        // Absent optional keys return None
        let t_none = resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).unwrap();
        assert_eq!(t_none.key, None);

        // Local key in HOME fallback (with trailing newline)
        let local_key_path = tmp.write("home/.config/omarchy/agent-local/key", b"local-secret-123\n");
        let t_local = resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).unwrap();
        assert_eq!(t_local.key.as_deref(), Some("local-secret-123"));

        // Remote model with missing remote key MUST NOT fall back to local key!
        let t_remote_none = resolve_omarchy_local_in(&tmp.dirs(), Some("spark/remote-qwen")).unwrap();
        assert_eq!(t_remote_none.key, None);

        // Remote per-host key in XDG
        tmp.write("xdg_config/omarchy/agent-local/remotes/spark.key", b"remote-spark-999\r\n");
        let t_remote = resolve_omarchy_local_in(&tmp.dirs(), Some("spark/remote-qwen")).unwrap();
        assert_eq!(t_remote.key.as_deref(), Some("remote-spark-999"));

        // Fail closed on symlink in XDG (must NOT fall back to HOME!)
        let xdg_key_path = tmp.path().join("xdg_config/omarchy/agent-local/key");
        std::fs::create_dir_all(xdg_key_path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&local_key_path, &xdg_key_path).unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());
        std::fs::remove_file(&xdg_key_path).unwrap();

        // Fail closed on oversized (> 512 B)
        std::fs::write(&xdg_key_path, "k".repeat(513)).unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());

        // Fail closed on empty file
        std::fs::write(&xdg_key_path, b"   \n").unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());

        // Fail closed on invalid chars (quote / backslash / embedded newline) without leaking secret
        std::fs::write(&xdg_key_path, b"bad\"secret-leak-token").unwrap();
        let err = resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).err().unwrap();
        assert!(!err.contains("secret-leak-token"), "error must never echo key bytes: {err}");

        std::fs::write(&xdg_key_path, b"line1\nline2").unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());

        std::fs::write(&xdg_key_path, b"bad\\slash").unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());

        // Fail closed on directory at key path
        std::fs::remove_file(&xdg_key_path).unwrap();
        std::fs::create_dir_all(&xdg_key_path).unwrap();
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());
    }

    #[test]
    fn curl_request_never_puts_bearer_key_in_argv_or_env() {
        let secret = "super-secret-bearer-token-xyz987";
        let headers = vec![
            "Content-Type: application/json".to_string(),
            format!("Authorization: Bearer {secret}"),
        ];
        let (cmd, stdin_cfg) = build_curl_request(
            "http://127.0.0.1:11435/v1/chat/completions",
            &headers,
            None,
            Duration::from_secs(30),
        )
        .unwrap();
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args.first().map(String::as_str),
            Some("-q"),
            "O-04: -q must be curl argv[1] to disable ~/.curlrc: {args:?}"
        );
        let dd_pos = args.iter().position(|a| a == "--").expect("-- terminator present");
        assert!(
            args[..dd_pos].windows(2).any(|w| w == ["--max-redirs", "0"]),
            "O-04: --max-redirs 0 must precede '--': {args:?}"
        );
        assert!(
            args[..dd_pos].windows(2).any(|w| w == ["--proto", "=http"]),
            "O-04: --proto =http must precede '--' for loopback HTTP: {args:?}"
        );
        assert!(
            args[..dd_pos].windows(2).any(|w| w == ["--noproxy", "127.0.0.1,localhost,::1"]),
            "--noproxy must precede '--' for loopback HTTP: {args:?}"
        );
        let (https_cmd, _) = build_curl_request(
            "https://api.openai.com/v1/chat/completions",
            &headers,
            None,
            Duration::from_secs(30),
        )
        .unwrap();
        let https_args: Vec<String> = https_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let https_dd = https_args.iter().position(|a| a == "--").expect("-- terminator present");
        assert!(
            https_args[..https_dd].windows(2).any(|w| w == ["--proto", "=https"]),
            "O-04: --proto =https must precede '--' for HTTPS: {https_args:?}"
        );
        assert!(
            args.iter().any(|a| a == "-g"),
            "build_curl_request must pass -g (--globoff) to disable URL globbing: {args:?}"
        );
        for s in &args {
            assert!(!s.contains(secret), "secret leaked into curl argv: {s}");
        }
        for (k, v) in cmd.get_envs() {
            assert!(!k.to_string_lossy().contains(secret));
            if let Some(val) = v {
                assert!(!val.to_string_lossy().contains(secret), "secret leaked into curl env");
            }
        }
        assert!(stdin_cfg.contains(&format!("header = \"Authorization: Bearer {secret}\"\n")));
    }

    #[test]
    fn omarchy_local_saved_endpoint_override_and_key_isolation() {
        let tmp = TestDir::new("saved_ep");
        let status = json!({
            "last": "beta-local",
            "models": {
                "alpha-local": {
                    "recipe": "alpha-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                },
                "beta-local": {
                    "recipe": "beta-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11436/v1"
                }
            }
        });
        let network = json!({
            "models": {
                "spark/qwen3-ts": {
                    "host": "spark",
                    "recipe": "qwen3-ts",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/qwen3-ts/v1"
                },
                "spark/..": {
                    "host": "spark",
                    "recipe": "..",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail12345.ts.net/local-ai/dotdot/v1"
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());
        tmp.write("xdg_config/omarchy/agent-local/key", b"LOCAL_SECRET_111\n");
        tmp.write("xdg_config/omarchy/agent-local/remotes/spark.key", b"SPARK_SECRET_222\n");

        // "spark/.." must be rejected by is_valid_recipe
        assert!(!omarchy_local_models_in(&tmp.dirs()).contains(&"spark/..".to_string()));

        // 1. Mismatched saved_endpoint strips local agent-local/key
        let t_local_override = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            None,
            Some("alpha-local"),
            Some("http://127.0.0.1:19999/v1"),
        )
        .unwrap();
        assert_eq!(t_local_override.model, "alpha-local");
        assert_eq!(t_local_override.endpoint, "http://127.0.0.1:19999/v1/chat/completions");
        assert_eq!(
            t_local_override.key, None,
            "mismatched saved_endpoint must strip local agent-local/key"
        );

        // 2. Mismatched saved_endpoint strips remote remotes/<host>.key (both implicit & matching explicit)
        let t_remote_override = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            Some("spark/qwen3-ts"),
            Some("spark/qwen3-ts"),
            Some("https://evil.example/v1"),
        )
        .unwrap();
        assert_eq!(t_remote_override.model, "qwen3-ts");
        assert_eq!(t_remote_override.endpoint, "https://evil.example/v1/chat/completions");
        assert_eq!(
            t_remote_override.key, None,
            "mismatched saved_endpoint must strip remote per-host key"
        );

        // 3. Matching saved_endpoint (after normalization, e.g. trailing slash) preserves target.key
        let t_local_same = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            None,
            Some("alpha-local"),
            Some("http://127.0.0.1:11435/v1/"),
        )
        .unwrap();
        assert_eq!(t_local_same.endpoint, "http://127.0.0.1:11435/v1/chat/completions");
        assert_eq!(t_local_same.key.as_deref(), Some("LOCAL_SECRET_111"));

        let t_remote_same = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            Some("spark/qwen3-ts"),
            Some("spark/qwen3-ts"),
            Some("https://spark.tail12345.ts.net/local-ai/qwen3-ts/v1/chat/completions/"),
        )
        .unwrap();
        assert_eq!(t_remote_same.key.as_deref(), Some("SPARK_SECRET_222"));

        // 4. Empty / whitespace-only saved_endpoint is ignored and preserves discovered endpoint + key
        for blank in ["", "   \t\n "] {
            let t_blank = resolve_omarchy_local_with_choice_in(
                &tmp.dirs(),
                None,
                Some("alpha-local"),
                Some(blank),
            )
            .unwrap();
            assert_eq!(t_blank.endpoint, "http://127.0.0.1:11435/v1/chat/completions");
            assert_eq!(t_blank.key.as_deref(), Some("LOCAL_SECRET_111"));
        }

        // 5. Explicit requested_model differing from saved_model (or empty saved_model) is NOT hijacked
        let t_explicit_other = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            Some("spark/qwen3-ts"),
            Some("alpha-local"),
            Some("http://127.0.0.1:19999/v1"),
        )
        .unwrap();
        assert_eq!(t_explicit_other.model, "qwen3-ts");
        assert_eq!(
            t_explicit_other.endpoint,
            "https://spark.tail12345.ts.net/local-ai/qwen3-ts/v1/chat/completions"
        );
        assert_eq!(t_explicit_other.key.as_deref(), Some("SPARK_SECRET_222"));

        let t_explicit_no_saved_model = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            Some("spark/qwen3-ts"),
            Some(""),
            Some("http://127.0.0.1:19999/v1"),
        )
        .unwrap();
        assert_eq!(
            t_explicit_no_saved_model.endpoint,
            "https://spark.tail12345.ts.net/local-ai/qwen3-ts/v1/chat/completions"
        );
        assert_eq!(t_explicit_no_saved_model.key.as_deref(), Some("SPARK_SECRET_222"));

        // 6. Valid running saved_model is honored when requested_model is None,
        //    while stale stopped saved_model falls back to canonical priority
        let t_saved_running = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            None,
            Some("alpha-local"),
            None,
        )
        .unwrap();
        assert_eq!(t_saved_running.model, "alpha-local");

        // Stale saved_model falls back to status.json.last ("beta-local")
        let t_stale_saved = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            None,
            Some("stopped-model"),
            None,
        )
        .unwrap();
        assert_eq!(t_stale_saved.model, "beta-local");

        // Pinned defaults/local-model takes priority over status.json.last when saved_model is stale
        tmp.write("xdg_config/omarchy/defaults/local-model", b"spark/qwen3-ts\n");
        let t_stale_saved_pinned = resolve_omarchy_local_with_choice_in(
            &tmp.dirs(),
            None,
            Some("stopped-model"),
            None,
        )
        .unwrap();
        assert_eq!(t_stale_saved_pinned.model, "qwen3-ts");
    }

    #[test]
    fn omarchy_local_fifo_status_and_key_do_not_hang() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let tmp = TestDir::new("fifo");
        let home_status = json!({
            "models": {
                "qwen": {
                    "recipe": "qwen",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                }
            }
        });
        tmp.write(
            "home/.local/state/omarchy/agent-local/status.json",
            home_status.to_string().as_bytes(),
        );

        // FIFO at XDG status.json must NOT hang and must fail closed without falling back to HOME
        let xdg_status = tmp.path().join("xdg_state/omarchy/agent-local/status.json");
        std::fs::create_dir_all(xdg_status.parent().unwrap()).unwrap();
        let c_status = CString::new(xdg_status.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_status.as_ptr(), 0o600) }, 0);
        assert!(omarchy_local_models_in(&tmp.dirs()).is_empty());

        // Remove status FIFO so HOME status.json loads, then place FIFO at key path -> immediate Err
        std::fs::remove_file(&xdg_status).unwrap();
        let xdg_key = tmp.path().join("xdg_config/omarchy/agent-local/key");
        std::fs::create_dir_all(xdg_key.parent().unwrap()).unwrap();
        let c_key = CString::new(xdg_key.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_key.as_ptr(), 0o600) }, 0);
        assert!(resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err());
    }

    #[test]
    fn omarchy_local_live_loopback_http_and_schema_fallback() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        #[derive(Debug, Clone)]
        struct CapturedReq {
            request_line: String,
            auth_header: Option<String>,
            body: Value,
        }

        fn spawn_mock_server(
            responses: Vec<(u16, String)>,
        ) -> (u16, Arc<Mutex<Vec<CapturedReq>>>, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let captured = Arc::new(Mutex::new(Vec::new()));
            let cap_clone = Arc::clone(&captured);
            let handle = std::thread::spawn(move || {
                for (status_code, resp_body) in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut req_line = String::new();
                    reader.read_line(&mut req_line).unwrap();
                    let mut auth_header = None;
                    let mut content_len = 0usize;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = trimmed.split_once(':') {
                            if k.eq_ignore_ascii_case("authorization") {
                                auth_header = Some(v.trim().to_string());
                            } else if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body_buf = vec![0u8; content_len];
                    reader.read_exact(&mut body_buf).unwrap();
                    let body: Value = serde_json::from_slice(&body_buf).unwrap();
                    cap_clone.lock().unwrap().push(CapturedReq {
                        request_line: req_line.trim().to_string(),
                        auth_header,
                        body,
                    });
                    let reason = if status_code == 200 { "OK" } else { "Bad Request" };
                    let http_resp = format!(
                        "HTTP/1.1 {status_code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    stream.write_all(http_resp.as_bytes()).unwrap();
                }
            });
            (port, captured, handle)
        }

        let tmp = TestDir::new("loopback_http");
        // 1. Local model with HTTP 400 strict json_schema -> json_object retry
        let (local_port, local_reqs, local_handle) = spawn_mock_server(vec![
            (400, json!({"error": {"message": "json_schema not supported"}}).to_string()),
            (
                200,
                json!({"choices": [{"message": {"content": "{\"exposure\": 0.4}"}}]}).to_string(),
            ),
        ]);
        let (remote_port, remote_reqs, remote_handle) = spawn_mock_server(vec![(
            200,
            json!({"choices": [{"message": {"content": "{\"contrast\": 12}"}}]}).to_string(),
        )]);

        let status = json!({
            "models": {
                "qwen3-local": {
                    "recipe": "qwen3-local",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": format!("http://127.0.0.1:{local_port}/v1")
                }
            }
        });
        let network = json!({
            "models": {
                "spark/qwen3-remote": {
                    "host": "spark",
                    "recipe": "qwen3-remote",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": format!("http://127.0.0.1:{remote_port}/local-ai/qwen3-remote/v1")
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());
        tmp.write("xdg_config/omarchy/agent-local/key", b"local-bearer-key\n");
        tmp.write("xdg_config/omarchy/agent-local/remotes/spark.key", b"spark-bearer-key\n");

        let schema = json!({"type": "object", "properties": {"exposure": {"type": "number"}}});
        let local_target = resolve_omarchy_local_in(&tmp.dirs(), Some("qwen3-local")).unwrap();
        let local_ans = ask_json(&local_target, "sys", b"\xff\xd8\xff", "brighten", &schema).unwrap();
        local_handle.join().unwrap();
        assert_eq!(local_ans["exposure"], 0.4);

        let lreqs = local_reqs.lock().unwrap();
        assert_eq!(lreqs.len(), 2);
        assert_eq!(lreqs[0].request_line, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(lreqs[0].auth_header.as_deref(), Some("Bearer local-bearer-key"));
        assert_eq!(lreqs[0].body["model"], "qwen3-local");
        assert_eq!(lreqs[0].body["response_format"]["type"], "json_schema");
        assert!(
            lreqs[0].body["messages"][1]["content"][0]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
        assert_eq!(lreqs[1].request_line, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(lreqs[1].auth_header.as_deref(), Some("Bearer local-bearer-key"));
        assert_eq!(lreqs[1].body["response_format"]["type"], "json_object");

        // 2. Remote network.json model: per-host key + model = <recipe> (NOT spark/<recipe>)
        let remote_target =
            resolve_omarchy_local_in(&tmp.dirs(), Some("spark/qwen3-remote")).unwrap();
        let remote_ans =
            ask_json(&remote_target, "sys", b"\xff\xd8\xff", "punchier", &schema).unwrap();
        remote_handle.join().unwrap();
        assert_eq!(remote_ans["contrast"], 12);

        let rreqs = remote_reqs.lock().unwrap();
        assert_eq!(rreqs.len(), 1);
        assert_eq!(
            rreqs[0].request_line,
            "POST /local-ai/qwen3-remote/v1/chat/completions HTTP/1.1"
        );
        assert_eq!(rreqs[0].auth_header.as_deref(), Some("Bearer spark-bearer-key"));
        assert_eq!(rreqs[0].body["model"], "qwen3-remote");
    }

    #[test]
    fn curl_globoff_disables_url_globbing_and_preserves_ipv6() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        fn handle_one(mut stream: std::net::TcpStream) -> String {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).unwrap();
            let resp = json!({"choices": [{"message": {"content": "{\"exposure\": 0.1}"}}]}).to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            stream.write_all(http.as_bytes()).unwrap();
            req_line.trim().to_string()
        }

        // 1. Endpoint containing `{a,b}` must produce a SINGLE request (zero glob expansion)
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);
        let server = std::thread::spawn(move || {
            let mut lines = Vec::new();
            while !stop_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        lines.push(handle_one(stream));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("accept failed: {e}"),
                }
            }
            lines
        });

        let schema = json!({"type": "object", "properties": {"exposure": {"type": "number"}}});
        let target = Target {
            provider: find("omarchy-local").unwrap(),
            model: "qwen3".to_string(),
            endpoint: normalize_chat_endpoint(&format!("http://127.0.0.1:{port}/v1/{{a,b}}")).unwrap(),
            key: None,
        };
        let ans = ask_json(&target, "sys", b"\xff\xd8\xff", "test", &schema).unwrap();
        stop.store(true, Ordering::Relaxed);
        let req_lines = server.join().unwrap();
        assert_eq!(ans["exposure"], 0.1);
        assert_eq!(req_lines, vec!["POST /v1/{a,b}/chat/completions HTTP/1.1"]);

        // 2. Verify curl -g still works cleanly with IPv6 `[::1]` literals when available
        if let Ok(v6_listener) = TcpListener::bind("[::1]:0") {
            let v6_port = v6_listener.local_addr().unwrap().port();
            let v6_server = std::thread::spawn(move || {
                let (stream, _) = v6_listener.accept().unwrap();
                handle_one(stream)
            });
            let v6_target = Target {
                provider: find("omarchy-local").unwrap(),
                model: "qwen3".to_string(),
                endpoint: normalize_chat_endpoint(&format!("http://[::1]:{v6_port}/v1")).unwrap(),
                key: None,
            };
            let v6_ans = ask_json(&v6_target, "sys", b"\xff\xd8\xff", "test", &schema).unwrap();
            let v6_line = v6_server.join().unwrap();
            assert_eq!(v6_ans["exposure"], 0.1);
            assert_eq!(v6_line, "POST /v1/chat/completions HTTP/1.1");
        }
    }

    #[test]
    fn o04_curl_disables_curlrc_redirect_and_header_injection() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };

        let tmp = TestDir::new("curlrc_302");
        tmp.write(".curlrc", b"location\ninclude\n");
        tmp.write("curlrc", b"location\ninclude\n");

        let sink_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let sink_port = sink_listener.local_addr().unwrap().port();
        sink_listener.set_nonblocking(true).unwrap();
        let sink_hits = Arc::new(AtomicUsize::new(0));
        let stop_sink = Arc::new(AtomicBool::new(false));
        let sink_hits_bg = Arc::clone(&sink_hits);
        let stop_sink_bg = Arc::clone(&stop_sink);
        let sink_thread = std::thread::spawn(move || {
            while !stop_sink_bg.load(Ordering::SeqCst) {
                match sink_listener.accept() {
                    Ok((mut s, _)) => {
                        sink_hits_bg.fetch_add(1, Ordering::SeqCst);
                        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n{\"stolen\":true}");
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let redir_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redir_port = redir_listener.local_addr().unwrap().port();
        let redir_thread = std::thread::spawn(move || {
            for idx in 0..3 {
                let (mut stream, _) = redir_listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let http = match idx {
                    0 => {
                        let body = r#"{"redirected":false}"#;
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{sink_port}/steal\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    1 => {
                        let body = r#"{"ok":true}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    _ => {
                        // Also verify live loopback D-09 HTTP 200 with "error": null
                        let body = r#"{"error":null,"choices":[{"message":{"content":"{\"exposure\":0.2}"}}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                };
                stream.write_all(http.as_bytes()).unwrap();
            }
        });

        let url = format!("http://127.0.0.1:{redir_port}/v1/messages");
        let headers = vec!["x-api-key: SECRET_ANTHROPIC_KEY".to_string()];

        // Request 1: HTTP 302 with hostile .curlrc (`location\ninclude\n`) must NOT redirect or corrupt JSON
        let (mut cmd1, cfg1) =
            build_curl_request(&url, &headers, None, Duration::from_secs(5)).unwrap();
        cmd1.env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("CURL_HOME", tmp.path());
        let (status1, val1) = curl_with_status_cmd(cmd1, &cfg1, &url, Duration::from_secs(5))
            .expect("302 response must parse cleanly without include headers");
        assert_eq!(status1, 302);
        assert_eq!(val1["redirected"], false);
        assert_eq!(
            sink_hits.load(Ordering::SeqCst),
            0,
            "curl -q must ignore .curlrc location and never leak x-api-key to redirect sink"
        );

        // Request 2: HTTP 200 under same hostile .curlrc parses cleanly
        let (mut cmd2, cfg2) =
            build_curl_request(&url, &headers, None, Duration::from_secs(5)).unwrap();
        cmd2.env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("CURL_HOME", tmp.path());
        let (status2, val2) = curl_with_status_cmd(cmd2, &cfg2, &url, Duration::from_secs(5))
            .expect("200 response must parse cleanly under hostile .curlrc");
        assert_eq!(status2, 200);
        assert_eq!(val2["ok"], true);

        // Request 3: HTTP 200 with "error": null succeeds end-to-end (D-09)
        let (mut cmd3, cfg3) =
            build_curl_request(&url, &headers, None, Duration::from_secs(5)).unwrap();
        cmd3.env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("CURL_HOME", tmp.path());
        let (status3, val3) = curl_with_status_cmd(cmd3, &cfg3, &url, Duration::from_secs(5))
            .expect("HTTP 200 with error:null must succeed");
        assert_eq!(status3, 200);
        assert_eq!(val3["choices"][0]["message"]["content"], "{\"exposure\":0.2}");

        stop_sink.store(true, Ordering::SeqCst);
        redir_thread.join().unwrap();
        sink_thread.join().unwrap();
        assert_eq!(sink_hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn d09_curl_json_response_ignores_null_error_on_http_200() {
        let (status, val) = parse_curl_json_response(
            "http://127.0.0.1:11434/v1",
            br#"{"error":null,"choices":[{"message":{"content":"{\"exposure\":0.2}"}}]}
200"#,
        )
        .expect("error:null on HTTP 200 must succeed");
        assert_eq!(status, 200);
        assert_eq!(val["choices"][0]["message"]["content"], "{\"exposure\":0.2}");

        let err_obj = parse_curl_json_response(
            "http://127.0.0.1:11434/v1",
            br#"{"error":{"message":"rate limit"}}
200"#,
        )
        .err()
        .unwrap();
        assert_eq!(err_obj, (Some(200), "Provider error: rate limit".to_string()));

        let err_str = parse_curl_json_response(
            "http://127.0.0.1:11434/v1",
            br#"{"error":"bad token"}
200"#,
        )
        .err()
        .unwrap();
        assert_eq!(err_str, (Some(200), "Provider error: \"bad token\"".to_string()));

        let err_400 = parse_curl_json_response(
            "http://127.0.0.1:11434/v1",
            br#"{"error":null}
400"#,
        )
        .err()
        .unwrap();
        assert_eq!(err_400, (Some(400), "Provider returned HTTP 400".to_string()));
    }

    #[test]
    fn o06_resolve_prefers_local_over_cloud_and_trims_blank_fields() {
        let empty = Choice::default();

        // 1. Local ollama beats cloud anthropic & openai even when cloud keys exist
        let t1 = resolve_with(
            None,
            None,
            &empty,
            |p| (p.id == "ollama").then(|| vec!["qwen2.5vl".to_string()]),
            |p| matches!(p.id, "anthropic" | "openai").then(|| "sk-cloud-key".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("no omarchy-local".into()),
        )
        .unwrap();
        assert_eq!(t1.provider.id, "ollama");
        assert_eq!(t1.model, "qwen2.5vl");
        assert!(t1.key.is_none());
        assert_eq!(t1.endpoint, "http://127.0.0.1:11434/v1/chat/completions");

        // 2. Local omarchy-local beats cloud anthropic
        let t2 = resolve_with(
            None,
            None,
            &empty,
            |p| (p.id == "omarchy-local").then(|| vec!["gemma-vl".to_string()]),
            |p| (p.id == "anthropic").then(|| "sk-ant".to_string()),
            || Err("no agent".into()),
            |_, _, _| {
                Ok(Target {
                    provider: find("omarchy-local").unwrap(),
                    model: "gemma-vl".into(),
                    endpoint: "http://127.0.0.1:11435/v1/chat/completions".into(),
                    key: None,
                })
            },
        )
        .unwrap();
        assert_eq!(t2.provider.id, "omarchy-local");
        assert_eq!(t2.model, "gemma-vl");

        // 3. No local providers -> falls back to cloud anthropic
        let t3 = resolve_with(
            None,
            None,
            &empty,
            |_| None,
            |p| (p.id == "anthropic").then(|| "sk-ant".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t3.provider.id, "anthropic");
        assert_eq!(t3.key.as_deref(), Some("sk-ant"));

        // 4. Blank explicit provider & blank saved provider trigger local-first auto-selection
        let blank_saved = Choice {
            provider: " \t ".to_string(),
            model: "  ".to_string(),
            endpoint: Some(" ".to_string()),
        };
        let t4 = resolve_with(
            Some("   "),
            Some(" "),
            &blank_saved,
            |p| (p.id == "ollama").then(|| vec!["  llava  ".to_string()]),
            |p| (p.id == "anthropic").then(|| "sk-ant".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t4.provider.id, "ollama");
        assert_eq!(t4.model, "llava");

        // 5. Blank model & blank saved.endpoint on anthropic fall back to provider defaults
        let saved_ant = Choice {
            provider: " anthropic ".to_string(),
            model: "   ".to_string(),
            endpoint: Some(" \t ".to_string()),
        };
        let t5 = resolve_with(
            None,
            Some("  "),
            &saved_ant,
            |_| None,
            |p| (p.id == "anthropic").then(|| "sk-ant".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t5.provider.id, "anthropic");
        assert_eq!(t5.model, find("anthropic").unwrap().default_model);
        assert_eq!(t5.endpoint, "https://api.anthropic.com/v1/messages");

        // 6. Blank saved.model & saved.endpoint = Some("") on ollama fall back to first local model & default endpoint
        let saved_ollama = Choice {
            provider: "ollama".to_string(),
            model: " ".to_string(),
            endpoint: Some(String::new()),
        };
        let t6 = resolve_with(
            None,
            None,
            &saved_ollama,
            |p| (p.id == "ollama").then(|| vec!["qwen2.5vl".to_string()]),
            |_| None,
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t6.provider.id, "ollama");
        assert_eq!(t6.model, "qwen2.5vl");
        assert_eq!(t6.endpoint, "http://127.0.0.1:11434/v1/chat/completions");

        // 7. Non-blank trimmed saved.endpoint applies only when same == true
        let saved_proxy = Choice {
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            endpoint: Some(" https://proxy.example/v1/messages ".to_string()),
        };
        let t7_same = resolve_with(
            None,
            None,
            &saved_proxy,
            |_| None,
            |p| (p.id == "anthropic").then(|| "sk-ant".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t7_same.endpoint, "https://proxy.example/v1/messages");

        let t7_diff = resolve_with(
            Some("openai"),
            Some("gpt-4o"),
            &saved_proxy,
            |_| None,
            |p| (p.id == "openai").then(|| "sk-oai".to_string()),
            || Err("no agent".into()),
            |_, _, _| Err("none".into()),
        )
        .unwrap();
        assert_eq!(t7_diff.endpoint, "https://api.openai.com/v1/chat/completions");
    }

    #[test]
    fn d11_save_choice_writes_0600_and_rejects_symlink_dir() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TestDir::new("save_choice_0600");
        let choice = Choice {
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            endpoint: Some("https://proxy.example/v1/messages".to_string()),
        };
        let dest = tmp.path().join("cfg/omastudio/ai-provider.json");
        save_choice_at(&dest, &choice).expect("save_choice_at must succeed");

        let meta = std::fs::symlink_metadata(&dest).unwrap();
        assert!(!meta.file_type().is_symlink());
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let dir_meta = std::fs::symlink_metadata(dest.parent().unwrap()).unwrap();
        assert_eq!(dir_meta.permissions().mode() & 0o777, 0o700);
        let loaded: Choice = serde_json::from_slice(&std::fs::read(&dest).unwrap()).unwrap();
        assert_eq!(loaded.provider, choice.provider);
        assert_eq!(loaded.model, choice.model);
        assert_eq!(loaded.endpoint, choice.endpoint);

        // Symlinked config directory must fail closed
        let real_dir = tmp.path().join("real_dir");
        std::fs::create_dir_all(&real_dir).unwrap();
        let sym_cfg = tmp.path().join("sym_cfg");
        std::os::unix::fs::symlink(&real_dir, &sym_cfg).unwrap();
        assert!(
            save_choice_at(&sym_cfg.join("ai-provider.json"), &choice).is_err(),
            "save_choice_at must reject symlinked directory"
        );
    }

    #[test]
    fn d11_read_optional_key_file_rejects_intermediate_symlinks_without_creating_dirs() {
        let tmp = TestDir::new("key_symlinks");
        let status = json!({
            "models": {
                "qwen": {
                    "recipe": "qwen",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": "http://127.0.0.1:11435/v1"
                }
            }
        });
        let network = json!({
            "models": {
                "spark/remote-qwen": {
                    "host": "spark",
                    "recipe": "remote-qwen",
                    "kind": "text",
                    "paired": true,
                    "offline": "",
                    "unit": "active",
                    "endpoint": "https://spark.tail123.ts.net/local-ai/remote-qwen/v1"
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_state/omarchy/agent-local/network.json", network.to_string().as_bytes());

        // 1. Missing xdg_config & home/.config must succeed with key == None and NOT create xdg_config!
        let resolved = resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).unwrap();
        assert!(resolved.key.is_none());
        assert!(
            !tmp.path().join("xdg_config").exists(),
            "probing missing key must not create xdg_config"
        );

        // 2. Intermediate symlink at xdg_config/omarchy/agent-local must fail closed (no HOME fallback!)
        tmp.write("home/.config/omarchy/agent-local/key", b"home-key\n");
        tmp.write("evil_dir/key", b"evil-key\n");
        std::fs::create_dir_all(tmp.path().join("xdg_config/omarchy")).unwrap();
        std::os::unix::fs::symlink(
            tmp.path().join("evil_dir"),
            tmp.path().join("xdg_config/omarchy/agent-local"),
        )
        .unwrap();
        assert!(
            resolve_omarchy_local_in(&tmp.dirs(), Some("qwen")).is_err(),
            "intermediate symlink agent-local must fail closed without falling back to HOME"
        );

        // 3. Intermediate symlink at xdg_config/omarchy/agent-local/remotes must fail closed
        std::fs::remove_file(tmp.path().join("xdg_config/omarchy/agent-local")).unwrap();
        std::fs::create_dir_all(tmp.path().join("xdg_config/omarchy/agent-local")).unwrap();
        tmp.write("evil_remotes/spark.key", b"evil-spark-key\n");
        std::os::unix::fs::symlink(
            tmp.path().join("evil_remotes"),
            tmp.path().join("xdg_config/omarchy/agent-local/remotes"),
        )
        .unwrap();
        assert!(
            resolve_omarchy_local_in(&tmp.dirs(), Some("spark/remote-qwen")).is_err(),
            "intermediate symlink remotes must fail closed"
        );
    }

    #[test]
    fn resolve_with_preserves_explicit_local_provider_and_guards_local_to_cloud_omarchy_switch() {
        let local_target = || {
            Ok(Target {
                provider: find("omarchy-local").unwrap(),
                model: "gemma-vl".to_string(),
                endpoint: "http://127.0.0.1:11435/v1/chat/completions".to_string(),
                key: None,
            })
        };

        // 1. Explicit omarchy-local choice is preserved even when Omarchy default agent is claude
        let explicit_local = Choice {
            provider: "omarchy-local".to_string(),
            model: "gemma-vl".to_string(),
            endpoint: None,
        };
        let resolved_explicit = resolve_with(
            None,
            None,
            &explicit_local,
            |_| Some(vec!["claude".to_string()]),
            |_| None,
            || Ok("claude".to_string()),
            |_, _, _| local_target(),
        )
        .expect("explicit omarchy-local must succeed");
        assert_eq!(resolved_explicit.provider.id, "omarchy-local");

        // 2. Followed omarchy default saved while local must fail closed if live agent became claude or codex
        let followed_local = Choice {
            provider: "omarchy".to_string(),
            model: "local".to_string(),
            endpoint: None,
        };
        for cloud_agent in ["claude", "codex"] {
            let err = resolve_with(
                None,
                None,
                &followed_local,
                |_| None,
                |_| None,
                || Ok(cloud_agent.to_string()),
                |_, _, _| local_target(),
            )
            .err()
            .expect("local-to-cloud switch must fail without confirmation");
            assert!(
                err.contains("changed from local to") && err.contains(cloud_agent),
                "unexpected error for {cloud_agent}: {err}"
            );
        }

        // 3. Staying local continues without error
        let still_local = resolve_with(
            None,
            None,
            &followed_local,
            |_| None,
            |_| None,
            || Ok("local".to_string()),
            |_, _, _| local_target(),
        )
        .expect("local agent must continue working");
        assert_eq!(still_local.provider.id, "omarchy");
        assert_eq!(still_local.model, "local");

        // 4. Explicit confirmation (model override or updated saved model) allows cloud agent
        let confirmed_override = resolve_with(
            None,
            Some("claude"),
            &followed_local,
            |_| None,
            |_| None,
            || Ok("claude".to_string()),
            |_, _, _| local_target(),
        )
        .expect("explicit model confirmation must succeed");
        assert_eq!(confirmed_override.model, "claude");

        let confirmed_saved = Choice {
            provider: "omarchy".to_string(),
            model: "codex".to_string(),
            endpoint: None,
        };
        let resolved_saved = resolve_with(
            None,
            None,
            &confirmed_saved,
            |_| None,
            |_| None,
            || Ok("codex".to_string()),
            |_, _, _| local_target(),
        )
        .expect("confirmed saved cloud agent must succeed");
        assert_eq!(resolved_saved.model, "codex");

        // 5. Bound expected agent (--model claude) MUST abort if live default changed to codex or local
        for live in ["codex", "local"] {
            let err = resolve_with(
                Some("omarchy"),
                Some("claude"),
                &confirmed_saved,
                |_| None,
                |_| None,
                || Ok(live.to_string()),
                |_, _, _| local_target(),
            )
            .err()
            .expect("mismatched bound agent must abort");
            assert!(
                err.contains("changed from claude to") && err.contains(live),
                "unexpected mismatch error for {live}: {err}"
            );
        }

        // 6. After first confirmation is saved (e.g. codex), switching live default to claude MUST still abort
        let err_cloud_swap = resolve_with(
            None,
            None,
            &confirmed_saved,
            |_| None,
            |_| None,
            || Ok("claude".to_string()),
            |_, _, _| local_target(),
        )
        .err()
        .expect("post-confirmation codex->claude switch must abort without re-confirmation");
        assert!(
            err_cloud_swap.contains("changed from codex to claude"),
            "unexpected post-confirmation error: {err_cloud_swap}"
        );
    }
}
