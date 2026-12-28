# Stratified Simplicial Storage Architecture (S3A)

[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](LICENSE-MIT)
[![Rust](https://img.shields.io/badge/rust-stable-brightgreen.svg)](https://www.rust-lang.org)

**S3A** is a high-performance, crash-resilient, multi-modal columnar database and storage engine. It replaces traditional row-based databases and flat vector indexes with **bounded, self-indexing geometric manifolds** called **Hyper-Tiles**. 

High-dimensional states, spatiotemporal points, robotics kinematics, and continuous learning records are bounded by simplicial convex hulls and Bloom filters directly within 512-byte sector-aligned headers. Tile rejection is `can_reject_tile_time`, `can_reject_tile_range`, and `can_reject_tile_bloom` (time-range, bounds, and bloom), with zero-copy memory mapping.

**New here?** Start with [QUICKSTART.md](QUICKSTART.md). [docs/NEWCOMERS.md](docs/NEWCOMERS.md) points at the spec, and the [glossary](docs/GLOSSARY.md) defines the terms. Contributors and agents: see [AGENTS.md](AGENTS.md).

---

## Workspace Crates & Architecture

| Crate | Description |
| :--- | :--- |
| **[`s3a-core`](crates/s3a-core)** | `no_std` Hyper-Tile headers, record layouts, and `L<lvl>:T<tile>:R<offset>` coordinate addressing |
| **[`s3a-agent-registry`](crates/s3a-agent-registry)** | Domain-neutral Tile 18 AgentRegistryRecord (64-byte POD) and its tile-type descriptor |
| **[`s3a-simd`](crates/s3a-simd)** | `no_std` cosine similarity, 960-bit Bloom filter, and time/range/Bloom tile rejection |
| **[`s3a-engine`](crates/s3a-engine)** | `MmapReader`, `TileWriter` dual-slot A/B commits, L0 ring buffer, S3A-QL, and compaction |
| **[`s3a-cabi`](crates/s3a-cabi)** | C ABI (`cdylib`) over the S3A engine for foreign-language callers |
| **[`s3a-cli`](crates/s3a-cli)** | Command-line interface and tools for S3A multidimensional hyper-tile spatial storage |
| **[`s3a-harness`](crates/s3a-harness)** | Profile-based agent harness and Model Context Protocol (MCP) server for S3A |
| **[`s3a-agentfile-verify`](crates/s3a-agentfile-verify)** | Independent verifier for named agent (.s3a) files, written from docs/named-agent-file-v1.md. Shares no code with the harness or the scholar pack. |
| **[`s3a-pack-scholar`](crates/s3a-pack-scholar)** | Scholar Explorer Domain Pack for S3A Database (Tiles 10-15: Literature, Cognitive Provenance, SRS/LRS) |
| **[`s3a-pack-wearable`](crates/s3a-pack-wearable)** | Wearable Micro-Telemetry Domain Pack for S3A Database (Tile 3: Earbuds, Smart Rings, Wristbands) |
| **[`s3a-pack-robotics`](crates/s3a-pack-robotics)** | Robotics Kinematic & IMU Trajectory Domain Pack for S3A Database (Tile 4: Humanoids, Drones, Manipulators) |
| **[`s3a-pack-gis`](crates/s3a-pack-gis)** | GIS Surveying & Subsurface Topography Mesh Domain Pack for S3A Database (Tile 5: Point Clouds, LiDAR, Terrains) |
| **[`s3a-spatial`](crates/s3a-spatial)** | Spatial Computing Domain Pack for S3A Database (Tile 33: OGC GeoPose Basic-Quaternion records) |
| **[`s3a-pack-da`](crates/s3a-pack-da)** | Decentralized Data Availability & State Commitments Domain Pack for S3A Database (Tile 6: Rollups, State Roots, KZG) |
| **[`s3a-pack-ontology`](crates/s3a-pack-ontology)** | S3A Domain Pack for Web Ontologies (OWL), Axiom Grounding, and xAPI Profile Verification (Tiles 16..=17) |
| **[`s3a-pack-to`](crates/s3a-pack-to)** | S3A Domain Pack for Technical Order and OEM maintenance manual records (Tiles 41..=46, 49..=51, and 52) |
| **[`s3a-pack-food`](crates/s3a-pack-food)** | S3A Domain Pack for USDA FoodData Central records (Tiles 53..=59) |
| **[`s3a-can-bridge`](crates/s3a-can-bridge)** | S3A CAN bus bridge: J1939/OBD ingest, fail-closed fault-isolation triggers (Tiles 47..=48) |
| **[`s3a-wasm-snapshot`](crates/s3a-wasm-snapshot)** | Additive In-Memory WebAssembly Snapshot Engine for Scholar Explorer Web Application & AI Agents |
| **[`s3a-lrs-server`](crates/s3a-lrs-server)** | S3A xAPI 1.0.3 LRS Server. |
| **[`s3a-spec-vectors`](crates/s3a-spec-vectors)** | Conformance test vectors and vector generator for the S3A Hyper-Tile Storage Specification |
| **[`s3a-edge`](crates/s3a-edge)** | S3A Edge Profile: #![no_std] heapless flash writer with power-loss safety and trust chain |
| **[`s3a-vault`](crates/s3a-vault)** | S3A Digital Vault: cryptographic identity, physical asset custody, delegation grants, and gate network addressing |
| **[`s3a-vcs`](crates/s3a-vcs)** | Git-style version control for S3A archives: commits, refs, log, diff, merge, vault sync, and git export |
| **[`s3a-swarm`](crates/s3a-swarm)** | `s3a-swarm`: High-concurrency agent simulation and deterministic merge demo for S3A Git-Style Version Control. |
| **[`s3a-ledger`](crates/s3a-ledger)** | Usage metering and daily budget caps for agent actions. USD figures are cost estimates only; no payments. |
| **[`s3a-trace`](crates/s3a-trace)** | S3A Task Tracing & Fine-Tuning Replay Engine |
| **[`s3a-pack-clean`](crates/s3a-pack-clean)** | Clean Pack for S3A: raw-sealed intake, company rulebook, signed cleaned versions with provenance |
| **[`s3a-flat`](crates/s3a-flat)** | Flattened transport/storage form (.s3af) for sealed/export/backup/sync copies of S3A files: zero runs elided, byte-identical unflatten. Outside S3A core; the .s3a format is unchanged. |
| **[`s3a-runledger`](crates/s3a-runledger)** | Append-only, hash-chained, Ed25519-signed ledger of research plans, amendments and runs |
| **[`s3a-timestamp`](crates/s3a-timestamp)** | Anchor a hash with RFC 3161 timestamps from k-of-n independent TSAs (outside S3A core) |
| **[`s3a-pack-tdp`](crates/s3a-pack-tdp)** | Technical Data Package (TDP) pack for S3A: PDF metadata, AP242 STEP parsing, and BOM generation |
| **[`s3a-sandbox`](crates/s3a-sandbox)** | Work-queue sandboxes and isolated task runners for S3A |
| **[`s3a-cold-bench`](crates/s3a-cold-bench)** | NA-20 cold-reader point-lookup benchmark harness for S3A archives (zero new external dependencies) |

---

## Key Architectural Breakthroughs

### 1. Dual-Slot A/B Atomic Commits (Zero WAL Double-Write Penalty)
Traditional databases (SQL Server, Postgres) write data twice: first to a Write-Ahead Log (WAL), then to table pages. S3A uses sector-aligned (512-byte) A/B header slots with monotonic generation counters and hardware CRC32C. Commits are atomic 64-byte slot flips. In the event of power loss, torn writes are detected and truncated to the committed generation.

### 2. The 6 Advanced Metadata Subsystems
Every 128 KB Hyper-Tile includes a 512-byte header containing:
1. **Probabilistic Filter (`TileFilterMetadata`)**: 960-bit Bloom filter for discrete ID pruning (`can_reject_tile_bloom`; `sensor_id`, `actor_id`, `metric_id`).
2. **Cryptographic Provenance (`TileProvenanceMetadata`)**: 256-bit payload Merkle digest for tamper-proof AI audit trails.
3. **Lifecycle & Freshness (`TileLifecycleMetadata`)**: Exact soft-deletion tombstone counts, stratum tiers, and granular TTL boundaries.
4. **Multi-Tenant Security (`TileSecurityMetadata`)**: 64-bit Tenant ID and classification clearance bitmask.
5. **Columnar Encoding (`TileEncodingMetadata`)**: Frame-of-Reference (FoR) baselines and scales for zero-decompression random access.
6. **Learned Index Splines (`TileLearnedIndex`)**: Linear spline parameters providing $O(1)$ interpolated record searching.

### 3. Unified Multi-Modal Storage
S3A natively unifies multiple data domains in a single engine:
- **Time-Series Telemetry**: High-throughput sensor logging.
- **High-Dimensional Embeddings**: 128D FP32, 256D Int8 quantized, and 512D 4-bit packed vectors with algebraic retrieval.
- **Learning Record Store (LRS)**: xAPI / ADL educational analytics and AI agent reinforcement learning experience replays.
- **Robotics Kinematics**: 1 kHz continuous 3D trajectory ring-buffering.
- **3D GIS & Subsurface Topography**: LiDAR and geophysical point clouds with 3D simplicial hulls.
- **Blockchain / AI Data Availability**: L2 rollup state commitments and KZG proofs.

---

## Getting Started

### Prerequisites
- Rust 1.75+ (stable)
- Supported targets: Linux, macOS, Windows (`x86_64`, `aarch64`)

### Building & Testing
```bash
# Verify all crates compile
cargo check --workspace

# Run the workspace tests
cargo test --workspace
```

---

## Using S3A Like SQL Server

### 1. Start the Server Daemon
Run S3A as a background database daemon on TCP port `9333`:
```bash
cargo run -p s3a-cli -- serve-tcp 127.0.0.1:9333
```

### 2. Interactive SQL Query Shell (`sqlcmd` equivalent)
```bash
cargo run -p s3a-cli -- shell
```
```sql
===========================================================
  S3A Interactive SQL Shell (SQL Server / sqlcmd interface)
  Type S3A-QL queries ending with ';' or type 'exit' / 'quit'
===========================================================
s3a> INSERT TELEMETRY (1710892800, 10, 201, 98.6) INTO 'sensor.s3a';
Appended record. New coordinate address: L0:T0:R0

s3a> SIFT TELEMETRY FROM 'sensor.s3a' WHERE SENSOR_ID = 10;
Matched 1 records in 180µs:
  [0] L0:T0:R0 -> Timestamp: 1710892800, Sensor: 10, Metric: 201, Value: 98.60

s3a> FETCH RECORD AT L0:T0:R0 FROM 'sensor.s3a';
Record at L0:T0:R0: Timestamp: 1710892800, Sensor: 10, Metric: 201, Value: 98.60
```

### 3. Remote Network Queries
```bash
cargo run -p s3a-cli -- remote-query "SIFT TELEMETRY FROM 'sensor.s3a' WHERE SENSOR_ID = 10;" 127.0.0.1:9333
```

---

## AI Agent Integration: Model Context Protocol (MCP)

S3A includes native support for the **Model Context Protocol (MCP 2024-11-05)** over standard JSON-RPC `stdio`.

**The MCP server is read-only by default.** An AI tool that connects can query and inspect an archive, and it cannot change it. The write tools are neither listed nor callable unless you start the server with the explicit `--allow-writes` flag (off by default):

```bash
s3a mcp-server production.s3a                  # read-only (default)
s3a mcp-server production.s3a --allow-writes   # also exposes insert, delete, compact and export
```

Register S3A in Claude Desktop, Cursor, or Gemini (read-only):
```json
{
  "mcpServers": {
    "s3a-storage": {
      "command": "s3a.exe",
      "args": ["mcp-server", "production.s3a"]
    }
  }
}
```

Read tools (always available):
- `s3a_query`: Execute native S3A-QL `FETCH` and `SIFT` statements. In read-only mode `INSERT`, `DELETE`, `COMPACT`, `FUSE` and anything that does not parse are refused.
- `s3a_fetch_coordinate`: Instant $O(1)$ coordinate lookup (`L0:T0:R0`). Never creates a missing archive.
- `s3a_inspect_archive`: Inspect generation, slot state, Bloom filter, and CRC32C status.
- `s3a_search_library`, `s3a_get_synthesis_matrix`, `s3a_intake_srs`: read scholar records and mount a snapshot.

Write tools (only with `--allow-writes`):
- `s3a_insert_telemetry`: Real-time ingestion into L0 buffer & Hyper-Tiles.
- `s3a_delete_telemetry`: Transactional tombstoning.
- `s3a_compact_archive`: Purge tombstones and re-stratify Hyper-Tiles.
- `s3a_export_srs`: Write a snapshot file.

Note: tools take an optional `file` argument, so a connected AI can name any archive path the server process can read. Run the server with an account that can only see the archives you intend to share.

Verify MCP protocol compliance:
```bash
cargo run -p s3a-cli -- mcp-client test.s3a                  # read-only: the insert step is expected to be refused
cargo run -p s3a-cli -- mcp-client test.s3a --allow-writes   # also exercises the write path
```

---

## Empirical Benchmarks

Run any of the built-in reproducible benchmarks:

```bash
# Standard telemetry density and tile-rejection benchmark
cargo run -p s3a-cli -- benchmark

# Learning Record Store (LRS) & Bloom filter discrete ID pruning benchmark
cargo run -p s3a-cli -- benchmark-lrs

# Live concurrent L0 streaming ingestion & background compactor benchmark
cargo run -p s3a-cli -- stream-ingest live.s3a 3 20000

# Wearable 4KB Flash page zero-heap benchmark
cargo run -p s3a-cli -- benchmark-wearable

# Robotics 1 kHz kinematic trajectory benchmark
cargo run -p s3a-cli -- benchmark-robotics

# 3D GIS & LiDAR subsurface topographic mesh benchmark
cargo run -p s3a-cli -- benchmark-gis

# Blockchain & AI Data Availability block commitment benchmark
cargo run -p s3a-cli -- benchmark-da

# Hierarchical Tree of Hulls (BVH) logarithmic pruning benchmark
cargo run -p s3a-cli -- benchmark-bvh
```

### Measured Gains:
- **Embedded / Edge RAM**: 0 bytes heap allocation (`no_std` safe).

---

## Documentation & Specifications

- **[Autonomous Platform Engineering Pattern (Rehearsal Loop)](docs/PLATFORM-PATTERN.md)**: Generic rehearsal-driven simulation loop, declarative tournament formats, game packs, auto-filing of missing pages/logic, and real R2 visual evidence verification barriers.
- **[S3A Batched Synchronization Contract](docs/sync.md)**: Client-to-server batched synchronization contract between Scholar Explorer WebAssembly client, Google AI Studio agents, and the S3A LRS server.
- **[Formal Research Traceability Profile & Ontology](docs/vocab/scholar-xapi-profile.jsonld)**: W3C PROV-O aligned xAPI Profile (JSON-LD) and OWL Ontology (Turtle: `docs/vocab/scholar.ttl`) establishing human epistemic judgment invariants.
- **[S3A-QL v1 Language Specification & Query Contract](docs/s3a-ql-v1.md)**: Frozen grammar, statements (`FETCH`, `SIFT`, `INSERT`, `DELETE`, `COMPACT`, `FUSE`), pack domain handoff, and machine-readable error models.
- **[Production Operations Manual & DBA Runbook](docs/ops.md)**: Administrator operations (`inspect`, `verify`, `status`, `doctor`, `recover`, `compact`, `fuse`, `addon`, `snapshot`), machine-readable `--json` output, and recovery runbooks.
- **[S3A Pack Contract](docs/pack-contract.md)**: Modular domain pack architecture, wire tile ID allocation, and capability mask (`addon_mask`) fail-closed write gates.
- **[Durability & Crash Recovery Contract](docs/durability.md)**: Dual-slot A/B commit mechanics, append write barriers, and crash-safe compaction replacement.
- **[NA-20 Cold-Reader Point-Lookup Benchmark](docs/benchmarks/NA-20-cold-reader.md)**: Cold-process point-lookup receipts, baselines, and honesty limits for packed and sealed archives.
- **[Schema Evolution Contract](docs/schema-evolution.md)**: Hyper-tile record layout versioning (`record_layout_version`), global registry, and additive evolution rules.
- **[Scholar Ingestion & Snapshot Specification](docs/scholar-ingest.md)**: Ingestion of external literature corpora into Scholar Hyper-Tiles and portable SRS snapshot containers.
- **[Commercial Vision & Business Architecture](docs/VISION-BUSINESS.md)**: Autonomous agent data cleaning, problem scoping, human-in-the-loop governance, and commercial engagement flow.

---

## License

Dual-licensed under either:
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

