# S3A Hyper-Tile conformance suite (`vectors-1.0` … `vectors-1.6`)

**`vectors-1.6`** (80 cases) is a superset of `vectors-1.5`. It adds two reader-level cases for Scholar layout v2 (tiles 12 and 13, `record_layout_version = 2`):
- `scholar_v2_paper_and_edge`: unsealed archive with one Scholar v2 paper (tile 12, layout 2) and one v2 graph edge (tile 13, layout 2).
- `scholar_v2_paper_sealed_about`: Scholar v2 paper record sealed with a self-describing embedded schema (tile 77 about entry).

The reference reader is checked against `vectors-1.6` in CI (job `spec-vectors`: `cargo test -p s3a-spec-vectors`, then `conformance/run.py --level writer conformance/vectors-1.6`).

**`vectors-1.5`** (78 cases) is a superset of `vectors-1.4`. It adds 8 reader-level `alg_*` cases for the algorithm ID registry (TILE-SPEC §14.5.4, `docs/spec/registry.md` §6). Readers report `algorithms` (`seal_hash`, `signature`) and `algorithm_status`. They reject IDs that are not registered (`UnknownAlgorithm`) or are reserved, such as ML-DSA (`UnsupportedAlgorithm`).

**`vectors-1.4`** (70 cases) is a superset of `vectors-1.3`. It adds two writer-level rewrite cases for compaction conservation (TILE-SPEC §6.1):
- `compact_same_key_records`: two live records share a key and both must survive.
- `compact_sealed_with_manifest`: a sealed input with a manifest must be accepted without losing data.

**`vectors-1.3`** (68 cases) is a superset of `vectors-1.2`. It adds the writer-level rewrite case `about_rewrite`: compact a file whose Schema tile has an about entry, and the output must report the same `about`.

**`vectors-1.2`** (67 cases) is a superset of `vectors-1.1`. It adds the self-describing about entry (TILE-SPEC §14.5.4): `about_absent`, `about_unsealed`, `about_crc_corrupt` (must be rejected), `about_embedded_spec_mismatch` and `about_sealed_self_describing`. The report gains two keys:
- `about`: `{"spec_version", "spec_url", "spec_sha256", "writer"}` from the first Schema tile, or `null`.
- `embedded_spec`: `match`, `mismatch` or `absent`. This compares the inflated tile 79 against `about.spec_sha256`. It is advisory and does not change `outcome`.

**`vectors-1.1`** (62 cases) is a superset of `vectors-1.0`. It adds ADR-0013:
- **Reserved bytes:** `reserved_tile_header_nonzero` and `reserved_file_header_padding_nonzero` must be **ignored** (outcome `ok`).
- **Layout-affecting header fields:** `header_unknown_flag_bit`, `header_invalid_tile_stride` and `header_unknown_flag_newest_slot_only` must be **rejected**, with no fallback to the older slot.
- **Unknown tile rewrite:** the writer-level `kind: "rewrite"` case `unknown_tile_rewrite`. Your implementation gets `<impl> rewrite <in> <out>` (your compaction or rewrite path). Expectations such as `tile_payload_sha256.9999` are checked on the **output**; dotted keys address nested report objects. Add `tile_payload_sha256: {"<type>": [sha256 hex of each payload]}` to your report.

Run 1.1 with `--level writer` to include the rewrite case.

A set of test vectors that **any** implementation can run, in any language. Each case is a file in that version's `files/` directory (or pure hash data for Merkle cases) plus an `expect` object in `manifest.json`. CI checks the reference reader through `vectors-1.6` (80 cases).

The suite is versioned. `vectors-1.0` is frozen: cases may be added only in a new version directory (`vectors-1.1`, …), and an existing case's file or `expect` never changes inside a version.

## What's in vectors-1.0 (56 cases)

| Group | Cases | Covers |
|---|---|---|
| Core valid / invalid | 13 | empty, single and multi tile, compaction, dual header slots, snapshot container, consent-withdrawn mark hidden, torn-write fallback to the older slot, bad magic, both slots corrupt, tile CRC mismatch, truncated tile, unsupported `record_layout_version` |
| Unknown tile | 1 | tile type 9999 must open and pass CRC checks (`valid_unknown_tile_type`) |
| Schema catalog | 1 | Schema tile 77 present (`valid_schema_catalog`) |
| Sealed (v1.1) | 9 | sealed ok, footer missing, end cap corrupt, truncated mid-tile, 1 tile repaired by Reed-Solomon, 3 tiles unrepairable, out-of-order tiles, foreign `file_uuid`, legacy unaddressed tiles |
| Legacy | 2 | unmodified v1.0 file (must be **rejected**, checksum) and the same file after `s3a-cli migrate` (must be ok, same tile types) |
| Record-root tile 83 | 3 | roots ok, roots absent, and a CRC-consistent record tamper (`record_roots: "mismatch"`, outcome `error`) |
| Edge / vault profiles | 7 | 4 KB edge tiles, truncated edge file, signed seal chain, vault files (reader level only checks they open and verify) |
| Merkle proofs (RFC 6962) | 20 | valid audit paths for tree sizes 1–8, tampered leaf, wrong index, index ≥ size, Bitcoin CVE-2012-2459 duplicate-leaf |

## The reader report

For an archive case, your implementation reads the file and prints **one JSON object**:

| Key | Type | Meaning |
|---|---|---|
| `outcome` | string | `ok`, `ok_with_warning` (sealed, verified, but the directory had to be rebuilt / tiles out of order), `repaired` (sealed, Reed-Solomon fixed tiles in memory), or `error` (must not be trusted) |
| `tile_count` | int | tiles in the active header |
| `generation` | int | active header generation |
| `active_slot` | int | 0 = slot A, 1 = slot B, after arbitration/fallback |
| `is_sealed` | bool | a valid sealed footer was found |
| `repaired_tiles` | int | tiles repaired (sealed only) |
| `tile_types` | object | `{"<tile_type decimal>": <number of tiles>}` |
| `record_roots` | string | `ok`, `mismatch` or `absent` (tile 83) |
| `error_class` | string | optional; e.g. `UnsupportedLayoutVersion`, `UnknownAlgorithm`, `UnsupportedAlgorithm` |
| `about` | object or null | 1.2: self-describing about entry (spec version, URL, spec SHA-256, writer) |
| `embedded_spec` | string | 1.2: `match`, `mismatch` or `absent` |
| `algorithms` | object | 1.5: `{"seal_hash", "signature"}` when an about entry is present |
| `algorithm_status` | string | 1.5: `recommended`, `allowed`, or `deprecated` |

For a `merkle-proof` case (fields `leaf_hex`, `index`, `tree_size`, `proof_hex`, `root_hex`), print `{"valid": true|false}` per RFC 6962 §2.1.1 (leaf hash = SHA-256(0x00‖leaf), node = SHA-256(0x01‖l‖r)).

A case **passes** when every key in `expect` equals the same key in your report. Extra keys are ignored, so a reader can start with just `outcome` and add keys over time. Archives the reader cannot open still print a report, with `"outcome":"error"`.

## Conformance levels

- **Reader:** passes every case with `"level": "reader"` (all 56 in 1.0).
- **Writer:** Reader level, plus every file your writer produces (unsealed and sealed) gives `outcome: ok` under the reference reader (`s3a-conformance read <file>`). It must also never modify an input file.

## Running it against your implementation

Give your implementation a command line with two subcommands:

```
<impl> read <file.s3a>      # prints the reader report JSON
<impl> merkle               # reads one case JSON on stdin, prints {"valid": bool}
```

Independent readers that pass at reader level: `readers/python` (stdlib Python) and `readers/js` (TypeScript, Node and Bun).

Then run the stdlib-only runner (Python ≥ 3.8):

```
python3 conformance/run.py --impl "<impl>" conformance/vectors-1.6
# vectors-1.6 reader level: 76 passed, 0 failed     (exit 0; exit 1 lists FAIL lines)
```

The runner checks each vector file's `sha256` from the manifest first, so a corrupted checkout shows up as a failure rather than a false pass.

Reference implementation:

```
cargo build -p s3a-spec-vectors --bin s3a-conformance
python3 conformance/run.py --impl target/debug/s3a-conformance --level writer conformance/vectors-1.6
target/debug/s3a-conformance run conformance/vectors-1.6     # same check, in Rust (80 cases)
```

## Regenerating (maintainers only)

`s3a-conformance gen conformance/vectors-1.0` rebuilds the files and the manifest. Every `expect` is taken from the spec-vectors `expected.json` (or written explicitly in the generator), and generation fails if the reference reader disagrees. Files contain random UUIDs, so their bytes and sha256 change on every regeneration. CI checks that regenerated *ids and expectations* still match the committed manifest. Only regenerate when starting a new suite version.

## Notes for implementers

- `sealed_footer_missing` and `sealed_endcap_corrupt` are, byte for byte, ordinary unsealed archives. They expect `outcome: ok, is_sealed: false`, because a reader can't tell "never sealed" from "seal lost".
- `invalid_torn_write_fallback`: the newest header slot is corrupt. Expect `outcome: ok` with `active_slot`/`generation` from the older slot.
- `legacy_v1_0_telemetry`: v1.0 tile header CRCs cover bytes 0..36 only. Current readers reject it; migration is a separate, non-destructive step.
