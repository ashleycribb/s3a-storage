# Isolate Retention Crash Injection — Results

- **Branch:** `fix/isolate-retention-crash-injection`
- **Base SHA (`origin/main`):** `4241e6b53a49280cc7d4373ef09cd96f26320ac1`

## Commits

1. `5f9bba1` — `test: add fail-first retention crash injection isolation test`
   - Added `crates/s3a-engine/src/retention_crash_isolation_tests.rs` (wired in `crates/s3a-engine/src/lrs_store.rs`) and `prompts/s3a-storage/isolate-retention-crash-injection.md`.
   - Verified fail-first on `4241e6b`: `cargo test -p s3a-engine --lib retention_crash_isolation_tests -- --nocapture` failed in the isolated subprocess because both concurrent single-tile and batch writes hit `Interrupted: Crash simulated between tile write and header commit switch` / `Crash simulated between batch tile write and header commit switch`.
2. `e8de574` — `fix(s3a-engine): scope retention crash injection to archive file_uuid`
   - Added `ScopedCrashBeforeCommitGuard` and `should_inject_crash_before_commit(file_uuid: [u64; 2])` in `crates/s3a-engine/src/compactor_gates.rs` under `#[cfg(any(test, feature = "fault-injection"))]`, preserving `INJECT_CRASH_BEFORE_COMMIT` and `reset()` for integration tests (`crates/s3a-engine/tests/acceptance_056.rs` and `crates/s3a-engine/tests/checkpoint_compaction_gates.rs`).
   - Added `ConcurrentTileWriter::file_uuid(&self) -> [u64; 2]` in `crates/s3a-engine/src/concurrent_writer.rs`.
   - Updated `TileWriter::write_tile_slot` and `TileWriter::write_raw_hyper_tile_batch` in `crates/s3a-engine/src/lib.rs` to call `should_inject_crash_before_commit(self.file_uuid)`.
   - Updated `crates/s3a-engine/src/lrs_store_retention_tests_051.rs` to use `arm_retention_crash_injection(&store)` returning `ScopedCrashBeforeCommitGuard`.
   - Updated `crates/s3a-engine/src/retention_crash_isolation_tests.rs` to share `arm_retention_crash_injection(&store)` and added `scoped_crash_injection_cleared_after_panic` and `post_crash_same_writer_triggers_header_crc_mismatch`.

## Test File SHA-256 Hashes

- `crates/s3a-engine/src/lrs_store_retention_tests_051.rs` (flagged edit: switched crash hook from process-wide `INJECT_CRASH_BEFORE_COMMIT` to `ScopedCrashBeforeCommitGuard` via `arm_retention_crash_injection` so concurrent tests on separate archives are unaffected):
  - Before (`4241e6b`): `00B003742BA9A56FEB07BE870EF89370C1890617CEF7EAEF167554BB87CA664B`
  - After (`e8de574`): `12CD22BC165AE6817D266C70A5249A6D1AD36076F276887B0E809B5103B25DBE`
- `crates/s3a-engine/src/retention_crash_isolation_tests.rs` (revised in fix commit to use shared `arm_retention_crash_injection(&store)`, add panic-cleanup test, add deterministic CRC consequence test, and apply `rustfmt`):
  - Fail-first (`5f9bba1`): `5AAE889B47CC068D7DC379B76044D6C018E4D94027561AE3554375C4F7530036`
  - After fix + `rustfmt` (`e8de574`): `B7BE58D6BBA9D6B9808E01CA3B6D8CF32D976EFC2586445DF75CBAF870F07713`

## Mutation Check

Temporarily reverted `arm_retention_crash_injection` in `crates/s3a-engine/src/lrs_store_retention_tests_051.rs` to set `INJECT_CRASH_BEFORE_COMMIT` globally, then ran `cargo test -p s3a-engine --lib retention_crash_isolation_tests -- --nocapture`:
- Result: `2 passed; 1 failed`
- Exact failing test: `lrs_store::retention_crash_isolation_tests::retention_crash_injection_isolates_concurrent_single_and_batch_writes` (both single-tile and batch concurrent writer threads failed with `Interrupted: Crash simulated...`).
- Restored the fix via `git checkout -- crates/s3a-engine/src/lrs_store_retention_tests_051.rs`.

## Deterministic CRC Consequence Check & Production Error Analysis

- `lrs_store::retention_crash_isolation_tests::post_crash_same_writer_triggers_header_crc_mismatch` passed:
  - Armed `ScopedCrashBeforeCommitGuard` on a `TileWriter`, wrote tile 1 -> failed with `io::ErrorKind::Interrupted` (`Crash simulated between tile write and header commit switch`).
  - Dropped the guard, then wrote tile 2 on the same `TileWriter` -> failed with `io::ErrorKind::InvalidData` containing `"After-gate output tile header CRC mismatch on disk"`.
- **Production (non-test) write error analysis (no production write/recovery behavior changed in this PR):**
  - `TileWriter::write_tile_slot` (`crates/s3a-engine/src/lib.rs:1512-1561`) and `TileWriter::write_raw_hyper_tile_batch` (`crates/s3a-engine/src/lib.rs:1906-1958`) write at the current OS file cursor without seeking to `self.data_end()` first.
  - Real non-test errors in `self.file.sync_data()?`, `verify_written_tile_from_disk` (which explicitly calls `file.seek(SeekFrom::End(0))?` before returning `Err(InvalidData)` on CRC mismatch), or `self.commit_header_slot(...)` (which seeks to header/manifest offsets near byte 0 and does not seek back to `data_end()` on error) can leave `self.tile_count` / `self.packed_data_end` unchanged while the OS file cursor is at `tile_offset + slot_size` (or in the header/manifest region). A subsequent write on the same `TileWriter` instance would then write at that stale cursor rather than `self.data_end()`.

## Verification Results (Windows)

- `cargo test -p s3a-engine --lib --no-fail-fast` (20 parallel runs):
  - 19/20 runs passed (`96 passed; 0 failed; 2 ignored`).
  - Run 3/20 had 1 unrelated timing failure in `tests::test_background_compactor_lifecycle` (`Background compactor should have flushed batched records`).
  - Zero `Interrupted: Crash simulated...` or `After-gate output tile header CRC mismatch on disk` failures across all 20 runs; `concurrent_writer::tests::test_concurrent_tile_writer_parallel_threads` and `lrs_store::tests::test_document_store_crud_and_concurrency` passed in 20/20 runs.
- `cargo test --workspace --exclude s3a-ledger --exclude s3a-trace --exclude s3a-runledger --exclude s3a-harness --exclude s3a-cli --no-fail-fast`:
  - Exit 0 (all included crates passed).
- `cargo test -p s3a-engine --no-fail-fast`:
  - Exit 0 (all unit, integration, and doc-test suites passed, including `acceptance_056` and `checkpoint_compaction_gates`).
- `cargo fmt -p s3a-engine -- --check`:
  - Exit 0.
- `cargo clippy -p s3a-engine --lib --no-deps`:
  - Exit 0 (0 warnings in modified files; 37 pre-existing warnings in untouched files).
