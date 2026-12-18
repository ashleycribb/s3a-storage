# SRS — Scholar Research Snapshot Specification

**Specification Identifier:** SECS-SRS-1.0.0  
**Status:** Canonical Reference Specification  
**Version:** 1.0.0  
**Target File Format:** `*.snapshot.s3a` (S3A Binary Sector Container)  
**Target Audience:** Storage Architects, Data Engineers, Rust/WASM Developers, Academic Reproducibility Auditors  

---

## 1. Specification Goals

The **Scholar Research Snapshot (SRS)** defines the canonical, portable research object for the Scholar Explorer platform. It fulfills five strict scientific requirements:

1. **Portable**: Encapsulated into a single, self-contained binary file that moves frictionlessly between Web browsers, cloud servers, local workstations, and archival repositories.
2. **Versioned**: Every snapshot represents an immutable, point-in-time state checkpoint with a Git-like parent pointer for branchable research lineage.
3. **Deterministic**: Given identical research inputs and human decisions, the snapshot packing produces bit-for-bit identical binary sectors.
4. **Reproducible**: Third-party auditors can replay every agent run and human review decision from the snapshot without access to the original runtime environment.
5. **Privacy Preserving**: Strictly excludes environment variables, user credentials, API keys, and unreferenced local filesystem paths.

---

## 2. File Format Architecture: The S3A Binary Container

Snapshots use the **`.snapshot.s3a`** (or `.s3a`) file extension.

Rather than packing loose, slow JSON files inside a compressed ZIP archive (which introduces CPU decompression overhead and multi-second JSON parsing latency), **SRS is an S3A container: a 512-byte file header followed by 131,072-byte hyper-tiles**.

### Physical File Layout

```
OFFSET                    BYTE SIZE   SECTION                         DESCRIPTION
──────────────────────────────────────────────────────────────────────────────────────────────────
0x00000000                512         File header                     S3A dual-slot header (`FILE_HEADER_SIZE`).
512 + i * 131072          131072      Hyper-tile at tile index i      One hyper-tile (`HYPER_TILE_SIZE`): 512-byte header plus payload.
—                         131072      Tile 10 `human_lrs`             64-byte `HumanLrsRecord` rows.
—                         131072      Tile 11 `ai_trace_log`          64-byte `AiTraceRecord` rows.
—                         131072      Tile 12 `academic_papers`       64-byte `AcademicPaperRecord` rows.
—                         131072      Tile 13 `research_graph`        64-byte `ResearchGraphEdgeRecord` rows.
—                         131072      Tile 14 `srs_workspace`         64-byte `SrsWorkspaceRecord` rows.
—                         131072      Tile 15 `srs_manifest`          Snapshot manifest record (§3) inside the hyper-tile.
```

Tile index `i` is the on-disk position, not the type id. Empty tile types are omitted, so types 10–15 are not a fixed six-tile prefix. Each present hyper-tile still occupies 131,072 bytes. Record structs for tiles 10–14 stay 64 bytes.

---

## 3. Section 3: Manifest Header (Hyper-Tile 15)

Hyper-tile 15 stores one 512-byte `SrsManifestHeader` record. The 512-byte block at offset 0 is the S3A file header, not this struct:

```rust
#[repr(C, align(8))]
pub struct SrsManifestHeader {
    pub magic: [u8; 8],                // b"S3ASTOR1"
    pub schema_version: u32,           // SRS Specification version (e.g. 1)
    pub archive_flags: u32,            // Bit 0: IS_IMMUTABLE, Bit 1: IS_SNAPSHOT, Bit 2: WASM_EXPORTED
    pub project_uuid: [u64; 2],        // 128-bit persistent project identifier
    pub snapshot_uuid: [u64; 2],       // 128-bit unique checkpoint identifier
    pub parent_snapshot_uuid: [u64; 2],// 128-bit parent checkpoint (0 if root)
    pub origin_session_uuid: [u64; 2], // 128-bit session identifier
    pub created_at_sec: u64,           // Unix epoch timestamp (seconds)
    pub tile_count: u32,               // Number of Hyper-Tiles in container
    pub total_records: u64,            // Total record count across all tiles
    pub crc32c_checksum: u32,          // Hardware CRC32C of entire archive payload
    pub reserved: [u8; 436],           // Zero-padded to exact 512-byte sector boundary
}
```

---

## 4. Section 4: Workspace Metadata (Tile 14)

Defines the active scholarly inquiry context:
- **Research Question**: The natural language inquiry guiding synthesis (supports evolutionary versions).
- **Active Collections**: Bitmask and naming of selected collections (e.g. `gno_vault`, `openalex_recent`).
- **Topic Centroid**: 3D Skilling Hilbert coordinate cluster centroid representing the query embedding space.
- **Search Constraints**: Publication year ranges, peer-review filters, and open-access mandates.

---

## 5. Section 5: Corpus Works (Tile 12)

Every selected academic work is stored as a 64-byte `AcademicPaperRecord`:
- `topic_x`, `topic_y`, `topic_z`: 3D coordinates on the Skilling compact Hilbert space.
- `doi_prefix_hash`, `doi_suffix_hash`: 64-bit cryptographic hashes for $O(1)$ DOI lookups.
- `citation_count`: Published citations.
- `flags`: Open-Access flag, peer-review certification bit, retraction status.

---

## 6. Section 6: Evidence & Claims Graph (Tile 13)

Evidence relationships connect scholarly claims to supporting or refuting corpus works:
- Stored as 64-byte `ResearchGraphEdgeRecord` structs.
- **Predicate IDs**:
  - `1`: `SUPPORTS` (Empirical evidence verifies the claim)
  - `2`: `CONTRADICTS` (Empirical evidence refutes or limits the claim)
  - `3`: `CONTEXTUAL` (Passage provides background or boundary condition)
  - `4`: `INCONCLUSIVE` (Under-specified or conflicting evidence)
- **Weight**: 32-bit float representing extraction confidence and sample-size weight.

---

## 7. Section 7: Provenance Ledger (Tiles 10 & 11)

Maintains the complete, tamper-proof dual-actor interaction audit trail:
- **`HumanLrsRecord` (Tile 10)**:
  - 64-byte Pod record capturing every human researcher decision (`questioned`, `delegated`, `decided`, `annotated`).
  - Contains actor hash, verb ID, decision score, and direct `S3ACoordinate` pointer to the corresponding AI trace.
- **`AiTraceRecord` (Tile 11)**:
  - 64-byte Pod record capturing every autonomous agent action (`searched`, `synthesized`, `verified`, `flagged`).
  - Contains agent ID, confidence rating, tool execution hash, and direct pointer back to the triggering human decision.

---

## 8. Section 8: Import Protocol & Validation

When an S3A engine intakes a `.snapshot.s3a` file:
1. **Magic & Boundary Check**: Validates the 512-byte file header magic `S3A1`. Hyper-tile 15's `SrsManifestHeader` carries magic `S3ASTOR1`.
2. **CRC32C Validation**: Verifies the payload checksum.
3. **Compatibility Negotiation**: Validates `schema_version <= CURRENT_SRS_VERSION`. If older, runs zero-copy sector migration.
4. **Instant Ingestion**: Directly memory-maps the snapshot via `memmap2` with zero deserialization overhead.

---

## 9. Section 9: Local Lab Bootstrap

Once the snapshot is mounted locally:
1. **Immediate In-Memory Materialization ($O(1)$)**: Workspace filters, 3D paper clusters, and claims are active within 1 millisecond.
2. **Lazy PDF Retrieval**: Full-text PDFs are not required to be bundled inside the snapshot; they are retrieved asynchronously on-demand using the DOI/OA-URL references in Tile 12.
3. **Local Agent Wakeup**: The local autonomous research agent resumes execution from the exact point of the web session, honoring all human gating verdicts stored in Tile 10.
