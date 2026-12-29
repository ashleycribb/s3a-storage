# 056 — Multi-tile atomic batch commit (staged tail + single A/B commit flip)

## Rules
- Branch from latest `origin/main` (`git fetch origin && git checkout -b feat/056-multi-tile-atomic-batch origin/main`).
- Do **not** merge, do **not** push to `main`, do **not** force-push.
- One feature only: multi-tile atomic batch writes on `TileWriter` (and `ConcurrentTileWriter` wrapper if present). Do **not** add a new tile type or change `S3A-TILE-SPEC.md` yet (the transaction record tile is `057`).
- Fail-first acceptance tests go in `crates/s3a-engine/tests/acceptance_056.rs` and must be committed **before** the fix, verified failing on current code, and left unedited afterward (other than `cargo fmt` if needed, which must be reported with before/after SHA-256).
- Do **not** edit existing tests, fixtures, or frozen spec vectors. No new crate dependencies. Code must be Windows-safe.
- Save a copy of this prompt at `prompts/056-multi-tile-atomic-batch.md` and append one entry to `prompts/LOG.md`.

## Goal & Invariants
Today `TileWriter::write_raw_hyper_tile` commits every tile individually (`commit_header_slot` per tile). If a multi-tile write crashes mid-sequence, earlier tiles are already visible while later tiles are missing.

Add `pub fn write_raw_hyper_tile_batch(&mut self, tiles: &[(&HyperTileHeader, &[u8])]) -> io::Result<Vec<u64>>` on `TileWriter` (and forward it on `ConcurrentTileWriter` if `ConcurrentTileWriter` wraps `TileWriter` write methods) with these fail-closed invariants:
1. **Sealed & empty handling:**
   - Call `self.ensure_writable()?` first so sealed archives fail closed (even for an empty batch).
   - An empty batch (`tiles.is_empty()`) is a no-op returning `Ok(Vec::new())` without bumping `generation`, flipping slots, or writing to disk.
2. **All-or-nothing pre-validation before any disk write or state mutation:**
   - Before writing a single byte, validate **every** tile in `tiles` with the exact same registry + addon-mask write gate as `write_raw_hyper_tile`, validate `slot_size_for(payload.len())?` for every tile, validate `tile_count.checked_add(tiles.len() as u32)`, `generation.checked_add(1)`, and sequence-number allocation for every tile.
   - If tile *k* fails validation (e.g., forbidden addon bit, payload too large, retired/disallowed registered tile), return the error with **zero** bytes written, **zero** tiles committed, and **unchanged** `TileWriter` in-memory state (`tile_count`, `generation`, `next_sequence`, `sequence_exhausted`, `current_tile_id`, `packed_data_end`).
3. **Staged tail + single flush barrier + AFTER-GATE on every staged tile:**
   - Seek to `start_offset = self.data_end()` and write all `N` tile slots sequentially (header + payload + zero padding to each tile's `slot_size`).
   - Assign contiguous `tile_index` (`self.tile_count + i`), monotonic `sequence_number`, `tile_id`, `data_crc32`, `payload_bytes`, `file_uuid`, `generation`, and `header_crc32` matching `write_raw_hyper_tile`'s conventions.
   - Run one data flush barrier (`self.file.flush()?; self.file.sync_data()?;`).
   - Run `crate::compactor_gates::verify_written_tile_from_disk` on **every** staged tile before committing.
   - Check the existing `INJECT_CRASH_BEFORE_COMMIT` fault-injection hook (`#[cfg(any(test, feature = "fault-injection"))]`) right before `commit_header_slot`.
4. **Single atomic A/B commit flip:**
   - Call `self.commit_header_slot(self.tile_count + n, self.addon_mask, next_data_end)?` **once** for the entire batch — advancing `generation` by **exactly 1** regardless of `N`.
   - Must work identically on legacy (128 KiB-stride), packed, and manifest-slots (`NA-19`) archives.
   - On any error before `commit_header_slot` succeeds (including `INJECT_CRASH_BEFORE_COMMIT`), leave all `TileWriter` in-memory counters unchanged so the archive's committed state is untouched; a fresh `TileReader::open` must see **zero** tiles from the failed batch, and a subsequent `TileWriter::open_append` must recover cleanly and be able to commit new tiles without corruption.

## Fail-First Acceptance Tests (`crates/s3a-engine/tests/acceptance_056.rs`)
Write real integration tests covering all of the following (must fail to compile or fail assertions before implementation):
1. `batch_commits_all_tiles_in_single_generation_legacy_and_packed`:
   - Write a 3-tile batch on both a legacy archive and a packed + manifest-slots archive.
   - Verify `generation` increased by exactly `1`, `tile_count` increased by `3`, all 3 tiles read back with exact distinct payloads and contiguous `tile_index` / monotonic `sequence_number`, and different batch inputs produce different payloads on readback.
2. `batch_validation_failure_is_all_or_nothing`:
   - Construct a 3-tile batch where tiles 0 and 1 are valid and tile 2 violates the addon-mask write gate (or exceeds max payload size).
   - Verify the call returns `Err`, the archive still has its prior `tile_count` and `generation`, and a subsequent valid write still succeeds cleanly with the expected next `tile_index` and `sequence_number`.
3. `batch_crash_before_commit_exposes_zero_tiles_and_recovers`:
   - Commit 1 baseline tile, then enable `INJECT_CRASH_BEFORE_COMMIT` (resetting it via a RAII guard so other tests never see it stuck) and attempt a 3-tile batch.
   - Verify the batch returns `Err(Interrupted)`, `TileReader::open` still sees **only** the 1 baseline tile (zero tiles from the crashed batch) and the unchanged generation, and `TileWriter::open_append` can subsequently commit a new tile that reads back cleanly.
4. `batch_refuses_sealed_archive_and_empty_batch_is_noop`:
   - Verify empty batch on an open archive returns `Ok(vec![])` without incrementing `generation`.
   - Verify a sealed archive refuses both non-empty and empty batches (fail closed).

## Mutation Checks (required — run each, record exact failing test, restore)
- **M1:** Commit inside the loop (one `commit_header_slot` per tile instead of one per batch) -> `batch_commits_all_tiles_in_single_generation_legacy_and_packed` (and crash test) must fail.
- **M2:** Validate tiles lazily inside the write loop after writing tile 0 to disk -> `batch_validation_failure_is_all_or_nothing` must fail.
- **M3:** Skip the `INJECT_CRASH_BEFORE_COMMIT` / rollback protection before `commit_header_slot` -> `batch_crash_before_commit_exposes_zero_tiles_and_recovers` must fail.
- **M4:** Skip `ensure_writable()` on `write_raw_hyper_tile_batch` -> `batch_refuses_sealed_archive_and_empty_batch_is_noop` must fail.

## Verification & Report
Run and report exact outputs/counts on Windows:
1. Fail-first commit (`acceptance_056.rs` + prompt) + SHA-256 of `acceptance_056.rs`.
2. `cargo test -p s3a-engine --test acceptance_056 --no-fail-fast`
3. `cargo test -p s3a-engine --no-fail-fast`
4. `cargo fmt --all -- --check`
5. `cargo clippy -p s3a-engine --lib --test acceptance_056 --no-deps -- -D warnings`
6. M1–M4 mutation results.
7. Push `feat/056-multi-tile-atomic-batch` and report base SHA, commits, changed files, test hashes, and PR creation link. **Do not merge before Ashley reviews.**
