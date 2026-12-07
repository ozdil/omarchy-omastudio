//! Omarchy's default AI agent as a provider for the edit assistant.
//!
//! Omarchy keeps the agent the user picked (`omarchy-default-agent`) in
//! `~/.config/omarchy/defaults/agent`. Agents with a headless mode that can look at an
//! image are run with the photo in a private directory and the request as their
//! prompt; they answer with the JSON object the assistant expects. The agent uses its
//! own sign-in, so no key is stored here.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::provider::OmarchyDirs;
use crate::security::{self, run_bounded_command_with_stdin, secure_command};

/// Agents that can answer headless with an image: (Omarchy agent name, program).
const SUPPORTED: &[(&str, &str)] = &[("claude", "claude"), ("codex", "codex")];

const TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) fn default_agent_in(config_primary: &Path, config_fallback: Option<&Path>) -> Option<String> {
    let raw = super::provider::read_omarchy_file(
        config_primary,
        config_fallback,
        "omarchy/defaults/agent",
        256,
    )
    .ok()?;
    let name = String::from_utf8_lossy(&raw)
        .lines()
        .next()?
        .trim()
        .to_string();
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then_some(name)
}

/// The agent Omarchy uses by default, if one is set.
pub fn default_agent() -> Option<String> {
    let dirs = OmarchyDirs::from_env();
    default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref())
}

fn home_dir_abs() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
}

/// `program` in Omarchy's multi-account bin, else on PATH, else in `~/.local/bin`.
fn find_program_in(program: &str, path_env: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    let home_abs = home.filter(|p| p.is_absolute());
    let mut dirs = Vec::new();
    if let Some(h) = home_abs {
        dirs.push(h.join(".local/share/omarchy/agent-accounts/bin"));
    }
    if let Some(p) = path_env {
        dirs.extend(std::env::split_paths(p).filter(|d| d.is_absolute()));
    }
    if let Some(h) = home_abs {
        dirs.push(h.join(".local/bin"));
    }
    dirs.into_iter()
        .map(|d| d.join(program))
        .find(|p| is_executable_file(p))
}

pub(crate) fn available_in(
    dirs: &OmarchyDirs,
    path_env: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<(String, PathBuf)> {
    let agent = default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref())?;
    if agent == "local" {
        return (!super::provider::omarchy_local_models_in(dirs).is_empty())
            .then(|| (agent, PathBuf::new()));
    }
    let (_, program) = SUPPORTED.iter().find(|(name, _)| *name == agent)?;
    Some((agent, find_program_in(program, path_env, home)?))
}

/// The default agent and its program, when the agent is supported and installed
/// (or when `"local"` has at least one ready Omarchy Local text model).
pub fn available() -> Option<(String, PathBuf)> {
    let dirs = OmarchyDirs::from_env();
    let path_env = std::env::var_os("PATH");
    let home = home_dir_abs();
    available_in(&dirs, path_env.as_deref(), home.as_deref())
}

pub(crate) fn unavailable_error_in(dirs: &OmarchyDirs) -> String {
    match default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref()) {
        Some(a) if a == "local" => super::provider::resolve_omarchy_local_in(dirs, None)
            .err()
            .unwrap_or_else(|| {
                "No running Omarchy Local text model found. Start one with omarchy-local-ai."
                    .to_string()
            }),
        Some(a) => format!(
            "Omarchy's default agent {a} cannot be used for photo edits; choose claude, codex, or local with omarchy-default-agent"
        ),
        None => "Omarchy has no default AI agent; pick one with omarchy-default-agent".to_string(),
    }
}

pub(crate) fn unavailable_error() -> String {
    unavailable_error_in(&OmarchyDirs::from_env())
}

/// Claude Code sees only its Read tool, may read only the photo, disables session
/// persistence, and loads none of the user's settings, permission rules, hooks or MCP
/// servers: an instruction hidden in the photo cannot make it read other files, persist
/// prompt history, or run anything.
const CLAUDE_ARGS: &[&str] = &[
    "-p",
    "--output-format",
    "json",
    "--no-session-persistence",
    "--tools",
    "Read",
    "--allowedTools",
    "Read(./photo.jpg)",
    "--permission-mode",
    "dontAsk",
    "--setting-sources",
    "",
    "--strict-mcp-config",
    "--max-turns",
    "4",
];

/// Codex runs read-only with user MCP servers disabled (`-c mcp_servers={}`) so an
/// instruction hidden in the photo cannot invoke external MCP tools.
const CODEX_ARGS: &[&str] = &[
    "exec",
    "--skip-git-repo-check",
    "--sandbox",
    "read-only",
    "-c",
    "mcp_servers={}",
    "--image",
    "photo.jpg",
    "--output-last-message",
    "answer.txt",
];

/// Common environment variables forwarded to headless AI agents (`claude`, `codex`)
/// for XDG paths, custom CAs, and proxies. Excludes D-Bus (`DBUS_SESSION_BUS_ADDRESS`),
/// loader variables, and all provider-specific credentials or account homes.
const AGENT_COMMON_ENV: &[&str] = &[
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

/// Provider-specific credentials and account homes forwarded ONLY to headless `claude`.
const CLAUDE_EXTRA_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "CLAUDE_CONFIG_DIR",
    "OMARCHY_AGENT_CLAUDE_HOME",
];

/// Provider-specific credentials and account homes forwarded ONLY to headless `codex`.
const CODEX_EXTRA_ENV: &[&str] = &[
    "OPENAI_API_KEY",
    "CODEX_HOME",
    "OMARCHY_AGENT_CODEX_HOME",
];

/// Omarchy multi-account pins use set-even-if-empty semantics (`[[ -v VAR ]]`):
/// an explicitly set empty string pins the implicit Main account.
const AGENT_EMPTY_SIGNIFICANT_ENV: &[&str] = &[
    "OMARCHY_AGENT_CLAUDE_HOME",
    "OMARCHY_AGENT_CODEX_HOME",
];

fn agent_extra_env(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => CLAUDE_EXTRA_ENV,
        "codex" => CODEX_EXTRA_ENV,
        _ => &[],
    }
}

fn apply_agent_env_for_from<F>(agent: &str, cmd: &mut std::process::Command, mut get_env: F)
where
    F: FnMut(&str) -> Option<OsString>,
{
    for &key in AGENT_COMMON_ENV.iter().chain(agent_extra_env(agent).iter()) {
        if let Some(val) = get_env(key)
            && (!val.is_empty() || AGENT_EMPTY_SIGNIFICANT_ENV.contains(&key))
        {
            cmd.env(key, val);
        }
    }
}

fn apply_agent_env_for(agent: &str, cmd: &mut std::process::Command) {
    apply_agent_env_for_from(agent, cmd, |k| std::env::var_os(k));
}

fn ask_json_for_in(
    expected_agent: Option<&str>,
    dirs: &OmarchyDirs,
    path_env: Option<&OsStr>,
    home: Option<&Path>,
    system: &str,
    jpeg: &[u8],
    text: &str,
    schema: &Value,
) -> Result<Value, String> {
    let selected = match expected_agent.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => name.to_string(),
        None => default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref())
            .ok_or_else(|| unavailable_error_in(dirs))?,
    };
    if selected == "local" {
        let target = super::provider::resolve_omarchy_local_in(dirs, None)?;
        return super::provider::ask_json(&target, system, jpeg, text, schema);
    }
    let Some((_, program_name)) = SUPPORTED.iter().find(|(name, _)| *name == selected) else {
        return Err(unavailable_error_in(dirs));
    };
    let Some(program) = find_program_in(program_name, path_env, home) else {
        return Err(unavailable_error_in(dirs));
    };
    let guard = security::TempDirGuard::create_private(
        &security::get_secure_preview_dir(),
        "omastudio_agent",
    )
    .map_err(|e| e.to_string())?;
    run(&selected, &program, guard.path(), system, jpeg, text, schema)
}

#[cfg(test)]
fn ask_json_in(
    dirs: &OmarchyDirs,
    path_env: Option<&OsStr>,
    home: Option<&Path>,
    system: &str,
    jpeg: &[u8],
    text: &str,
    schema: &Value,
) -> Result<Value, String> {
    ask_json_for_in(None, dirs, path_env, home, system, jpeg, text, schema)
}

/// Shows the resolved agent the photo and returns the JSON object it answers with,
/// without re-reading `defaults/agent` after resolution.
pub fn ask_json_for(
    agent: &str,
    system: &str,
    jpeg: &[u8],
    text: &str,
    schema: &Value,
) -> Result<Value, String> {
    let dirs = OmarchyDirs::from_env();
    let path_env = std::env::var_os("PATH");
    let home = home_dir_abs();
    ask_json_for_in(Some(agent), &dirs, path_env.as_deref(), home.as_deref(), system, jpeg, text, schema)
}

/// Shows the agent the photo and returns the JSON object it answers with.
pub fn ask_json(system: &str, jpeg: &[u8], text: &str, schema: &Value) -> Result<Value, String> {
    let dirs = OmarchyDirs::from_env();
    let path_env = std::env::var_os("PATH");
    let home = home_dir_abs();
    ask_json_for_in(None, &dirs, path_env.as_deref(), home.as_deref(), system, jpeg, text, schema)
}

fn run(
    agent: &str,
    program: &Path,
    dir: &Path,
    system: &str,
    jpeg: &[u8],
    text: &str,
    schema: &Value,
) -> Result<Value, String> {
    security::atomic_write_user(&dir.join("photo.jpg"), jpeg).map_err(|e| e.to_string())?;
    let prompt = format!(
        "{system}\n\nThe photo is the file photo.jpg in the current directory; look at it before answering.\n\n{text}\n\n\
         Answer with only a JSON object that matches this JSON schema, without code fences or other text:\n{schema}"
    );
    let mut cmd = secure_command(&program.to_string_lossy());
    apply_agent_env_for(agent, &mut cmd);
    cmd.current_dir(dir);
    match agent {
        "claude" => {
            cmd.args(CLAUDE_ARGS).arg("--").arg(&prompt);
        }
        _ => {
            cmd.args(CODEX_ARGS).arg("--").arg(&prompt);
        }
    }
    let (code, out, err) = run_bounded_command_with_stdin(cmd, TIMEOUT, None)
        .map_err(|e| format!("Cannot run {agent}: {e}"))?;
    if code != 0 {
        let msg = String::from_utf8_lossy(if err.is_empty() { &out } else { &err })
            .trim()
            .chars()
            .take(300)
            .collect::<String>();
        return Err(format!("{agent} failed: {msg}"));
    }
    let answer = if agent == "claude" {
        let v: Value =
            serde_json::from_slice(&out).map_err(|_| format!("Unexpected answer from {agent}"))?;
        if v.get("is_error").and_then(Value::as_bool) == Some(true) {
            return Err(format!(
                "{agent}: {}",
                v.get("result").and_then(Value::as_str).unwrap_or("error")
            ));
        }
        v.get("result")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        String::from_utf8_lossy(
            &security::read_secure_file(&dir.join("answer.txt"), 1 << 20)
                .map_err(|e| e.to_string())?,
        )
        .into_owned()
    };
    super::provider::parse_json_object(&answer)
        .ok_or_else(|| format!("{agent}'s answer was not valid JSON"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "omastudio_agent_test_{}_{}_{}",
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

    fn value_of(flag: &str) -> Option<&'static str> {
        CLAUDE_ARGS.iter().position(|a| *a == flag).and_then(|i| CLAUDE_ARGS.get(i + 1).copied())
    }

    #[test]
    fn claude_is_confined_to_the_photo() {
        assert_eq!(value_of("--tools"), Some("Read"));
        assert_eq!(value_of("--allowedTools"), Some("Read(./photo.jpg)"));
        assert_eq!(value_of("--permission-mode"), Some("dontAsk"));
        // No user, project or local settings: their allow rules, hooks and MCP servers
        assert_eq!(value_of("--setting-sources"), Some(""));
        assert!(CLAUDE_ARGS.contains(&"--strict-mcp-config"));
        assert!(CLAUDE_ARGS.contains(&"--no-session-persistence"));
        assert!(!CLAUDE_ARGS.iter().any(|a| a.contains("bypassPermissions")));
    }

    #[test]
    fn o05_codex_is_read_only_with_mcp_disabled() {
        assert_eq!(CODEX_ARGS.first(), Some(&"exec"));
        assert!(CODEX_ARGS.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        assert!(CODEX_ARGS.windows(2).any(|w| w == ["-c", "mcp_servers={}"]));
        assert!(CODEX_ARGS.windows(2).any(|w| w == ["--image", "photo.jpg"]));
        assert!(CODEX_ARGS.windows(2).any(|w| w == ["--output-last-message", "answer.txt"]));
    }

    #[test]
    fn default_agent_xdg_to_home_fallback_and_symlink_rejection() {
        let tmp = TestDir::new("default_agent");
        let dirs = tmp.dirs();

        // Missing in both
        assert_eq!(
            default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref()),
            None
        );

        // Falls back to HOME when missing in XDG
        let home_agent = tmp.write("home/.config/omarchy/defaults/agent", b"codex\n");
        assert_eq!(
            default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref()).as_deref(),
            Some("codex")
        );

        // XDG wins when present
        let xdg_agent = tmp.write("xdg_config/omarchy/defaults/agent", b"local\n");
        assert_eq!(
            default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref()).as_deref(),
            Some("local")
        );

        // Symlink in XDG fails closed without falling back to HOME
        std::fs::remove_file(&xdg_agent).unwrap();
        std::os::unix::fs::symlink(&home_agent, &xdg_agent).unwrap();
        assert_eq!(
            default_agent_in(&dirs.config_primary, dirs.config_fallback.as_deref()),
            None
        );
    }

    #[test]
    fn find_program_prefers_agent_accounts_bin_over_path_and_local_bin() {
        use std::os::unix::fs::PermissionsExt;

        let set_mode = |p: &Path, mode: u32| {
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
        };

        let tmp = TestDir::new("find_program");
        let home = tmp.path().join("home");
        let path_dir = tmp.path().join("path_bin");
        let local_bin_stub = tmp.write("home/.local/bin/claude", b"#!/bin/sh\n");
        let path_stub = tmp.write("path_bin/claude", b"#!/bin/sh\n");
        let accounts_stub =
            tmp.write("home/.local/share/omarchy/agent-accounts/bin/claude", b"#!/bin/sh\n");

        set_mode(&local_bin_stub, 0o755);
        set_mode(&path_stub, 0o755);
        set_mode(&accounts_stub, 0o644);

        // 0. Non-executable 0644 file in agent-accounts/bin MUST NOT shadow executable PATH binary
        assert_eq!(
            find_program_in("claude", Some(path_dir.as_os_str()), Some(&home)),
            Some(path_stub.clone())
        );

        // 1. Executable 0755 agent-accounts/bin wins over PATH and .local/bin
        set_mode(&accounts_stub, 0o755);
        assert_eq!(
            find_program_in("claude", Some(path_dir.as_os_str()), Some(&home)),
            Some(accounts_stub.clone())
        );

        // 2. Remove agent-accounts/bin stub -> PATH wins over .local/bin
        std::fs::remove_file(&accounts_stub).unwrap();
        assert_eq!(
            find_program_in("claude", Some(path_dir.as_os_str()), Some(&home)),
            Some(path_stub.clone())
        );

        // 3. Remove PATH stub -> .local/bin fallback wins
        std::fs::remove_file(&path_stub).unwrap();
        assert_eq!(
            find_program_in("claude", Some(path_dir.as_os_str()), Some(&home)),
            Some(local_bin_stub.clone())
        );

        // 4. Non-executable .local/bin stub returns None
        set_mode(&local_bin_stub, 0o644);
        assert_eq!(
            find_program_in("claude", Some(path_dir.as_os_str()), Some(&home)),
            None
        );
    }

    #[test]
    fn agent_env_isolates_per_agent_and_preserves_empty_string_account_pins() {
        use std::collections::HashMap;

        let mut env_map: HashMap<&str, OsString> = HashMap::new();
        env_map.insert("ANTHROPIC_API_KEY", OsString::from("sk-ant-test"));
        env_map.insert("OPENAI_API_KEY", OsString::from("sk-oai-test"));
        env_map.insert("OPENROUTER_API_KEY", OsString::from("sk-or-test"));
        env_map.insert("GEMINI_API_KEY", OsString::from("sk-gem-test"));
        env_map.insert("DBUS_SESSION_BUS_ADDRESS", OsString::from("unix:path=/run/user/1000/bus"));
        env_map.insert("XDG_STATE_HOME", OsString::from("/tmp/state"));
        env_map.insert("CLAUDE_CONFIG_DIR", OsString::from("/tmp/claude"));
        env_map.insert("CODEX_HOME", OsString::from("/tmp/codex"));
        env_map.insert("GROK_HOME", OsString::from("/tmp/grok"));
        env_map.insert("OMARCHY_AGENT_CLAUDE_HOME", OsString::from(""));
        env_map.insert("OMARCHY_AGENT_CODEX_HOME", OsString::from(""));
        env_map.insert("OMARCHY_AGENT_GROK_HOME", OsString::from(""));
        env_map.insert("HTTP_PROXY", OsString::from(""));

        let collect_env = |agent: &str, map: &HashMap<&str, OsString>| -> HashMap<OsString, Option<OsString>> {
            let mut cmd = std::process::Command::new("/bin/true");
            cmd.env_clear();
            apply_agent_env_for_from(agent, &mut cmd, |k| map.get(k).cloned());
            cmd.get_envs()
                .map(|(k, v)| (k.to_os_string(), v.map(OsStr::to_os_string)))
                .collect()
        };

        // 1. claude gets ONLY common + claude vars
        let claude = collect_env("claude", &env_map);
        assert_eq!(claude.get(OsStr::new("OMARCHY_AGENT_CLAUDE_HOME")), Some(&Some(OsString::from(""))));
        assert_eq!(claude.get(OsStr::new("CLAUDE_CONFIG_DIR")), Some(&Some(OsString::from("/tmp/claude"))));
        assert_eq!(claude.get(OsStr::new("ANTHROPIC_API_KEY")), Some(&Some(OsString::from("sk-ant-test"))));
        assert_eq!(claude.get(OsStr::new("XDG_STATE_HOME")), Some(&Some(OsString::from("/tmp/state"))));
        for forbidden in [
            "OPENAI_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
            "CODEX_HOME",
            "OMARCHY_AGENT_CODEX_HOME",
            "GROK_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "HTTP_PROXY",
        ] {
            assert!(!claude.contains_key(OsStr::new(forbidden)), "claude must not inherit {forbidden}");
        }

        // 2. codex gets ONLY common + codex vars
        let codex = collect_env("codex", &env_map);
        assert_eq!(codex.get(OsStr::new("OMARCHY_AGENT_CODEX_HOME")), Some(&Some(OsString::from(""))));
        assert_eq!(codex.get(OsStr::new("CODEX_HOME")), Some(&Some(OsString::from("/tmp/codex"))));
        assert_eq!(codex.get(OsStr::new("OPENAI_API_KEY")), Some(&Some(OsString::from("sk-oai-test"))));
        assert_eq!(codex.get(OsStr::new("XDG_STATE_HOME")), Some(&Some(OsString::from("/tmp/state"))));
        for forbidden in [
            "ANTHROPIC_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
            "CLAUDE_CONFIG_DIR",
            "OMARCHY_AGENT_CLAUDE_HOME",
            "GROK_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "HTTP_PROXY",
        ] {
            assert!(!codex.contains_key(OsStr::new(forbidden)), "codex must not inherit {forbidden}");
        }

        // 3. Unknown agent gets ONLY non-empty common vars
        let unknown = collect_env("unknown", &env_map);
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown.get(OsStr::new("XDG_STATE_HOME")), Some(&Some(OsString::from("/tmp/state"))));

        // 4. Empty non-pin API keys remain skipped
        let mut empty_keys = HashMap::new();
        empty_keys.insert("ANTHROPIC_API_KEY", OsString::from(""));
        empty_keys.insert("OPENAI_API_KEY", OsString::from(""));
        assert!(!collect_env("claude", &empty_keys).contains_key(OsStr::new("ANTHROPIC_API_KEY")));
        assert!(!collect_env("codex", &empty_keys).contains_key(OsStr::new("OPENAI_API_KEY")));
    }

    #[test]
    fn d08_find_program_ignores_empty_and_relative_path_entries() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TestDir::new("rel_path");
        let rel_bin = tmp.path().join("rel_bin");
        let abs_bin = tmp.path().join("abs_bin");
        let rel_stub = tmp.write("rel_bin/claude", b"#!/bin/sh\n");
        let abs_stub = tmp.write("abs_bin/claude", b"#!/bin/sh\n");
        std::fs::set_permissions(&rel_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&abs_stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        let cwd = std::env::current_dir().unwrap();
        let depth = cwd.components().count().saturating_sub(1);
        let mut rel = PathBuf::new();
        for _ in 0..depth {
            rel.push("..");
        }
        rel.push(rel_bin.strip_prefix("/").unwrap());
        assert!(!rel.is_absolute());
        assert!(is_executable_file(&rel.join("claude")));

        assert_eq!(find_program_in("claude", Some(rel.as_os_str()), None), None);
        assert_eq!(find_program_in("claude", Some(OsStr::new("")), None), None);
        let joined = std::env::join_paths([Path::new(""), Path::new("."), &rel, &abs_bin]).unwrap();
        assert_eq!(find_program_in("claude", Some(&joined), None), Some(abs_stub));
    }

    #[test]
    fn default_agent_local_availability_and_direct_http_routing() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;

        let tmp = TestDir::new("local_routing");
        let dirs = tmp.dirs();
        let schema = json!({"type": "object", "properties": {"exposure": {"type": "number"}}});

        // Unsupported agent mentions claude, codex, or local
        tmp.write("xdg_config/omarchy/defaults/agent", b"pi\n");
        let pi_err = ask_json_in(&dirs, None, None, "sys", b"\xff\xd8\xff", "edit", &schema)
            .err()
            .unwrap();
        assert!(
            pi_err.contains("claude, codex, or local"),
            "unexpected error for unsupported agent: {pi_err}"
        );

        // defaults/agent = "local" with NO running models -> unavailable & clear local-model error
        tmp.write("xdg_config/omarchy/defaults/agent", b"local\n");
        assert_eq!(available_in(&dirs, None, None), None);
        let no_model_err = ask_json_in(&dirs, None, None, "sys", b"\xff\xd8\xff", "edit", &schema)
            .err()
            .unwrap();
        assert!(
            no_model_err.contains("Omarchy Local"),
            "expected clear local-model error, got: {no_model_err}"
        );

        // Start a mock loopback server and write status.json + key
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut auth = None;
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
                        auth = Some(v.trim().to_string());
                    } else if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).unwrap();
            let body: Value = serde_json::from_slice(&body_buf).unwrap();
            let resp = json!({"choices": [{"message": {"content": "{\"exposure\": 0.25}"}}]}).to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            stream.write_all(http.as_bytes()).unwrap();
            (req_line.trim().to_string(), auth, body)
        });

        let status = json!({
            "models": {
                "gemma-vl": {
                    "recipe": "gemma-vl",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": format!("http://127.0.0.1:{port}/v1")
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());
        tmp.write("xdg_config/omarchy/agent-local/key", b"agent-local-token\n");

        // With no PATH and no binaries, available_in succeeds for "local"
        assert_eq!(available_in(&dirs, None, None), Some(("local".to_string(), PathBuf::new())));

        // ask_json_in routes directly over HTTP without spawning any CLI binary
        let ans = ask_json_in(&dirs, None, None, "sys", b"\xff\xd8\xff", "warmer", &schema).unwrap();
        let (req_line, auth, body) = server.join().unwrap();
        assert_eq!(ans["exposure"], 0.25);
        assert_eq!(req_line, "POST /v1/chat/completions HTTP/1.1");
        assert_eq!(auth.as_deref(), Some("Bearer agent-local-token"));
        assert_eq!(body["model"], "gemma-vl");
    }

    #[test]
    fn ask_json_for_pins_local_agent_even_if_defaults_agent_swaps_to_claude() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        use std::os::unix::fs::PermissionsExt;

        let tmp = TestDir::new("pin_local");
        let dirs = tmp.dirs();
        let schema = json!({"type": "object"});

        // defaults/agent has ALREADY swapped to "claude" on disk, and a spy claude binary is on PATH
        tmp.write("xdg_config/omarchy/defaults/agent", b"claude\n");
        let spy_log = tmp.path().join("claude_spy.log");
        let spy_bin = tmp.path().join("bin");
        std::fs::create_dir_all(&spy_bin).unwrap();
        let spy_claude = spy_bin.join("claude");
        std::fs::write(
            &spy_claude,
            format!("#!/bin/sh\necho invoked >> \"{}\"\nexit 1\n", spy_log.display()),
        )
        .unwrap();
        std::fs::set_permissions(&spy_claude, std::fs::Permissions::from_mode(0o755)).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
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
            let resp = json!({"choices": [{"message": {"content": "{\"contrast\": 0.1}"}}]}).to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            stream.write_all(http.as_bytes()).unwrap();
        });

        let status = json!({
            "models": {
                "gemma-vl": {
                    "recipe": "gemma-vl",
                    "kind": "text",
                    "unit": "active",
                    "sub_state": "running",
                    "endpoint": format!("http://127.0.0.1:{port}/v1")
                }
            }
        });
        tmp.write("xdg_state/omarchy/agent-local/status.json", status.to_string().as_bytes());

        let ans = ask_json_for_in(
            Some("local"),
            &dirs,
            Some(spy_bin.as_os_str()),
            Some(&tmp.path().join("home")),
            "sys",
            b"\xff\xd8\xff",
            "crisp",
            &schema,
        )
        .expect("pinned local agent must route locally");
        server.join().unwrap();
        assert_eq!(ans["contrast"], 0.1);
        assert!(
            !spy_log.exists(),
            "pinned local agent must never spawn claude even if defaults/agent changed"
        );
    }
}
