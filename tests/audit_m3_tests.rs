//! M3 integration tests: live `omastudio-engine` binary verification for `O-08` (race-free
//! `umask 0077`/`0022` export permissions), `O-13`/`O-14` (`--` option terminator & zero-flag
//! paths), `D-10` (strict CLI numeric/flag/endpoint validation), `D-11` (`0600` `ai-provider.json`),
//! and `D-15` (240/255-byte output filenames across all external-encoder export paths).

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(label: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "omastudio_m3_int_{}_{}_{}",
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
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine_cmd(tmp: &TempTestDir, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_omastudio-engine"));
    cmd.args(args)
        .env("HOME", tmp.path().join("home"))
        .env("XDG_CONFIG_HOME", tmp.path().join("xdg_config"))
        .env("XDG_DATA_HOME", tmp.path().join("xdg_data"))
        .env("XDG_CACHE_HOME", tmp.path().join("xdg_cache"))
        .env("XDG_STATE_HOME", tmp.path().join("xdg_state"));
    cmd
}

fn run_json(tmp: &TempTestDir, args: &[&str]) -> (Output, Value) {
    let output = engine_cmd(tmp, args).output().expect("spawn omastudio-engine");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last_line = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_else(|| panic!("empty stdout for args {args:?}; stderr={}", String::from_utf8_lossy(&output.stderr)));
    let parsed: Value = serde_json::from_str(last_line)
        .unwrap_or_else(|e| panic!("invalid JSON {last_line:?} for args {args:?}: {e}"));
    (output, parsed)
}

#[test]
fn o08_export_respects_process_umask_0077_and_0022_without_chmod_override() {
    let tmp = TempTestDir::new("o08_umask");
    std::fs::create_dir_all(tmp.path().join("home")).unwrap();

    let src = tmp.path().join("source.png");
    let img = image::RgbImage::from_fn(16, 8, |x, y| {
        image::Rgb([(x * 16) as u8, (y * 32) as u8, 200])
    });
    img.save(&src).unwrap();

    for (mask, expected_mode, sub) in [
        (0o077u32, 0o600u32, "out_0077"),
        (0o022u32, 0o644u32, "out_0022"),
    ] {
        let out_dir = tmp.path().join(sub);
        std::fs::create_dir_all(&out_dir).unwrap();
        let opts = serde_json::json!({
            "format": "png",
            "preserve_exif": false,
            "output_dir": out_dir.to_string_lossy(),
        })
        .to_string();

        let mut cmd = engine_cmd(
            &tmp,
            &["export", "--options", &opts, "--", &src.to_string_lossy()],
        );
        // SAFETY: libc::umask is async-signal-safe per POSIX signal-safety(7) and affects only the forked child.
        unsafe {
            cmd.pre_exec(move || {
                libc::umask(mask as libc::mode_t);
                Ok(())
            });
        }
        let output = cmd.output().expect("spawn omastudio-engine export");
        assert!(
            output.status.success(),
            "export failed under umask {mask:04o}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let json: Value = serde_json::from_str(stdout.trim()).expect("valid JSON envelope");
        assert_eq!(json["success"], true, "export JSON error: {json}");
        let exported_path = json["data"]["exported_path"]
            .as_str()
            .expect("data.exported_path string");
        let meta = std::fs::symlink_metadata(exported_path).expect("stat exported file");
        assert!(!meta.file_type().is_symlink());
        let mode = meta.permissions().mode() & 0o777;
        assert_eq!(
            mode, expected_mode,
            "umask {mask:04o}: expected exported mode {expected_mode:04o}, got {mode:04o} ({exported_path})"
        );
    }
}

#[test]
fn o13_o14_d10_d11_live_binary_cli_strict_validation_and_dashdash() {
    let tmp = TempTestDir::new("cli_live");
    std::fs::create_dir_all(tmp.path().join("home")).unwrap();

    // 1. render --split abc
    let (_, r1) = run_json(&tmp, &["render", "/nonexistent.raf", "--split", "abc"]);
    assert_eq!(r1["success"], false);
    assert!(r1["error"].as_str().unwrap_or("").contains("--split"), "{r1}");

    // 2. render --split 1.5
    let (_, r2) = run_json(&tmp, &["render", "/nonexistent.raf", "--split", "1.5"]);
    assert_eq!(r2["success"], false);
    assert!(r2["error"].as_str().unwrap_or("").contains("--split"), "{r2}");

    // 3. render --recpie {}
    let (_, r3) = run_json(&tmp, &["render", "/nonexistent.raf", "--recpie", "{}"]);
    assert_eq!(r3["success"], false);
    assert!(r3["error"].as_str().unwrap_or("").contains("Unknown option"), "{r3}");

    // 4. export --unknown 1
    let (_, r4) = run_json(&tmp, &["export", "/nonexistent.raf", "--unknown", "1"]);
    assert_eq!(r4["success"], false);
    assert!(r4["error"].as_str().unwrap_or("").contains("Unknown option"), "{r4}");

    // 5. catalog query --rating abc & --rating 6
    for bad in ["abc", "6"] {
        let (_, rc) = run_json(&tmp, &["catalog", "query", "--rating", bad]);
        assert_eq!(rc["success"], false);
        assert!(rc["error"].as_str().unwrap_or("").contains("--rating"), "{rc}");
    }

    // 6. catalog query --ratng 4
    let (_, r6) = run_json(&tmp, &["catalog", "query", "--ratng", "4"]);
    assert_eq!(r6["success"], false);
    assert!(r6["error"].as_str().unwrap_or("").contains("Unknown option"), "{r6}");

    // 7. bench --runs 0
    let (_, r7) = run_json(&tmp, &["bench", "--runs", "0"]);
    assert_eq!(r7["success"], false);
    assert!(r7["error"].as_str().unwrap_or("").contains("--runs"), "{r7}");

    // 8. medium-format lcc-create --crop 0
    let (_, r8) = run_json(&tmp, &["medium-format", "lcc-create", "/nonexistent.iiq", "--crop", "0"]);
    assert_eq!(r8["success"], false);
    assert!(r8["error"].as_str().unwrap_or("").contains("--crop"), "{r8}");

    // 9. ai use --endpoint http://example.com/v1 -> rejected BEFORE writing ai-provider.json
    let choice_file = tmp.path().join("xdg_config/omastudio/ai-provider.json");
    let (_, r9) = run_json(
        &tmp,
        &["ai", "use", "openai", "gpt-4o", "--endpoint", "http://example.com/v1"],
    );
    assert_eq!(r9["success"], false);
    assert!(r9["error"].as_str().unwrap_or("").contains("HTTPS"), "{r9}");
    assert!(
        !choice_file.exists(),
        "invalid --endpoint must NOT create ai-provider.json"
    );

    // 9b. Valid ai use writes ai-provider.json with 0600 permissions (D-11 live check)
    let (_, r9_ok) = run_json(
        &tmp,
        &[
            "ai",
            "use",
            "--endpoint",
            "https://api.openai.com/v1/chat/completions",
            "--",
            "openai",
            "gpt-4o",
        ],
    );
    assert_eq!(r9_ok["success"], true, "{r9_ok}");
    let choice_meta = std::fs::symlink_metadata(&choice_file).expect("ai-provider.json exists");
    assert_eq!(choice_meta.permissions().mode() & 0o777, 0o600);

    // 10. cloud connect gdrive --client-secret -> exit 1 & disallowed error
    let (out10, r10) = run_json(&tmp, &["cloud", "connect", "gdrive", "--client-secret"]);
    assert_eq!(out10.status.code(), Some(1));
    assert_eq!(r10["success"], false);
    assert!(r10["error"].as_str().unwrap_or("").contains("disallowed"), "{r10}");

    // 11. cloud list -- acc --Archive -> exit 1 due to unknown account 'acc', NOT dropped path / Usage
    let (out11, r11) = run_json(&tmp, &["cloud", "list", "--", "acc", "--Archive"]);
    assert_eq!(out11.status.code(), Some(1));
    assert_eq!(r11["success"], false);
    let err11 = r11["error"].as_str().unwrap_or("");
    assert!(!err11.contains("Usage:"), "path/account must not be dropped: {r11}");
    assert!(err11.contains("acc"), "expected unknown account error mentioning 'acc': {r11}");

    // 12. fuji-camera write-preset 0 /nonexistent.fp1 -> rejected BEFORE USB connect
    let (_, r12) = run_json(&tmp, &["fuji-camera", "write-preset", "0", "/nonexistent.fp1"]);
    assert_eq!(r12["success"], false);
    assert!(
        r12["error"].as_str().unwrap_or("").contains("Slot must be 1-7"),
        "{r12}"
    );
}

fn install_spy_script(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    std::fs::write(&path, body).expect("write spy encoder script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod 0755 spy encoder");
}

#[test]
fn d15_live_export_long_240_and_255_byte_filenames_across_external_encoders() {
    let tmp = TempTestDir::new("d15_long_export");
    std::fs::create_dir_all(tmp.path().join("home")).unwrap();

    let mock_bin = tmp.path().join("mock_bin");
    std::fs::create_dir_all(&mock_bin).unwrap();
    std::fs::set_permissions(&mock_bin, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Spy encoders verify compact (<= 64B), private (0600), non-empty temp inputs & compact stage paths.
    install_spy_script(
        &mock_bin,
        "cjxl",
        r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--" ]; then shift; break; fi
    shift
done
in_png="$1"
out_stage="$2"
test -f "$in_png" && test -s "$in_png"
in_base=$(basename -- "$in_png")
out_base=$(basename -- "$out_stage")
[ "${#in_base}" -le 64 ]
[ "${#out_base}" -le 64 ]
[ "$(stat -c '%a' -- "$in_png")" = "600" ]
printf 'MOCK_JXL_OK' > "$out_stage"
"#,
    );
    install_spy_script(
        &mock_bin,
        "avifenc",
        r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--" ]; then shift; break; fi
    shift
done
in_png="$1"
out_stage="$2"
test -f "$in_png" && test -s "$in_png"
in_base=$(basename -- "$in_png")
out_base=$(basename -- "$out_stage")
[ "${#in_base}" -le 64 ]
[ "${#out_base}" -le 64 ]
[ "$(stat -c '%a' -- "$in_png")" = "600" ]
printf 'MOCK_AVIF_OK' > "$out_stage"
"#,
    );
    install_spy_script(
        &mock_bin,
        "avifgainmaputil",
        r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--" ]; then shift; break; fi
    shift
done
sdr_png="$1"
hdr_png="$2"
out_stage="$3"
[ "$sdr_png" != "$hdr_png" ]
for f in "$sdr_png" "$hdr_png"; do
    test -f "$f" && test -s "$f"
    base=$(basename -- "$f")
    [ "${#base}" -le 64 ]
    [ "$(stat -c '%a' -- "$f")" = "600" ]
done
out_base=$(basename -- "$out_stage")
[ "${#out_base}" -le 64 ]
printf 'MOCK_AVIF_GAINMAP_OK' > "$out_stage"
"#,
    );
    install_spy_script(
        &mock_bin,
        "heif-enc",
        r#"#!/bin/sh
set -eu
out_stage=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) out_stage="$2"; shift 2 ;;
        --) shift; break ;;
        *) shift ;;
    esac
done
in_png="$1"
test -n "$out_stage"
test -f "$in_png" && test -s "$in_png"
in_base=$(basename -- "$in_png")
out_base=$(basename -- "$out_stage")
[ "${#in_base}" -le 64 ]
[ "${#out_base}" -le 64 ]
[ "$(stat -c '%a' -- "$in_png")" = "600" ]
printf 'MOCK_HEIC_OK' > "$out_stage"
"#,
    );
    install_spy_script(
        &mock_bin,
        "cwebp",
        r#"#!/bin/sh
set -eu
out_stage=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) out_stage="$2"; shift 2 ;;
        --) shift; break ;;
        *) shift ;;
    esac
done
in_png="$1"
test -n "$out_stage"
test -f "$in_png" && test -s "$in_png"
in_base=$(basename -- "$in_png")
out_base=$(basename -- "$out_stage")
[ "${#in_base}" -le 64 ]
[ "${#out_base}" -le 64 ]
[ "$(stat -c '%a' -- "$in_png")" = "600" ]
printf 'MOCK_WEBP_OK' > "$out_stage"
"#,
    );
    install_spy_script(
        &mock_bin,
        "ultrahdr_app",
        r#"#!/bin/sh
set -eu
hdr_raw=""
sdr_jpg=""
out_stage=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -p) hdr_raw="$2"; shift 2 ;;
        -i) sdr_jpg="$2"; shift 2 ;;
        -z) out_stage="$2"; shift 2 ;;
        -m|-w|-h|-a|-C|-c|-t|-Q) shift 2 ;;
        *) shift ;;
    esac
done
test -n "$hdr_raw" && test -n "$sdr_jpg" && test -n "$out_stage"
[ "$hdr_raw" != "$sdr_jpg" ]
for f in "$hdr_raw" "$sdr_jpg"; do
    test -f "$f" && test -s "$f"
    base=$(basename -- "$f")
    [ "${#base}" -le 64 ]
    [ "$(stat -c '%a' -- "$f")" = "600" ]
done
out_base=$(basename -- "$out_stage")
[ "${#out_base}" -le 64 ]
printf 'MOCK_ULTRAHDR_OK' > "$out_stage"
"#,
    );

    let img = image::RgbImage::from_fn(16, 12, |x, y| {
        image::Rgb([(x * 16) as u8, (y * 20) as u8, 180])
    });
    let stem_226 = "a".repeat(226);
    let stem_240 = "c".repeat(240);
    let stem_241 = "b".repeat(241);
    let src_226 = tmp.path().join(format!("{stem_226}.png"));
    let src_240 = tmp.path().join(format!("{stem_240}.png"));
    let src_241 = tmp.path().join(format!("{stem_241}.png"));
    img.save(&src_226).unwrap();
    img.save(&src_240).unwrap();
    img.save(&src_241).unwrap();

    let spy_path = format!("{}:/usr/bin:/bin", mock_bin.display());

    struct Case<'a> {
        label: &'a str,
        src: &'a Path,
        stem: &'a str,
        format: &'a str,
        ext: &'a str,
        quality: u32,
        hdr_mode: Value,
        expected_name_len: usize,
        expected_payload: &'a [u8],
    }

    let cases = [
        // 226B stem -> 240B/241B output names across all external-encoder formats
        Case {
            label: "jxl_sdr_240",
            src: &src_226,
            stem: &stem_226,
            format: "jxl",
            ext: "jxl",
            quality: 90,
            hdr_mode: serde_json::json!("sdr"),
            expected_name_len: 240,
            expected_payload: b"MOCK_JXL_OK",
        },
        Case {
            label: "avif_pq10_241",
            src: &src_226,
            stem: &stem_226,
            format: "avif",
            ext: "avif",
            quality: 90,
            hdr_mode: serde_json::json!("pq10"),
            expected_name_len: 241,
            expected_payload: b"MOCK_AVIF_OK",
        },
        Case {
            label: "avif_gainmap_241",
            src: &src_226,
            stem: &stem_226,
            format: "avif",
            ext: "avif",
            quality: 90,
            hdr_mode: serde_json::json!({"gain_map": {"headroom_stops": 2.0}}),
            expected_name_len: 241,
            expected_payload: b"MOCK_AVIF_GAINMAP_OK",
        },
        Case {
            label: "jpeg_ultrahdr_240",
            src: &src_226,
            stem: &stem_226,
            format: "jpeg",
            ext: "jpg",
            quality: 90,
            hdr_mode: serde_json::json!({"gain_map": {"headroom_stops": 2.0}}),
            expected_name_len: 240,
            expected_payload: b"MOCK_ULTRAHDR_OK",
        },
        Case {
            label: "heic_sdr_241",
            src: &src_226,
            stem: &stem_226,
            format: "heic",
            ext: "heic",
            quality: 90,
            hdr_mode: serde_json::json!("sdr"),
            expected_name_len: 241,
            expected_payload: b"MOCK_HEIC_OK",
        },
        Case {
            label: "webp_lossy_241",
            src: &src_226,
            stem: &stem_226,
            format: "webp",
            ext: "webp",
            quality: 90,
            hdr_mode: serde_json::json!("sdr"),
            expected_name_len: 241,
            expected_payload: b"MOCK_WEBP_OK",
        },
        // Exact Linux NAME_MAX (255B) destinations across TempPng (1x & 2x) and TempBytes (2x)
        Case {
            label: "jxl_sdr_255",
            src: &src_241,
            stem: &stem_241,
            format: "jxl",
            ext: "jxl",
            quality: 90,
            hdr_mode: serde_json::json!("sdr"),
            expected_name_len: 255,
            expected_payload: b"MOCK_JXL_OK",
        },
        Case {
            label: "avif_gainmap_255",
            src: &src_240,
            stem: &stem_240,
            format: "avif",
            ext: "avif",
            quality: 90,
            hdr_mode: serde_json::json!({"gain_map": {"headroom_stops": 2.0}}),
            expected_name_len: 255,
            expected_payload: b"MOCK_AVIF_GAINMAP_OK",
        },
        Case {
            label: "jpeg_ultrahdr_255",
            src: &src_241,
            stem: &stem_241,
            format: "jpeg",
            ext: "jpg",
            quality: 90,
            hdr_mode: serde_json::json!({"gain_map": {"headroom_stops": 2.0}}),
            expected_name_len: 255,
            expected_payload: b"MOCK_ULTRAHDR_OK",
        },
    ];

    for case in &cases {
        let out_dir = tmp.path().join(format!("out_{}", case.label));
        std::fs::create_dir_all(&out_dir).unwrap();

        let opts = serde_json::json!({
            "format": case.format,
            "quality": case.quality,
            "hdr_mode": case.hdr_mode,
            "preserve_exif": false,
            "output_dir": out_dir.to_string_lossy(),
        })
        .to_string();

        let mut cmd = engine_cmd(
            &tmp,
            &["export", "--options", &opts, "--", &case.src.to_string_lossy()],
        );
        cmd.env("PATH", &spy_path);
        let output = cmd.output().expect("spawn omastudio-engine export");
        assert!(
            output.status.success(),
            "case {} exited non-zero: stdout={} stderr={}",
            case.label,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let json: Value = serde_json::from_str(stdout.trim())
            .unwrap_or_else(|e| panic!("case {} invalid JSON {stdout:?}: {e}", case.label));
        assert_eq!(json["success"], true, "case {} failed: {json}", case.label);

        let expected_name = format!("{}_omastudio.{}", case.stem, case.ext);
        assert_eq!(expected_name.len(), case.expected_name_len, "case {} name len", case.label);
        let expected_dest = out_dir.join(&expected_name);
        assert_eq!(
            json["data"]["exported_path"].as_str(),
            Some(expected_dest.to_string_lossy().as_ref()),
            "case {} exported_path mismatch",
            case.label
        );
        let meta = std::fs::symlink_metadata(&expected_dest)
            .unwrap_or_else(|e| panic!("case {} missing output {}: {e}", case.label, expected_dest.display()));
        assert!(meta.file_type().is_file() && !meta.file_type().is_symlink());
        assert_eq!(
            std::fs::read(&expected_dest).unwrap(),
            case.expected_payload,
            "case {} output payload mismatch",
            case.label
        );

        let leftovers: Vec<String> = std::fs::read_dir(&out_dir)
            .unwrap()
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().to_string_lossy().into_owned();
                name.starts_with(".tmp_").then_some(name)
            })
            .collect();
        assert!(
            leftovers.is_empty(),
            "case {} left temporary files behind: {:?}",
            case.label,
            leftovers
        );
    }
}

#[test]
fn github_default_export_repo_must_be_private_at_connect_and_upload() {
    let tmp = TempTestDir::new("gh_private_upload");
    let fake_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let put_log = tmp.path().join("put.log");
    let state_file = tmp.path().join("repo_state.json");

    let fake_gh = fake_bin.join("gh");
    let script = format!(
        r#"#!/bin/sh
set -eu
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  exit 0
fi
if [ "$1" = "api" ] && [ "$2" = "user" ]; then
  printf 'alice\n'
  exit 0
fi
if [ "$1" = "api" ] && [ "$2" = "repos/alice/OmaStudio" ]; then
  cat "{state}"
  exit 0
fi
if [ "$1" = "api" ] && [ "$2" = "-X" ] && [ "$3" = "PUT" ]; then
  printf '%s\n' "$4" >> "{put_log}"
  exit 0
fi
if [ "$1" = "api" ]; then
  # Contents SHA lookup -> not found yet
  exit 1
fi
exit 1
"#,
        state = state_file.display(),
        put_log = put_log.display(),
    );
    std::fs::write(&fake_gh, script).unwrap();
    std::fs::set_permissions(&fake_gh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut path_env = fake_bin.to_string_lossy().into_owned();
    if let Ok(existing) = std::env::var("PATH") {
        path_env.push(':');
        path_env.push_str(&existing);
    }

    // 1. Existing public default repo must be rejected during connect.
    std::fs::write(
        &state_file,
        r#"{"private": false, "visibility": "public", "full_name": "alice/OmaStudio"}"#,
    )
    .unwrap();
    let connect_pub = engine_cmd(&tmp, &["cloud", "connect", "github"])
        .env("PATH", &path_env)
        .output()
        .expect("spawn cloud connect github (public)");
    assert!(
        !connect_pub.status.success(),
        "connect must fail when existing default repo is public: stdout={} stderr={}",
        String::from_utf8_lossy(&connect_pub.stdout),
        String::from_utf8_lossy(&connect_pub.stderr)
    );
    assert!(
        String::from_utf8_lossy(&connect_pub.stdout).contains("not private"),
        "expected 'not private' error on public connect, got: {}",
        String::from_utf8_lossy(&connect_pub.stdout)
    );

    // 2. Existing private default repo succeeds during connect.
    std::fs::write(
        &state_file,
        r#"{"private": true, "visibility": "private", "full_name": "alice/OmaStudio"}"#,
    )
    .unwrap();
    let connect_priv = engine_cmd(&tmp, &["cloud", "connect", "github"])
        .env("PATH", &path_env)
        .output()
        .expect("spawn cloud connect github (private)");
    assert!(
        connect_priv.status.success(),
        "connect should succeed on private default repo: stdout={} stderr={}",
        String::from_utf8_lossy(&connect_priv.stdout),
        String::from_utf8_lossy(&connect_priv.stderr)
    );

    let photo = tmp.path().join("shot.jpg");
    std::fs::write(&photo, b"fake-jpeg-bytes").unwrap();

    // 3. If the default repo later becomes public, upload MUST fail closed before any PUT.
    std::fs::write(
        &state_file,
        r#"{"private": false, "visibility": "public", "full_name": "alice/OmaStudio"}"#,
    )
    .unwrap();
    let upload_pub = engine_cmd(
        &tmp,
        &["cloud", "upload", "--", "github-1", &photo.to_string_lossy()],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn cloud upload (public)");
    assert!(
        !upload_pub.status.success(),
        "upload must fail when default repo turned public: stdout={}",
        String::from_utf8_lossy(&upload_pub.stdout)
    );
    assert!(
        String::from_utf8_lossy(&upload_pub.stdout).contains("not private"),
        "expected 'not private' upload error, got: {}",
        String::from_utf8_lossy(&upload_pub.stdout)
    );
    assert!(
        !put_log.exists(),
        "must never issue PUT when default repo is public"
    );

    // 4. Explicit --dir targeting the default repo is also checked and blocked when public.
    let upload_explicit_default = engine_cmd(
        &tmp,
        &[
            "cloud",
            "upload",
            "--dir",
            "Alice/omastudio/2026",
            "--",
            "github-1",
            &photo.to_string_lossy(),
        ],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn cloud upload explicit default (public)");
    assert!(!upload_explicit_default.status.success());
    assert!(!put_log.exists());

    // 5. Once private again, upload verifies visibility and performs PUT.
    std::fs::write(
        &state_file,
        r#"{"private": true, "visibility": "private", "full_name": "alice/OmaStudio"}"#,
    )
    .unwrap();
    let upload_priv = engine_cmd(
        &tmp,
        &["cloud", "upload", "--", "github-1", &photo.to_string_lossy()],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn cloud upload (private)");
    assert!(
        upload_priv.status.success(),
        "upload should succeed when default repo is private: stdout={} stderr={}",
        String::from_utf8_lossy(&upload_priv.stdout),
        String::from_utf8_lossy(&upload_priv.stderr)
    );
    let logged = std::fs::read_to_string(&put_log).expect("PUT should have been recorded");
    assert!(
        logged.contains("repos/alice/OmaStudio/contents/shot.jpg"),
        "unexpected PUT target: {logged}"
    );
}

#[test]
fn ai_followed_omarchy_local_to_cloud_requires_confirmation_before_sending_photo() {
    let tmp = TempTestDir::new("ai_local_to_cloud_gate");
    let defaults_dir = tmp.path().join("xdg_config/omarchy/defaults");
    std::fs::create_dir_all(&defaults_dir).unwrap();
    let agent_file = defaults_dir.join("agent");
    std::fs::write(&agent_file, "local\n").unwrap();

    // Spy claude binary that logs if ever executed and returns a valid Claude JSON envelope
    let fake_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let claude_log = tmp.path().join("claude_invoked.log");
    let fake_claude = fake_bin.join("claude");
    std::fs::write(
        &fake_claude,
        format!(
            "#!/bin/sh\necho invoked >> \"{}\"\ncat <<'EOF'\n{{\"is_error\":false,\"result\":\"{{\\\"exposure\\\":0.1,\\\"explanation\\\":\\\"ok\\\"}}\"}}\nEOF\n",
            claude_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut path_env = fake_bin.to_string_lossy().into_owned();
    if let Ok(existing) = std::env::var("PATH") {
        path_env.push(':');
        path_env.push_str(&existing);
    }

    // Create a minimal valid JPEG photo for ai edit
    let photo = tmp.path().join("sample.jpg");
    let img = image::RgbImage::from_pixel(4, 4, image::Rgb([128, 128, 128]));
    img.save(&photo).expect("save sample.jpg");

    // 1. User chooses `omarchy` while default agent is `local` -> baseline "local" is persisted
    let use_out = engine_cmd(&tmp, &["ai", "use", "--", "omarchy"])
        .env("PATH", &path_env)
        .output()
        .expect("spawn ai use omarchy");
    assert!(use_out.status.success());
    let use_json: Value = serde_json::from_slice(&use_out.stdout).expect("ai use JSON");
    assert_eq!(use_json["success"], true, "ai use omarchy failed: {use_json}");
    assert_eq!(use_json["data"]["provider"], "omarchy");
    assert_eq!(use_json["data"]["model"], "local");

    // 2. Omarchy's default agent changes from local -> claude
    std::fs::write(&agent_file, "claude\n").unwrap();

    // 3. Next `ai edit` MUST fail closed and MUST NOT invoke claude
    let edit_blocked = engine_cmd(
        &tmp,
        &[
            "ai",
            "edit",
            "--prompt",
            "warmer",
            "--",
            &photo.to_string_lossy(),
        ],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn blocked ai edit");
    let blocked_json: Value = serde_json::from_slice(&edit_blocked.stdout).expect("blocked JSON");
    assert_eq!(
        blocked_json["success"], false,
        "local-to-cloud switch must not send photo without confirmation: {blocked_json}"
    );
    assert!(
        blocked_json["error"]
            .as_str()
            .unwrap_or("")
            .contains("changed from local to claude"),
        "expected local-to-cloud confirmation error, got: {blocked_json}"
    );
    assert!(
        !claude_log.exists(),
        "claude binary must NOT be invoked when local-to-cloud switch is unconfirmed"
    );

    // 4. After explicit confirmation (`ai use -- omarchy claude`), `ai edit` succeeds
    let confirm_out = engine_cmd(&tmp, &["ai", "use", "--", "omarchy", "claude"])
        .env("PATH", &path_env)
        .output()
        .expect("spawn ai use omarchy claude");
    let confirm_json: Value = serde_json::from_slice(&confirm_out.stdout).expect("confirm JSON");
    assert_eq!(confirm_json["success"], true, "confirm failed: {confirm_json}");
    assert_eq!(confirm_json["data"]["model"], "claude");

    let edit_ok = engine_cmd(
        &tmp,
        &[
            "ai",
            "edit",
            "--provider",
            "omarchy",
            "--model",
            "claude",
            "--prompt",
            "warmer",
            "--",
            &photo.to_string_lossy(),
        ],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn confirmed ai edit");
    let ok_json: Value = serde_json::from_slice(&edit_ok.stdout).expect("ok JSON");
    assert_eq!(ok_json["success"], true, "confirmed ai edit failed: {ok_json}");
    assert!(claude_log.is_file(), "confirmed ai edit should invoke claude");

    // 5. Add a spy codex binary and switch defaults/agent from claude -> codex
    let codex_log = tmp.path().join("codex_invoked.log");
    let fake_codex = fake_bin.join("codex");
    std::fs::write(
        &fake_codex,
        format!("#!/bin/sh\necho invoked >> \"{}\"\nexit 1\n", codex_log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&agent_file, "codex\n").unwrap();

    // 5a. Resuming a claude-confirmed edit (--provider omarchy --model claude) MUST abort and never run codex
    let edit_stale_bound = engine_cmd(
        &tmp,
        &[
            "ai",
            "edit",
            "--provider",
            "omarchy",
            "--model",
            "claude",
            "--prompt",
            "warmer",
            "--",
            &photo.to_string_lossy(),
        ],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn stale-bound ai edit");
    let stale_json: Value = serde_json::from_slice(&edit_stale_bound.stdout).expect("stale JSON");
    assert_eq!(stale_json["success"], false, "stale bound edit must abort: {stale_json}");
    assert!(
        stale_json["error"]
            .as_str()
            .unwrap_or("")
            .contains("changed from claude to codex"),
        "expected claude->codex abort error, got: {stale_json}"
    );
    assert!(!codex_log.exists(), "codex must NOT be invoked on stale bound edit");

    // 5b. Even without --model, post-confirmation claude -> codex switch MUST abort without re-confirmation
    let edit_post_confirm_swap = engine_cmd(
        &tmp,
        &[
            "ai",
            "edit",
            "--prompt",
            "warmer",
            "--",
            &photo.to_string_lossy(),
        ],
    )
    .env("PATH", &path_env)
    .output()
    .expect("spawn post-confirm swapped ai edit");
    let swap_json: Value =
        serde_json::from_slice(&edit_post_confirm_swap.stdout).expect("swap JSON");
    assert_eq!(swap_json["success"], false, "post-confirm claude->codex must abort: {swap_json}");
    assert!(
        swap_json["error"]
            .as_str()
            .unwrap_or("")
            .contains("changed from claude to codex"),
        "expected post-confirm claude->codex error, got: {swap_json}"
    );
    assert!(!codex_log.exists(), "codex must NOT be invoked after unconfirmed claude->codex swap");
}


