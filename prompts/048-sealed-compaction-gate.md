# 048: block daemon and in-place compaction of sealed archives

**Decision locked by Ashley (2026-12-28):** Keep explicit manual compaction (`Compactor::compact` / `compact_with_columnar_opt_in`) from a sealed input into a **separate** new unsealed output file working as required by `S3A-TILE-SPEC.md` §6.1 item 9 and frozen conformance case `compact_sealed_with_manifest`. Block `BackgroundCompactor` (`compactor_daemon.rs`), `S3ACrudEngine::purge_and_compact_with_columnar_opt_in`, and any compaction whose destination path is an existing sealed archive from ever replacing, modifying, or deleting a sealed archive.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 1 of 7. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 048 is already used by another prompt, stop and report it.
- [`crates/s3a-engine/src/compactor_daemon.rs:120-141`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/compactor_daemon.rs#L120-L141) and [`crates/s3a-engine/src/lib.rs:7034-7054`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7034-L7054): daemon and `S3ACrudEngine::purge_and_compact_with_columnar_opt_in` replace the archive through `fsutil::atomic_replace`.
- [`crates/s3a-engine/src/lib.rs:7251-7305`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7251-L7305): `Compactor::compact` and `compact_with_columnar_opt_in` error handling and output-path cleanup.
- [`crates/s3a-engine/src/seal_probe.rs:60-130`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/seal_probe.rs#L60-L130), [`crates/s3a-engine/src/lib.rs:1069-1079`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L1069-L1079), [`crates/s3a-engine/src/sealed.rs:1594-1608`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/sealed.rs#L1594-L1608): v1/v2 end caps and NA-19 `MANIFEST_FLAG_SEALED`.
- [`docs/spec/S3A-TILE-SPEC.md:464-479`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L464-L479); [`crates/s3a-spec-vectors/src/bin/s3a-conformance.rs:702-713`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-spec-vectors/src/bin/s3a-conformance.rs#L702-L713).

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/048-sealed-compaction-gate origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
Manual compaction of a sealed archive into a separate unsealed output file is specified by `S3A-TILE-SPEC.md` §6.1 item 9 and verified by frozen conformance vector `compact_sealed_with_manifest`. However, `BackgroundCompactor` (`compactor_daemon.rs`) and in-place compaction (`purge_and_compact_with_columnar_opt_in`, or compacting onto an existing sealed output path) can silently replace a sealed archive in place with an unsealed file, destroying its seal.

## Goal
- **Preserve spec-compliant manual compaction:** `Compactor::compact` and `Compactor::compact_with_columnar_opt_in` MUST continue to accept sealed inputs when writing to a **separate** unsealed/new output path, keeping `s3a-spec-vectors` (`compact_sealed_with_manifest`) 100% green and untouched.
- **Detect sealed archives read-only:** detect v1 and v2 end caps (a present seal end cap counts as sealed even if its CRC or hash is damaged) and a sealed active NA-19 manifest slot (`MANIFEST_FLAG_SEALED`). An I/O error while inspecting an existing target must fail closed (refuse), never count as unsealed.
- **Return a typed error:** add a public `SealedArchiveCompactionRefused` error (path + detected reason) wrapped in `io::Error` (`ErrorKind::PermissionDenied`, message starting `"Compaction refused:"`) recoverable via `get_ref().downcast_ref()`, so the outer wrapper neither retries nor quarantines.
- **Protect existing sealed output paths:** in `Compactor::compact` and `compact_with_columnar_opt_in`, refuse **before** creating or truncating anything if the existing `output_path` is sealed (including when `input == output` for a sealed archive). Return before any generic error-cleanup can delete the pre-existing sealed file.
- **Block daemon auto-replacement:** `BackgroundCompactor` (`compactor_daemon.rs`) MUST check whether `archive_path` is sealed **before** starting compaction AND recheck immediately **before** `fsutil::atomic_replace`. If sealed, changed to sealed during compaction, or uninspectable, do not replace it, remove only the temp file created by that run, and do not increment `compaction_runs`.
- **Block in-place `purge_and_compact`:** `S3ACrudEngine::purge_and_compact_with_columnar_opt_in` MUST refuse sealed archives (both before compacting and immediately before `atomic_replace`) with `SealedArchiveCompactionRefused`, leaving the sealed archive byte-identical and removing only its own temp file.
- If a writer can still seal the archive between the pre-replace recheck and `atomic_replace`, use an existing lock/sync mechanism or document the remaining race honestly.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-engine/tests/acceptance_048.rs`.
- `daemon_never_replaces_sealed_v1_v2_and_na19`: Run `BackgroundCompactor` with a short `auto_compact_interval` on sealed v1, v2, NA-19-sealed, and damaged-end-cap archives, plus two distinct unsealed archives. Use bounded polling. All sealed archives stay byte-identical and `compaction_runs` stays `0`; both unsealed archives compact and retain their own distinct records.
- `purge_and_compact_refuses_sealed`: Call `S3ACrudEngine::purge_and_compact_with_columnar_opt_in` on sealed v1 and v2 archives; assert `SealedArchiveCompactionRefused`, unchanged bytes, valid seal, and no leftover temp file.
- `sealed_output_destination_refused_without_deletion`: Call `Compactor::compact` with an existing sealed `output_path` (both separate input -> sealed output, and same sealed file as input & output). Assert `SealedArchiveCompactionRefused` and that the pre-existing sealed output file is still present and byte-identical.
- `manual_compact_sealed_to_separate_output_still_works`: Compact two distinct sealed archives each into its own separate new output path; assert both succeed, each output contains only its own records (different input -> different output), and both original sealed inputs remain byte-identical.
- `replacement_rechecks_seal`: Test the pre-replacement check when an archive is unsealed at start and sealed before `atomic_replace` (using a dedicated internal test hook in the first test commit if needed).

- Run them on the unchanged base and save the output. At least the tests covering the current defects must fail for the behavioral reason, not only because of a typo.
- Commit only this prompt (copied to `prompts/048-sealed-compaction-gate.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
- `conformance/**` and `crates/s3a-spec-vectors`, including `compact_sealed_with_manifest` in `conformance/vectors-1.4`, `vectors-1.5`, and `vectors-1.6`. They MUST pass unchanged.
- Tile fusion and daemon L0 flush paths are out of scope; report them only.
- All existing tests, fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run. Never rewrite existing entries. Dave does not edit that file.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Disable the sealed-archive check in `BackgroundCompactor` | `daemon_never_replaces_sealed_v1_v2_and_na19` |
| M2 | Recognize only v2 end caps (ignore v1 or NA-19) | `daemon_never_replaces_sealed_v1_v2_and_na19`, `purge_and_compact_refuses_sealed` |
| M3 | Allow generic cleanup to delete a pre-existing sealed output | `sealed_output_destination_refused_without_deletion` |
| M4 | Disable the pre-`atomic_replace` seal recheck | `replacement_rechecks_seal` |

## Exact commands
```bash
cargo test -p s3a-engine --test acceptance_048 --no-fail-fast
cargo test -p s3a-engine --no-fail-fast
cargo test -p s3a-spec-vectors --no-fail-fast
cargo fmt --all -- --check
cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings
```
Run the crate suites before and after the change. Run the same acceptance tests on Windows as well; if you cannot, write "Windows: not run".

## Report, LOG and PR
Include all of the following in the report and PR description:
1. Base SHA, branch, commits, and every changed file.
2. Exact `cargo test` commands with passed / failed / ignored counts: fail-first, after the fix, and full crate suites before and after. Name any failure and say whether it also failed on the base.
3. Mutation proof for M1–M4: the exact mutation, command, counts, and names of failing tests. A surviving mutation means the work is not done.
4. Every test file added or changed, with SHA-256 before and after implementation; explicitly say "none" for changed existing tests if none changed.
5. New dependencies (expected: none), Windows result, and unresolved observations. Missing evidence is **not run**, not passed.
6. Suggested append-only `prompts/LOG.md` entry, using the template below, filled with actual results. Antigravity appends that entry; Dave never edits `prompts/LOG.md`.

```text
## 048-sealed-compaction-gate, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against main. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to main, force-push, merge, or tag.
