# 051: make retention receipts state that data remains on disk

**Decision locked by Ashley (2026-12-28): Option B (Honest logical receipt).** Keep the current logical expiration and write a receipt stating that the statement was marked expired and its bytes remain on disk until compacted. Physical on-disk erasure becomes a separate later prompt.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 4 of 7. Waits on: 050 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 051 is already used by another prompt, stop and report it.
- [`crates/s3a-engine/src/lrs_store.rs:3493-3586`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L3493-L3586): `LrsStore::purge_and_compact_retention` ignores the result of `mark_statement`, replaces in-memory `entry.raw_json`, and appends a receipt saying `Zeroed from storage.`.
- [`crates/s3a-engine/src/lrs_store.rs:1949-1964`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L1949-L1964) and [`crates/s3a-engine/src/lrs_store.rs:2385-2420`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L2385-L2420): the store holds a `ConcurrentTileWriter`; retention marks are persisted with the statement ID in `mark._reserved`.
- [`crates/s3a-engine/src/lrs_store.rs:5119-5190`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L5119-L5190): existing `test_purge_and_compact_retention_90_days`.
- [`crates/s3a-lrs-server/src/learner_api.rs:553-575`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-lrs-server/src/learner_api.rs#L553-L575): HTTP caller.
- [`docs/spec/S3A-TILE-SPEC.md:522-532`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L522-L532): §8 retention receipt must record the expiration reason.

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/051-honest-retention-purge-receipts origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
The receipt claims the data was zeroed from storage, while the original statement body remains in the archive. A privacy receipt must not claim an erasure that did not happen.

## Goal
- Implement **B only**. Keep the function name and existing API so the LRS server remains compatible.
- Change only newly created retention receipts. Use exactly this `result.response` text: `Marked expired per retention policy (MARK_RETENTION_EXPIRED). Logical expiration only; on-disk data was not erased.` Add the extension `https://s3a.local/ext/physical-erasure` with value `"not_performed"`. Set `PurgeReceipt.reason` to `Retention policy expired (> N days, MARK_RETENTION_EXPIRED); logical expiration only; on-disk data was not erased.` using the actual retention days.
- Do not claim `Zeroed from storage.` or physical deletion anywhere in a new retention receipt. Do not rewrite historical receipts already stored in archives.
- Propagate the error from `mark_statement` **before** changing the in-memory body or writing a receipt. If the statement disappears from the map, return an error rather than issuing a receipt for it.
- Preserve legal-hold exemptions, attachments and data of unexpired statements, and idempotent repeated calls.
- Fix the function's doc comment: it currently mentions `MARK_CONSENT_WITHDRAWN` and zeroing raw JSON; describe the actual logical behavior.
- Reject overflowing retention periods using checked arithmetic instead of panicking; return an existing appropriate error or add a typed one.
- Do not perform on-disk compaction in this PR.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-engine/tests/acceptance_051.rs`.
- `retention_receipt_reports_logical_only`: Store statements with distinct unique body markers, expire one as the existing test does, and call `purge_and_compact_retention`. Read the persisted receipt and returned `PurgeReceipt`; assert the exact honest text and extension, absence of `Zeroed from storage`, and that the persisted `MARK_RETENTION_EXPIRED` exists. Assert the expired body is still physically present, documenting what this logical operation does. Close the store before reading raw bytes on Windows if its lock requires it.
- `retention_preserves_holds_and_is_idempotent`: An expired legal-hold statement and an unexpired statement remain unchanged and get no receipt. A second call adds no duplicate receipt.
- `retention_different_archives_differ`: Run the same operation on two archives with different expired statements; assert each archive's receipts name only its own expired statement IDs.
- `retention_mark_failure_emits_no_receipt`: Make persisting the retention mark fail using an existing fault-injection hook or an invalid/sealed archive condition that actually causes the write to fail. Assert an error, no receipt, and unchanged in-memory body. If no existing mechanism can trigger this, add a documented internal test seam only for tests.
- `retention_overflow_returns_error`: Call with `u64::MAX` retention days and assert an error without panicking or changing the archive.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/051-honest-retention-purge-receipts.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
Leave `purge_consent_withdrawn_statements` (line 3476) and `purge_by_actor_account` (line 3689), which emit similar wording, unchanged; report them as separate follow-ups. Historical receipts remain unchanged.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit that file.
- The existing test backdates `statements` through a private field. Put backdating tests in a new internal test module file included from `lrs_store.rs` with `#[cfg(test)]`, or use publicly reproducible expiration; commit that test file first.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Restore `Zeroed from storage.` in the persisted retention receipt | retention_receipt_reports_logical_only |
| M2 | Ignore an error from `mark_statement` again | retention_mark_failure_emits_no_receipt |
| M3 | Disable the legal-hold skip | retention_preserves_holds_and_is_idempotent |

## Exact commands
```bash
cargo test -p s3a-engine --test acceptance_051 --no-fail-fast
cargo test -p s3a-engine --no-fail-fast
cargo test -p s3a-lrs-server --no-fail-fast
cargo fmt --all -- --check
cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings
```
Run the crate suites before and after the change. Run the same acceptance tests on Windows as well; if you cannot, write "Windows: not run".

## Report, LOG and PR
Include all of the following in the report and PR description:
1. Base SHA, branch, commits, and every changed file.
2. Exact `cargo test` commands with passed / failed / ignored counts: fail-first, after the fix, and full crate suites before and after. Name any failure and say whether it also failed on the base.
3. Mutation proof for M1 onward: the exact mutation, command, counts, and names of failing tests. A surviving mutation means the work is not done.
4. Every test file added or changed, with SHA-256 before and after implementation; explicitly say "none" for changed existing tests if none changed.
5. New dependencies (expected: none), Windows result, and unresolved observations. Missing evidence is **not run**, not passed.
6. Suggested append-only `prompts/LOG.md` entry, using the template below, filled with actual results. Antigravity appends that entry; Dave never edits `prompts/LOG.md`.

```text
## 051-honest-retention-purge-receipts, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
