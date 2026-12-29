#!/usr/bin/env python3
"""Verify or update spec/charter-manifest.json against CHARTER.md, Blood specs, and fixtures."""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

SPEC_DIR = Path(__file__).resolve().parent
CHARTER_PATH = SPEC_DIR / "CHARTER.md"
BLOOD_SPEC_PATH = SPEC_DIR / "s3a_p0.blood"
BLOOD_TESTS_PATH = SPEC_DIR / "s3a_p0_tests.blood"
FIXTURES_DIR = SPEC_DIR / "fixtures"
MANIFEST_PATH = SPEC_DIR / "charter-manifest.json"

CLAUSE_MAPPING = {
    "S3A-1": {
        "title": "sealed-compaction",
        "owner": "Ashley Cribb",
        "model": "s3a.p0.SealModel",
        "mutant": "p0_1_sealed_compaction",
        "fixture": "fixtures/p0_1_sealed_compaction.json",
    },
    "S3A-2": {
        "title": "lock-before-destroy+CAS",
        "owner": "Ashley Cribb",
        "model": "s3a.p0.LockModel",
        "mutant": "p0_2_lock_before_destroy_cas",
        "fixture": "fixtures/p0_2_lock_before_destroy_cas.json",
    },
    "S3A-3": {
        "title": "fail-closed codec",
        "owner": "Ashley Cribb",
        "model": "s3a.p0.CodecModel",
        "mutant": "p0_3_fail_closed_codec",
        "fixture": "fixtures/p0_3_fail_closed_codec.json",
    },
    "S3A-4": {
        "title": "purge honesty",
        "owner": "Ashley Cribb",
        "model": "s3a.p0.PurgeModel",
        "mutant": "p0_4_purge_honesty",
        "fixture": "fixtures/p0_4_purge_honesty.json",
    },
    "S3A-5": {
        "title": "mark remap-or-refuse",
        "owner": "Ashley Cribb",
        "model": "s3a.p0.MarkModel",
        "mutant": "p0_5_mark_remap_or_refuse",
        "fixture": "fixtures/p0_5_mark_remap_or_refuse.json",
    },
}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tracked_spec_files() -> dict[str, Path]:
    files = {
        "CHARTER.md": CHARTER_PATH,
        "s3a_p0.blood": BLOOD_SPEC_PATH,
        "s3a_p0_tests.blood": BLOOD_TESTS_PATH,
    }
    for path in sorted(FIXTURES_DIR.glob("*.json")):
        files[f"fixtures/{path.name}"] = path
    return files


def current_file_hashes() -> dict[str, str]:
    return {name: sha256_file(path) for name, path in tracked_spec_files().items()}


def build_manifest() -> dict:
    return {
        "schema_version": 1,
        "files": current_file_hashes(),
        "clauses": CLAUSE_MAPPING,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Check or update spec/charter-manifest.json.")
    parser.add_argument(
        "--update",
        action="store_true",
        help="Regenerate spec/charter-manifest.json from current CHARTER.md, Blood specs, and fixtures.",
    )
    args = parser.parse_args()

    for required in (CHARTER_PATH, BLOOD_SPEC_PATH, BLOOD_TESTS_PATH):
        if not required.is_file():
            print(f"ERROR: missing required spec file: {required}", file=sys.stderr)
            return 2
    if not FIXTURES_DIR.is_dir():
        print(f"ERROR: missing required spec directory: {FIXTURES_DIR}", file=sys.stderr)
        return 2
    fixture_paths = sorted(FIXTURES_DIR.glob("*.json"))
    if not fixture_paths:
        print(f"ERROR: no fixture json files in {FIXTURES_DIR}", file=sys.stderr)
        return 2

    if args.update:
        manifest = build_manifest()
        MANIFEST_PATH.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print(f"ok: updated {MANIFEST_PATH.name}")
        for name, digest in manifest["files"].items():
            print(f"  {name}: {digest}")
        return 0

    if not MANIFEST_PATH.is_file():
        print(
            f"ERROR: missing {MANIFEST_PATH.name}; run with --update after approving spec changes.",
            file=sys.stderr,
        )
        return 1

    try:
        recorded = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        print(f"ERROR: invalid {MANIFEST_PATH.name}: {exc}", file=sys.stderr)
        return 1

    recorded_files = recorded.get("files", {})
    actual_files = current_file_hashes()

    mismatches = []
    for name in sorted(set(recorded_files) | set(actual_files)):
        expected_hash = recorded_files.get(name)
        actual_hash = actual_files.get(name)
        if expected_hash != actual_hash:
            mismatches.append((name, expected_hash, actual_hash))

    if recorded.get("clauses") != CLAUSE_MAPPING:
        print("ERROR: clause-to-model mapping in charter-manifest.json is out of sync.", file=sys.stderr)
        return 1

    if mismatches:
        for name, exp, got in mismatches:
            print(
                f"ERROR: {name} hash mismatch (manifest={exp}, actual={got}); "
                "run `python spec/check-charter-sync.py --update` if change is approved.",
                file=sys.stderr,
            )
        return 1

    print("ok: charter-manifest.json is in sync with CHARTER.md, Blood specs, and fixtures")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
