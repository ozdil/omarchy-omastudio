use std::fs::{self};
use std::io::{self, Read, Write};
use std::os::unix::io::RawFd;
use std::path::Path;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

/// Monotonic per-process counter keeping concurrent staging file names unique
static STAGING_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whitelisted environment variables for subprocess execution.
/// Proxy and TLS CA override variables (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`,
/// `SSL_CERT_FILE`, `SSL_CERT_DIR`) are excluded globally so subprocesses cannot be
/// redirected or stripped of trust roots via ambient environment variables.
pub const WHITELISTED_ENV_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LC_ALL",
    "LANG",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
];

/// Maximum buffer size for command output to prevent memory overrun (1 MiB ceiling for large directory listings)
pub const MAX_COMMAND_OUTPUT_BYTES: usize = 1024 * 1024;

/// Default minimal system PATH used when no safe entries exist.
const DEFAULT_SAFE_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Cleans and configures a Command according to Omarchy security standards:
/// - Isolated process group (cmd.process_group(0))
/// - Cleared environment variables with whitelist only
pub fn secure_command(program: &str) -> Command {
    secure_command_with_mem_limit_os(std::ffi::OsStr::new(program), None)
}

/// [`secure_command`] accepting arbitrary non-UTF-8 executable paths.
pub fn secure_command_os(program: &std::ffi::OsStr) -> Command {
    secure_command_with_mem_limit_os(program, None)
}

/// Returns the real UID of the current process.
pub fn current_uid() -> libc::uid_t {
    // SAFETY: libc::getuid is thread-safe and infallible on Unix.
    unsafe { libc::getuid() }
}

/// Returns a sanitized `PATH` keeping only absolute directories owned by root or the
/// current user and not world-writable (`mode & 0o002 == 0`). Falls back to
/// `/usr/local/bin:/usr/bin:/bin` if empty.
pub fn sanitize_path_env(raw: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
    use std::os::unix::fs::MetadataExt;
    let uid = current_uid();
    let mut kept = Vec::new();
    if let Some(raw) = raw {
        for dir in std::env::split_paths(raw) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            if dir
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                continue;
            }
            let Ok(sym_meta) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if sym_meta.uid() != 0 && sym_meta.uid() != uid {
                continue;
            }
            let meta = if sym_meta.file_type().is_symlink() {
                match fs::metadata(&dir) {
                    Ok(m) => m,
                    Err(_) => continue,
                }
            } else {
                sym_meta
            };
            if !meta.file_type().is_dir() {
                continue;
            }
            if (meta.uid() != 0 && meta.uid() != uid) || (meta.mode() & 0o002) != 0 {
                continue;
            }
            kept.push(dir);
        }
    }
    if kept.is_empty() {
        return std::ffi::OsString::from(DEFAULT_SAFE_PATH);
    }
    std::env::join_paths(kept).unwrap_or_else(|_| std::ffi::OsString::from(DEFAULT_SAFE_PATH))
}

/// Escapes a value for use inside a double-quoted curl `-K` config string.
/// Rejects CR, LF, and NUL bytes that could break config syntax or inject headers.
pub fn escape_curl_config_value(s: &str) -> Result<String, String> {
    if s.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err("curl config value contains CR, LF, or NUL".to_string());
    }
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    Ok(out)
}

/// Cleans and configures a Command according to Omarchy security standards:
/// - Isolated process group (cmd.process_group(0))
/// - Standard input closed (`Stdio::null()`) by default so children cannot steal parent IPC stdin
/// - Cleared environment variables with whitelist only
/// - Optional virtual memory limit (RLIMIT_AS / address space cap) via pre_exec
pub fn secure_command_with_mem_limit(program: &str, max_memory_bytes: Option<u64>) -> Command {
    secure_command_with_mem_limit_os(std::ffi::OsStr::new(program), max_memory_bytes)
}

/// [`secure_command_with_mem_limit`] accepting arbitrary non-UTF-8 executable paths.
pub fn secure_command_with_mem_limit_os(
    program: &std::ffi::OsStr,
    max_memory_bytes: Option<u64>,
) -> Command {
    let mut cmd = Command::new(program);
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.stdin(std::process::Stdio::null());
    cmd.env_clear();

    for &var in WHITELISTED_ENV_VARS {
        if var == "PATH" {
            cmd.env("PATH", sanitize_path_env(std::env::var_os("PATH").as_deref()));
        } else if let Some(val) = std::env::var_os(var) {
            cmd.env(var, val);
        }
    }
    cmd.env("LC_ALL", "C");
    cmd.env("GIT_TERMINAL_PROMPT", "0");

    if let Some(mem_bytes) = max_memory_bytes {
        // SAFETY: closure runs between fork and exec and only calls async-signal-safe setrlimit.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut cmd, move || {
                let limit = libc::rlimit {
                    rlim_cur: mem_bytes as libc::rlim_t,
                    rlim_max: mem_bytes as libc::rlim_t,
                };
                if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    cmd
}

/// Reaps a process group unconditionally with SIGTERM followed by SIGKILL
pub fn reap_process_group(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let pid = child.id() as i32;
    if pid <= 1 {
        return;
    }

    // SAFETY: pid is verified > 1, libc kill with negative pid targets the process group
    unsafe {
        libc::kill(-pid, libc::SIGTERM);
    }

    // Grace period for cooperative shutdown (5-10ms)
    thread::sleep(Duration::from_millis(8));

    // Forceful kill
    // SAFETY: pid is verified > 1
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }

    // Prevent zombies
    let _ = child.wait();
}

/// RAII Guard ensuring process groups are terminated even upon panic or early return
pub struct ProcessGroupGuard<'a> {
    child: &'a mut Child,
    active: bool,
}

impl<'a> ProcessGroupGuard<'a> {
    pub fn new(child: &'a mut Child) -> Self {
        Self {
            child,
            active: true,
        }
    }

    pub fn defuse(mut self) {
        self.active = false;
    }
}

impl<'a> Drop for ProcessGroupGuard<'a> {
    fn drop(&mut self) {
        if self.active {
            reap_process_group(self.child);
        }
    }
}

fn set_nonblocking(fd: RawFd) {
    // SAFETY: fd is an open pipe descriptor owned by the child process.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputCapMode {
    FailOnOverrun,
    DrainExcess,
}

/// Runs a command with a monotonic deadline, non-blocking I/O polling, and buffer limit
pub fn run_bounded_command(
    cmd: Command,
    timeout: Duration,
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    run_bounded_command_with_stdin(cmd, timeout, None)
}

/// Runs a command with a monotonic deadline and a caller-specified stdout/stderr byte cap.
pub fn run_bounded_command_with_cap(
    cmd: Command,
    timeout: Duration,
    max_bytes: usize,
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    run_bounded_command_inner(
        cmd,
        timeout,
        None,
        OutputCapMode::FailOnOverrun,
        max_bytes,
        None,
    )
}

/// Runs a command with optional stdin data, a monotonic deadline, single `libc::poll()`
/// I/O multiplexing across stdin/stdout/stderr, and a strict output buffer cap.
pub fn run_bounded_command_with_stdin(
    cmd: Command,
    timeout: Duration,
    stdin_data: Option<&[u8]>,
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    run_bounded_command_inner(
        cmd,
        timeout,
        stdin_data,
        OutputCapMode::FailOnOverrun,
        MAX_COMMAND_OUTPUT_BYTES,
        None,
    )
}

/// Runs a command with a monotonic deadline while invoking `on_stderr_line` for each
/// line emitted on stderr. Retains up to `MAX_COMMAND_OUTPUT_BYTES` for both stdout and
/// stderr while continuing to drain any excess output so the child never stalls on a full pipe.
pub fn run_bounded_command_streaming(
    cmd: Command,
    timeout: Duration,
    on_stderr_line: &mut dyn FnMut(&str),
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    run_bounded_command_inner(
        cmd,
        timeout,
        None,
        OutputCapMode::DrainExcess,
        MAX_COMMAND_OUTPUT_BYTES,
        Some(on_stderr_line),
    )
}

fn run_bounded_command_inner(
    mut cmd: Command,
    timeout: Duration,
    stdin_data: Option<&[u8]>,
    cap_mode: OutputCapMode,
    max_output_bytes: usize,
    mut on_stderr_line: Option<&mut dyn FnMut(&str)>,
) -> io::Result<(i32, Vec<u8>, Vec<u8>)> {
    use std::os::unix::io::AsRawFd;

    const MAX_STREAM_LINE_BYTES: usize = 64 * 1024;

    if stdin_data.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    } else {
        cmd.stdin(std::process::Stdio::null());
    }
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn()?;
    let guard = ProcessGroupGuard::new(&mut child);
    let deadline = Instant::now() + timeout;

    let mut stdin = if stdin_data.is_some_and(|d| !d.is_empty()) {
        guard.child.stdin.take()
    } else {
        // Close immediately so empty stdin sends EOF rather than holding the pipe open.
        drop(guard.child.stdin.take());
        None
    };
    let mut stdout = guard.child.stdout.take();
    let mut stderr = guard.child.stderr.take();

    if let Some(ref p) = stdin {
        set_nonblocking(p.as_raw_fd());
    }
    if let Some(ref p) = stdout {
        set_nonblocking(p.as_raw_fd());
    }
    if let Some(ref p) = stderr {
        set_nonblocking(p.as_raw_fd());
    }

    let mut stdin_pos = 0usize;
    let mut stdout_buf = Vec::new();
    let mut stderr_buf = Vec::new();
    let mut stderr_line_buf = Vec::new();
    let mut temp_chunk = [0u8; 8192];

    while stdin.is_some() || stdout.is_some() || stderr.is_some() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Command exceeded monotonic deadline",
            ));
        }

        let mut pollfds = [libc::pollfd { fd: -1, events: 0, revents: 0 }; 3];
        let mut nfds = 0usize;
        let mut stdin_idx = None;
        let mut stdout_idx = None;
        let mut stderr_idx = None;

        if let Some(ref p) = stdin {
            stdin_idx = Some(nfds);
            pollfds[nfds] = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
            nfds += 1;
        }
        if let Some(ref p) = stdout {
            stdout_idx = Some(nfds);
            pollfds[nfds] = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            nfds += 1;
        }
        if let Some(ref p) = stderr {
            stderr_idx = Some(nfds);
            pollfds[nfds] = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            nfds += 1;
        }

        let timeout_ms = remaining.as_millis().clamp(1, 50) as libc::c_int;
        // SAFETY: pollfds holds nfds valid open pipe descriptors for the duration of the call.
        let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), nfds as libc::nfds_t, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if rc == 0 {
            continue;
        }

        if let Some(i) = stdin_idx {
            let rev = pollfds[i].revents;
            if rev != 0 {
                let mut close_stdin = (rev & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0;
                if !close_stdin
                    && let Some(data) = stdin_data
                    && let Some(ref mut pipe) = stdin
                {
                    loop {
                        if stdin_pos >= data.len() {
                            close_stdin = true;
                            break;
                        }
                        match pipe.write(&data[stdin_pos..]) {
                            Ok(0) => {
                                close_stdin = true;
                                break;
                            }
                            Ok(n) => {
                                stdin_pos += n;
                                if stdin_pos >= data.len() {
                                    close_stdin = true;
                                    break;
                                }
                            }
                            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(ref e) if e.kind() == io::ErrorKind::BrokenPipe => {
                                close_stdin = true;
                                break;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                if close_stdin {
                    stdin = None;
                }
            }
        }

        if let Some(i) = stdout_idx
            && pollfds[i].revents != 0
            && let Some(ref mut pipe) = stdout
        {
            let mut eof = false;
            loop {
                match pipe.read(&mut temp_chunk) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => match cap_mode {
                        OutputCapMode::FailOnOverrun => {
                            if stdout_buf.len() + n > max_output_bytes {
                                return Err(io::Error::new(
                                    io::ErrorKind::OutOfMemory,
                                    "Command stdout exceeded buffer cap",
                                ));
                            }
                            stdout_buf.extend_from_slice(&temp_chunk[..n]);
                        }
                        OutputCapMode::DrainExcess => {
                            let room = max_output_bytes.saturating_sub(stdout_buf.len());
                            if room > 0 {
                                stdout_buf.extend_from_slice(&temp_chunk[..n.min(room)]);
                            }
                        }
                    },
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if eof {
                stdout = None;
            }
        }

        if let Some(i) = stderr_idx
            && pollfds[i].revents != 0
            && let Some(ref mut pipe) = stderr
        {
            let mut eof = false;
            loop {
                match pipe.read(&mut temp_chunk) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        let slice = &temp_chunk[..n];
                        if let Some(cb) = on_stderr_line.as_deref_mut() {
                            for &b in slice {
                                if b == b'\n' {
                                    let line = String::from_utf8_lossy(&stderr_line_buf);
                                    cb(line.trim_end_matches('\r'));
                                    stderr_line_buf.clear();
                                } else if stderr_line_buf.len() < MAX_STREAM_LINE_BYTES {
                                    stderr_line_buf.push(b);
                                }
                            }
                        }
                        match cap_mode {
                            OutputCapMode::FailOnOverrun => {
                                if stderr_buf.len() + n > max_output_bytes {
                                    return Err(io::Error::new(
                                        io::ErrorKind::OutOfMemory,
                                        "Command stderr exceeded buffer cap",
                                    ));
                                }
                                stderr_buf.extend_from_slice(slice);
                            }
                            OutputCapMode::DrainExcess => {
                                let room = max_output_bytes.saturating_sub(stderr_buf.len());
                                if room > 0 {
                                    stderr_buf.extend_from_slice(&slice[..n.min(room)]);
                                }
                            }
                        }
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if eof {
                if !stderr_line_buf.is_empty()
                    && let Some(cb) = on_stderr_line.as_deref_mut()
                {
                    let line = String::from_utf8_lossy(&stderr_line_buf);
                    cb(line.trim_end_matches('\r'));
                    stderr_line_buf.clear();
                }
                stderr = None;
            }
        }
    }

    let exit_code = loop {
        if let Some(status) = guard.child.try_wait()? {
            break status.code().unwrap_or(-1);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Command exceeded monotonic deadline",
            ));
        }
        thread::sleep(Duration::from_millis(5).min(remaining));
    };

    guard.defuse();
    Ok((exit_code, stdout_buf, stderr_buf))
}

/// Represents an open directory file descriptor bound to a verified secure directory hierarchy
pub struct SecureDir {
    fd: RawFd,
}

impl Drop for SecureDir {
    fn drop(&mut self) {
        if self.fd >= 0 {
            // SAFETY: self.fd is exclusively owned by this SecureDir instance.
            unsafe {
                libc::close(self.fd);
            }
        }
    }
}

impl std::os::unix::io::AsRawFd for SecureDir {
    fn as_raw_fd(&self) -> RawFd {
        self.fd
    }
}

/// Trusted existing system/user base roots that may legitimately traverse symlinks on
/// immutable Linux distributions (e.g. OSTree `/home -> /var/home`) or user-relocated
/// XDG directories (`~/.cache`, `~/.config`, `~/.local`). Everything below the matched
/// root is still traversed strictly with `O_NOFOLLOW`.
fn trusted_base_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    for var in [
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
        "HOME",
    ] {
        if let Some(val) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            let p = std::path::PathBuf::from(val);
            if p.is_absolute() && !p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                if var == "HOME" {
                    roots.push(p.join(".config"));
                    roots.push(p.join(".cache"));
                    roots.push(p.join(".local"));
                    roots.push(p.join(".local/share"));
                    roots.push(p.join(".local/state"));
                }
                roots.push(p);
            }
        }
    }
    for sys in ["/home", "/var/home", "/run", "/dev/shm", "/tmp", "/var/tmp"] {
        roots.push(std::path::PathBuf::from(sys));
    }
    roots
}

fn split_trusted_prefix_from(abs_path: &Path, roots: &[std::path::PathBuf]) -> (Option<std::path::PathBuf>, std::path::PathBuf) {
    let mut best: Option<(usize, std::path::PathBuf, std::path::PathBuf)> = None;
    for root in roots {
        if let Ok(rel) = abs_path.strip_prefix(root) {
            let depth = root.components().count();
            if best.as_ref().is_none_or(|(best_depth, ..)| depth > *best_depth)
                && let Ok(canon) = fs::canonicalize(root)
            {
                best = Some((depth, canon, rel.to_path_buf()));
            }
        }
    }
    match best {
        Some((_, canon, rel)) => (Some(canon), rel),
        None => (None, abs_path.to_path_buf()),
    }
}

fn step_dir_component(cur_fd: RawFd, name: &std::ffi::OsStr, current_uid: libc::uid_t, allow_create: bool) -> io::Result<RawFd> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let c_str = CString::new(name.as_bytes()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    // SAFETY: cur_fd is an open directory FD and c_str is NUL-terminated.
    let mut next_fd = unsafe {
        libc::openat(
            cur_fd,
            c_str.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };

    let mut created_now = false;
    if next_fd < 0 && allow_create {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ENOENT) {
            // SAFETY: cur_fd is an open directory FD and c_str is NUL-terminated.
            let ret = unsafe { libc::mkdirat(cur_fd, c_str.as_ptr(), 0o700) };
            if ret != 0 {
                let mkdir_err = io::Error::last_os_error();
                if mkdir_err.raw_os_error() != Some(libc::EEXIST) {
                    return Err(mkdir_err);
                }
            } else {
                created_now = true;
            }

            // SAFETY: cur_fd is an open directory FD and c_str is NUL-terminated.
            next_fd = unsafe {
                libc::openat(
                    cur_fd,
                    c_str.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
        }
    }

    if next_fd < 0 {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: stat is plain old data; fstat initializes it for the valid descriptor next_fd.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: next_fd is an open descriptor and stat is a valid mutable pointer.
    if unsafe { libc::fstat(next_fd, &mut stat) } != 0 {
        let err = io::Error::last_os_error();
        // SAFETY: next_fd is an open descriptor owned by this function.
        unsafe { libc::close(next_fd) };
        return Err(err);
    }

    // Must be a directory (S_IFDIR) and definitely not a symlink
    if (stat.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        // SAFETY: next_fd is an open descriptor owned by this function.
        unsafe { libc::close(next_fd) };
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Path component is not a directory or is a symbolic link",
        ));
    }

    // Reject any component owned by a foreign non-root user
    if stat.st_uid != current_uid && stat.st_uid != 0 {
        // SAFETY: next_fd is an open descriptor owned by this function.
        unsafe { libc::close(next_fd) };
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Path component is owned by a foreign user",
        ));
    }

    // Enforce strict 0700 only on directories this call created. Pre-existing
    // ancestors ($HOME, ~/Pictures, /dev/shm, ...) belong to the user and must
    // keep their permissions; chmod-ing them broke shared and served folders.
    if created_now && stat.st_uid == current_uid && (stat.st_mode & 0o777) != 0o700 {
        // SAFETY: next_fd is an open directory owned by current_uid.
        let _ = unsafe { libc::fchmod(next_fd, 0o700) };
    }

    Ok(next_fd)
}

/// Linux `NAME_MAX` filename byte ceiling (excluding NUL terminator).
const LINUX_NAME_MAX: usize = 255;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Builds a valid single-component staging `CString` strictly `<= LINUX_NAME_MAX` (255) bytes,
/// preserving raw bytes for short names (including non-UTF-8 Linux filenames) and hashing/bounding
/// long names so 240–255 byte target filenames never fail with `ENAMETOOLONG`.
fn build_staging_name_bytes(
    prefix: &str,
    pid: u32,
    seq: u64,
    suffix_bytes: &[u8],
) -> io::Result<std::ffi::CString> {
    use std::ffi::CString;

    if prefix.as_bytes().contains(&0)
        || prefix.as_bytes().contains(&b'/')
        || suffix_bytes.contains(&0)
        || suffix_bytes.contains(&b'/')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Staging filename contains NUL or path separator",
        ));
    }

    let head = format!("{prefix}_{pid}_{seq}_");
    if head.len() + suffix_bytes.len() <= LINUX_NAME_MAX {
        let mut name = Vec::with_capacity(head.len() + suffix_bytes.len());
        name.extend_from_slice(head.as_bytes());
        name.extend_from_slice(suffix_bytes);
        return CString::new(name)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e));
    }

    // Target filename + staging header exceeds Linux NAME_MAX (255 bytes):
    // hash the suffix into 16 hex chars and append a short ASCII-safe tail when room allows.
    let hash = fnv1a_64(suffix_bytes);
    let hashed = if head.len() + 16 <= LINUX_NAME_MAX {
        let max_tail = (LINUX_NAME_MAX - head.len() - 16).saturating_sub(1).min(32);
        // Take the trailing contiguous ASCII-safe run (e.g. `.jpg` / `.omastudio`) so we never
        // slice mid-UTF-8 codepoint or emit invalid characters.
        let safe_tail_len = suffix_bytes
            .iter()
            .rev()
            .take(max_tail)
            .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            .count();
        if safe_tail_len > 0 {
            let tail_start = suffix_bytes.len() - safe_tail_len;
            let tail = std::str::from_utf8(&suffix_bytes[tail_start..]).unwrap_or("");
            format!("{head}{hash:016x}_{tail}")
        } else {
            format!("{head}{hash:016x}")
        }
    } else {
        // Extreme caller-provided prefix (> 239 bytes): fall back to compact fixed prefix (<= 53B).
        format!(".tmp_{pid}_{seq}_{hash:016x}")
    };
    debug_assert!(hashed.len() <= LINUX_NAME_MAX);
    CString::new(hashed.into_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

impl SecureDir {
    /// Opens or creates each component of a directory hierarchy without following symlinks
    /// (`O_NOFOLLOW`) inside the application subtree, while resolving trusted existing
    /// system/XDG base prefixes (supporting OSTree `/home -> /var/home` and symlinked XDG roots).
    /// Retains and returns an open directory descriptor bound to the final directory.
    pub fn open_or_create_hierarchy(path: &Path) -> io::Result<Self> {
        let roots = trusted_base_roots();
        Self::open_or_create_with_roots(path, &roots)
    }

    /// Opens each component of an *existing* directory hierarchy without creating missing
    /// directories, without altering permissions, and without following symlinks (`O_NOFOLLOW`)
    /// below trusted system/XDG base roots. Returns `ErrorKind::NotFound` if any directory
    /// component does not exist.
    pub fn open_existing_hierarchy(path: &Path) -> io::Result<Self> {
        let roots = trusted_base_roots();
        Self::open_existing_with_roots(path, &roots)
    }

    fn open_or_create_with_roots(path: &Path, roots: &[std::path::PathBuf]) -> io::Result<Self> {
        Self::open_hierarchy_with_roots(path, roots, true)
    }

    fn open_existing_with_roots(path: &Path, roots: &[std::path::PathBuf]) -> io::Result<Self> {
        Self::open_hierarchy_with_roots(path, roots, false)
    }

    fn open_hierarchy_with_roots(
        path: &Path,
        roots: &[std::path::PathBuf],
        allow_create: bool,
    ) -> io::Result<Self> {
        if path.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Directory path must not be empty",
            ));
        }
        if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Parent directory traversal (..) is not permitted in secure paths",
            ));
        }

        let abs_path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        if abs_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Parent directory traversal (..) is not permitted in secure paths",
            ));
        }

        // SAFETY: literal c"/" is a valid NUL-terminated path.
        let mut cur_fd = unsafe {
            libc::open(
                c"/".as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if cur_fd < 0 {
            return Err(io::Error::last_os_error());
        }

        let current_uid = current_uid();
        let (trusted_prefix, suffix) = split_trusted_prefix_from(&abs_path, roots);

        if let Some(prefix) = trusted_prefix {
            for comp in prefix.components() {
                if let std::path::Component::Normal(c_name) = comp {
                    match step_dir_component(cur_fd, c_name, current_uid, false) {
                        Ok(next_fd) => {
                            // SAFETY: cur_fd is an open descriptor owned by this function.
                            unsafe { libc::close(cur_fd) };
                            cur_fd = next_fd;
                        }
                        Err(err) => {
                            // SAFETY: cur_fd is an open descriptor owned by this function.
                            unsafe { libc::close(cur_fd) };
                            return Err(err);
                        }
                    }
                }
            }
        }

        for comp in suffix.components() {
            match comp {
                std::path::Component::RootDir
                | std::path::Component::Prefix(_)
                | std::path::Component::CurDir => continue,
                std::path::Component::ParentDir => {
                    // SAFETY: cur_fd is an open descriptor owned by this function.
                    unsafe { libc::close(cur_fd) };
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Parent directory traversal (..) is not permitted in secure paths",
                    ));
                }
                std::path::Component::Normal(c_name) => {
                    match step_dir_component(cur_fd, c_name, current_uid, allow_create) {
                        Ok(next_fd) => {
                            // SAFETY: cur_fd is an open descriptor owned by this function.
                            unsafe { libc::close(cur_fd) };
                            cur_fd = next_fd;
                        }
                        Err(err) => {
                            // SAFETY: cur_fd is an open descriptor owned by this function.
                            unsafe { libc::close(cur_fd) };
                            return Err(err);
                        }
                    }
                }
            }
        }

        Ok(Self { fd: cur_fd })
    }

    /// Opens (creating if needed) a directory the *user* chose, such as an export
    /// folder or the folder holding their photos. Unlike `open_or_create_hierarchy`
    /// this follows symlinks and accepts directories owned by other uids (NAS / USB
    /// mounts), and never changes permissions. Files are still staged with
    /// O_EXCL | O_NOFOLLOW and renamed into place relative to the opened descriptor.
    pub fn open_user_dir(path: &Path) -> io::Result<Self> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Parent directory traversal (..) is not permitted in output paths",
            ));
        }
        fs::create_dir_all(path)?;
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        // SAFETY: c_path is NUL-terminated; O_DIRECTORY ensures only a directory FD is returned.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd })
    }

    /// Creates an exclusive, no-follow temporary staging file with mode 0600 relative to this directory
    pub fn open_staging_file(&self, prefix: &str, suffix: &str) -> io::Result<(fs::File, std::ffi::CString)> {
        self.open_staging_file_with_mode(prefix, suffix, 0o600)
    }

    /// Creates an exclusive, no-follow temporary staging file with the requested mode (masked by process umask)
    /// relative to this directory.
    pub fn open_staging_file_with_mode(
        &self,
        prefix: &str,
        suffix: &str,
        mode: libc::mode_t,
    ) -> io::Result<(fs::File, std::ffi::CString)> {
        self.open_staging_file_bytes_with_mode(prefix, suffix.as_bytes(), mode)
    }

    fn open_staging_file_bytes_with_mode(
        &self,
        prefix: &str,
        suffix_bytes: &[u8],
        mode: libc::mode_t,
    ) -> io::Result<(fs::File, std::ffi::CString)> {
        use std::os::unix::io::FromRawFd;

        let pid = std::process::id();
        let seq = STAGING_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let c_name = build_staging_name_bytes(prefix, pid, seq, suffix_bytes)?;

        // SAFETY: self.fd is an open directory FD and c_name is NUL-terminated.
        let fd = unsafe {
            libc::openat(
                self.fd,
                c_name.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode,
            )
        };

        if fd < 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: fd was just opened exclusively and is owned solely by this File.
        let file = unsafe { fs::File::from_raw_fd(fd) };
        if (mode & 0o077) == 0 {
            use std::os::unix::io::AsRawFd;
            // SAFETY: file.as_raw_fd() is exclusively owned by this File.
            if unsafe { libc::fchmod(file.as_raw_fd(), mode & 0o777) } != 0 {
                let err = io::Error::last_os_error();
                let _ = self.unlink_file(&c_name);
                return Err(err);
            }
        }
        Ok((file, c_name))
    }

    /// Opens an existing file read-only relative to this directory without following symlinks
    pub fn open_existing_file_ro(&self, c_name: &std::ffi::CStr) -> io::Result<fs::File> {
        use std::os::unix::io::FromRawFd;

        // SAFETY: self.fd is an open directory FD and c_name is a valid CStr.
        let fd = unsafe {
            libc::openat(
                self.fd,
                c_name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd was just opened and is owned solely by the returned File.
        Ok(unsafe { fs::File::from_raw_fd(fd) })
    }

    /// Reads an existing regular file owned by the current user relative to this directory
    /// without following symlinks (`O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK`) and enforces a hard
    /// byte ceiling (`max_bytes`).
    ///
    /// Unlike [`verify_secure_open_file`], group/world-readable modes such as `0o640`/`0o644`
    /// are accepted (for externally managed files like Omarchy Local keys), while symlinks,
    /// non-regular files (FIFOs, directories, devices), foreign UIDs, and oversized files are
    /// strictly rejected.
    pub fn read_owned_file(&self, c_name: &std::ffi::CStr, max_bytes: usize) -> io::Result<Vec<u8>> {
        use std::os::unix::io::{AsRawFd, FromRawFd};

        let name_bytes = c_name.to_bytes();
        if name_bytes.is_empty()
            || name_bytes == b"."
            || name_bytes == b".."
            || name_bytes.contains(&b'/')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "File name must be a single path component",
            ));
        }

        // SAFETY: self.fd is an open directory FD and c_name is a valid NUL-terminated CStr.
        // O_NOFOLLOW rejects symlinks; O_NONBLOCK prevents blocking on FIFOs before fstat().
        let fd = unsafe {
            libc::openat(
                self.fd,
                c_name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd was just opened and is owned exclusively by file.
        let file = unsafe { fs::File::from_raw_fd(fd) };

        // SAFETY: libc::stat is plain old data; fstat initializes it for the open descriptor.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: file.as_raw_fd() is valid and stat is a valid mutable pointer.
        if unsafe { libc::fstat(file.as_raw_fd(), &mut stat) } != 0 {
            return Err(io::Error::last_os_error());
        }

        if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Target is not a regular file",
            ));
        }

        if stat.st_uid != current_uid() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Target file is not owned by current user",
            ));
        }

        let mut buf = Vec::new();
        file.take((max_bytes as u64).saturating_add(1))
            .read_to_end(&mut buf)?;
        if buf.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                format!("File exceeded maximum allowed size of {} bytes", max_bytes),
            ));
        }
        Ok(buf)
    }

    /// Unlinks a file relative to this directory
    pub fn unlink_file(&self, c_name: &std::ffi::CStr) -> io::Result<()> {
        // SAFETY: self.fd is an open directory FD and c_name is a valid CStr.
        let ret = unsafe { libc::unlinkat(self.fd, c_name.as_ptr(), 0) };
        if ret != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Atomically renames a file relative to this directory
    pub fn rename_file(&self, from_name: &std::ffi::CStr, to_name: &std::ffi::CStr) -> io::Result<()> {
        // SAFETY: self.fd is an open directory FD and both names are valid CStrs.
        let ret = unsafe {
            libc::renameat(self.fd, from_name.as_ptr(), self.fd, to_name.as_ptr())
        };
        if ret != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// RAII Guard ensuring staging files created relative to a SecureDir are unlinked on error or timeout
pub struct SecureDirCleanupGuard<'a> {
    pub secure_dir: &'a SecureDir,
    pub filename: std::ffi::CString,
    pub active: bool,
}

impl<'a> Drop for SecureDirCleanupGuard<'a> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.secure_dir.unlink_file(&self.filename);
        }
    }
}

/// Ensures directory exists with strict Mode 0700 permissions without following symbolic links
pub fn ensure_secure_dir(path: &Path) -> io::Result<()> {
    let dir = SecureDir::open_or_create_hierarchy(path)?;
    // The leaf is an engine-owned private directory: verify ownership and tighten to 0700
    // even if it pre-existed with looser permissions (ancestors are left untouched).
    // SAFETY: libc::stat is plain old data; fstat initializes it for valid dir.fd.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: dir.fd is an open directory descriptor and stat is a valid mutable pointer.
    if unsafe { libc::fstat(dir.fd, &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if stat.st_uid != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Secure directory is not owned by current user",
        ));
    }
    if (stat.st_mode & 0o777) != 0o700 {
        // SAFETY: dir.fd is an open directory owned by the current user.
        if unsafe { libc::fchmod(dir.fd, 0o700) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Verifies that a file is a regular file and NOT a symlink
pub fn verify_safe_file(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Symlink access is strictly prohibited",
        ));
    }
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Target is not a regular file",
        ));
    }
    Ok(())
}

/// Reads a file securely, verifying it is a regular file, rejecting symlinks via O_NOFOLLOW and descriptor verification,
/// and enforcing a hard byte limit (take(max + 1)) to prevent memory exhaustion / DoS.
pub fn read_secure_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, FromRawFd};

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    // SAFETY: c_path is NUL-terminated; O_NOFOLLOW prevents following symlinks and
    // O_NONBLOCK prevents blocking indefinitely when opening a FIFO before fstat().
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd was just opened and is owned exclusively by file.
    let file = unsafe { fs::File::from_raw_fd(fd) };

    // SAFETY: libc::stat is plain old data; fstat initializes it for the open file descriptor.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: file.as_raw_fd() is valid and stat is a valid mutable pointer.
    if unsafe { libc::fstat(file.as_raw_fd(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }

    if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Target is not a regular file",
        ));
    }

    let mut buf = Vec::new();
    file.take((max_bytes as u64) + 1).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!("File exceeded maximum allowed size of {} bytes", max_bytes),
        ));
    }
    Ok(buf)
}

/// Alias for [`read_secure_file`] documenting callers that legitimately traverse symlinked
/// ancestor directories (for example Omarchy's `~/.config/omarchy/current/theme` symlink)
/// while still rejecting leaf symlinks, FIFOs, and oversized files.
pub fn read_regular_file_bounded(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    read_secure_file(path, max_bytes)
}

/// Reads a private configuration file (mode `0600`, owned by current UID, regular file,
/// zero intermediate symlinks below trusted roots, never creates missing directories)
/// with a hard byte ceiling. Unlike [`verify_secure_open_file`], empty (0-byte) files are allowed.
pub fn read_private_config_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    read_config_file_with_forbidden_bits(path, max_bytes, 0o077, "mode 0600 required")
}

/// Reads a user-owned non-secret configuration file (owned by current UID, not group/world-writable,
/// i.e. `(st_mode & 0o022) == 0`, regular file, zero intermediate symlinks below trusted roots,
/// never creates missing directories) with a hard byte ceiling.
pub fn read_owned_config_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    read_config_file_with_forbidden_bits(path, max_bytes, 0o022, "must not be group/world-writable")
}

fn read_config_file_with_forbidden_bits(
    path: &Path,
    max_bytes: usize,
    forbidden_mode_bits: libc::mode_t,
    mode_msg: &str,
) -> io::Result<Vec<u8>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, FromRawFd};

    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Parent directory traversal (..) is not permitted in private config paths",
        ));
    }
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Private config path must have a parent directory",
            ));
        }
    };
    let filename_bytes = path
        .file_name()
        .map(OsStrExt::as_bytes)
        .filter(|b| !b.is_empty() && *b != b"." && *b != b".." && !b.contains(&b'/'))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid private config filename"))?;
    let c_name = CString::new(filename_bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let sec_dir = SecureDir::open_existing_hierarchy(parent)?;
    // SAFETY: sec_dir.fd is an open directory FD and c_name is a valid NUL-terminated CStr.
    let fd = unsafe {
        libc::openat(
            sec_dir.fd,
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd was just opened and is owned exclusively by file.
    let file = unsafe { fs::File::from_raw_fd(fd) };

    // SAFETY: stat is plain old data initialized by fstat.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: file.as_raw_fd() is valid and stat is a valid mutable pointer.
    if unsafe { libc::fstat(file.as_raw_fd(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Target config is not a regular file",
        ));
    }
    if stat.st_uid != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Target config is not owned by current user",
        ));
    }
    if (stat.st_mode & forbidden_mode_bits) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Target config permissions are insecure ({mode_msg})"),
        ));
    }
    if stat.st_size < 0 || (stat.st_size as u64) > (max_bytes as u64) {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!("Config file exceeded maximum allowed size of {} bytes", max_bytes),
        ));
    }

    let mut buf = Vec::new();
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!("Config file exceeded maximum allowed size of {} bytes", max_bytes),
        ));
    }
    Ok(buf)
}

/// Atomically writes sensitive data to a file with Mode 0600 permissions using descriptor-bound staging
pub fn atomic_write_secure(target: &Path, data: &[u8]) -> io::Result<()> {
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let secure_dir = SecureDir::open_or_create_hierarchy(parent)?;
    // SAFETY: libc::stat is plain old data; fstat initializes it for valid secure_dir.fd.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: secure_dir.fd is an open directory descriptor and stat is a valid mutable pointer.
    if unsafe { libc::fstat(secure_dir.fd, &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if stat.st_uid != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Secure directory is not owned by current user",
        ));
    }
    atomic_write_parts_in(&secure_dir, target, &[data], 0o600)
}

/// Atomic write into a user-chosen folder (exports, sidecars, render output) with
/// umask-respecting mode 0644. The folder may be a symlink or live on a mount owned by
/// another uid; see [`SecureDir::open_user_dir`]. Engine-private state keeps using
/// [`atomic_write_secure`] (strict 0600).
pub fn atomic_write_user(target: &Path, data: &[u8]) -> io::Result<()> {
    atomic_write_user_parts(target, &[data])
}

/// [`atomic_write_user`] for a file made of several buffers written in order, so a
/// large export need not be copied into one buffer first.
pub fn atomic_write_user_parts(target: &Path, parts: &[&[u8]]) -> io::Result<()> {
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let dir = SecureDir::open_user_dir(parent)?;
    atomic_write_parts_in(&dir, target, parts, 0o644)
}

/// Atomically creates a user file only when no entry currently exists at `target`.
/// Returns `io::ErrorKind::AlreadyExists` if any file, symlink (including dangling),
/// or other directory entry already exists at `target`, leaving it untouched.
pub fn atomic_write_user_if_absent(target: &Path, data: &[u8]) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::FromRawFd;

    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let dir = SecureDir::open_user_dir(parent)?;

    let filename_bytes = target
        .file_name()
        .map(OsStrExt::as_bytes)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid target filename"))?;
    let c_dest_name = CString::new(filename_bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let (mut stage_file, c_stage_name) =
        dir.open_staging_file_bytes_with_mode(".tmp_atomic", filename_bytes, 0o644)?;
    // Keep active = true so the staging link is always unlinked whether linkat succeeds or fails.
    let guard = SecureDirCleanupGuard {
        secure_dir: &dir,
        filename: c_stage_name.clone(),
        active: true,
    };

    stage_file.write_all(data)?;
    stage_file.sync_all()?;
    drop(stage_file);

    // SAFETY: dir.fd is an open directory FD and both names are valid NUL-terminated CStrings.
    // linkat never overwrites an existing directory entry (fails with EEXIST even for symlinks).
    let rc = unsafe { libc::linkat(dir.fd, c_stage_name.as_ptr(), dir.fd, c_dest_name.as_ptr(), 0) };
    if rc == 0 {
        return Ok(());
    }

    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EEXIST) => Err(io::Error::new(io::ErrorKind::AlreadyExists, err)),
        // Filesystems without hard-link support (e.g. FAT32/exFAT photo cards): fall back to
        // O_CREAT | O_EXCL | O_NOFOLLOW, which still guarantees no overwrite and no symlink follow.
        Some(libc::EPERM | libc::EOPNOTSUPP | libc::ENOSYS | libc::EXDEV) => {
            drop(guard);
            // SAFETY: dir.fd is an open directory FD and c_dest_name is a valid CString.
            let fd = unsafe {
                libc::openat(
                    dir.fd,
                    c_dest_name.as_ptr(),
                    libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    0o644 as libc::c_uint,
                )
            };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd was just opened exclusively by openat above.
            let mut file = unsafe { fs::File::from_raw_fd(fd) };
            let mut dest_guard = SecureDirCleanupGuard {
                secure_dir: &dir,
                filename: c_dest_name,
                active: true,
            };
            file.write_all(data)?;
            file.sync_all()?;
            dest_guard.active = false;
            Ok(())
        }
        _ => Err(err),
    }
}

fn atomic_write_parts_in(
    secure_dir: &SecureDir,
    target: &Path,
    parts: &[&[u8]],
    mode: libc::mode_t,
) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let filename_bytes = target
        .file_name()
        .map(OsStrExt::as_bytes)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid target filename"))?;

    let c_dest_name = CString::new(filename_bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let (mut stage_file, c_stage_name) =
        secure_dir.open_staging_file_bytes_with_mode(".tmp_atomic", filename_bytes, mode)?;
    let mut guard = SecureDirCleanupGuard {
        secure_dir,
        filename: c_stage_name.clone(),
        active: true,
    };

    for part in parts {
        stage_file.write_all(part)?;
    }
    stage_file.sync_all()?;

    secure_dir.rename_file(&c_stage_name, &c_dest_name)?;
    guard.active = false;
    Ok(())
}

/// Streams child process stdout directly to a file descriptor, enforcing a hard byte limit and deadline.
/// Uses `libc::poll()` to drain both stdout and stderr to EOF before reaping the child and defusing the
/// process-group guard; if `max_bytes` is exceeded or timeout occurs, the process group is reaped.
pub fn run_bounded_command_stream_to_file(
    mut cmd: Command,
    target_file: &mut fs::File,
    timeout: Duration,
    max_bytes: usize,
) -> io::Result<usize> {
    use std::os::unix::io::AsRawFd;

    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn()?;
    let guard = ProcessGroupGuard::new(&mut child);
    let deadline = Instant::now() + timeout;

    let mut stdout = guard.child.stdout.take();
    let mut stderr = guard.child.stderr.take();

    if let Some(ref p) = stdout {
        set_nonblocking(p.as_raw_fd());
    }
    if let Some(ref p) = stderr {
        set_nonblocking(p.as_raw_fd());
    }

    let mut total_written = 0usize;
    let mut chunk = [0u8; 8192];
    let mut err_chunk = [0u8; 4096];
    let mut stderr_buf = Vec::new();

    while stdout.is_some() || stderr.is_some() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Command exceeded monotonic deadline",
            ));
        }

        let mut pollfds = [libc::pollfd { fd: -1, events: 0, revents: 0 }; 2];
        let mut nfds = 0usize;
        let mut stdout_idx = None;
        let mut stderr_idx = None;

        if let Some(ref p) = stdout {
            stdout_idx = Some(nfds);
            pollfds[nfds] = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            nfds += 1;
        }
        if let Some(ref p) = stderr {
            stderr_idx = Some(nfds);
            pollfds[nfds] = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            nfds += 1;
        }

        let timeout_ms = remaining.as_millis().clamp(1, 50) as libc::c_int;
        // SAFETY: pollfds holds nfds valid open pipe descriptors for the duration of the call.
        let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), nfds as libc::nfds_t, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if rc == 0 {
            continue;
        }

        if let Some(i) = stdout_idx
            && pollfds[i].revents != 0
            && let Some(ref mut pipe) = stdout
        {
            let mut eof = false;
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        if total_written.saturating_add(n) > max_bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::OutOfMemory,
                                format!("Output exceeded maximum allowed size of {} bytes", max_bytes),
                            ));
                        }
                        target_file.write_all(&chunk[..n])?;
                        total_written += n;
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if eof {
                stdout = None;
            }
        }

        if let Some(i) = stderr_idx
            && pollfds[i].revents != 0
            && let Some(ref mut pipe) = stderr
        {
            let mut eof = false;
            loop {
                match pipe.read(&mut err_chunk) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        // Drain all stderr to EOF while keeping captured diagnostics bounded.
                        let room = MAX_COMMAND_OUTPUT_BYTES.saturating_sub(stderr_buf.len());
                        if room > 0 {
                            stderr_buf.extend_from_slice(&err_chunk[..n.min(room)]);
                        }
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if eof {
                stderr = None;
            }
        }
    }

    let exit_code = loop {
        if let Some(status) = guard.child.try_wait()? {
            break status.code().unwrap_or(-1);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Command exceeded monotonic deadline",
            ));
        }
        thread::sleep(Duration::from_millis(5).min(remaining));
    };

    // Defuse immediately once try_wait() reaped the child so subsequent error returns
    // never signal a recycled PID.
    guard.defuse();

    if exit_code != 0 {
        return Err(io::Error::other(format!(
            "Command failed with exit code {}: {}",
            exit_code,
            String::from_utf8_lossy(&stderr_buf).trim()
        )));
    }

    target_file.sync_all()?;
    Ok(total_written)
}

/// Verifies an open file descriptor is a regular file, owned by current user, mode 0600, and within size limit
pub fn verify_secure_open_file(file: &fs::File, max_bytes: usize) -> io::Result<u64> {
    use std::os::unix::io::AsRawFd;

    // SAFETY: libc::stat is plain old data; fstat initializes it for the open file descriptor.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: file.as_raw_fd() is valid and stat is a valid mutable pointer.
    if unsafe { libc::fstat(file.as_raw_fd(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }

    // Must be regular file (S_IFREG)
    if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Target file is not a regular file",
        ));
    }

    // Must be owned by current user
    if stat.st_uid != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Target file is not owned by current user",
        ));
    }

    // Must be private (no group or others permissions: st_mode & 0o077 == 0)
    if (stat.st_mode & 0o077) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Target file permissions are not private (mode 0600 required)",
        ));
    }

    let size = stat.st_size;
    if size <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Target file is empty",
        ));
    }
    if (size as u64) > (max_bytes as u64) {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            format!("File size {} exceeds maximum allowed limit {}", size, max_bytes),
        ));
    }

    Ok(size as u64)
}

/// Sequence counter ensuring unique temporary file/directory names even under
/// concurrent threads in the same process.
static TEMP_GUARD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// RAII temporary file created exclusively (`openat` with `O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC`)
/// relative to a descriptor-bound [`SecureDir`], and automatically unlinked via `unlinkat` on drop
/// unless persisted via [`TempFileGuard::persist`].
pub struct TempFileGuard {
    dir: SecureDir,
    file_name: std::ffi::CString,
    path: std::path::PathBuf,
    armed: bool,
}

impl TempFileGuard {
    /// Creates a new uniquely named temporary file in `dir` with the requested Unix `mode`
    /// (`0o600` for private files, `0o644` for user-shareable files before atomic rename).
    pub fn create_in_dir(
        dir: &Path,
        prefix: &str,
        suffix: &str,
        mode: u32,
    ) -> io::Result<(Self, fs::File)> {
        use std::ffi::CString;
        use std::os::unix::io::{AsRawFd, FromRawFd};

        let sec_dir = if (mode & 0o077) == 0 {
            SecureDir::open_existing_hierarchy(dir)?
        } else {
            SecureDir::open_user_dir(dir)?
        };
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = TEMP_GUARD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!(".{prefix}-{pid}-{seq}{suffix}");
            let c_name = CString::new(name.as_str())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            // SAFETY: sec_dir.fd is an open directory FD and c_name is NUL-terminated.
            let fd = unsafe {
                libc::openat(
                    sec_dir.fd,
                    c_name.as_ptr(),
                    libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    mode as libc::mode_t,
                )
            };
            if fd >= 0 {
                // SAFETY: fd was just opened exclusively and belongs solely to file.
                let file = unsafe { fs::File::from_raw_fd(fd) };
                if (mode & 0o077) == 0 {
                    // SAFETY: file.as_raw_fd() is valid and owned by file.
                    if unsafe { libc::fchmod(file.as_raw_fd(), (mode & 0o777) as libc::mode_t) } != 0
                    {
                        let err = io::Error::last_os_error();
                        let _ = sec_dir.unlink_file(&c_name);
                        return Err(err);
                    }
                }
                let path = dir.join(&name);
                return Ok((
                    Self {
                        dir: sec_dir,
                        file_name: c_name,
                        path,
                        armed: true,
                    },
                    file,
                ));
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(err);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Failed to allocate a unique temporary file after 32 attempts",
        ))
    }

    /// Creates a private (`0600`) temporary file inside `dir` (verifying/creating `dir`
    /// with `ensure_secure_dir`), writes `content` to it, calls `sync_all()`, and returns the RAII guard.
    pub fn write_private(dir: &Path, prefix: &str, suffix: &str, content: &[u8]) -> io::Result<Self> {
        ensure_secure_dir(dir)?;
        let (guard, mut file) = Self::create_in_dir(dir, prefix, suffix, 0o600)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(guard)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Atomically renames this temporary file onto `dest` using `renameat` and disarms removal.
    pub fn persist(mut self, dest: &Path) -> io::Result<()> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let dest_parent = match dest.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let dest_name = dest
            .file_name()
            .map(OsStrExt::as_bytes)
            .filter(|b| !b.is_empty() && *b != b"." && *b != b".." && !b.contains(&b'/'))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid destination filename"))?;
        let c_dest = CString::new(dest_name)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let dest_dir = SecureDir::open_user_dir(dest_parent)?;
        // SAFETY: both directory FDs are open and both names are NUL-terminated.
        let ret = unsafe {
            libc::renameat(
                self.dir.fd,
                self.file_name.as_ptr(),
                dest_dir.fd,
                c_dest.as_ptr(),
            )
        };
        if ret != 0 {
            return Err(io::Error::last_os_error());
        }
        self.armed = false;
        Ok(())
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.dir.unlink_file(&self.file_name);
        }
    }
}

/// RAII private (`0700`) temporary directory created via `mkdirat` relative to a [`SecureDir`]
/// that removes itself recursively on drop.
pub struct TempDirGuard {
    path: std::path::PathBuf,
}

impl TempDirGuard {
    pub fn create_private(parent: &Path, prefix: &str) -> io::Result<Self> {
        use std::ffi::CString;

        ensure_secure_dir(parent)?;
        let sec_parent = SecureDir::open_existing_hierarchy(parent)?;
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = TEMP_GUARD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("{prefix}_{pid}_{seq}");
            let c_name = CString::new(name.as_str())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            // SAFETY: sec_parent.fd is an open directory FD and c_name is NUL-terminated.
            let ret = unsafe { libc::mkdirat(sec_parent.fd, c_name.as_ptr(), 0o700) };
            if ret == 0 {
                // Ensure strict 0700 regardless of process umask.
                // SAFETY: sec_parent.fd and c_name refer to the directory we just created.
                let dir_fd = unsafe {
                    libc::openat(
                        sec_parent.fd,
                        c_name.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    )
                };
                if dir_fd >= 0 {
                    // SAFETY: dir_fd is exclusively owned here and closed immediately after fchmod.
                    unsafe {
                        let _ = libc::fchmod(dir_fd, 0o700);
                        libc::close(dir_fd);
                    }
                }
                return Ok(Self { path: parent.join(name) });
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(err);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Failed to allocate a unique temporary directory after 32 attempts",
        ))
    }

    /// Creates a private `0700` temporary directory inside a user-chosen folder (which may be a
    /// symlink or mount), without modifying the parent directory's permissions.
    pub fn create_private_in_user_dir(parent: &Path, prefix: &str) -> io::Result<Self> {
        use std::ffi::CString;

        let user_parent = SecureDir::open_user_dir(parent)?;
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = TEMP_GUARD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("{prefix}_{pid}_{seq}");
            let c_name = CString::new(name.as_str())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            // SAFETY: user_parent.fd is an open directory FD and c_name is NUL-terminated.
            let ret = unsafe { libc::mkdirat(user_parent.fd, c_name.as_ptr(), 0o700) };
            if ret == 0 {
                // SAFETY: user_parent.fd and c_name refer to the directory we just created.
                let dir_fd = unsafe {
                    libc::openat(
                        user_parent.fd,
                        c_name.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    )
                };
                if dir_fd >= 0 {
                    // SAFETY: dir_fd is exclusively owned here and closed immediately after fchmod.
                    unsafe {
                        let _ = libc::fchmod(dir_fd, 0o700);
                        libc::close(dir_fd);
                    }
                }
                return Ok(Self { path: parent.join(name) });
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(err);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Failed to allocate a unique temporary directory after 32 attempts",
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Returns a secure user preview directory with strict 0700 permissions and UID ownership verification.
/// Prefers `$XDG_RUNTIME_DIR/omastudio` when set and valid, then `/dev/shm/omastudio-<uid>`,
/// falling back to `$XDG_CACHE_HOME/omastudio`.
pub fn get_secure_preview_dir() -> std::path::PathBuf {
    use std::os::unix::fs::MetadataExt;
    let uid = current_uid();
    if let Some(rt_raw) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_path = std::path::PathBuf::from(rt_raw);
        if rt_path.is_absolute()
            && !rt_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            && rt_path.is_dir()
        {
            let user_rt = rt_path.join("omastudio");
            if ensure_secure_dir(&user_rt).is_ok()
                && let Ok(meta) = fs::symlink_metadata(&user_rt)
                && meta.file_type().is_dir()
                && !meta.file_type().is_symlink()
                && meta.uid() == uid
            {
                return user_rt;
            }
        }
    }
    let shm_dir = Path::new("/dev/shm");
    if shm_dir.exists() && shm_dir.is_dir() {
        let user_shm = std::path::PathBuf::from(format!("/dev/shm/omastudio-{}", uid));
        if ensure_secure_dir(&user_shm).is_ok()
            && let Ok(meta) = fs::symlink_metadata(&user_shm)
            && meta.file_type().is_dir() && !meta.file_type().is_symlink() && meta.uid() == uid
        {
            return user_shm;
        }
    }
    let cache_dir = crate::paths::app_cache_dir();
    let _ = ensure_secure_dir(&cache_dir);
    cache_dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_dir_allows_symlinked_trusted_root_but_rejects_app_subtree_symlink() {
        let base = std::path::PathBuf::from(format!("/tmp/omastudio_secdir_prefix_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real_xdg = base.join("real_cache");
        let link_xdg = base.join("link_cache");
        fs::create_dir_all(&real_xdg).unwrap();
        std::os::unix::fs::symlink(&real_xdg, &link_xdg).unwrap();

        let target = link_xdg.join("omastudio/cloud");
        let (prefix, suffix) = split_trusted_prefix_from(&target, &[link_xdg.clone(), std::path::PathBuf::from("/tmp")]);
        assert_eq!(prefix.as_deref(), Some(fs::canonicalize(&real_xdg).unwrap().as_path()));
        assert_eq!(suffix, Path::new("omastudio/cloud"));

        let opened = SecureDir::open_or_create_with_roots(&target, &[link_xdg.clone(), std::path::PathBuf::from("/tmp")])
            .expect("symlinked trusted XDG base prefix must succeed");
        drop(opened);
        assert!(real_xdg.join("omastudio/cloud").is_dir());

        // A symlink inside the application subtree below the trusted root must still be rejected.
        let evil_real = base.join("evil_real");
        fs::create_dir_all(&evil_real).unwrap();
        let evil_link = real_xdg.join("omastudio/evil_link");
        std::os::unix::fs::symlink(&evil_real, &evil_link).unwrap();
        let evil_target = link_xdg.join("omastudio/evil_link/sub");
        assert!(
            SecureDir::open_or_create_with_roots(&evil_target, &[link_xdg.clone(), std::path::PathBuf::from("/tmp")]).is_err(),
            "symlink inside application subtree must still be rejected by O_NOFOLLOW"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn temp_file_guard_unlinks_on_drop_and_persists_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::path::PathBuf::from(format!("/tmp/omastudio_temp_guard_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let ephemeral_path = {
            let guard = TempFileGuard::write_private(&base, "ephemeral", ".json", b"{\"ok\":true}").unwrap();
            let p = guard.path().to_path_buf();
            assert!(p.exists());
            let mode = fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            p
        };
        assert!(!ephemeral_path.exists(), "TempFileGuard must unlink file on drop");

        let dest = base.join("final.dat");
        let (guard, mut f) = TempFileGuard::create_in_dir(&base, "persist", ".tmp", 0o644).unwrap();
        let tmp_path = guard.path().to_path_buf();
        f.write_all(b"payload").unwrap();
        drop(f);
        guard.persist(&dest).unwrap();
        assert!(!tmp_path.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"payload");

        let dir_path = {
            let d = TempDirGuard::create_private(&base, "work").unwrap();
            fs::write(d.path().join("inner.txt"), b"x").unwrap();
            d.path().to_path_buf()
        };
        assert!(!dir_path.exists(), "TempDirGuard must clean up directory on drop");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn whitelisted_env_vars_includes_xdg_state_home() {
        assert!(WHITELISTED_ENV_VARS.contains(&"XDG_STATE_HOME"));
    }

    #[test]
    fn read_secure_file_rejects_fifo_without_blocking() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let base = std::path::PathBuf::from(format!(
            "/tmp/omastudio_sec_fifo_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let fifo_path = base.join("pipe.json");
        let c_fifo = CString::new(fifo_path.as_os_str().as_bytes()).unwrap();
        // SAFETY: c_fifo is a valid NUL-terminated path inside our unique temp dir.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

        let err = read_secure_file(&fifo_path, 4096)
            .expect_err("FIFO must be rejected immediately without hanging");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        // Verify regular files still read normally with O_NONBLOCK
        let reg_path = base.join("ok.txt");
        fs::write(&reg_path, b"hello").unwrap();
        assert_eq!(read_secure_file(&reg_path, 4096).unwrap(), b"hello");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn y03_subprocess_stdin_defaults_to_dev_null_and_explicit_stdin_still_works() {
        // 1. secure_command() itself defaults stdin to /dev/null even when spawned directly.
        let mut direct = secure_command("sh");
        direct.args(["-c", "readlink /proc/self/fd/0"]);
        let direct_out = direct.output().expect("spawn direct sh");
        assert!(direct_out.status.success());
        assert_eq!(String::from_utf8_lossy(&direct_out.stdout).trim(), "/dev/null");

        // 2. Raw Command::new (not secure_command) passed to run_bounded_command_with_stdin(..., None)
        let mut raw_none = Command::new("sh");
        raw_none.args(["-c", "readlink /proc/self/fd/0"]);
        let (code, out, _) =
            run_bounded_command_with_stdin(raw_none, Duration::from_secs(5), None).unwrap();
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out).trim(), "/dev/null");

        // 3. Raw Command::new passed to run_bounded_command_streaming
        let mut raw_stream = Command::new("sh");
        raw_stream.args(["-c", "readlink /proc/self/fd/0"]);
        let mut lines = Vec::new();
        let (code, out, _) =
            run_bounded_command_streaming(raw_stream, Duration::from_secs(5), &mut |line| {
                lines.push(line.to_string());
            })
            .unwrap();
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out).trim(), "/dev/null");

        // 4. Raw Command::new passed to run_bounded_command_stream_to_file
        let base = std::path::PathBuf::from(format!(
            "/tmp/omastudio_y03_stream_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let out_path = base.join("fd0.txt");
        let mut out_file = fs::File::create(&out_path).unwrap();
        let mut raw_file = Command::new("sh");
        raw_file.args(["-c", "readlink /proc/self/fd/0"]);
        let written =
            run_bounded_command_stream_to_file(raw_file, &mut out_file, Duration::from_secs(5), 4096)
                .unwrap();
        assert!(written > 0);
        drop(out_file);
        assert_eq!(fs::read_to_string(&out_path).unwrap().trim(), "/dev/null");
        let _ = fs::remove_dir_all(&base);

        // 5. Explicit Some(b"ping") overrides Stdio::null() and feeds child stdin
        let (code, out, _) = run_bounded_command_with_stdin(
            secure_command("cat"),
            Duration::from_secs(5),
            Some(b"ping"),
        )
        .unwrap();
        assert_eq!(code, 0);
        assert_eq!(out, b"ping");

        // 6. Explicit Some(b"") yields immediate EOF and exits 0
        let (code, out, _) = run_bounded_command_with_stdin(
            secure_command("cat"),
            Duration::from_secs(5),
            Some(b""),
        )
        .unwrap();
        assert_eq!(code, 0);
        assert!(out.is_empty());
    }

    #[test]
    fn d11_open_existing_hierarchy_and_read_owned_file_and_ensure_secure_dir() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let base = std::path::PathBuf::from(format!(
            "/tmp/omastudio_d11_secdir_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // 1. open_existing_hierarchy returns NotFound and NEVER creates missing dirs
        let missing = base.join("does_not_exist/sub");
        let err = SecureDir::open_existing_hierarchy(&missing).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!base.join("does_not_exist").exists());

        // 2. Empty path & '..' rejected; '/' succeeds
        assert_eq!(
            SecureDir::open_existing_hierarchy(Path::new("")).err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            SecureDir::open_existing_hierarchy(&base.join("../escape"))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(SecureDir::open_existing_hierarchy(Path::new("/")).is_ok());

        // 3. Intermediate symlink rejected with ELOOP or ENOTDIR per POSIX openat(O_DIRECTORY|O_NOFOLLOW) (never NotFound)
        let real_sub = base.join("real_sub");
        fs::create_dir_all(&real_sub).unwrap();
        let sym_sub = base.join("sym_sub");
        std::os::unix::fs::symlink(&real_sub, &sym_sub).unwrap();
        let sym_err = SecureDir::open_existing_hierarchy(&sym_sub).err().unwrap();
        assert_ne!(sym_err.kind(), io::ErrorKind::NotFound);
        assert!(
            matches!(sym_err.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)),
            "expected ELOOP or ENOTDIR, got {sym_err:?}"
        );

        // 4. open_existing_with_roots allows symlinked trusted base root, rejects app-subtree symlink,
        //    and does not create missing subdirs
        let real_root = base.join("real_root");
        let link_root = base.join("link_root");
        fs::create_dir_all(real_root.join("app")).unwrap();
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();
        let roots = [link_root.clone(), std::path::PathBuf::from("/tmp")];
        assert!(SecureDir::open_existing_with_roots(&link_root.join("app"), &roots).is_ok());
        assert_eq!(
            SecureDir::open_existing_with_roots(&link_root.join("app/missing"), &roots)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert!(!real_root.join("app/missing").exists());
        std::os::unix::fs::symlink(&real_sub, real_root.join("app/link_in_app")).unwrap();
        let app_sym_err = SecureDir::open_existing_with_roots(&link_root.join("app/link_in_app"), &roots)
            .err()
            .unwrap();
        assert_ne!(app_sym_err.kind(), io::ErrorKind::NotFound);
        assert!(
            matches!(app_sym_err.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)),
            "expected ELOOP or ENOTDIR, got {app_sym_err:?}"
        );

        // 5. read_owned_file accepts 0600, 0640, 0644 own files; rejects symlink, FIFO, dir,
        //    oversized, invalid component names, and foreign UID
        let sec = SecureDir::open_existing_hierarchy(&real_sub).unwrap();
        for (fname, mode) in [("k600", 0o600), ("k640", 0o640), ("k644", 0o644)] {
            let p = real_sub.join(fname);
            fs::write(&p, b"secret-key").unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
            let c_name = CString::new(fname).unwrap();
            assert_eq!(sec.read_owned_file(&c_name, 64).unwrap(), b"secret-key");
        }

        // Leaf symlink
        std::os::unix::fs::symlink(real_sub.join("k600"), real_sub.join("sym_leaf")).unwrap();
        assert_eq!(
            sec.read_owned_file(c"sym_leaf", 64).err().unwrap().raw_os_error(),
            Some(libc::ELOOP)
        );

        // FIFO (must not block)
        let fifo = real_sub.join("fifo_leaf");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(
            sec.read_owned_file(c"fifo_leaf", 64).err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );

        // Subdirectory
        fs::create_dir(real_sub.join("subdir")).unwrap();
        assert_eq!(
            sec.read_owned_file(c"subdir", 64).err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );

        // Oversized
        fs::write(real_sub.join("big"), vec![b'x'; 65]).unwrap();
        assert_eq!(
            sec.read_owned_file(c"big", 64).err().unwrap().kind(),
            io::ErrorKind::OutOfMemory
        );

        // Invalid component names
        for bad in [c"", c".", c"..", c"sub/a"] {
            assert_eq!(
                sec.read_owned_file(bad, 64).err().unwrap().kind(),
                io::ErrorKind::InvalidInput
            );
        }

        // 6. ensure_secure_dir tightens own 0755 -> 0700 and rejects foreign-owned dir when non-root
        let loose = base.join("loose_dir");
        fs::create_dir(&loose).unwrap();
        fs::set_permissions(&loose, fs::Permissions::from_mode(0o755)).unwrap();
        ensure_secure_dir(&loose).unwrap();
        assert_eq!(fs::symlink_metadata(&loose).unwrap().permissions().mode() & 0o777, 0o700);

        if current_uid() != 0 {
            let etc = SecureDir::open_existing_hierarchy(Path::new("/etc")).unwrap();
            assert_eq!(
                etc.read_owned_file(c"hosts", 65536).err().unwrap().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                ensure_secure_dir(Path::new("/tmp")).err().unwrap().kind(),
                io::ErrorKind::PermissionDenied
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn d15_staging_names_bounded_to_name_max_and_non_utf8_atomic_writes_succeed() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        // 1. Unit-test build_staging_name_bytes boundaries
        for len in [220usize, 230, 240, 254, 255] {
            let ascii_suffix = vec![b'a'; len];
            let n1 = build_staging_name_bytes(".tmp_atomic", 12345, 1, &ascii_suffix).unwrap();
            let n2 = build_staging_name_bytes(".tmp_atomic", 12345, 2, &ascii_suffix).unwrap();
            assert!(n1.as_bytes().len() <= LINUX_NAME_MAX, "len={len} produced {}B", n1.as_bytes().len());
            assert!(n2.as_bytes().len() <= LINUX_NAME_MAX);
            assert_ne!(n1, n2, "different seq must yield distinct staging names");

            let mut non_utf8 = vec![0xffu8; len];
            non_utf8[len - 4..].copy_from_slice(b".jpg");
            let nu = build_staging_name_bytes(".tmp_atomic", 12345, 3, &non_utf8).unwrap();
            assert!(nu.as_bytes().len() <= LINUX_NAME_MAX);
        }

        // Extreme 250-byte prefix
        let long_prefix = "p".repeat(250);
        let lp = build_staging_name_bytes(&long_prefix, 12345, 7, b"file.jpg").unwrap();
        assert!(lp.as_bytes().len() <= LINUX_NAME_MAX);

        // Reject NUL and '/'
        assert_eq!(
            build_staging_name_bytes(".tmp", 1, 1, b"bad/name").err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            build_staging_name_bytes(".tmp", 1, 1, b"bad\0name").err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            build_staging_name_bytes("bad/pre", 1, 1, b"ok").err().unwrap().kind(),
            io::ErrorKind::InvalidInput
        );

        // 2. Live atomic_write_user & atomic_write_secure on 240B, 255B, and non-UTF-8 filenames
        let base = std::path::PathBuf::from(format!(
            "/tmp/omastudio_d15_atomic_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let name_240 = format!("{}.jpg", "x".repeat(236));
        assert_eq!(name_240.len(), 240);
        let name_255 = format!("{}.jpg", "y".repeat(251));
        assert_eq!(name_255.len(), 255);
        let short_non_utf8 = OsString::from_vec(b"img_\xff\xfe.jpg".to_vec());
        let mut long_non_utf8_bytes = vec![b'z'; 249];
        long_non_utf8_bytes.extend_from_slice(b"\xff\xfe.jpg");
        assert_eq!(long_non_utf8_bytes.len(), 255);
        let long_non_utf8 = OsString::from_vec(long_non_utf8_bytes);

        for (idx, fname) in [
            OsString::from(name_240),
            OsString::from(name_255),
            short_non_utf8,
            long_non_utf8,
        ]
        .into_iter()
        .enumerate()
        {
            let target_user = base.join(&fname);
            let payload_user = format!("user-payload-{idx}").into_bytes();
            atomic_write_user(&target_user, &payload_user).expect("atomic_write_user must succeed");
            assert_eq!(fs::read(&target_user).unwrap(), payload_user);

            let sec_dir = base.join("sec");
            let target_sec = sec_dir.join(&fname);
            let payload_sec = format!("sec-payload-{idx}").into_bytes();
            atomic_write_secure(&target_sec, &payload_sec)
                .expect("atomic_write_secure must succeed");
            assert_eq!(fs::read(&target_sec).unwrap(), payload_sec);
        }

        // Ensure zero leftover .tmp_atomic_* staging files remain
        for dir in [&base, &base.join("sec")] {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let raw = entry.file_name();
                let bytes = std::os::unix::ffi::OsStrExt::as_bytes(raw.as_os_str());
                assert!(
                    !bytes.starts_with(b".tmp_atomic"),
                    "leftover staging file found: {:?}",
                    raw
                );
            }
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn atomic_write_user_if_absent_preserves_existing_file_and_symlink() {
        use std::os::unix::fs::symlink;

        let base = std::env::temp_dir().join(format!("omastudio_write_if_absent_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let target = base.join("edit.omastudio");
        atomic_write_user_if_absent(&target, b"first").expect("creating absent file must succeed");
        assert_eq!(fs::read(&target).unwrap(), b"first");

        let err = atomic_write_user_if_absent(&target, b"second")
            .expect_err("existing file must not be overwritten");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"first");

        let dangling = base.join("link.omastudio");
        let missing = base.join("missing.omastudio");
        symlink(&missing, &dangling).unwrap();
        let link_err = atomic_write_user_if_absent(&dangling, b"overwrite")
            .expect_err("dangling symlink must not be replaced");
        assert_eq!(link_err.kind(), io::ErrorKind::AlreadyExists);
        assert!(fs::symlink_metadata(&dangling).unwrap().file_type().is_symlink());
        assert!(!missing.exists());

        for entry in fs::read_dir(&base).unwrap() {
            let name = entry.unwrap().file_name();
            assert!(
                !name.to_string_lossy().starts_with(".tmp_atomic"),
                "leftover staging file found: {:?}",
                name
            );
        }

        let _ = fs::remove_dir_all(&base);
    }
}


