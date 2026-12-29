# 052: remap marks to exact records during compaction

Decision D-052 (proposed default used below): drop a mark only when its exact target record is proven to have been removed by an existing tombstone or erasure. Refuse compaction for any missing or ambiguous target. Whole-tile marks on rewritten telemetry/embedding tiles expand into per-record marks.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 5 of 7. Waits on: 051 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 052 is already used by another prompt, stop and report it.
- [`crates/s3a-engine/src/lib.rs:7384-7441`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7384-L7441): compaction reads telemetry, columnar telemetry ([`crates/s3a-engine/src/lib.rs:7417-7419`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7417-L7419)), embeddings, marks, and copy-through tiles.
- [`crates/s3a-engine/src/lib.rs:7460-7564`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7460-L7564): tombstones, erasure, and sorting. Despite the comment about deduplication, this pinned loop removes tombstones/erasures and sorts; it does not otherwise deduplicate identical live records.
- [`crates/s3a-engine/src/lib.rs:7629-7706`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7629-L7706): output chunks; every input tile ID is overwritten with the latest output chunk.
- [`crates/s3a-engine/src/lib.rs:7734-7770`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7734-L7770): output marks replace `target_tile_id` but leave `record_index` unchanged; if there is no mapping, the old ID is kept.
- [`crates/s3a-core/src/lib.rs:755-813`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/lib.rs#L755-L813) and [`crates/s3a-engine/src/lib.rs:6214-6246`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L6214-L6246): `MarkRecord`, `MARK_TARGET_ALL_RECORDS`, and reader matching by tile type, tile ID, and record index.
- [`crates/s3a-engine/src/lrs_store.rs:2045-2065`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L2045-L2065), [`crates/s3a-engine/src/lrs_store.rs:2385-2403`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L2385-L2403), [`crates/s3a-engine/src/lrs_store.rs:3848-3868`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L3848-L3868): logical LRS marks store the statement or person ID in `_reserved`, with tile ID 0 and record index 0.
- [`docs/spec/S3A-TILE-SPEC.md:464-479`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L464-L479) and [`docs/spec/S3A-TILE-SPEC.md:508-532`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L508-L532).

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/052-compaction-remap-mark-records origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
After compaction reorders records or splits them across tiles, a mark can hide, quarantine, or legally protect the wrong record, or fail to protect the right one.

## Goal
- Track every rewritten record's origin as `(input_idx, input tile position, record_index)` through filtering and sorting, and record its actual output tile type, tile ID, and record index. Do not infer mapping from tile order or from the last output chunk.
- Resolve marks against the original input using `(input_idx, target_tile_type, target_tile_id)`. Two inputs may contain the same tile IDs. If a target tile ID matches more than one input tile of that type, refuse as ambiguous.
- Resolve the effective mark for each original record before moving it, preserving per-record overrides of whole-tile marks as defined by `QuerySieve::is_marked` (a per-record mark overrides a whole-tile mark). Emit the effective active marks at the new output coordinates. Preserve `actor_hash`, `timestamp`, `mark_kind`, and other mark metadata except the remapped location and generation.
- For a whole-tile mark on telemetry, columnar telemetry, or embeddings, apply it to each surviving record of that input tile only. For copy-through tiles, keep record indices unchanged and preserve whole-tile marks as whole-tile marks.
- When telemetry is converted to columnar output, set `target_tile_type` to `TileType::COLUMNAR`; when columnar telemetry becomes ordinary telemetry, set it to `TileType::TELEMETRY`.
- If multiple identical records exist, map each occurrence by tracked origin. Do not match by content: carry each occurrence's origin through sorting so identical records retain one-to-one mapping.
- Drop a mark **only** when the compactor recorded that its exact target was removed by tombstone or erasure. A removed-record mark must never be applied to another record. Do not drop an active legal hold on a surviving record.
- Preserve logical LRS marks: marks with `target_tile_type` equal to `TILE_STATEMENT_INDEX` (22) or `TILE_ELR_PERSON` (25), `target_tile_id == 0`, `record_index == 0`, and statement/person ID in `_reserved`. Keep their identifying fields and resolve latest state per logical ID and mark kind, so marks for different statements or people do not collapse. If a physical target also has tile ID 0 and the mark's meaning is ambiguous, stop and report it.
- Return a new typed `MarkRemapError` inside `io::Error`, with message prefix `Compaction refused:`, for a missing target, out-of-range record index, mismatched target type, ambiguous target, or conflicting marks mapped onto one output record. Do not retry or quarantine for this error, and do not leave a successful output.
- Preserve 048's sealed-archive gate and 050's columnar refusals.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-engine/tests/acceptance_052.rs`.
- `marks_follow_sorted_records`: Write telemetry in unsorted order across two tiles, mark a specific record `MARK_QUARANTINE` and another `MARK_LEGAL_HOLD`, compact, and assert each output mark points to the same record content. Assert query visibility is unchanged.
- `marks_across_output_chunks`: Write more telemetry records than one tile holds (`HYPER_TILE_PAYLOAD_SIZE / size_of::<TelemetryRecord>()`), mark records landing in the first and last output chunks, and add a whole-tile mark to a separate smaller input. Repeat with columnar opt-in. Assert exact locations and that unrelated records are not hidden.
- `marks_preserve_overrides_and_removed_records`: Cover a per-record clear overriding a whole-tile mark, identical duplicate records, a marked record removed by a tombstone, and embeddings. Assert no mark moves to an unrelated record.
- `marks_copy_through_and_multiple_inputs`: Compact two archives containing the same input tile IDs and different copy-through payloads; assert each mark refers to its own archive's payload.
- `logical_lrs_marks_survive`: Compact an LRS archive with marks on two different statements and an ELR person mark; reopen `LrsStore` and assert all marks remain attached to the correct IDs.
- `unmappable_mark_refuses`: Add marks pointing to a missing tile, an out-of-range index, and a wrong tile type. Assert typed refusal, no retry/quarantine, and unchanged input.
- `different_marked_archives_differ`: Compact two archives with different records and mark positions; assert each output reproduces its own record-to-mark relationship and the outputs differ.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/052-compaction-remap-mark-records.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
Do not change the 64-byte `MarkRecord` layout. Do not change erasure-record rewriting in this PR; report any related stale erasure coordinates.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit that file.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Leave output `record_index` equal to the input index | marks_follow_sorted_records |
| M2 | Map every telemetry mark to the last output chunk | marks_across_output_chunks |
| M3 | Spread a whole-tile mark over unrelated merged records | marks_across_output_chunks |
| M4 | Keep unresolved marks with their old IDs instead of refusing | unmappable_mark_refuses |
| M5 | Ignore logical LRS identifiers when collapsing marks | logical_lrs_marks_survive |

## Exact commands
```bash
cargo test -p s3a-engine --test acceptance_052 --no-fail-fast
cargo test -p s3a-engine --no-fail-fast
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
## 052-compaction-remap-mark-records, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
