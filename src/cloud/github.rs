//! GitHub through the GitHub CLI (`gh`).
//!
//! Signing in uses `gh auth login --web`: GitHub's device flow, where the user types a
//! short code on github.com. `gh` keeps the token in the system keyring. OmaStudio
//! reuses an existing `gh` sign-in and never logs it out.
//!
//! Paths are `owner/repo/dir/file`; the top level lists the user's repositories.
//! Uploads go to the private repository `<user>/OmaStudio`, created on connecting.
//! The contents API used here handles files up to 100 MB (GitHub's own limit).

use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::{ConnectEvent, Entry, UPLOAD_FOLDER, last_error, open_browser, run, run_streaming, run_with_cap, tool, which};
use crate::security;

const HOST: &str = "github.com";
const QUICK_TIMEOUT: Duration = Duration::from_secs(60);
/// GitHub's device codes expire after 15 minutes
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const MAX_FILE_BYTES: u64 = 100 << 20;
const MAX_LIST_BYTES: usize = 16 << 20;
/// Multiple of 3 so each streamed base64 chunk has no internal `=` padding.
const BASE64_CHUNK_BYTES: usize = 48 * 1024;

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

fn gh(args: &[&str]) -> std::process::Command {
    let mut cmd = tool("gh");
    cmd.args(args).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    cmd
}

fn require_gh() -> Result<(), String> {
    if which("gh") { Ok(()) } else { Err("The GitHub CLI is not installed (sudo pacman -S github-cli)".into()) }
}

/// The one-time code and verification URL `gh` prints during the device flow.
fn device_code(line: &str) -> Option<String> {
    let at = line.find("one-time code:")?;
    let code = line[at + "one-time code:".len()..].trim();
    let ok = code.len() == 9 && code.as_bytes()[4] == b'-' && code.chars().all(|c| c == '-' || c.is_ascii_alphanumeric());
    ok.then(|| code.to_string())
}

fn device_url(line: &str) -> Option<String> {
    let start = line.find("https://github.com/login/device")?;
    Some(line[start..].chars().take_while(|c| !c.is_whitespace()).collect())
}

#[derive(Deserialize)]
struct RepoVisibility {
    private: bool,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    full_name: Option<String>,
}

/// Parses GitHub's `GET /repos/{owner}/{repo}` payload and confirms the repository is
/// strictly private (and, when `full_name` is returned, matches the expected `owner/repo`
/// rather than following a transfer redirect elsewhere).
fn parse_repo_is_private(json: &str, expected_owner: &str, expected_repo: &str) -> Result<bool, String> {
    let info: RepoVisibility = serde_json::from_str(json)
        .map_err(|_| "Cannot verify GitHub repository visibility".to_string())?;
    let expected_full = format!("{expected_owner}/{expected_repo}");
    let same_repo = info
        .full_name
        .as_deref()
        .is_none_or(|full| full.eq_ignore_ascii_case(&expected_full));
    let private_vis = info
        .visibility
        .as_deref()
        .is_none_or(|v| v.eq_ignore_ascii_case("private"));
    Ok(info.private && private_vis && same_repo)
}

fn repo_from_target(target: &str) -> Result<(&str, &str), String> {
    let mut parts = target.split('/');
    match (parts.next().filter(|s| !s.is_empty()), parts.next().filter(|s| !s.is_empty())) {
        (Some(owner), Some(repo)) => Ok((owner, repo)),
        _ => Err(format!("Not a repository path: {target}")),
    }
}

/// Returns true when `path` targets the account's default `<user>/OmaStudio` export repository.
#[cfg(test)]
pub fn is_default_repo_path(user: &str, path: &str) -> bool {
    let mut parts = path.split('/');
    match (parts.next(), parts.next()) {
        (Some(owner), Some(repo)) => {
            !user.is_empty()
                && owner.eq_ignore_ascii_case(user)
                && repo.eq_ignore_ascii_case(UPLOAD_FOLDER)
        }
        _ => false,
    }
}

fn verify_repo_private(owner: &str, repo: &str) -> Result<(), String> {
    let endpoint = format!("repos/{}/{}", encode(owner), encode(repo));
    let (code, out, err) = run(gh(&["api", &endpoint]), QUICK_TIMEOUT)?;
    if code != 0 {
        return Err(format!(
            "Cannot verify that GitHub repository {owner}/{repo} is private: {}",
            last_error(&err, "gh failed")
        ));
    }
    if !parse_repo_is_private(&out, owner, repo)? {
        return Err(format!(
            "Refusing to use GitHub repository {owner}/{repo} as the default upload destination because it is not private"
        ));
    }
    Ok(())
}

/// Signs in (unless `gh` already is), makes sure the upload repository exists and is
/// private, and returns the user's login.
pub fn connect(progress: &mut dyn FnMut(ConnectEvent)) -> Result<String, String> {
    require_gh()?;
    let (code, _, _) = run(gh(&["auth", "status", "--hostname", HOST]), QUICK_TIMEOUT)?;
    if code != 0 {
        let mut pending_code: Option<String> = None;
        let mut on_line = |line: &str| {
            if let Some(c) = device_code(line) {
                pending_code = Some(c);
            } else if let (Some(url), Some(c)) = (device_url(line), pending_code.take()) {
                open_browser(&url);
                progress(ConnectEvent::DeviceCode { code: c, url });
            }
        };
        let login = gh(&["auth", "login", "--hostname", HOST, "--web", "--git-protocol", "https", "--skip-ssh-key"]);
        let (code, _, err) = run_streaming(login, SIGN_IN_TIMEOUT, &mut on_line)?;
        if code != 0 {
            return Err(format!("GitHub sign-in failed: {}", last_error(&err, "gh failed")));
        }
    }
    let (code, out, err) = run(gh(&["api", "user", "--jq", ".login"]), QUICK_TIMEOUT)?;
    let login = out.trim().to_string();
    if code != 0 || login.is_empty() || !login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("Cannot read the GitHub user: {}", last_error(&err, "gh failed")));
    }
    let repo = format!("{login}/{UPLOAD_FOLDER}");
    let endpoint = format!("repos/{}/{}", encode(&login), encode(UPLOAD_FOLDER));
    let (exists_code, exists_out, exists_err) = run(gh(&["api", &endpoint]), QUICK_TIMEOUT)?;
    if exists_code == 0 {
        if !parse_repo_is_private(&exists_out, &login, UPLOAD_FOLDER)? {
            return Err(format!(
                "Signed in, but the default export repository {repo} is not private; make it private on GitHub before using it as the default upload destination"
            ));
        }
    } else {
        let create = gh(&[
            "repo", "create", UPLOAD_FOLDER, "--private", "--add-readme",
            "--description", "Photos exported from OmaStudio",
        ]);
        let (code, _, err) = run(create, QUICK_TIMEOUT)?;
        if code != 0 {
            return Err(format!(
                "Signed in, but the private repository {repo} could not be created (lookup: {}; create: {})",
                last_error(&exists_err, "gh failed"),
                last_error(&err, "gh failed"),
            ));
        }
        verify_repo_private(&login, UPLOAD_FOLDER)?;
    }
    Ok(login)
}

/// Percent-encodes one path segment for the REST API.
fn encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `repos/owner/repo/contents/a/b` for `owner/repo/a/b`.
fn contents_endpoint(path: &str) -> Result<String, String> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 2 {
        return Err(format!("Not a repository path: {path}"));
    }
    let rest: Vec<String> = parts[2..].iter().map(|p| encode(p)).collect();
    Ok(format!("repos/{}/{}/contents/{}", encode(parts[0]), encode(parts[1]), rest.join("/")))
}

#[derive(Deserialize)]
struct ContentItem {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    size: u64,
}

pub fn list(path: &str) -> Result<Vec<Entry>, String> {
    require_gh()?;
    if path.is_empty() {
        let args = ["api", "--paginate", "user/repos?per_page=100&sort=updated", "--jq", ".[].full_name"];
        let (code, out, err) = run_with_cap(gh(&args), QUICK_TIMEOUT * 2, MAX_LIST_BYTES)?;
        if code != 0 {
            return Err(format!("Cannot list the repositories: {}", last_error(&err, "gh failed")));
        }
        return Ok(out
            .lines()
            .map(str::trim)
            .filter(|l| l.split('/').count() == 2)
            .map(|full| Entry { name: full.to_string(), path: full.to_string(), is_dir: true, size: 0 })
            .collect());
    }
    if path.split('/').count() == 1 {
        return Err(format!("Not a repository path: {path}"));
    }
    let (code, out, err) = run_with_cap(gh(&["api", &contents_endpoint(path)?]), QUICK_TIMEOUT, MAX_LIST_BYTES)?;
    if code != 0 {
        return Err(format!("Cannot list the folder: {}", last_error(&err, "gh failed")));
    }
    let items: Vec<ContentItem> = serde_json::from_str(&out).map_err(|_| format!("{path} is not a folder"))?;
    Ok(items
        .into_iter()
        .filter(|i| (i.kind == "dir" || i.kind == "file") && !i.name.starts_with('.') && !i.name.contains('/'))
        .map(|i| Entry { path: format!("{path}/{}", i.name), is_dir: i.kind == "dir", size: i.size, name: i.name })
        .collect())
}

static GH_PARTIAL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn meta_sidecar_path(local: &Path) -> PathBuf {
    let mut name = local.as_os_str().to_owned();
    name.push(".meta");
    PathBuf::from(name)
}

fn unique_partial_path(local: &Path) -> PathBuf {
    let seq = GH_PARTIAL_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = local.as_os_str().to_owned();
    name.push(format!(".{}.{}.partial", std::process::id(), seq));
    PathBuf::from(name)
}

pub fn fetch(path: &str, local: &Path) -> Result<(), String> {
    require_gh()?;
    if path.split('/').count() < 3 {
        return Err(format!("Not a file: {path}"));
    }
    let endpoint = contents_endpoint(path)?;
    let (code, out, err) = run(gh(&["api", &endpoint]), QUICK_TIMEOUT)?;
    if code != 0 {
        return Err(format!("Cannot open the file: {}", last_error(&err, "gh failed")));
    }
    let meta_json: serde_json::Value = serde_json::from_str(&out).map_err(|_| format!("{path} is not a file"))?;
    let size = meta_json
        .get("size")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("{path} is not a file"))?;
    let sha = meta_json
        .get("sha")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if size > MAX_FILE_BYTES {
        return Err(format!("{path} is larger than 100 MB"));
    }
    let expected_meta = format!("{size}\n{sha}");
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
    let mut partial_guard = PartialCleanupGuard { path: partial.clone(), active: true };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .mode(0o600)
        .open(&partial)
        .map_err(|e| format!("Cannot write {}: {e}", partial.display()))?;
    let cmd = gh(&["api", "-H", "Accept: application/vnd.github.raw", &endpoint]);
    let written = security::run_bounded_command_stream_to_file(cmd, &mut file, TRANSFER_TIMEOUT, MAX_FILE_BYTES as usize + 1);
    match written {
        Ok(n) if n as u64 == size => {
            drop(file);
            std::fs::rename(&partial, local).map_err(|e| format!("Download failed: {e}"))?;
            partial_guard.active = false;
            security::atomic_write_secure(&meta_path, expected_meta.as_bytes())
                .map_err(|e| format!("Cannot write cache metadata {}: {e}", meta_path.display()))?;
            Ok(())
        }
        Ok(_) => Err("Download failed: the file arrived incomplete".into()),
        Err(e) => Err(format!("Download failed: {e}")),
    }
}

fn write_streaming_upload_json(
    src_path: &Path,
    name: &str,
    sha: Option<&str>,
    dest: &mut std::fs::File,
) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::os::unix::io::AsRawFd;

    let src = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(src_path)
        .map_err(|e| format!("{}: {e}", src_path.display()))?;
    // SAFETY: libc::stat is plain old data; fstat populates it for open fd.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: src.as_raw_fd() is valid and stat is a valid mutable pointer.
    if unsafe { libc::fstat(src.as_raw_fd(), &mut stat) } != 0 {
        return Err(format!("{}: {}", src_path.display(), std::io::Error::last_os_error()));
    }
    if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(format!("{}: not a regular file", src_path.display()));
    }
    if stat.st_size < 0 || (stat.st_size as u64) > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 100 MB, GitHub's limit", src_path.display()));
    }

    let message = serde_json::to_string(&format!("Add {name} from OmaStudio")).map_err(|e| e.to_string())?;
    write!(dest, "{{\"message\":{message}").map_err(|e| e.to_string())?;
    if let Some(sha_val) = sha {
        let sha_json = serde_json::to_string(sha_val).map_err(|e| e.to_string())?;
        write!(dest, ",\"sha\":{sha_json}").map_err(|e| e.to_string())?;
    }
    dest.write_all(b",\"content\":\"").map_err(|e| e.to_string())?;

    let mut reader = src.take(MAX_FILE_BYTES + 1);
    let mut buf = vec![0u8; BASE64_CHUNK_BYTES];
    let mut filled = 0usize;
    let mut total = 0u64;
    loop {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled > 0 {
                    let encoded = crate::util::base64::encode(&buf[..filled]);
                    dest.write_all(encoded.as_bytes()).map_err(|e| e.to_string())?;
                }
                break;
            }
            Ok(n) => {
                total = total.saturating_add(n as u64);
                if total > MAX_FILE_BYTES {
                    return Err(format!("{} is larger than 100 MB, GitHub's limit", src_path.display()));
                }
                filled += n;
                if filled == BASE64_CHUNK_BYTES {
                    let encoded = crate::util::base64::encode(&buf);
                    dest.write_all(encoded.as_bytes()).map_err(|e| e.to_string())?;
                    filled = 0;
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("{}: {e}", src_path.display())),
        }
    }
    dest.write_all(b"\"}").map_err(|e| e.to_string())?;
    dest.sync_all().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn upload(file: &Path, target: &str, require_private: bool) -> Result<(), String> {
    require_gh()?;
    if target.split('/').count() < 3 {
        return Err(format!("Not a file path inside a repository: {target}"));
    }
    if require_private {
        let (owner, repo) = repo_from_target(target)?;
        verify_repo_private(owner, repo)?;
    }
    let endpoint = contents_endpoint(target)?;
    // Replacing a file needs the current one's blob id
    let sha = match run(gh(&["api", &endpoint, "--jq", ".sha"]), QUICK_TIMEOUT)? {
        (0, out, _) if !out.trim().is_empty() => Some(out.trim().to_string()),
        _ => None,
    };
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("photo");
    let cache = super::cache_dir();
    security::ensure_secure_dir(&cache).map_err(|e| e.to_string())?;
    let (request, mut req_file) = security::TempFileGuard::create_in_dir(&cache, "upload", ".json", 0o600)
        .map_err(|e| e.to_string())?;
    write_streaming_upload_json(file, name, sha.as_deref(), &mut req_file)?;
    drop(req_file);
    let (code, _, err) = run(
        gh(&["api", "-X", "PUT", &endpoint, "--input", &request.path().to_string_lossy(), "--silent"]),
        TRANSFER_TIMEOUT,
    )?;
    if code != 0 {
        return Err(format!("Upload failed: {}", last_error(&err, "gh failed")));
    }
    Ok(())
}

#[cfg(test)]
fn base64(data: &[u8]) -> String {
    crate::util::base64::encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_device_flow() {
        assert_eq!(device_code("! First copy your one-time code: AB12-CD34").as_deref(), Some("AB12-CD34"));
        assert_eq!(device_code("! First copy your one-time code: nonsense"), None);
        assert_eq!(
            device_url("Open this URL to continue in your web browser: https://github.com/login/device").as_deref(),
            Some("https://github.com/login/device")
        );
    }

    #[test]
    fn encodes_paths() {
        assert_eq!(contents_endpoint("ozdil/photos/2024 trip/DSCF1.RAF").unwrap(), "repos/ozdil/photos/contents/2024%20trip/DSCF1.RAF");
        assert_eq!(contents_endpoint("ozdil/photos").unwrap(), "repos/ozdil/photos/contents/");
        assert!(contents_endpoint("ozdil").is_err());
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn verifies_default_repo_privacy_fail_closed() {
        assert_eq!(
            parse_repo_is_private(
                r#"{"private": true, "visibility": "private", "full_name": "ozdil/OmaStudio"}"#,
                "ozdil",
                "OmaStudio",
            ),
            Ok(true)
        );
        assert_eq!(
            parse_repo_is_private(r#"{"private": true}"#, "ozdil", "OmaStudio"),
            Ok(true)
        );
        assert_eq!(
            parse_repo_is_private(
                r#"{"private": false, "visibility": "public", "full_name": "ozdil/OmaStudio"}"#,
                "ozdil",
                "OmaStudio",
            ),
            Ok(false)
        );
        assert_eq!(
            parse_repo_is_private(
                r#"{"private": true, "visibility": "internal", "full_name": "ozdil/OmaStudio"}"#,
                "ozdil",
                "OmaStudio",
            ),
            Ok(false)
        );
        assert_eq!(
            parse_repo_is_private(
                r#"{"private": true, "visibility": "private", "full_name": "other-org/OmaStudio"}"#,
                "ozdil",
                "OmaStudio",
            ),
            Ok(false)
        );
        assert!(parse_repo_is_private("{}", "ozdil", "OmaStudio").is_err());
        assert!(parse_repo_is_private("not json", "ozdil", "OmaStudio").is_err());
    }

    #[test]
    fn detects_default_github_export_repo_paths() {
        assert!(is_default_repo_path("ozdil", "ozdil/OmaStudio"));
        assert!(is_default_repo_path("ozdil", "Ozdil/omastudio/2026"));
        assert!(!is_default_repo_path("ozdil", "ozdil/other-repo/2026"));
        assert!(!is_default_repo_path("ozdil", "someone-else/OmaStudio"));
        assert!(!is_default_repo_path("", "ozdil/OmaStudio"));
        assert!(!is_default_repo_path("ozdil", "ozdil"));
        assert_eq!(repo_from_target("ozdil/OmaStudio/a.jpg").unwrap(), ("ozdil", "OmaStudio"));
        assert!(repo_from_target("ozdil").is_err());
    }
}
