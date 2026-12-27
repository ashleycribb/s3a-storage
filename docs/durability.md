# S3A Durability & Crash Recovery Contract

This specification documents the S3A dual-generation header architecture, append ordering barriers, compaction replacement protocol, and crash recovery guarantees under unexpected process termination and system restarts.

---

## 1. Dual-Slot A/B Header Model

Every S3A archive begins with a fixed 512-byte `DualFileHeader` structure aligned to 8-byte boundaries.

```
+-------------------------------------------------------------------------------+
|                           S3A Archive File Layout                             |
+-------------------------------------------------------------------------------+
| Byte 0..63    : Slot A (64-byte FileHeader)                                   |
| Byte 64..127  : Slot B (64-byte FileHeader)                                   |
| Byte 128..511 : Reserved Padding Zeroes (384 bytes)                           |
| Byte 512..    : Hyper-Tiles (128 KB each, page-aligned)                       |
+-------------------------------------------------------------------------------+
```

### Slot Structure (`FileHeader`, 64 bytes)

See [S3A-TILE-SPEC.md §2.2](spec/S3A-TILE-SPEC.md).

### Active Slot Resolution Algorithm (`resolve_active_header`)
On archive open or recovery:
1. Verify Slot A: magic per [S3A-TILE-SPEC.md §2.2](spec/S3A-TILE-SPEC.md), `version == 1`, and `header_crc32 == compute_header_crc32(slot_a)`.
2. Verify Slot B the same way.
3. Decision matrix:
   - **Both valid**: Select slot with highest `generation`. If generations match, Slot A wins.
   - **Slot A valid, Slot B invalid**: Select Slot A.
   - **Slot B valid, Slot A invalid**: Select Slot B.
   - **Both invalid**: Return `S3AError::CorruptedHeader` (fail-closed to prevent silent data corruption).

---

## 2. Append Ordering & Data Flush Barriers

All Hyper-Tile writes follow a strict three-phase commit sequence:

```
[Phase 1: Write Data]       [Phase 2: Data Sync Barrier]      [Phase 3: Header Slot Commit]
Write 128 KB tile bytes  ->  file.flush()                 ->   Write alternate slot
(Header + payload + pad)     file.sync_data()                  (Next gen, tile_count + 1)
                                                               file.flush()
                                                               file.sync_all()
```

### Guarantees:
- Tile payloads are physically synced to underlying storage via `file.sync_data()` before the file header slot is updated.
- If a crash occurs before Phase 3 completes, the active header still points to the prior committed `tile_count`, rendering the partial or uncommitted tile bytes invisible to readers.

---

## 3. Recovery Protocol (`recover_archive` & `TileWriter::open_append`)

When opening an existing archive for read, append, or recovery:
1. **Header Slot Evaluation**: Run `resolve_active_header` to find the active valid generation and committed `tile_count`.
2. **Torn EOF Truncation**:
   - Compute expected archive file size: `expected = 512 + committed_tile_count * 131,072`.
   - If actual `file_len > expected`: The file suffered an interrupted tile write or crash before header commit. The recovery routine calls `file.set_len(expected)`, followed by `file.flush()` and `file.sync_all()`.
3. **Orphan Compaction Temp Cleanup**:
   - Call `clean_orphan_temps(path)` to remove abandoned compaction and swap artifacts (`*.compact.*`, `*.tmp.*`, `*.old.*`).
4. **Append Resumption**:
   - Seek to `expected` EOF.
   - Next append targets the alternate header slot with `generation = active_generation + 1`.

---

## 4. Compaction & Atomic Replacement Protocol

Compaction merges and purges tombstones without in-place mutation of the live archive:

```
[Step 1: Generate Temp Path]
unique_compact_temp_path(&live_path)
-> live.compact.{pid}.{unix_nano}_{nonce}.s3a

[Step 2: Compact to Temp File]
Compactor::compact(&[input_paths], &temp_path)
- Telemetry tombstones purged via O(N) HashMap deduplication
- Domain pack tiles (10..=15) and unspecialized tiles copied through intact
- addon_mask bitwise OR accumulated onto temp archive
- sync_all() called on completed temp archive

[Step 3: Atomic Replace]
atomic_replace(&temp_path, &live_path)
- POSIX `rename`; Windows `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`
- Sync parent directory / live file handle

[Step 4: Cleanup on Failure]
If compaction or replacement fails, temp file is unlinked immediately.
Live archive remains entirely untouched and readable.
```

---

## 5. Crash Outcome Matrix

The following fault-injection scenarios are verified in `crates/s3a-engine/tests/durability_crash_harness.rs`:

| Scenario | Injected Failure State | Recovery Action | Post-Recovery Guarantees |
|:---|:---|:---|:---|
| **Active Slot Corrupted** | 4 bytes zeroed/scrambled in active Slot A header (CRC invalid) | `resolve_active_header` falls back to Slot B | Reader sees Generation N-1; append overwrites corrupt Slot A as Generation N+1 |
| **Torn EOF Partial Tile** | Process killed after appending 40 KB of a 128 KB tile | `open_append` / `recover_archive` truncates file to `512 + N * 131072` | Torn bytes removed; file size exact; checksums pass; appends resume safely |
| **Uncommitted Full Tile** | 128 KB tile written + synced, but process killed before header slot commit | Active header reflects prior `tile_count = N`; recovery truncates uncommitted tile | Reader sees N tiles; no ghost tiles; appends cleanly overwrite uncommitted slot |
| **Mid-Compact Abandoned Temp** | Compactor crashes while writing `foo.compact.<pid>.<ts>.s3a` | `open_append` / `recover_archive` cleans orphan temps matching `{stem}.compact.*` | Live archive `foo.s3a` unaffected; disk space reclaimed; reader intact |
| **Atomic Replace Success** | Compaction succeeds and replaces live file atomically | Atomically renames temp -> live with sync barrier | Tombstones purged; only active records visible; no orphan temporary files |
| **Pack Tile & Mask Preservation** | Compacting archive with Scholar Pack tiles (10..=15) + external pack tiles | Copy-through preserves pack tiles and tombstones; OR-accumulates `addon_mask` | `ADDON_EDU` and other pack masks preserved; pack records intact; checksums pass |

---

## 6. Scope Boundaries & Non-Goals (Phase 1)

> [!NOTE]
> S3A provides **single-writer crash resilience** via dual-generation slots and write barriers. This is a robust append/compaction durability harness, not a full distributed transactional database.

### What Phase 1 Durability Covers:
- Process crash, `SIGKILL`, or OS abnormal termination during writes or compaction.
- Torn writes on append and graceful truncation back to the last atomic commit.
- Active header slot corruption recovery via redundant alternate slot.
- Atomic file replacement for compaction and background garbage collection.

### Non-Goals (Explicitly Out of Scope for Phase 1):
- **Multi-writer concurrent locking**: S3A assumes a single writer process (or coordinator) at a time per archive.
- **Physical drive power-loss without write cache flush**: Physical disks with volatile, unbuffered write caching disabled may reorder underlying controller buffers unless enterprise write-through drives are used.
- **ACID Distributed Transactions**: S3A does not claim multi-file distributed 2PC or distributed WAL.
- **Undo logging for partially overwritten files**: S3A uses append-only storage and atomic file replacement; it never writes record data in-place.

---

## 7. Alternating Manifest Slots (Opt-In `FLAG_MANIFEST_SLOTS = 0x0080`, NA-19)

Archives written with `TileWriter::create_with_manifest_slots` (or `create_with_manifest_slots_and_uuid`) opt into a new header family using bytes `128..448` of the existing 512-byte header region (leaving `FILE_HEADER_SIZE = 512` and all tile offsets unchanged for both stride and `FLAG_PACKED_SLOTS = 0x0040` layouts):

```
Byte 0..63    : Legacy FileHeader Slot A (64 B; carries FLAG_MANIFEST_SLOTS = 0x0080)
Byte 64..127  : Legacy FileHeader Slot B (64 B; carries FLAG_MANIFEST_SLOTS = 0x0080)
Byte 128..255 : ManifestSlot A (128 B, magic "S3AMNF01", CRC32C)
Byte 256..383 : ManifestSlot B (128 B, magic "S3AMNF01", CRC32C)
Byte 384..447 : ManifestSlotPointer (64 B, magic "S3AACT01", active_slot 0/1, generation, CRC32C)
Byte 448..511 : Reserved Padding Zeroes (64 B)
```

### Opt-In & Backward Compatibility
- Default writers (`TileWriter::create*`) do **not** set `FLAG_MANIFEST_SLOTS` and leave bytes `128..512` zeroed, preserving the existing on-disk family byte-for-byte.
- Existing archives (stride, packed-slots `0x0040`, seal v1/v2) have `FLAG_MANIFEST_SLOTS` unset and report `ManifestRecoveryStatus::NotEnabled`.
- Pre-NA-19 readers reject `FLAG_MANIFEST_SLOTS` (`0x0080`) with `S3AError::UnsupportedHeaderFlags` rather than misreading the header.
- Seal v1 refuses `FLAG_MANIFEST_SLOTS` archives with `InvalidInput` (use seal v2).

### Commit Sequence (Single Atomic Flip)
1. Write tile payload (or seal v2 footer data) and `sync_data()`.
2. Write the inactive `ManifestSlot` (`generation + 1`, `tile_count`, `data_end`, optional `seal_generation` / `seal_hash` / `prev_seal_hash`, `slot_crc32`) and `sync_data()`.
3. Write the inactive legacy `FileHeader` slot (carrying `FLAG_MANIFEST_SLOTS`, plus `FLAG_PACKED_SLOTS` when packed) and `sync_data()`.
4. Final single write: update `ManifestSlotPointer` (`active_slot`, `generation + 1`, `pointer_crc32`) and `sync_all()`.

### Reader Resolution & Recovery Honesty (`resolve_manifest_slots`)
- **Active slot valid and pointer valid with matching generation**: return active slot (`ManifestRecoveryStatus::Active`). If the inactive slot holds non-zero invalid bytes (e.g., mid-slot-write crash before flip), report `inactive_slot_torn: Some(idx)`.
- **Active slot torn/CRC-invalid, other slot valid**: recover to the other slot and return `ManifestRecoveryStatus::RecoveredToPreviousGeneration` naming the recovered generation, torn slot, and seal state for that generation.
- **Pointer torn/CRC-invalid or generation mismatch**: never silently trust `active_slot`; return `RecoveredToPreviousGeneration` with `pointer_invalid: true` selecting the valid slot (highest generation if both are valid).
- **Both manifest slots invalid**: fail closed with `S3AError::ManifestSlotsCorrupted`.

### Integrity Note (Unchanged)
The seal-chain head reference (`seal_generation`, `seal_hash`, `prev_seal_hash`) and slot CRC (`slot_crc32`) provide **hash/CRC integrity only — not cryptographic authenticity or authorship**. Storing the seal head in a manifest slot commits to the seal chain reference; it does not turn the manifest slot into a signature.

