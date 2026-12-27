# S3A for newcomers

This page is short on purpose. It links to the normative documents instead of repeating them.

## What S3A is

An S3A archive is a single file:

- a 512-byte **file header** with two 64-byte header slots (A/B), so a crash during a commit leaves the older slot valid;
- then fixed-size **Hyper-Tiles** of 128 KiB (131,072 bytes). Each tile has a 512-byte header (type, record count, CRC32C checksums, generation, file UUID) and up to 130,560 payload bytes.

The tile **type** says what the payload holds, for example telemetry, embeddings, schema or manifest. A **sealed** file also gets a v2 footer at the end: a directory of tiles with SHA-256 hashes, a seal hash chain, and optional Reed-Solomon parity.

Normative sources:

- [`docs/spec/S3A-TILE-SPEC.md`](spec/S3A-TILE-SPEC.md): §2 file header, §3 tile header, §10 sealed format, §14 tile catalog.
- [`docs/spec/S3A-EDGE-PROFILE.md`](spec/S3A-EDGE-PROFILE.md): 4 KB / 8 KB micro-tiles for microcontrollers.
- [`docs/spec/registry.md`](spec/registry.md): tile type IDs.
- Decisions are recorded as ADRs in [`docs/adr/`](adr/).
- Terms are in the [glossary](GLOSSARY.md).

## Quickstart

Follow [QUICKSTART.md](../QUICKSTART.md).

## Other readers and checks

- Independent Python reader: [`readers/python`](../readers/python/README.md).
- Independent TypeScript reader: [`readers/js`](../readers/js/README.md).
- Versioned conformance vectors: [`conformance/`](../conformance/README.md).

## Where to go next

- How a crash-safe commit works: [`docs/durability.md`](durability.md), [ADR-0001](adr/0001-atomic-replace-durability.md).
- Unknown tiles and reserved bytes (what a reader must ignore or reject): [ADR-0011](adr/0011-unknown-tile-copy-through-default.md), [ADR-0013](adr/0013-unknown-tiles-and-reserved-bytes.md).
- Schema tile and layout versions: [ADR-0008](adr/0008-schema-tile-catalog.md), [`docs/schema-evolution.md`](schema-evolution.md).
- Domain packs (Scholar, GIS, robotics, …): [`docs/pack-contract.md`](pack-contract.md).
