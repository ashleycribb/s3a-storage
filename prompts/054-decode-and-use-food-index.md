# 054: decode and use the food pack's food_index

Decision D-054 (proposed default used below): keep the existing Tile 59 format. It stores only `identity_key`, `fdc_id`, and `description` for visible foods, so identity and FDC lookups and text search use it; nutrient filters continue evaluating the underlying records.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 7 of 7. Waits on: 053 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 054 is already used by another prompt, stop and report it.
- [`crates/s3a-pack-food/src/archive.rs:43-111`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/archive.rs#L43-L111): `write_catalog` encodes Tile 59; `phone_minimal` omits some tiles but still writes the index.
- [`crates/s3a-pack-food/src/archive.rs:115-199`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/archive.rs#L115-L199): `FoodArchive::open` sets `saw_index` at lines 166–167 and checks only presence at lines 182–184.
- [`crates/s3a-pack-food/src/archive.rs:201-230`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/archive.rs#L201-L230) and [`crates/s3a-pack-food/src/archive.rs:297-326`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/archive.rs#L297-L326): `lookup_identity`, `lookup_fdc`, `search`, and `filter_condition`.
- [`crates/s3a-pack-food/src/codec.rs:77-104`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/codec.rs#L77-L104) and [`crates/s3a-pack-food/src/codec.rs:413-429`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/codec.rs#L413-L429): `read_header` and `encode_index`.
- [`crates/s3a-pack-food/src/pack.rs:18`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-pack-food/src/pack.rs#L18): `FoodTileType::FOOD_INDEX = 59`.
- [`crates/s3a-engine/src/lib.rs:2160-2188`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L2160-L2188): `MmapReader::try_get_tile` verifies outer CRCs.
- `crates/s3a-pack-food/tests/acceptance.rs`: existing food fixtures and helpers.

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/054-decode-and-use-food-index origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
Opening a food archive requires Tile 59, but the reader never decodes it. A corrupt or inconsistent index is accepted, and lookups scan the hot records.

## Goal
- Add `decode_index(tile_type, payload)` in `crates/s3a-pack-food/src/codec.rs`, using the existing `Cursor` and `read_header`. Reject truncated data, invalid UTF-8, wrong tile type, unsupported version, and trailing bytes. Do not preallocate memory from an unchecked count.
- Replace `saw_index` with the decoded index stored in `FoodArchive`. Keep `FoodError::MissingField("food_index")` when absent. Reject duplicate index tiles.
- Validate the index after applying the existing empty-hot/full-data handling. The index must contain exactly the visible current foods, with matching `(identity_key, fdc_id, description)`. Reject missing, extra, or altered entries with `FoodError::Decode`. Reject duplicate identity keys. Different identity keys may share an FDC ID; preserve the existing behavior of returning the first matching visible record for `lookup_fdc`.
- Build lookup maps from the decoded index to positions in `self.hot`. Use those maps in `lookup_identity` and `lookup_fdc`, rechecking that the referenced record matches. An unknown key or an inconsistent map entry must never fall back to a linear scan. Use the decoded index for `search`, preserving result order. Use the validated indexed records as the current-food set for `filter_condition`, preserving Pass/Fail/Unknown counts.
- Keep the food index inside `s3a-pack-food`. Do not change the on-disk format or add a core-wide index contract.
- CRC and consistency checks are integrity checks, not signatures; do not describe them as proof of authenticity.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-pack-food/tests/acceptance_054.rs`.
- `food_index_roundtrip_full_and_phone`: Open both full and `phone_minimal` catalogs, unsealed and sealed. Assert identity, FDC, and search results. Include an empty catalog, which must open with an empty valid index.
- `food_index_different_catalogs_differ`: Create two catalogs with different foods; assert each returns its own identity, FDC, and search results and does not return the other catalog's foods.
- `food_index_corruption_fails_closed`: Corrupt on-disk index bytes without fixing CRCs and assert open fails. Then build separate catalogs containing malformed index payloads (truncated, bad magic, wrong type, trailing bytes) with **valid outer CRCs**, and assert `FoodError::Decode`. Also keep the existing missing-index error.
- `food_index_mismatch_fails_closed`: Build catalogs with validly encoded indexes and valid outer CRCs where one entry is removed, duplicated, added, or has a changed identity, FDC ID, or description. Assert every case fails at open. Also add a second index tile and assert failure.
- `food_queries_use_decoded_index`: In a separate internal test module committed with the other tests, alter or remove one in-memory decoded-index mapping after opening a valid catalog. Assert the corresponding lookup no longer returns the record through a linear scan; if the mapping points to a mismatched record, assert a decode error.
- `food_filters_preserve_results`: Assert search order and nutrient-filter Pass/Fail/Unknown counts match the expected values for a catalog containing several foods.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/054-decode-and-use-food-index.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
Do not change food tile layouts or provenance fields. Historical lookup and recipe evaluation behavior outside the indexed current-food queries are out of scope.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit that file.
- `crates/s3a-pack-food` already has `tempfile` as a dev-dependency. To construct malformed catalogs, assemble the other tiles exactly as `write_catalog` does, or rewrite a test archive through the public engine APIs; do not modify existing fixtures.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Skip decoding or consistency validation at open | food_index_corruption_fails_closed, food_index_mismatch_fails_closed |
| M2 | Restore linear scanning in `lookup_identity` | food_queries_use_decoded_index |
| M3 | Remove the consistency check while still decoding the index | food_index_mismatch_fails_closed |

## Exact commands
```bash
cargo test -p s3a-pack-food --test acceptance_054 --no-fail-fast
cargo test -p s3a-pack-food --no-fail-fast
cargo fmt --all -- --check
cargo clippy -p s3a-pack-food --no-deps --all-targets -- -D warnings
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
## 054-decode-and-use-food-index, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
