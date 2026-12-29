# 053: preserve existing tile data during compaction copy-through

Decision D-053 (proposed default used below): the dedicated path bypasses only deprecated/retired lifecycle and layout-version write checks. Reserved-type and required-addon checks remain enforced. Also proposed: if an explicit erasure zeroes part of a copied tile, recompute that tile's data CRC so the erased copy is valid.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 6 of 7. Waits on: 052 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 053 is already used by another prompt, stop and report it.
- [`crates/s3a-engine/src/lib.rs:7708-7733`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7708-L7733): compaction copy-through loop calls `writer.write_raw_hyper_tile`.
- [`crates/s3a-engine/src/lib.rs:1542-1634`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L1542-L1634): `TileWriter::write_raw_hyper_tile` calls `registry.validate_write` at line 1563 and relocates header fields.
- [`crates/s3a-core/src/registry.rs:257-310`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/registry.rs#L257-L310): `validate_write` separately rejects deprecated, retired, reserved, missing-addon, too-old, and too-new tiles.
- [`crates/s3a-core/src/registry.rs:1198-1207`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/registry.rs#L1198-L1207) and [`crates/s3a-core/src/registry.rs:1269-1296`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-core/src/registry.rs#L1269-L1296): `with_global_registry_mut` and an example of registering deprecated and retired descriptors.
- [`crates/s3a-engine/src/compactor_gates.rs:205-285`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/compactor_gates.rs#L205-L285) and [`crates/s3a-engine/src/lib.rs:1271-1351`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L1271-L1351): input CRC checks and output slot framing.
- [`crates/s3a-engine/src/lib.rs:7563-7591`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L7563-L7591): compaction zeroes erased records inside copy-through tiles without updating `data_crc32` at that point.
- [`docs/spec/S3A-TILE-SPEC.md:500-505`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/spec/S3A-TILE-SPEC.md#L500-L505) and [`docs/schema-evolution.md:112-128`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/docs/schema-evolution.md#L112-L128).

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/053-compaction-copy-through-preservation origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
Existing registered tiles that became deprecated, retired, or newer-layout cannot be compacted, although copying them preserves data without creating a new domain write. TILE-SPEC §7.2 requires unknown tiles to be copied intact.

## Goal
- Add a private/crate-visible `TileWriter::write_copy_through_tile` used **only** by the `Compactor` copy-through loop. Do not expose it as a public API.
- Bypass only these normal-write restrictions: `DeprecatedTile`, `RetiredTile`, `UnsupportedLayoutVersionTooNew`, and `UnsupportedLayoutVersionTooOld`. Preserve original `record_layout_version` bytes, including legacy 0.
- Keep reserved-type checks and required-addon checks. Route every tile currently going through the copy-through loop through the new path.
- Before writing, verify the original input header CRC and data CRC, using only the existing explicitly defined legacy CRC rules. Verify `payload_bytes` matches the payload and the tile fits in its output slot. Use checked arithmetic. Do not recompute a CRC to hide corruption.
- Preserve payload bytes verbatim. Only relocation fields allowed by §7.2 may change: `tile_id`, `tile_index`, `generation`, `file_uuid`, and header CRCs. Avoid the normal writer's fill-in behavior where it would change a preserved layout or metadata field.
- Exception required by §7.2: explicit erasure still zeroes the targeted record bytes. If and only if this compaction performed such an erasure, recompute the copied tile's `data_crc32` from the erased payload after verifying the original CRC. Copy-through verification must distinguish this case explicitly.
- Normal public writes through `write_raw_hyper_tile`, `write_packed_hyper_tile`, and `write_hyper_tile` must continue rejecting deprecated, retired, and unsupported-layout tiles. Retire does not become readable: preserving opaque bytes must not make retired content readable through normal query APIs.
- Invalid copy-through framing or CRC returns a typed error; do not skip the tile silently.
- Preserve sealed refusal from 048, columnar validation from 050, and mark remapping from 052.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-engine/tests/acceptance_053.rs`.
- `copy_through_preserves_lifecycle_tiles`: Create a valid archive containing tiles with unique test type IDs while those IDs are still unregistered. Then register those IDs as deprecated, retired, and active (active with a different allowed layout, to represent a future layout). Compact and read the output with the structural reader. Assert type, layout version, flags, and payload are preserved, and only §7.2 relocation fields differ.
- `copy_through_different_archives_differ`: Compact two archives containing different unknown and registered copy-through payloads; assert each output contains exactly its own distinct bytes.
- `normal_writes_still_reject`: After registering the same restricted types, assert normal `write_raw_hyper_tile` and `write_hyper_tile` still reject deprecated, retired, and future-layout tiles.
- `copy_through_rejects_corruption`: Corrupt a copy-through tile's data and, separately, its header; assert compaction fails. Use an internal test to call the dedicated writer with mismatched payload length and oversized payload and assert errors before writing.
- `copy_through_keeps_capability_and_erasure`: Assert a copied tile requiring a missing addon is still refused, and a reserved type is still refused. With an explicit erasure targeting a copied record, assert only that record is zeroed and the output tile has valid CRCs.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/053-compaction-copy-through-preservation.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
Do not change normal write validation or tile byte layouts. Tile fusion also copies tiles; report it as a separate follow-up rather than expanding this PR.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit that file.
- The registry is process-global. Use unique tile type IDs per test so parallel tests do not interfere.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Route compaction copy-through back through `write_raw_hyper_tile` | copy_through_preserves_lifecycle_tiles |
| M2 | Disable CRC or framing checks in the dedicated copy-through path | copy_through_rejects_corruption |
| M3 | Relax normal public writes as well | normal_writes_still_reject |
| M4 | Disable required-addon checks in copy-through | copy_through_keeps_capability_and_erasure |

## Exact commands
```bash
cargo test -p s3a-engine --test acceptance_053 --no-fail-fast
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
## 053-compaction-copy-through-preservation, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
