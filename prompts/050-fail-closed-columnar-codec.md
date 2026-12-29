# 050: reject unsupported columnar codecs, encodings, and malformed offsets

Decision D-050 (proposed default used below): reject codecs 1–3 and non-raw encoding modes; do not implement new codecs.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 3 of 7. Waits on: 049 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 050 is already used by another prompt, stop and report it.
- [`crates/s3a-core/src/columnar.rs:26-114`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/columnar.rs#L26-L114): `ColumnarTileHeader.compression_codec` and `ColumnDescriptor`.
- [`crates/s3a-core/src/columnar.rs:234-350`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/columnar.rs#L234-L350): `ColumnarTileView::parse` uses panicking `bytemuck::cast_slice` for descriptors at line 271.
- [`crates/s3a-engine/src/lib.rs:174-228`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L174-L228): `decode_columnar_telemetry` indexes columns by `record_count` and ignores a present but unreadable `flags` column.
- [`crates/s3a-engine/src/lib.rs:6299-6385`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L6299-L6385), [`crates/s3a-engine/src/lakehouse.rs:188-263`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lakehouse.rs#L188-L263), [`crates/s3a-engine/src/lib.rs:7417-7422`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7417-L7422): `QuerySieve::query_telemetry_with_coords`, `project_columnar_to_arrow`, and compaction.
- [`crates/s3a-core/src/lib.rs:878-884`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/lib.rs#L878-L884) and [`crates/s3a-core/src/lib.rs:949`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/lib.rs#L949): `encoding_mode` is in the outer `HyperTileHeader.encoding`; the columnar payload header and descriptors have no such field.
- [`docs/spec/S3A-TILE-SPEC.md:956-978`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L956-L978): §14.3.2 lists 0=Raw, 1=LZ4, 2=ZSTD, 3=Snappy.

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/050-fail-closed-columnar-codec origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
Columnar readers interpret bytes as raw without checking `compression_codec`. Misaligned descriptors and mismatched record counts can panic, and some callers silently skip failed columnar reads.

## Goal
- Add a public typed `ColumnarError` distinguishing unsupported compression codec, unsupported encoding mode, invalid bounds, and invalid column. Wrap it in `io::Error` so callers can downcast it. Use `Unsupported` for unsupported codecs/encodings and `InvalidData` for malformed structure.
- `ColumnarTileView::parse` accepts only `compression_codec == 0`, rejecting 1, 2, 3, and every other value, including when `record_count == 0`.
- Add a shared validator for columnar tiles that have an outer `HyperTileHeader`, requiring `header.encoding.encoding_mode == 0`, and call it from every engine path that reads Tile 65. Limit this to Tile 65; Tile 75 (§14.5.2) defines different encoding values.
- Use checked arithmetic and `get`/`try_cast_slice`. Reject descriptor tables overlapping the header or past the payload, misaligned descriptors, unknown `data_type`, invalid `nullable`, out-of-range data, out-of-range null bitmaps, and column lengths other than `record_count × element width`. `verify_column_hash` hashes a bitmap for every descriptor, so check bitmaps for all columns. Valid empty and non-empty builder output must still pass.
- `decode_columnar_telemetry` returns errors instead of panicking or allocating from an unchecked `record_count`. Propagate errors if a `flags` column is present. Check whether an absent optional `flags` column is specified before retaining its current meaning; if unspecified, flag it to Ashley.
- Make sure caller-supplied descriptors passed to public accessors, including `is_valid`, cannot panic. Invalid addresses must be reportable through a fallible accessor; flag any required change to an existing public signature.
- Propagate columnar errors from telemetry queries. `query_telemetry_with_coords` returns a plain `Vec`: add fallible `try_query_telemetry_with_coords` and route engine callers that can return errors to it. Before changing the signature of an existing non-fallible public query, stop and flag it. Do not claim legacy APIs fail closed if they still swallow errors.
- Compaction refuses a telemetry Tile 65 with an unsupported codec/encoding or malformed columns, using a deterministic `Compaction refused:` error without retry or quarantine. Prompt 053 must preserve this refusal.
- Update §14.3.2 to state that only Raw is implemented and other codecs are rejected. Flag, without changing the format, that §14.3.2 describes descriptor fields differently from the 104-byte `ColumnDescriptor`.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-core/tests/acceptance_050.rs`, `crates/s3a-engine/tests/acceptance_050.rs`. Put parser-only tests in the first location and archive-level tests in the second.
- `unsupported_codecs_rejected`: Set `compression_codec` to 1, 2, 3, 99, and 65535. Recompute outer CRCs for archived tiles so the test reaches the columnar decoder. Assert typed errors from `ColumnarTileView::parse`, `decode_columnar_telemetry`, `project_columnar_to_arrow`, the fallible query, and compaction; include a zero-record tile.
- `unsupported_encoding_rejected`: Store columnar tiles with outer `encoding_mode` 1, 2, and 65535 and valid CRCs. Assert the fallible query and compaction reject them.
- `hostile_offsets_return_errors`: Cover a misaligned descriptor offset, a descriptor offset inside the header, offsets near `u32::MAX`, truncated data, short and long columns, bad null-bitmap offsets, unknown data types, huge `record_count`, and a malformed present `flags` column. Assert `Err` without panicking.
- `different_raw_archives_differ`: Write two valid raw columnar archives with different records, including nullable columns; read both back and assert exact, different contents. Compact both and verify again.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/050-fail-closed-columnar-codec.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
Do not change tile byte layouts. Tile 75 and `crates/s3a-core/src/array.rs` are out of scope; list any other columnar readers you find.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit `prompts/LOG.md`.
- Use aligned backing storage (for example `Vec<u64>`) for payload buffers so each test reaches the intended field instead of failing on header alignment.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Disable the `compression_codec` check | unsupported_codecs_rejected |
| M2 | Disable the outer `encoding_mode` check | unsupported_encoding_rejected |
| M3 | Restore panicking descriptor `cast_slice` | hostile_offsets_return_errors |
| M4 | Ignore errors from a present `flags` column | hostile_offsets_return_errors |
| M5 | Restore copying unsupported columnar tiles through during compaction | unsupported_codecs_rejected |

## Exact commands
```bash
cargo test -p s3a-core --test acceptance_050 --no-fail-fast
cargo test -p s3a-engine --test acceptance_050 --no-fail-fast
cargo test -p s3a-core --no-fail-fast
cargo test -p s3a-engine --no-fail-fast
cargo fmt --all -- --check
cargo clippy -p s3a-core --no-deps --all-targets -- -D warnings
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
## 050-fail-closed-columnar-codec, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
