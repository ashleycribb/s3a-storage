//! s3a-conformance: generate, read, and run the language-neutral conformance suite.
//!
//!   s3a-conformance gen  <suite_dir>   regenerate vectors + manifest.json
//!   s3a-conformance read <file.s3a>    print this implementation's reader report
//!   s3a-conformance merkle             read a merkle-proof case JSON on stdin, print report
//!   s3a-conformance run  <suite_dir>   check this implementation against the manifest

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use s3a_spec_vectors::conformance::{self, read_report, sha256_hex};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match (a.get(1).map(|s| s.as_str()), a.get(2)) {
        (Some("rewrite"), Some(i)) => {
            let o = a.get(3).expect("rewrite <in> <out>");
            if let Err(e) = conformance::rewrite(Path::new(i), Path::new(o)) {
                eprintln!("rewrite failed: {e}");
                std::process::exit(1);
            }
        }
        (Some("gen"), Some(d)) => {
            // Version comes from the directory name: .../vectors-1.0 or .../vectors-1.1
            let v = Path::new(d).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if !conformance::SUITE_VERSIONS.contains(&v.as_str()) {
                eprintln!("gen: directory name must be one of {:?}", conformance::SUITE_VERSIONS);
                std::process::exit(2);
            }
            if let Err(e) = gen(Path::new(d), &v) {
                eprintln!("gen failed: {e}");
                std::process::exit(1);
            }
        }
        (Some("read"), Some(f)) => println!("{}", read_report(Path::new(f))),
        (Some("merkle"), _) => {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).unwrap();
            let c: Value = serde_json::from_str(&s).expect("case JSON on stdin");
            println!("{}", conformance::merkle_report(&c));
        }
        (Some("run"), Some(d)) => match conformance::run_suite(Path::new(d)) {
            Ok((p, f)) => {
                for x in &f {
                    println!("FAIL {x}");
                }
                println!("{p} passed, {} failed", f.len());
                std::process::exit(if f.is_empty() { 0 } else { 1 });
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        _ => eprintln!(
            "usage: s3a-conformance gen|run <suite_dir> | read <file> | rewrite <in> <out> | merkle < case.json"
        ),
    }
}

const LEGACY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../s3a-engine/tests/fixtures/legacy_v1_0_telemetry.s3a"
);

fn pick(rep: &Value, keys: &[&str]) -> Value {
    let mut m = serde_json::Map::new();
    for k in keys {
        if let Some(v) = rep.get(*k) {
            m.insert(k.to_string(), v.clone());
        }
    }
    Value::Object(m)
}

struct Gen {
    dir: PathBuf,
    cases: Vec<Value>,
}

impl Gen {
    /// Add an archive case. `expect` must agree with our reader or gen fails.
    fn file(
        &mut self,
        id: &str,
        src: &Path,
        level: &str,
        desc: &str,
        expect: Value,
    ) -> Result<(), String> {
        let rel = format!("files/{id}.s3a");
        std::fs::copy(src, self.dir.join(&rel)).map_err(|e| format!("{id}: {e}"))?;
        let bytes = std::fs::read(self.dir.join(&rel)).unwrap();
        let rep = read_report(&self.dir.join(&rel));
        let d = conformance::diff(&expect, &rep);
        if !d.is_empty() {
            return Err(format!(
                "{id}: reader disagrees with expectation: {d:?} (report {rep})"
            ));
        }
        self.cases.push(json!({
            "id": id, "kind": "archive", "level": level, "file": rel,
            "sha256": sha256_hex(&bytes), "size": bytes.len(),
            "description": desc, "expect": expect,
        }));
        Ok(())
    }
}

fn gen(dir: &Path, version: &str) -> Result<(), String> {
    let files = dir.join("files");
    let _ = std::fs::remove_dir_all(&files);
    std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    let tmp = std::env::temp_dir().join(format!("s3a_conf_gen_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let names = s3a_spec_vectors::generate_all_vectors(&tmp).map_err(|e| e.to_string())?;
    let mut g = Gen {
        dir: dir.to_path_buf(),
        cases: Vec::new(),
    };

    // 1. Existing spec-vectors, expectations taken from their expected.json.
    for n in &names {
        let exp: Value = serde_json::from_str(
            &std::fs::read_to_string(tmp.join(format!("{n}.expected.json"))).unwrap(),
        )
        .unwrap();
        let mut outcome = exp["expected_outcome"].as_str().unwrap_or("ok").to_string();
        let mut e = serde_json::Map::new();
        if outcome == "fallback_recovered" {
            // Newest header slot is corrupt; reader must fall back to the older slot.
            outcome = "ok".into();
        }
        if outcome == "ok_with_warning" && exp.get("is_sealed") == Some(&Value::Bool(false)) {
            // Footer gone: the bytes are an ordinary unsealed archive, which is plain "ok"
            // (an unsealed file cannot be told apart from a sealed one that lost its footer).
            outcome = "ok".into();
        }
        let sealed = exp.get("is_sealed") == Some(&Value::Bool(true));
        e.insert("outcome".into(), outcome.clone().into());
        if outcome != "error" {
            if let Some(h) = exp.get("header") {
                for k in ["tile_count", "generation", "active_slot"] {
                    if let Some(v) = h.get(k) {
                        e.insert(k.into(), v.clone());
                    }
                }
            }
            if let Some(v) = exp.get("is_sealed") {
                e.insert("is_sealed".into(), v.clone());
            }
            if sealed {
                if let Some(v) = exp.get("repaired_tiles_count") {
                    e.insert("repaired_tiles".into(), v.clone());
                }
            }
        }
        let desc = exp["description"].as_str().unwrap_or("").to_string();
        g.file(
            n,
            &tmp.join(format!("{n}.s3a")),
            "reader",
            &desc,
            Value::Object(e),
        )?;
    }

    // 2. Legacy v1.0 file and its migration to the current format.
    let lrep = read_report(Path::new(LEGACY));
    g.file("legacy_v1_0_telemetry", Path::new(LEGACY), "reader",
        "Unmodified legacy v1.0 archive (tile header CRC covers bytes 0..36 only). Current readers must reject it with a checksum error and never write it; use `s3a-cli migrate` (see legacy_v1_0_migrated)",
        pick(&lrep, &["outcome", "tile_count", "tile_types"]))?;
    let mig = tmp.join("migrated.s3a");
    s3a_engine::migrate::migrate_file(Path::new(LEGACY), &mig, false).map_err(|e| e.to_string())?;
    let mrep = read_report(&mig);
    if mrep["tile_types"] != lrep["tile_types"] {
        return Err(format!(
            "migration changed tile types: {} vs {}",
            lrep["tile_types"], mrep["tile_types"]
        ));
    }
    g.file(
        "legacy_v1_0_migrated",
        &mig,
        "reader",
        "legacy_v1_0_telemetry after `s3a-cli migrate`; same tile types, current format",
        pick(&mrep, &["outcome", "tile_count", "tile_types"]),
    )?;

    // 3. Record-root tile (83): ok, and a CRC-consistent record tamper (mismatch).
    let rr_in = std::fs::read(LEGACY).unwrap();
    let rr = s3a_engine::seal_buffer_v2(
        &rr_in,
        &s3a_engine::SealOptionsV2::default().with_record_roots(),
    )
    .map_err(|e| e.to_string())?;
    let p = tmp.join("rr_ok.s3a");
    std::fs::write(&p, &rr).unwrap();
    g.file(
        "record_roots_ok",
        &p,
        "reader",
        "Sealed with record-root tile 83 (RFC 6962 roots per tile); all roots match",
        json!({"outcome": "ok", "is_sealed": true, "record_roots": "ok"}),
    )?;
    let mut bad = rr.clone();
    let off = s3a_core::FILE_HEADER_SIZE;
    let hsz = std::mem::size_of::<s3a_core::HyperTileHeader>();
    let mut h: s3a_core::HyperTileHeader = bytemuck::pod_read_unaligned(&bad[off..off + hsz]);
    let pstart = off + s3a_core::HYPER_TILE_HEADER_SIZE;
    bad[pstart + 3] ^= 0xff; // tile 0, record 0
    h.data_crc32 = crc32c::crc32c(&bad[pstart..pstart + h.payload_bytes as usize]);
    h.header_crc32 = s3a_engine::compute_tile_header_crc32(&h);
    bad[off..off + hsz].copy_from_slice(bytemuck::bytes_of(&h));
    let p = tmp.join("rr_bad.s3a");
    std::fs::write(&p, &bad).unwrap();
    g.file("record_roots_mismatch", &p, "reader",
        "record_roots_ok with one record byte changed and tile CRCs recomputed; record-root check must fail and the archive must not verify",
        json!({"outcome": "error", "record_roots": "mismatch"}))?;
    g.file(
        "record_roots_absent",
        &tmp.join("sealed_ok.s3a"),
        "reader",
        "Sealed archive without tile 83",
        json!({"record_roots": "absent"}),
    )?;

    // 4. RFC 6962 inclusion proofs (pure hash vectors; no archive needed).
    use s3a_edge::merkle;
    let rs = 8usize;
    for &(n, k) in &[(1usize, 0usize), (2, 1), (5, 4), (7, 3), (8, 0)] {
        let data: Vec<u8> = (0..n * rs).map(|i| (i * 7 % 251) as u8).collect();
        let root = merkle::merkle_root_fixed(&data, rs).unwrap();
        let mut buf = [[0u8; 32]; merkle::MAX_PROOF_LEN];
        let len = merkle::inclusion_proof_fixed(&data, rs, k, &mut buf).unwrap();
        let leaf = &data[k * rs..(k + 1) * rs];
        let proof: Vec<String> = buf[..len].iter().map(hex::encode).collect();
        let base = json!({"kind": "merkle-proof", "level": "reader", "leaf_hex": hex::encode(leaf),
            "index": k, "tree_size": n, "proof_hex": proof, "root_hex": hex::encode(root)});
        let mut add = |id: String, mut c: Value, valid: bool, desc: &str| {
            c["id"] = id.into();
            c["description"] = desc.into();
            c["expect"] = json!({"valid": valid});
            assert_eq!(
                conformance::merkle_report(&c)["valid"],
                valid,
                "{}",
                c["id"]
            );
            g.cases.push(c);
        };
        add(
            format!("merkle_n{n}_i{k}_valid"),
            base.clone(),
            true,
            "Valid RFC 6962 audit path",
        );
        let mut t = base.clone();
        let mut lb = leaf.to_vec();
        lb[0] ^= 1;
        t["leaf_hex"] = hex::encode(lb).into();
        add(
            format!("merkle_n{n}_i{k}_tampered_leaf"),
            t,
            false,
            "Leaf byte flipped",
        );
        if n > 1 {
            let mut t = base.clone();
            t["index"] = ((k + 1) % n).into();
            add(
                format!("merkle_n{n}_i{k}_wrong_index"),
                t,
                false,
                "Correct path, wrong index",
            );
        }
        let mut t = base.clone();
        t["index"] = n.into();
        add(
            format!("merkle_n{n}_i{k}_index_out_of_range"),
            t,
            false,
            "index >= tree_size",
        );
    }
    // CVE-2012-2459: duplicating the last leaf must not give the same root.
    let data: Vec<u8> = (0..3 * rs).map(|i| i as u8).collect();
    let mut dup = data.clone();
    dup.extend_from_slice(&data[2 * rs..]);
    let r3 = merkle::merkle_root_fixed(&data, rs).unwrap();
    let r4 = merkle::merkle_root_fixed(&dup, rs).unwrap();
    assert_ne!(r3, r4);
    let mut buf = [[0u8; 32]; merkle::MAX_PROOF_LEN];
    let len = merkle::inclusion_proof_fixed(&dup, rs, 3, &mut buf).unwrap();
    let c = json!({"id": "merkle_cve_2012_2459_duplicate_leaf", "kind": "merkle-proof", "level": "reader",
        "description": "Proof for a duplicated 4th leaf checked against the 3-leaf root must fail (Bitcoin CVE-2012-2459)",
        "leaf_hex": hex::encode(&dup[3 * rs..]), "index": 3, "tree_size": 4,
        "proof_hex": buf[..len].iter().map(hex::encode).collect::<Vec<_>>(), "root_hex": hex::encode(r3),
        "expect": {"valid": false}});
    assert_eq!(conformance::merkle_report(&c)["valid"], false);
    g.cases.push(c);

    if version != "vectors-1.0" {
        v1_1_cases(&mut g, &tmp)?;
    }
    if version != "vectors-1.0" && version != "vectors-1.1" {
        v1_2_cases(&mut g, &tmp)?;
    }
    if matches!(
        version,
        "vectors-1.3" | "vectors-1.4" | "vectors-1.5" | "vectors-1.6"
    ) {
        v1_3_cases(&mut g, &tmp)?;
    }
    if matches!(version, "vectors-1.4" | "vectors-1.5" | "vectors-1.6") {
        v1_4_cases(&mut g, &tmp)?;
    }
    if matches!(version, "vectors-1.5" | "vectors-1.6") {
        v1_5_cases(&mut g, &tmp)?;
    }
    if version == "vectors-1.6" {
        v1_6_cases(&mut g, &tmp)?;
    }

    let manifest = json!({
        "suite": "s3a-hypertile-conformance",
        "version": version,
        "spec": "docs/spec/S3A-TILE-SPEC.md",
        "levels": {
            "reader": "Must produce a report matching `expect` for every case with level=reader.",
            "writer": "Reader level, plus files it writes must yield outcome=ok under the reference reader (see README)."
        },
        "report_keys": ["tile_payload_sha256", "outcome", "tile_count", "generation", "active_slot", "is_sealed", "repaired_tiles", "tile_types", "record_roots", "valid", "algorithms", "algorithm_status", "error_class"],
        "case_count": g.cases.len(),
        "cases": g.cases,
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap() + "\n",
    )
    .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    println!(
        "wrote {} cases to {}",
        manifest["case_count"],
        dir.display()
    );
    Ok(())
}

/// Patch both header slots of `bytes` (offsets 0 and 64) and recompute their CRCs.
fn patch_slots(bytes: &mut [u8], f: impl Fn(&mut s3a_core::FileHeader)) {
    for off in [
        s3a_core::FILE_HEADER_SLOT_A_OFFSET,
        s3a_core::FILE_HEADER_SLOT_A_OFFSET + s3a_core::FILE_HEADER_SLOT_SIZE,
    ] {
        let r = off..off + s3a_core::FILE_HEADER_SLOT_SIZE;
        let mut h: s3a_core::FileHeader = bytemuck::pod_read_unaligned(&bytes[r.clone()]);
        if h.magic != s3a_core::S3A_MAGIC {
            continue;
        }
        f(&mut h);
        h.header_crc32 = s3a_engine::compute_header_crc32(&h);
        bytes[r].copy_from_slice(bytemuck::bytes_of(&h));
    }
}

/// vectors-1.1 additions (ADR-0013): reserved bytes are ignored, layout-affecting
/// header fields with unknown values are rejected, unknown tiles survive rewrites.
fn v1_1_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    let base = std::fs::read(tmp.join("valid_single_tile_core.s3a")).unwrap();
    let base_rep = read_report(&tmp.join("valid_single_tile_core.s3a"));
    let keep = pick(&base_rep, &["tile_count", "generation", "tile_types"]);
    let mut ok = keep.clone();
    ok["outcome"] = "ok".into();
    let w = |name: &str, b: &[u8]| {
        let p = tmp.join(format!("{name}.s3a"));
        std::fs::write(&p, b).unwrap();
        p
    };

    // Reserved: tile header _reserved_addr (492..496), CRC recomputed.
    let mut b = base.clone();
    let off = s3a_core::FILE_HEADER_SIZE;
    let hsz = std::mem::size_of::<s3a_core::HyperTileHeader>();
    let mut h: s3a_core::HyperTileHeader = bytemuck::pod_read_unaligned(&b[off..off + hsz]);
    h.sequence_number = 0xDEAD_BEEF;
    h.header_crc32 = s3a_engine::compute_tile_header_crc32(&h);
    b[off..off + hsz].copy_from_slice(bytemuck::bytes_of(&h));
    g.file("reserved_tile_header_nonzero", &w("r1", &b), "reader",
        "valid_single_tile_core with tile header _reserved_addr (bytes 492..496) = 0xDEADBEEF and header CRC recomputed; readers MUST ignore reserved bytes (TILE-SPEC 3.3)",
        ok.clone())?;

    // Reserved: file header block padding 128..512 (outside both 64-byte slots).
    let mut b = base.clone();
    for x in &mut b[128..512] {
        *x = 0xA5;
    }
    g.file("reserved_file_header_padding_nonzero", &w("r2", &b), "reader",
        "valid_single_tile_core with the file header block padding (bytes 128..512) set to 0xA5; readers MUST ignore it",
        ok.clone())?;

    // Critical: unknown file-header flag bit (0x0100), CRC recomputed.
    let mut b = base.clone();
    patch_slots(&mut b, |h| h.flags |= 0x0100);
    g.file("header_unknown_flag_bit", &w("r3", &b), "reader",
        "valid_single_tile_core with undefined FileHeader.flags bit 0x0100 set in both slots (CRCs valid); flags change parsing, so readers MUST reject (TILE-SPEC 2.1)",
        json!({"outcome": "error"}))?;

    // Critical: tile stride other than 0/4096/8192.
    let mut b = base.clone();
    patch_slots(&mut b, |h| h._reserved1 = 12345);
    g.file("header_invalid_tile_stride", &w("r4", &b), "reader",
        "valid_single_tile_core with FileHeader tile_stride (bytes 20..24) = 12345 in both slots; readers MUST reject strides other than 0, 4096, 8192",
        json!({"outcome": "error"}))?;

    // Critical bit set only in the newest slot: must fail, never silently fall back.
    let mut b = base.clone();
    let rep = read_report(&tmp.join("valid_single_tile_core.s3a"));
    let active = rep["active_slot"].as_u64().unwrap() as usize;
    let off = s3a_core::FILE_HEADER_SLOT_A_OFFSET + active * s3a_core::FILE_HEADER_SLOT_SIZE;
    let r = off..off + s3a_core::FILE_HEADER_SLOT_SIZE;
    let mut fh: s3a_core::FileHeader = bytemuck::pod_read_unaligned(&b[r.clone()]);
    fh.flags |= 0x0100;
    fh.header_crc32 = s3a_engine::compute_header_crc32(&fh);
    b[r].copy_from_slice(bytemuck::bytes_of(&fh));
    g.file("header_unknown_flag_newest_slot_only", &w("r5", &b), "reader",
        "Unknown flag bit only in the newest (CRC-valid) slot; readers MUST reject rather than fall back to the older slot",
        json!({"outcome": "error"}))?;

    // Unknown tile type without any flags: reader skips; rewrite keeps payload verbatim.
    let ut = tmp.join("valid_unknown_tile_type.s3a");
    let urep = read_report(&ut);
    let sha = urep["tile_payload_sha256"]["9999"].clone();
    let rel = "files/unknown_tile_rewrite.s3a";
    std::fs::copy(&ut, g.dir.join(rel)).unwrap();
    let bytes = std::fs::read(g.dir.join(rel)).unwrap();
    let expect = json!({"outcome": "ok", "tile_types.9999": 1, "tile_payload_sha256.9999": sha});
    let out = tmp.join("rw_out.s3a");
    conformance::rewrite(&g.dir.join(rel), &out)?;
    let d = conformance::diff(&expect, &read_report(&out));
    if !d.is_empty() {
        return Err(format!("unknown_tile_rewrite: {d:?}"));
    }
    g.cases.push(json!({
        "id": "unknown_tile_rewrite", "kind": "rewrite", "level": "writer", "file": rel,
        "sha256": sha256_hex(&bytes), "size": bytes.len(),
        "description": "Unregistered tile type 9999 (no COPY_THROUGH_COMPACT flag). Rewrite it (compaction) and report on the OUTPUT: the tile must still be there with a byte-identical payload (TILE-SPEC 7.2, ADR-0011/0013)",
        "expect": expect,
    }));
    Ok(())
}

/// Appends `trailer` to the first Schema tile's payload in `b` and recomputes its CRCs.
fn with_schema_trailer(mut b: Vec<u8>, trailer: &[u8]) -> Vec<u8> {
    let hsz = s3a_core::HYPER_TILE_HEADER_SIZE;
    let mut off = s3a_core::FILE_HEADER_SIZE;
    while off + s3a_core::HYPER_TILE_SIZE <= b.len() {
        let mut h: s3a_core::HyperTileHeader = bytemuck::pod_read_unaligned(&b[off..off + hsz]);
        if h.tile_type == s3a_core::TileType::SCHEMA {
            let p0 = off + hsz;
            let end = p0 + h.payload_bytes as usize;
            b[end..end + trailer.len()].copy_from_slice(trailer);
            h.payload_bytes += trailer.len() as u32;
            h.data_crc32 = crc32c::crc32c(&b[p0..p0 + h.payload_bytes as usize]);
            h.header_crc32 = s3a_engine::compute_tile_header_crc32(&h);
            b[off..off + hsz].copy_from_slice(bytemuck::bytes_of(&h));
            return b;
        }
        off += s3a_core::HYPER_TILE_SIZE;
    }
    panic!("no schema tile");
}

/// vectors-1.2 additions (item 6): the self-describing "about" entry in the Schema tile.
fn v1_2_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    let cat = std::fs::read(g.dir.join("files/valid_schema_catalog.s3a")).unwrap();
    // Fixed values so the file and its expectation never depend on the current spec text.
    let fixed = s3a_core::SchemaAbout {
        spec_version: "1.5-draft".into(),
        spec_url: s3a_engine::SPEC_URL.into(),
        spec_sha256: "0".repeat(64),
        writer: "s3a-conformance vectors-1.2".into(),
        ..Default::default()
    };
    let about_json = json!({"spec_version": fixed.spec_version, "spec_url": fixed.spec_url,
        "spec_sha256": fixed.spec_sha256, "writer": fixed.writer});
    let w = |name: &str, b: &[u8]| {
        let p = tmp.join(format!("{name}.s3a"));
        std::fs::write(&p, b).unwrap();
        p
    };

    g.file(
        "about_absent",
        &g.dir.join("files/valid_schema_catalog.s3a"),
        "reader",
        "Schema tile without an about entry: report about=null",
        json!({"outcome": "ok", "about": null, "embedded_spec": "absent"}),
    )?;

    let trailer = s3a_core::encode_schema_about(&fixed);
    let unsealed = with_schema_trailer(cat.clone(), &trailer);
    g.file("about_unsealed", &w("ab1", &unsealed), "reader",
        "valid_schema_catalog with an about entry appended to the Schema tile payload (TILE-SPEC 14.5.4); readers report its four fields",
        json!({"outcome": "ok", "about": about_json, "embedded_spec": "absent"}))?;

    let mut bad = trailer.clone();
    let n = bad.len();
    bad[n - 2] ^= 0x01; // inside the text, so text_crc32 fails
    g.file(
        "about_crc_corrupt",
        &w("ab2", &with_schema_trailer(cat.clone(), &bad)),
        "reader",
        "about entry whose text_crc32 does not match (tile CRCs recomputed); readers MUST reject",
        json!({"outcome": "error"}),
    )?;

    let mismatch = s3a_engine::seal_buffer_v2(
        &unsealed,
        &s3a_engine::SealOptionsV2::default()
            .with_manifest()
            .with_embed_spec(),
    )
    .map_err(|e| e.to_string())?;
    g.file("about_embedded_spec_mismatch", &w("ab3", &mismatch), "reader",
        "Sealed with an embedded spec (tile 79) whose SHA-256 differs from the about entry's spec_sha256; readers report embedded_spec=mismatch (advisory, outcome stays ok)",
        json!({"outcome": "ok", "is_sealed": true, "embedded_spec": "mismatch", "about.spec_sha256": "0".repeat(64)}))?;

    let sealed = s3a_engine::seal_buffer_v2(
        &cat,
        &s3a_engine::SealOptionsV2::default()
            .with_manifest()
            .with_embed_spec()
            .with_record_roots()
            .with_about(),
    )
    .map_err(|e| e.to_string())?;
    g.file("about_sealed_self_describing", &w("ab4", &sealed), "reader",
        "`seal --about --embed-spec --record-roots`: about entry, embedded spec that matches it, manifest, record roots",
        json!({"outcome": "ok", "is_sealed": true, "embedded_spec": "match",
               "about.spec_url": s3a_engine::SPEC_URL, "record_roots": "ok",
               "tile_types.77": 1, "tile_types.78": 1, "tile_types.79": 1, "tile_types.83": 1}))?;
    Ok(())
}

/// vectors-1.3 additions: rewriters carry the about entry through unchanged (TILE-SPEC §14.5.4).
fn v1_3_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    // A current-format file whose Schema tile carries an about entry: compact
    // valid_multi_tile (adds a Schema tile), then append a fixed about trailer.
    let compacted = tmp.join("ab_rw_base.s3a");
    conformance::rewrite(&g.dir.join("files/valid_multi_tile.s3a"), &compacted)?;
    let fixed = s3a_core::SchemaAbout {
        spec_version: "1.5-draft".into(),
        spec_url: s3a_engine::SPEC_URL.into(),
        spec_sha256: "1".repeat(64),
        writer: "s3a-conformance vectors-1.3".into(),
        ..Default::default()
    };
    let input = with_schema_trailer(
        std::fs::read(&compacted).unwrap(),
        &s3a_core::encode_schema_about(&fixed),
    );
    let rel = "files/about_rewrite.s3a";
    std::fs::write(g.dir.join(rel), &input).unwrap();
    let expect = json!({"outcome": "ok", "about": {"spec_version": fixed.spec_version,
        "spec_url": fixed.spec_url, "spec_sha256": fixed.spec_sha256, "writer": fixed.writer}});
    if !conformance::diff(&expect, &read_report(&g.dir.join(rel))).is_empty() {
        return Err("about_rewrite: input does not carry the about entry".into());
    }
    let out = tmp.join("ab_rw_out.s3a");
    conformance::rewrite(&g.dir.join(rel), &out)?;
    let d = conformance::diff(&expect, &read_report(&out));
    if !d.is_empty() {
        return Err(format!("about_rewrite: {d:?}"));
    }
    g.cases.push(json!({
        "id": "about_rewrite", "kind": "rewrite", "level": "writer", "file": rel,
        "sha256": sha256_hex(&input), "size": input.len(),
        "description": "Schema tile with an about entry. Rewrite it (compaction) and report on the OUTPUT: the about entry must be carried through unchanged (TILE-SPEC 14.5.4)",
        "expect": expect,
    }));
    Ok(())
}

/// vectors-1.5 additions: algorithm IDs in the about entry (TILE-SPEC §14.5.4, item 9).
fn v1_5_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    let cat = std::fs::read(g.dir.join("files/valid_schema_catalog.s3a")).unwrap();
    let about = |hash: &str, sig: &str| s3a_core::SchemaAbout {
        spec_version: "1.5-draft".into(),
        spec_url: s3a_engine::SPEC_URL.into(),
        spec_sha256: "0".repeat(64),
        writer: "s3a-conformance vectors-1.5".into(),
        seal_hash_alg: hash.into(),
        sig_alg: sig.into(),
    };
    let mut mk = |id: &str, hash: &str, sig: &str, desc: &str, expect: Value| {
        let b = with_schema_trailer(
            cat.clone(),
            &s3a_core::encode_schema_about(&about(hash, sig)),
        );
        let p = tmp.join(format!("{id}.s3a"));
        std::fs::write(&p, &b).unwrap();
        g.file(id, &p, "reader", desc, expect)
    };
    mk("alg_declared_recommended", "sha256", "ed25519",
        "About entry declares seal_hash_alg=sha256 and sig_alg=ed25519, both recommended in the algorithm registry",
        json!({"outcome": "ok", "algorithms": {"seal_hash": "sha256", "signature": "ed25519"}, "algorithm_status": "recommended"}))?;
    mk(
        "alg_declared_none_signature",
        "sha256",
        "none",
        "sig_alg=none is allowed (unsigned archive)",
        json!({"outcome": "ok", "algorithms": {"seal_hash": "sha256", "signature": "none"}, "algorithm_status": "allowed"}),
    )?;
    mk("alg_undeclared_defaults", "", "",
        "About entry without algorithm keys (every file before vectors-1.5): seal hash is SHA-256, no signature declared",
        json!({"outcome": "ok", "algorithms": {"seal_hash": "sha256", "signature": null}, "algorithm_status": "recommended"}))?;
    mk(
        "alg_unknown_seal_hash",
        "sha3-512",
        "",
        "seal_hash_alg names an ID not in the registry: readers MUST reject",
        json!({"outcome": "error", "error_class": "UnknownAlgorithm"}),
    )?;
    mk(
        "alg_unknown_signature",
        "sha256",
        "rsa-pss",
        "sig_alg names an ID not in the registry: readers MUST reject",
        json!({"outcome": "error", "error_class": "UnknownAlgorithm"}),
    )?;
    mk(
        "alg_wrong_kind",
        "ed25519",
        "",
        "seal_hash_alg names a signature ID: unknown for that kind, readers MUST reject",
        json!({"outcome": "error", "error_class": "UnknownAlgorithm"}),
    )?;
    mk("alg_reserved_ml_dsa", "sha256", "ml-dsa-65",
        "sig_alg=ml-dsa-65 (FIPS 204) is reserved but its S3A encoding is not specified: readers MUST reject",
        json!({"outcome": "error", "error_class": "UnsupportedAlgorithm"}))?;
    let sealed =
        s3a_engine::seal_buffer_v2(&cat, &s3a_engine::SealOptionsV2::default().with_about())
            .map_err(|e| e.to_string())?;
    let p = tmp.join("alg_sealed.s3a");
    std::fs::write(&p, &sealed).unwrap();
    g.file("alg_writer_declares_sha256", &p, "reader",
        "`seal --about` from a vectors-1.5 writer declares seal_hash_alg=sha256",
        json!({"outcome": "ok", "is_sealed": true, "algorithms.seal_hash": "sha256", "algorithm_status": "recommended"}))?;
    Ok(())
}

/// Adds a writer-level rewrite case: `expect` is checked on the rewritten OUTPUT.
fn rewrite_case(
    g: &mut Gen,
    tmp: &Path,
    id: &str,
    input: &[u8],
    desc: &str,
    expect: Value,
) -> Result<(), String> {
    let rel = format!("files/{id}.s3a");
    std::fs::write(g.dir.join(&rel), input).unwrap();
    let out = tmp.join(format!("{id}_out.s3a"));
    conformance::rewrite(&g.dir.join(&rel), &out)?;
    let d = conformance::diff(&expect, &read_report(&out));
    if !d.is_empty() {
        return Err(format!("{id}: {d:?}"));
    }
    g.cases.push(json!({
        "id": id, "kind": "rewrite", "level": "writer", "file": rel,
        "sha256": sha256_hex(input), "size": input.len(), "description": desc, "expect": expect,
    }));
    Ok(())
}

/// vectors-1.4 additions: compaction conservation (TILE-SPEC §6.1.7).
fn v1_4_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    use s3a_core::{TelemetryRecord, TileType};
    // Two live telemetry records with the same (sensor, metric, timestamp) and different
    // values. Both are live, so both must survive; the payload is already in output order.
    let p = tmp.join("same_key_in.s3a");
    let _ = std::fs::remove_file(&p);
    {
        let mut w = s3a_engine::TileWriter::create(&p).map_err(|e| e.to_string())?;
        let recs = [
            TelemetryRecord::new(100, 1, 1, 1.5),
            TelemetryRecord::new(100, 1, 1, 2.5),
        ];
        w.write_hyper_tile(TileType::TELEMETRY, &recs, None, None)
            .map_err(|e| e.to_string())?;
    }
    let input = std::fs::read(&p).unwrap();
    let sha = read_report(&p)["tile_payload_sha256"]["0"].clone();
    rewrite_case(g, tmp, "compact_same_key_records", &input,
        "Two live telemetry records share sensor/metric/timestamp but differ in value. Compaction MUST keep both (TILE-SPEC 6.1.7): the output telemetry payload is byte-identical to the input's",
        json!({"outcome": "ok", "tile_types.0": 1, "tile_payload_sha256.0": sha}))?;

    // A sealed file with a manifest: rewriting it must work (no quarantine), keep the data,
    // and drop the stale manifest (TILE-SPEC 14.5.5).
    let sealed = s3a_engine::seal_buffer_v2(
        &input,
        &s3a_engine::SealOptionsV2::default().with_manifest(),
    )
    .map_err(|e| e.to_string())?;
    rewrite_case(g, tmp, "compact_sealed_with_manifest", &sealed,
        "Sealed archive with a plain-text manifest (tile 78). Compaction MUST accept it, and keep every live record. (The reference compactor also drops the stale manifest, which only describes the sealed file; not checked here)",
        json!({"outcome": "ok", "tile_types.0": 1, "tile_payload_sha256.0": sha}))?;
    Ok(())
}

/// vectors-1.6 additions: Scholar v2 paper and edge records (tiles 12/13 layout 2), and a sealed
/// archive carrying an embedded Schema tile (77) with an about entry.
fn v1_6_cases(g: &mut Gen, tmp: &Path) -> Result<(), String> {
    use s3a_pack_scholar::{ScholarAuthor, ScholarPaperRecord};

    let paper = ScholarPaperRecord {
        key: "10.1234/conformance.paper".to_string(),
        doi: Some("10.1234/conformance.paper".to_string()),
        aliases: vec!["conf-v1-6".to_string()],
        title: Some("Self-Describing Scholar Archive Specification".to_string()),
        authors: vec![ScholarAuthor {
            name: "S3A Working Group".to_string(),
            orcid: None,
            affiliation: None,
        }],
        abstract_text: Some("Conformance test vector 1.6 verifying self-describing archives and Scholar v2 records.".to_string()),
        venue: Some("S3A Spec".to_string()),
        year: Some(2026),
        language: Some("en".to_string()),
        license: Some("CC-BY-4.0".to_string()),
        source_url: None,
        published_date: Some("2026-11-15T12:00:00Z".to_string()),
    };

    let p = tmp.join("scholar_v2_paper.s3a");
    let mut writer = s3a_engine::TileWriter::create(&p).map_err(|e| e.to_string())?;
    writer
        .enable_addon(s3a_core::ADDON_EDU)
        .map_err(|e| e.to_string())?;
    paper
        .put_to_writer(&mut writer)
        .map_err(|e| e.to_string())?;
    drop(writer);

    let raw_bytes = std::fs::read(&p).unwrap();

    let edge = s3a_pack_scholar::ScholarGraphEdge::new(
        "10.1234/conformance.paper",
        "10.1234/prior.work",
        "cites",
        "s3a-conformance",
        "2026-11-15T12:00:00Z",
    );
    let with_edge = edge.add_to_bytes(&raw_bytes).map_err(|e| e.to_string())?;
    let edge_p = tmp.join("scholar_v2_paper_edge.s3a");
    std::fs::write(&edge_p, &with_edge).unwrap();
    g.file(
        "scholar_v2_paper_and_edge",
        &edge_p,
        "reader",
        "Unsealed archive with one Scholar v2 paper (tile 12, layout 2) and one v2 graph edge (tile 13, layout 2)",
        json!({"outcome": "ok", "tile_types.12": 1, "tile_types.13": 1}),
    )?;
    let sealed = s3a_engine::seal_buffer_v2(
        &raw_bytes,
        &s3a_engine::SealOptionsV2::default().with_about(),
    )
    .map_err(|e| e.to_string())?;
    let sealed_p = tmp.join("scholar_v2_sealed_about.s3a");
    std::fs::write(&sealed_p, &sealed).unwrap();

    g.file(
        "scholar_v2_paper_sealed_about",
        &sealed_p,
        "reader",
        "Scholar v2 paper record sealed with self-describing embedded schema (Tile 77 about entry)",
        json!({"outcome": "ok", "is_sealed": true, "tile_types.12": 1, "tile_types.77": 1}),
    )?;

    Ok(())
}
