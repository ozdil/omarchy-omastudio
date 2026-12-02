#!/usr/bin/env python3
"""OmaStudio Omarchy v4.6.0-rc2 Opaque-Box 4-Tier E2E Test Runner.

Zero external pip dependencies (Python 3 stdlib only).

Usage:
    python3 tests/e2e/run_e2e.py --list
    python3 tests/e2e/run_e2e.py --tier 1
    python3 tests/e2e/run_e2e.py --tier 2
    python3 tests/e2e/run_e2e.py --tier 3
    python3 tests/e2e/run_e2e.py --tier 4
    python3 tests/e2e/run_e2e.py --tier all --json /tmp/e2e_report.json
"""

from __future__ import annotations

import argparse
import json
import sys
import time
import traceback
from pathlib import Path
from typing import Any

# Prevent tests/e2e/__pycache__/ pollution inside the repository working tree
sys.dont_write_bytecode = True

# Ensure tests/e2e/ is importable regardless of current working directory
_E2E_DIR = Path(__file__).resolve().parent
if str(_E2E_DIR) not in sys.path:
    sys.path.insert(0, str(_E2E_DIR))

import helpers  # noqa: E402
import tier1_features  # noqa: E402, F401
import tier2_boundaries  # noqa: E402, F401
import tier3_pairwise  # noqa: E402, F401
import tier4_scenarios  # noqa: E402, F401

TIER_TITLES: dict[int, str] = {
    1: "Tier 1 — Isolated Feature Coverage",
    2: "Tier 2 — Boundary, Corner & Negative Security Cases",
    3: "Tier 3 — Cross-Feature Pairwise Combinations",
    4: "Tier 4 — Real-World E2E Application Scenarios",
}


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="run_e2e.py",
        description="OmaStudio Omarchy v4.6.0-rc2 opaque-box 4-tier E2E test suite.",
    )
    p.add_argument(
        "--tier",
        choices=("1", "2", "3", "4", "all"),
        default="all",
        help="Tier to run or list (default: all)",
    )
    p.add_argument(
        "--list",
        action="store_true",
        help="List registered tests grouped by tier without running them and exit 0",
    )
    p.add_argument(
        "--filter",
        dest="filter_sub",
        default=None,
        help="Case-insensitive substring filter on test id, description, area, or features",
    )
    p.add_argument(
        "--json",
        dest="json_path",
        default=None,
        help="Write structured JSON execution report to <path>",
    )
    p.add_argument(
        "--engine-bin",
        dest="engine_bin",
        default=None,
        help="Override path to omastudio-engine binary",
    )
    p.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="Print full diagnostics for failed tests and descriptions for passing tests",
    )
    return p


def select_tests(tier_arg: str, filter_sub: str | None) -> list[helpers.TestCase]:
    tier_num = None if tier_arg == "all" else int(tier_arg)
    tests = helpers.registered_tests(tier=tier_num)
    if filter_sub:
        needle = filter_sub.lower()
        tests = [
            t
            for t in tests
            if needle in t.id.lower()
            or needle in t.description.lower()
            or needle in t.area.lower()
            or any(needle in f.lower() for f in t.features)
        ]
    return tests


def cmd_list(tests: list[helpers.TestCase]) -> int:
    by_tier: dict[int, list[helpers.TestCase]] = {1: [], 2: [], 3: [], 4: []}
    for t in tests:
        by_tier.setdefault(t.tier, []).append(t)

    total = 0
    for tier_num in sorted(by_tier):
        group = by_tier[tier_num]
        if not group:
            continue
        print(f"\n=== {TIER_TITLES.get(tier_num, f'Tier {tier_num}')} ({len(group)} tests) ===")
        for tc in group:
            feats = ",".join(tc.features)
            print(f"  [T{tc.tier}] {tc.id}  ({tc.area} | {feats}) — {tc.description}")
        total += len(group)

    counts = ", ".join(f"T{k}={len(by_tier[k])}" for k in (1, 2, 3, 4) if by_tier[k])
    print(f"\nTotal registered tests selected: {total} ({counts})")
    return 0


def run_suite(
    tests: list[helpers.TestCase],
    *,
    verbose: bool,
    json_path: str | None,
) -> int:
    if not tests:
        print("No tests matched the selected tier/filter.", file=sys.stderr)
        return 1

    results: list[dict[str, Any]] = []
    tier_counts: dict[int, dict[str, int]] = {}
    t_suite_start = time.monotonic()

    for tc in tests:
        tier_counts.setdefault(tc.tier, {"pass": 0, "fail": 0, "error": 0, "total": 0})
        tier_counts[tc.tier]["total"] += 1

        feats = ",".join(tc.features)
        t0 = time.monotonic()
        status = "PASS"
        err_msg = ""
        tb_text = ""

        try:
            tc.fn()
        except AssertionError as exc:
            status = "FAIL"
            err_msg = str(exc) or "AssertionError"
            if verbose:
                tb_text = traceback.format_exc()
        except Exception as exc:  # noqa: BLE001
            status = "ERROR"
            err_msg = f"{type(exc).__name__}: {exc}"
            tb_text = traceback.format_exc()

        dur = time.monotonic() - t0
        tier_counts[tc.tier][status.lower()] += 1
        results.append({
            "id": tc.id,
            "tier": tc.tier,
            "area": tc.area,
            "features": list(tc.features),
            "description": tc.description,
            "status": status,
            "duration_s": round(dur, 4),
            "error": err_msg,
        })

        print(f"[{status:5s}] [T{tc.tier}] [{tc.area:10s}] [{feats}] {tc.id} ({dur:.2f}s)")
        if verbose and status == "PASS":
            print(f"        {tc.description}")
        if status == "FAIL":
            first_lines = err_msg.splitlines()[:6]
            for ln in first_lines:
                print(f"        -> {ln}")
            if len(err_msg.splitlines()) > 6 and not verbose:
                print("        -> ... (re-run with -v for full output)")
            if verbose and tb_text:
                for ln in tb_text.splitlines():
                    print(f"        | {ln}")
        elif status == "ERROR":
            print(f"        !! HARNESS ERROR: {err_msg}")
            for ln in tb_text.splitlines():
                print(f"        | {ln}")

    total_dur = time.monotonic() - t_suite_start
    total_pass = sum(c["pass"] for c in tier_counts.values())
    total_fail = sum(c["fail"] for c in tier_counts.values())
    total_err = sum(c["error"] for c in tier_counts.values())
    total_all = len(results)

    print("\n" + "=" * 86)
    print(f"{'Tier':<54} {'Total':>6} {'PASS':>6} {'FAIL':>6} {'ERROR':>6}")
    print("-" * 86)
    for t_num in sorted(tier_counts):
        c = tier_counts[t_num]
        label = TIER_TITLES.get(t_num, f"Tier {t_num}")
        print(f"{label:<54} {c['total']:>6} {c['pass']:>6} {c['fail']:>6} {c['error']:>6}")
    print("-" * 86)
    print(f"{'TOTAL':<54} {total_all:>6} {total_pass:>6} {total_fail:>6} {total_err:>6}  ({total_dur:.2f}s)")
    print("=" * 86)

    if json_path:
        report = {
            "summary": {
                "total": total_all,
                "passed": total_pass,
                "failed": total_fail,
                "errors": total_err,
                "duration_s": round(total_dur, 4),
            },
            "tiers": {str(k): v for k, v in sorted(tier_counts.items())},
            "tests": results,
        }
        out = Path(json_path)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    return 0 if (total_fail == 0 and total_err == 0) else 1


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(line_buffering=True)
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(line_buffering=True)
    parser = build_parser()
    args = parser.parse_args(argv)
    helpers.set_engine_bin_override(args.engine_bin)

    tests = select_tests(args.tier, args.filter_sub)
    if args.list:
        return cmd_list(tests)
    return run_suite(tests, verbose=args.verbose, json_path=args.json_path)


if __name__ == "__main__":
    sys.exit(main())
