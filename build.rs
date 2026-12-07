use std::env;

#[path = "src/raw/libraw_version.rs"]
mod libraw_version;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/raw/libraw_shim.c");
    println!("cargo:rerun-if-changed=src/raw/libraw_shim.h");
    println!("cargo:rerun-if-changed=src/raw/libraw_version.rs");

    println!("cargo:rerun-if-env-changed=OMASTUDIO_ALLOW_LEGACY_LIBRAW");
    println!("cargo:rerun-if-env-changed=OMASTUDIO_ALLOW_NON_REENTRANT_LIBRAW");

    // LibRaw >= 0.22 is required on Omarchy / Arch Linux (and track 0.22.4+ for CVE-2026-135177,
    // `pentax_4shot_load_raw` OOB read). Set OMASTUDIO_ALLOW_LEGACY_LIBRAW=1 only on older LTS
    // development hosts that still ship 0.20/0.21.
    let allow_legacy = libraw_version::env_flag_enabled(env::var("OMASTUDIO_ALLOW_LEGACY_LIBRAW").ok().as_deref());
    let allow_non_reentrant =
        libraw_version::env_flag_enabled(env::var("OMASTUDIO_ALLOW_NON_REENTRANT_LIBRAW").ok().as_deref());
    let min_libraw = libraw_version::min_libraw_version(allow_legacy);

    let (lib, is_reentrant) = match pkg_config::Config::new()
        .atleast_version(min_libraw)
        .cargo_metadata(false)
        .probe("libraw_r")
    {
        Ok(l) => (l, true),
        Err(err_r) if allow_non_reentrant => {
            let l = pkg_config::Config::new()
                .atleast_version(min_libraw)
                .cargo_metadata(false)
                .probe("libraw")
                .unwrap_or_else(|e| {
                    panic!(
                        "libraw_r / libraw development files (>= {min_libraw}) required: \
                         libraw_r failed ({err_r}); non-reentrant libraw failed ({e}) \
                         (on older LTS hosts with LibRaw 0.21, set OMASTUDIO_ALLOW_LEGACY_LIBRAW=1)"
                    )
                });
            (l, false)
        }
        Err(err_r) => {
            panic!(
                "re-entrant libraw_r development files (>= {min_libraw}) required: {err_r} \
                 (on older LTS hosts with LibRaw 0.21, set OMASTUDIO_ALLOW_LEGACY_LIBRAW=1; \
                 to opt into non-reentrant libraw explicitly, set OMASTUDIO_ALLOW_NON_REENTRANT_LIBRAW=1)"
            );
        }
    };

    let decision = libraw_version::evaluate_libraw_selection(
        &lib.version,
        is_reentrant,
        allow_non_reentrant,
        allow_legacy,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for warning in decision.warnings {
        println!("cargo:warning={warning}");
    }

    let mut build = cc::Build::new();
    build.file("src/raw/libraw_shim.c");
    build.include("src/raw");

    for inc in &lib.include_paths {
        build.include(inc);
    }

    build.compile("omaraw_shim");

    let out_dir = env::var("OUT_DIR").unwrap();
    println!("cargo:rustc-link-search=native={}", out_dir);
    for dir in &lib.link_paths {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    println!("cargo:rustc-link-lib=static=omaraw_shim");
    let mut has_stdcpp = false;
    for name in &lib.libs {
        if name == "stdc++" {
            has_stdcpp = true;
        }
        println!("cargo:rustc-link-lib={}", name);
    }
    if !has_stdcpp {
        println!("cargo:rustc-link-lib=stdc++");
    }

    let sqlite = pkg_config::Config::new()
        .atleast_version("3.35")
        .cargo_metadata(false)
        .probe("sqlite3")
        .expect("sqlite3 development files required (package: sqlite / libsqlite3-dev)");
    for dir in &sqlite.link_paths {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    for name in &sqlite.libs {
        println!("cargo:rustc-link-lib={}", name);
    }
}
