# 058 — `TileFusionEngine` copy-through and `addon_mask` preservation

## Rules
- Branch from latest `origin/main` (`git fetch origin && git checkout -b fix/058-fusion-copy-through origin/main`).
- Do **not** merge, do **not** push to `main`, do **not** force-push.
- One feature only: update `TileFusionEngine::fuse_pass` in `crates/s3a-engine/src/lib.rs` to preserve input `addon_mask` bits and route passthrough tiles through `053`'s `TileWriter::write_copy_through_tile` instead of `write_raw_hyper_tile`.
- Fail-first acceptance tests go in `crates/s3a-engine/tests/acceptance_058.rs` and must be committed **before** the fix, verified failing on current code, and left unedited afterward (other than `cargo fmt` if needed, reported with before/after SHA-256).
- Do **not** edit existing tests, fixtures, or frozen vectors. No new dependencies. Windows-safe.
- Save a copy of this prompt at `prompts/058-fusion-copy-through.md` and append one entry to `prompts/LOG.md`.

## Goal & Invariants
In `crates/s3a-engine/src/lib.rs`, `TileFusionEngine::fuse_pass` (around L3031–L3078) still:
1. Creates the output `TileWriter` without carrying forward the bitwise OR of all input archives' `addon_mask` values.
2. Copies non-telemetry passthrough tiles via `writer.write_raw_hyper_tile(&h, &payload)?` (L3077), which runs `registry.validate_write` and rejects deprecated, retired, or newer-layout registered tiles contrary to `S3A-TILE-SPEC.md` §7.2 (and rejects pack tiles when `addon_mask` was not carried over).

Fix `TileFusionEngine::fuse_pass` to match `053`'s `Compactor` contract:
1. Accumulate `merged_addon_mask |= reader.addon_mask()` across all input archives and set it on the output `TileWriter` before writing tiles (matching how `Compactor` preserves `addon_mask`).
2. Replace `writer.write_raw_hyper_tile(&h, &payload)?;` at the passthrough loop with `writer.write_copy_through_tile(&header, &payload, false)?;` so passthrough tiles (deprecated, retired, newer `record_layout_version`, pack tiles, and unknown tiles) are preserved byte-for-byte with original `data_crc32`, `payload_bytes`, `record_layout_version`, and `tile_type` without hitting `registry.validate_write`.
3. Keep `TileFusionEngine`'s existing BEFORE-GATE verification, telemetry deduplication/fusion, `RECORD_ROOT` drop, and retry/quarantine behavior intact.

## Fail-First Acceptance Tests (`crates/s3a-engine/tests/acceptance_058.rs`)
1. `fusion_preserves_addon_mask_and_pack_passthrough_tile`:
   - Build two input archives with telemetry tiles, where input 1 has a pack addon bit set (e.g. `ADDON_EDU` or `ADDON_FOOD`) and carries a matching pack passthrough tile with a distinct payload.
   - Run `TileFusionEngine::fuse_telemetry_tiles(&[in1, in2], &out)`.
   - Verify fusion succeeds, `MmapReader::open(&out)` has the input's `addon_mask` preserved, `verify_checksums()` passes, and the passthrough tile's `tile_type`, `record_layout_version`, `data_crc32`, and exact payload bytes match the input (and a second run with different passthrough payload bytes produces those different bytes).
2. `fusion_preserves_deprecated_retired_and_newer_layout_registered_tiles`:
   - Register (or use `s3a-core` global registry with unique high tile type IDs so parallel tests never collide) a deprecated tile, a retired tile, and a tile whose `record_layout_version` is newer than the registry's `current_layout_version` (written before deprecation/retirement or via raw archive construction matching `acceptance_053.rs`).
   - Run `TileFusionEngine::fuse_telemetry_tiles` across inputs containing telemetry + those tiles.
   - Verify fusion succeeds and all three passthrough tiles survive byte-for-byte with intact `tile_type`, `record_layout_version`, `data_crc32`, and payload.

## Mutation Checks (required — run each, record exact failing test, restore)
- **M1:** Switch `write_copy_through_tile` back to `write_raw_hyper_tile` in `TileFusionEngine::fuse_pass` -> `fusion_preserves_deprecated_retired_and_newer_layout_registered_tiles` must fail.
- **M2:** Drop `merged_addon_mask` propagation on the output writer in `TileFusionEngine::fuse_pass` -> `fusion_preserves_addon_mask_and_pack_passthrough_tile` must fail.

## Verification & Report
Run and report exact outputs/counts on Windows:
1. Fail-first commit (`acceptance_058.rs` + prompt) + SHA-256 of `acceptance_058.rs`.
2. `cargo test -p s3a-engine --test acceptance_058 --no-fail-fast`
3. `cargo test -p s3a-engine --no-fail-fast`
4. `cargo fmt -p s3a-engine -- --check`
5. `cargo clippy -p s3a-engine --lib --test acceptance_058 --no-deps -- -D warnings`
6. M1–M2 mutation results.
7. Push `fix/058-fusion-copy-through` and report base SHA, commits, changed files, test hashes, and PR creation link. **Do not merge before Ashley reviews.**
