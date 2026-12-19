#!/usr/bin/env python3
"""Check that every place that states OmaStudio's version agrees.

The version lives in Cargo.toml and app/Cargo.toml (the binaries and the
About dialog read it through CARGO_PKG_VERSION), Cargo.lock, PKGBUILD,
omarchy-plugin/manifest.json, docs/guide/en.md, site/index.html, and
site/app.js. CI runs this on every pull request.

With a tag (`check-version.py v3.2.0`, as the release workflow does) it also
checks that the tag names that version and that CHANGELOG.md has a section
for it, so a release can't go out with a stale version or empty notes.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$")


def toml_package_version(path: Path) -> str:
    in_package = False
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[package]"
        elif in_package:
            m = re.match(r'version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    raise SystemExit(f"{path.relative_to(ROOT)}: no [package] version")


def lock_version(name: str) -> str:
    text = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    m = re.search(r'name = "' + re.escape(name) + r'"\nversion = "([^"]+)"', text)
    if not m:
        raise SystemExit(f"Cargo.lock: no entry for {name}")
    return m.group(1)


def lock_versions(name: str) -> list[str]:
    text = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    return re.findall(r'name = "' + re.escape(name) + r'"\nversion = "([^"]+)"', text)


def check_cxx_lockstep() -> list[str]:
    """Ensure cxx (1.0.N) and cxx-gen (0.7.N) share the same patch version.

    Both cxxbridge-macro and cxx-gen encode CARGO_PKG_VERSION_PATCH into
    generated symbol names (`cxxbridge1$<patch>$`), so bumping `cxx` without
    `cxx-gen` (used by `cxx-qt-build` / `cxx-qt-gen`) causes link failures.
    """
    cxx_vers = lock_versions("cxx")
    cxx_gen_vers = lock_versions("cxx-gen")
    if len(cxx_vers) != 1 or len(cxx_gen_vers) != 1:
        return [
            (
                f"Cargo.lock: expected exactly 1 cxx and 1 cxx-gen entry, "
                f"found cxx={cxx_vers} and cxx-gen={cxx_gen_vers}"
            )
        ]
    cxx_ver, cxx_gen_ver = cxx_vers[0], cxx_gen_vers[0]
    cxx_parts = cxx_ver.split("-")[0].split("+")[0].split(".")
    cxx_gen_parts = cxx_gen_ver.split("-")[0].split("+")[0].split(".")
    if len(cxx_parts) < 3 or len(cxx_gen_parts) < 3 or cxx_parts[2] != cxx_gen_parts[2]:
        return [
            (
                f"Cargo.lock: cxx {cxx_ver} and cxx-gen {cxx_gen_ver} patch versions diverge "
                f"(update both together with `cargo update -p cxx -p cxx-gen`)"
            )
        ]
    return []


def pkgbuild_version() -> str:
    m = re.search(r"^pkgver=(\S+)$", (ROOT / "PKGBUILD").read_text(encoding="utf-8"), re.MULTILINE)
    if not m:
        raise SystemExit("PKGBUILD: no pkgver")
    return m.group(1)


def check_site_versions(root: Path, version: str, major_minor: str) -> list[str]:
    """Validate all 12 version references in site/index.html (6) and site/app.js (6)."""
    errors: list[str] = []

    index_text = (root / "site" / "index.html").read_text(encoding="utf-8")

    brand_versions = re.findall(r'<span\s+class="brand-version">v([^<]+)</span>', index_text)
    if len(brand_versions) != 1:
        errors.append(f"site/index.html: expected 1 brand-version badge, found {len(brand_versions)}")
    for found_ver in brand_versions:
        if found_ver != version:
            errors.append(f"site/index.html: brand-version v{found_ver} (Cargo.toml says v{version})")

    # Case-sensitive word boundary so HTML attributes like popover="auto" never match.
    ver_assignments = re.findall(r"""\bVER=(?:["'])?([^\s;'"<>]+)(?:["'])?""", index_text)
    if len(ver_assignments) < 2:
        errors.append(
            f"site/index.html: expected >= 2 'VER=' archive version assignments, found {len(ver_assignments)}"
        )
    for found_ver in ver_assignments:
        if found_ver != version:
            errors.append(f"site/index.html: VER={found_ver} (Cargo.toml says {version})")

    html_series = re.findall(r"\bOmaStudio\s+(\d+\.\d+(?:\.\d+)?)\b", index_text, re.IGNORECASE)
    if len(html_series) < 3:
        errors.append(
            f"site/index.html: expected >= 3 'OmaStudio MAJOR.MINOR' references, found {len(html_series)}"
        )
    for found_series in html_series:
        if found_series != major_minor:
            errors.append(f"site/index.html: OmaStudio {found_series} (Cargo.toml says {major_minor})")

    app_js_text = (root / "site" / "app.js").read_text(encoding="utf-8")
    js_series = re.findall(r"\bOmaStudio\s+(\d+\.\d+(?:\.\d+)?)\b", app_js_text, re.IGNORECASE)
    if len(js_series) < 6:
        errors.append(
            f"site/app.js: expected >= 6 'OmaStudio MAJOR.MINOR' references, found {len(js_series)}"
        )
    for found_series in js_series:
        if found_series != major_minor:
            errors.append(f"site/app.js: OmaStudio {found_series} (Cargo.toml says {major_minor})")

    return errors


def main() -> int:
    found = {
        "Cargo.toml": toml_package_version(ROOT / "Cargo.toml"),
        "app/Cargo.toml": toml_package_version(ROOT / "app" / "Cargo.toml"),
        "Cargo.lock (omastudio-engine)": lock_version("omastudio-engine"),
        "Cargo.lock (omastudio-app)": lock_version("omastudio-app"),
        "PKGBUILD": pkgbuild_version(),
        "omarchy-plugin/manifest.json": json.loads((ROOT / "omarchy-plugin" / "manifest.json").read_text(encoding="utf-8"))["version"],
    }
    version = found["Cargo.toml"]
    errors = [f"{where}: {v} (Cargo.toml says {version})" for where, v in found.items() if v != version]
    if not SEMVER.match(version):
        errors.append(f"Cargo.toml: {version} is not a semantic version (MAJOR.MINOR.PATCH)")

    changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    if not re.search(r"^## \[Unreleased\]", changelog, re.MULTILINE):
        errors.append("CHANGELOG.md: no '## [Unreleased]' section")

    major_minor = ".".join(version.split(".")[:2])
    guide_en = (ROOT / "docs" / "guide" / "en.md").read_text(encoding="utf-8")
    guide_match = re.search(r"OmaStudio\s+(\d+\.\d+)", guide_en)
    if not guide_match:
        errors.append("docs/guide/en.md: no 'OmaStudio MAJOR.MINOR' version reference")
    elif guide_match.group(1) != major_minor:
        errors.append(f"docs/guide/en.md: OmaStudio {guide_match.group(1)} (Cargo.toml says {major_minor})")

    errors.extend(check_site_versions(ROOT, version, major_minor))
    errors.extend(check_cxx_lockstep())

    for readme_name in ("README.md", "README.tr.md"):
        readme_text = (ROOT / readme_name).read_text(encoding="utf-8")
        for m_ver in re.findall(r"""\bVER=(?:["'])?([^\s;'"<>]+)(?:["'])?""", readme_text):
            if m_ver != version:
                errors.append(f"{readme_name}: VER={m_ver} (Cargo.toml says {version})")

    aur_pkgbuild = ROOT / "packaging" / "aur" / "omastudio-bin" / "PKGBUILD"
    if aur_pkgbuild.is_file():
        m_aur = re.search(r"^pkgver=(\S+)$", aur_pkgbuild.read_text(encoding="utf-8"), re.MULTILINE)
        if not m_aur:
            errors.append("packaging/aur/omastudio-bin/PKGBUILD: no pkgver")
        elif m_aur.group(1) != version:
            errors.append(f"packaging/aur/omastudio-bin/PKGBUILD: pkgver={m_aur.group(1)} (Cargo.toml says {version})")

    if len(sys.argv) > 1:
        tag = sys.argv[1].removeprefix("refs/tags/")
        if tag != f"v{version}":
            errors.append(f"tag {tag} does not match version {version} (expected v{version})")
        if not re.search(r"^## \[" + re.escape(version) + r"\] - \d{4}-\d{2}-\d{2}$", changelog, re.MULTILINE):
            errors.append(f"CHANGELOG.md: no '## [{version}] - YYYY-MM-DD' section")

    if errors:
        print("Version check failed:", *errors, sep="\n  ", file=sys.stderr)
        return 1
    print(f"Version {version} is consistent" + (f" with tag {sys.argv[1]}" if len(sys.argv) > 1 else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
