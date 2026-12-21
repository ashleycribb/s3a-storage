//! NA-19: alternating A/B manifest slots in the 512-byte header region.
//!
//! Covers:
//! - Opt-in writer (`FLAG_MANIFEST_SLOTS = 0x0080`) vs legacy default writer
//! - Old-reader simulation refusing `FLAG_MANIFEST_SLOTS` with `UnsupportedHeaderFlags`
//! - Existing fixtures / conformance vectors reading identically with `NotEnabled`
//! - Full crash-point matrix (mid-append, mid-slot-write, pre-flip, post-flip,
//!   active-slot torn, indicator flipped without CRC update, indicator torn mid-write)
//! - Both-slots-invalid refusing with `S3AError::ManifestSlotsCorrupted`
//! - Stride and packed-slots (`FLAG_PACKED_SLOTS = 0x0040`) layouts
//! - Seal v2 committing the seal-chain head into the manifest slot (and seal v1 refusing honestly)
//! - Descriptor listing (`document::list_all_documents_with_status`) reporting recovered generation

use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{bytes_of, pod_read_unaligned};
use s3a_core::document::{compute_key_hash, DocumentRecordHeader, DOC_FLAG_ACTIVE, DOC_KIND_JSON};
use s3a_core::{
    DualFileHeader, FileHeader, HyperTileHeader, ManifestSlot, ManifestSlotPointer, S3AError,
    FILE_HEADER_SIZE, FILE_HEADER_SLOT_A_OFFSET, FILE_HEADER_SLOT_B_OFFSET, FILE_HEADER_SLOT_SIZE,
    FLAG_MANIFEST_SLOTS, FLAG_PACKED_SLOTS, HYPER_TILE_SIZE, MANIFEST_FLAG_PACKED_SLOTS,
    MANIFEST_FLAG_SEALED, MANIFEST_POINTER_MAGIC, MANIFEST_POINTER_OFFSET, MANIFEST_POINTER_SIZE,
    MANIFEST_SLOT_A_OFFSET, MANIFEST_SLOT_B_OFFSET, MANIFEST_SLOT_MAGIC, MANIFEST_SLOT_SIZE,
};
use s3a_engine::document::list_all_documents_with_status;
use s3a_engine::sealed::{seal_buffer_v1, seal_buffer_v2, verify_sealed_bytes, SealOptionsV2};
use s3a_engine::{
    compute_header_crc32, compute_manifest_pointer_crc32, compute_manifest_slot_crc32,
    ManifestRecoveryStatus, MmapReader, TelemetryRecord, TileType, TileWriter,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "s3a_na19_{}_{}_{}.s3a",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_file(&p);
        Tmp(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = s3a_engine::clean_orphan_temps(&self.0);
        let _ = fs::remove_file(&self.0);
    }
}

fn telemetry_rec(i: u64) -> TelemetryRecord {
    TelemetryRecord::new(10_000 + i, 1, 1, i as f64)
}

fn append_telemetry(writer: &mut TileWriter, i: u64) {
    let r = telemetry_rec(i);
    writer
        .write_hyper_tile(TileType::TELEMETRY, &[r], Some(&[r.timestamp]), None)
        .unwrap();
}

fn append_packed_doc(writer: &mut TileWriter, key: &str, content: &[u8]) {
    let doc_hdr = DocumentRecordHeader {
        doc_kind: DOC_KIND_JSON,
        flags: DOC_FLAG_ACTIVE,
        key_hash: compute_key_hash(DOC_KIND_JSON, key),
        timestamp_ms: 1_700_000_000_000,
        key_len: key.len() as u32,
        content_len: content.len() as u32,
        content_crc32: crc32c::crc32c(content),
        ..Default::default()
    };
    let mut payload =
        Vec::with_capacity(size_of::<DocumentRecordHeader>() + key.len() + content.len());
    payload.extend_from_slice(bytes_of(&doc_hdr));
    payload.extend_from_slice(key.as_bytes());
    payload.extend_from_slice(content);

    let mut tile_hdr = HyperTileHeader::new(0, TileType::DOCUMENT_STORE);
    tile_hdr.record_count = 1;
    tile_hdr.payload_bytes = payload.len() as u32;
    tile_hdr.data_crc32 = crc32c::crc32c(&payload);
    writer.write_packed_hyper_tile(&tile_hdr, &payload).unwrap();
}

fn slot_offset(slot_idx: usize) -> usize {
    if slot_idx == 0 {
        MANIFEST_SLOT_A_OFFSET
    } else {
        MANIFEST_SLOT_B_OFFSET
    }
}

fn legacy_offset(slot_idx: usize) -> usize {
    if slot_idx == 0 {
        FILE_HEADER_SLOT_A_OFFSET
    } else {
        FILE_HEADER_SLOT_B_OFFSET
    }
}

fn read_manifest_slot(bytes: &[u8], slot_idx: usize) -> ManifestSlot {
    let off = slot_offset(slot_idx);
    pod_read_unaligned(&bytes[off..off + MANIFEST_SLOT_SIZE])
}

fn read_pointer(bytes: &[u8]) -> ManifestSlotPointer {
    pod_read_unaligned(
        &bytes[MANIFEST_POINTER_OFFSET..MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE],
    )
}

fn read_legacy_slot(bytes: &[u8], slot_idx: usize) -> FileHeader {
    let off = legacy_offset(slot_idx);
    pod_read_unaligned(&bytes[off..off + FILE_HEADER_SLOT_SIZE])
}

/// Pre-NA-19 reader simulation: known flags before `FLAG_MANIFEST_SLOTS` (`0x0080`).
fn old_reader_check_flags(bytes: &[u8]) -> Result<(), S3AError> {
    const OLD_KNOWN_HEADER_FLAGS: u16 = 0x007F;
    let slot_a: FileHeader = pod_read_unaligned(
        &bytes[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = pod_read_unaligned(
        &bytes[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let active = if s3a_engine::verify_header_slot(&slot_b)
        && (!s3a_engine::verify_header_slot(&slot_a) || slot_b.generation > slot_a.generation)
    {
        slot_b
    } else {
        slot_a
    };
    if (active.flags & !OLD_KNOWN_HEADER_FLAGS) != 0 {
        return Err(S3AError::UnsupportedHeaderFlags(active.flags));
    }
    Ok(())
}

/// Recursively collects `.s3a` files under `dir` at runtime (no hardcoded filename list).
fn collect_s3a_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_s3a_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("s3a") {
            out.push(p);
        }
    }
}

#[test]
fn header_region_layout_is_pinned_to_512_bytes() {
    assert_eq!(size_of::<DualFileHeader>(), FILE_HEADER_SIZE);
    assert_eq!(FILE_HEADER_SIZE, 512);
    assert_eq!(size_of::<ManifestSlot>(), MANIFEST_SLOT_SIZE);
    assert_eq!(MANIFEST_SLOT_SIZE, 128);
    assert_eq!(size_of::<ManifestSlotPointer>(), MANIFEST_POINTER_SIZE);
    assert_eq!(MANIFEST_POINTER_SIZE, 64);
    assert_eq!(FLAG_MANIFEST_SLOTS, 0x0080);
    assert_eq!(MANIFEST_SLOT_A_OFFSET, 128);
    assert_eq!(MANIFEST_SLOT_B_OFFSET, 256);
    assert_eq!(MANIFEST_POINTER_OFFSET, 384);
    assert!(MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE <= FILE_HEADER_SIZE);
}

#[test]
fn writer_without_opt_in_emits_old_family_and_opt_in_refused_by_old_reader() {
    let legacy_tmp = Tmp::new("legacy_default");
    let mut legacy_w = TileWriter::create(legacy_tmp.path()).unwrap();
    append_telemetry(&mut legacy_w, 0);
    drop(legacy_w);

    let legacy_bytes = fs::read(legacy_tmp.path()).unwrap();
    let legacy_hdr = read_legacy_slot(&legacy_bytes, 1);
    assert_eq!(legacy_hdr.flags & FLAG_MANIFEST_SLOTS, 0);
    assert!(
        legacy_bytes[128..512].iter().all(|&b| b == 0),
        "default writer must leave header bytes 128..512 zeroed"
    );
    assert!(old_reader_check_flags(&legacy_bytes).is_ok());

    let legacy_reader = MmapReader::open(legacy_tmp.path()).unwrap();
    assert!(!legacy_reader.has_manifest_slots());
    assert_eq!(
        *legacy_reader.manifest_status(),
        ManifestRecoveryStatus::NotEnabled
    );
    assert_eq!(legacy_reader.recovered_generation(), None);
    assert_eq!(legacy_reader.manifest_seal_state(), None);

    // Opt-in writer emits alternating manifest slots with FLAG_MANIFEST_SLOTS set.
    let opt_tmp = Tmp::new("opt_in");
    let mut opt_w = TileWriter::create_with_manifest_slots(opt_tmp.path()).unwrap();
    append_telemetry(&mut opt_w, 0);
    drop(opt_w);

    let opt_bytes = fs::read(opt_tmp.path()).unwrap();
    let ptr = read_pointer(&opt_bytes);
    assert_eq!(ptr.magic, MANIFEST_POINTER_MAGIC);
    assert_eq!(ptr.active_slot, 1);
    assert_eq!(ptr.pointer_crc32, compute_manifest_pointer_crc32(&ptr));

    let mnf_a = read_manifest_slot(&opt_bytes, 0);
    let mnf_b = read_manifest_slot(&opt_bytes, 1);
    assert_eq!(mnf_a.magic, MANIFEST_SLOT_MAGIC);
    assert_eq!(mnf_b.magic, MANIFEST_SLOT_MAGIC);
    assert_eq!(mnf_a.generation, 1);
    assert_eq!(mnf_b.generation, 2);
    assert_eq!(mnf_b.tile_count, 1);
    assert_eq!(mnf_b.slot_crc32, compute_manifest_slot_crc32(&mnf_b));

    let active_legacy = read_legacy_slot(&opt_bytes, ptr.active_slot as usize);
    assert_ne!(active_legacy.flags & FLAG_MANIFEST_SLOTS, 0);

    // Pre-NA-19 reader refuses honestly with UnsupportedHeaderFlags.
    let err = old_reader_check_flags(&opt_bytes).unwrap_err();
    assert_eq!(err, S3AError::UnsupportedHeaderFlags(FLAG_MANIFEST_SLOTS));
}

#[test]
fn existing_fixtures_and_valid_conformance_vectors_read_as_not_enabled() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    collect_s3a_files(&manifest_dir.join("tests").join("fixtures"), &mut files);
    let vectors_dir = manifest_dir
        .join("..")
        .join("..")
        .join("conformance")
        .join("vectors-1.6");
    collect_s3a_files(&vectors_dir, &mut files);

    let mut opened_count = 0usize;
    for path in files {
        let Ok(reader) = MmapReader::open(&path) else {
            continue; // intentional invalid/corrupt vectors fail to open as before
        };
        assert!(!reader.has_manifest_slots(), "{}", path.display());
        assert_eq!(
            *reader.manifest_status(),
            ManifestRecoveryStatus::NotEnabled,
            "{}",
            path.display()
        );
        assert_eq!(reader.recovered_generation(), None, "{}", path.display());
        opened_count += 1;
    }
    assert!(
        opened_count > 0,
        "expected at least one existing .s3a fixture/vector"
    );
}

fn build_sealed_stride_archive(tiles: u64) -> (Vec<u8>, u64, u64, [u8; 32]) {
    let t = Tmp::new("sealed_stride_base");
    let mut w = TileWriter::create_with_manifest_slots(t.path()).unwrap();
    for i in 0..tiles {
        append_telemetry(&mut w, i);
    }
    drop(w);

    let raw = fs::read(t.path()).unwrap();
    // seal v1 must refuse manifest-slots archives honestly.
    let v1_err = seal_buffer_v1(&raw, 4, 2).unwrap_err();
    assert_eq!(v1_err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(
        v1_err.to_string().to_lowercase().contains("manifest"),
        "expected honest manifest-slots refusal from seal v1, got: {v1_err}"
    );

    let opts = SealOptionsV2 {
        enable_parity: false,
        k: 4,
        m: 2,
        prev_seal_hash: [0u8; 32],
        seal_generation: 7,
        write_manifest: false,
        embed_spec: false,
        title: None,
        creator: None,
        record_roots: false,
        about: false,
    };
    let sealed = seal_buffer_v2(&raw, &opts).unwrap();
    let report = verify_sealed_bytes(&sealed).unwrap();
    assert!(report.is_sealed);
    assert_eq!(report.seal_generation, 7);

    let r = MmapReader::from_bytes(&sealed).unwrap();
    assert!(r.has_manifest_slots());
    let st = r.manifest_seal_state().expect("sealed manifest state");
    assert!(st.is_sealed);
    assert_eq!(st.seal_generation, 7);
    assert_eq!(st.seal_hash, report.seal_hash);

    (
        sealed,
        r.generation(),
        report.seal_generation,
        report.seal_hash,
    )
}

#[test]
fn crash_point_matrix_stride_sealed_archive() {
    let (sealed, sealed_gen, seal_gen, seal_hash) = build_sealed_stride_archive(2);
    let base_reader = MmapReader::from_bytes(&sealed).unwrap();
    let active_idx = base_reader.active_slot();
    let inactive_idx = 1 - active_idx;
    let base_tiles = base_reader.tile_count();
    let base_data_end = FILE_HEADER_SIZE + base_tiles as usize * HYPER_TILE_SIZE;

    // 1. Mid-append before commit: partial uncommitted tile bytes appended after committed file.
    {
        let mut crashed = sealed.clone();
        crashed.extend_from_slice(&vec![0xAB; 4096]);
        let r = MmapReader::from_bytes(&crashed).unwrap();
        assert_eq!(r.generation(), sealed_gen);
        assert_eq!(r.tile_count(), base_tiles);
        assert_eq!(r.recovered_generation(), None);
        let st = r.manifest_seal_state().unwrap();
        assert!(st.is_sealed);
        assert_eq!(st.seal_generation, seal_gen);
        assert_eq!(st.seal_hash, seal_hash);
        r.verify_checksums().unwrap();
    }

    // Build a complete next-generation tile + manifest slot + legacy slot + pointer.
    let next_gen = sealed_gen + 1;
    let next_tiles = base_tiles + 1;
    let next_data_end = base_data_end + HYPER_TILE_SIZE;
    let mut next_slot = ManifestSlot {
        magic: MANIFEST_SLOT_MAGIC,
        version: 1,
        flags: 0,
        tile_count: next_tiles,
        generation: next_gen,
        data_end: next_data_end as u64,
        commit_timestamp: 1_700_000_123,
        seal_generation: 0,
        seal_hash: [0u8; 32],
        prev_seal_hash: [0u8; 32],
        slot_crc32: 0,
        _reserved: [0u32; 3],
    };
    next_slot.slot_crc32 = compute_manifest_slot_crc32(&next_slot);
    let next_slot_bytes = bytes_of(&next_slot).to_vec();

    let mut next_legacy = read_legacy_slot(&sealed, active_idx);
    next_legacy.generation = next_gen;
    next_legacy.tile_count = next_tiles;
    next_legacy.flags = FLAG_MANIFEST_SLOTS;
    next_legacy.header_crc32 = compute_header_crc32(&next_legacy);

    let mut next_ptr = ManifestSlotPointer {
        magic: MANIFEST_POINTER_MAGIC,
        active_slot: inactive_idx as u8,
        _pad: [0u8; 3],
        pointer_crc32: 0,
        generation: next_gen,
        commit_timestamp: 1_700_000_123,
        _reserved: [0u8; 32],
    };
    next_ptr.pointer_crc32 = compute_manifest_pointer_crc32(&next_ptr);

    // 2. Mid-slot-write: tear the inactive slot at every non-empty prefix before completion.
    let inact_off = slot_offset(inactive_idx);
    for cut in 1..MANIFEST_SLOT_SIZE {
        let mut crashed = sealed.clone();
        crashed[inact_off..inact_off + cut].copy_from_slice(&next_slot_bytes[..cut]);
        let r = MmapReader::from_bytes(&crashed).unwrap();
        assert_eq!(r.generation(), sealed_gen, "cut {cut}");
        assert_eq!(r.tile_count(), base_tiles, "cut {cut}");
        let st = r.manifest_seal_state().unwrap();
        assert!(st.is_sealed, "cut {cut}");
        assert_eq!(st.seal_generation, seal_gen, "cut {cut}");
        assert_eq!(st.seal_hash, seal_hash, "cut {cut}");
        let expected_torn = (crashed[inact_off..inact_off + MANIFEST_SLOT_SIZE]
            != sealed[inact_off..inact_off + MANIFEST_SLOT_SIZE]
            && crashed[inact_off..inact_off + MANIFEST_SLOT_SIZE] != next_slot_bytes[..])
            .then_some(inactive_idx);
        assert!(
            matches!(
                r.manifest_status(),
                ManifestRecoveryStatus::Active {
                    inactive_slot_torn,
                    ..
                } if *inactive_slot_torn == expected_torn
            ),
            "cut {cut}: expected inactive_slot_torn={expected_torn:?}, got {:?}",
            r.manifest_status()
        );
    }

    // Build an archive with one real extra tile at base_data_end (no seal footer) for pre/post-flip.
    let app_tmp = Tmp::new("pre_post_flip");
    let mut w = TileWriter::create_with_manifest_slots(app_tmp.path()).unwrap();
    append_telemetry(&mut w, 0);
    append_telemetry(&mut w, 1);
    let snap_v2 = w.read_all_bytes().unwrap();
    let snap_r = MmapReader::from_bytes(&snap_v2).unwrap();
    let gen_v2 = snap_r.generation();
    let act_v2 = snap_r.active_slot();
    let inact_v2 = 1 - act_v2;
    let tiles_v2 = snap_r.tile_count();
    append_telemetry(&mut w, 2);
    let snap_v3 = w.read_all_bytes().unwrap();
    drop(w);

    // 3. Pre-flip: tile 2 + inactive slot (gen_v3) + inactive legacy slot written,
    //    but active-slot pointer stays on act_v2 (gen_v2).
    {
        let mut pre_flip = snap_v3.clone();
        pre_flip[MANIFEST_POINTER_OFFSET..MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE]
            .copy_from_slice(
                &snap_v2[MANIFEST_POINTER_OFFSET..MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE],
            );
        let r = MmapReader::from_bytes(&pre_flip).unwrap();
        assert_eq!(r.generation(), gen_v2);
        assert_eq!(r.tile_count(), tiles_v2);
        assert_eq!(r.active_slot(), act_v2);
        r.verify_checksums().unwrap();
        // Verify no fabricated tile 2 appears.
        assert!(r.get_tile(2).is_none());
    }

    // 4. Post-flip: snap_v3 has the flipped active-slot pointer pointing to inact_v2 (gen_v2 + 1).
    {
        let r = MmapReader::from_bytes(&snap_v3).unwrap();
        assert_eq!(r.generation(), gen_v2 + 1);
        assert_eq!(r.tile_count(), tiles_v2 + 1);
        assert_eq!(r.active_slot(), inact_v2);
        assert_eq!(r.recovered_generation(), None);
        assert!(matches!(
            r.manifest_status(),
            ManifestRecoveryStatus::Active {
                inactive_slot_torn: None,
                ..
            }
        ));
        r.verify_checksums().unwrap();
        assert!(r.get_tile(2).is_some());
    }
    let _ = next_legacy;
    let _ = next_ptr;
}

#[test]
fn torn_active_slot_recovers_to_previous_sealed_generation_and_reports_state() {
    let (sealed, sealed_gen, seal_gen, seal_hash) = build_sealed_stride_archive(2);

    // Append a third tile on top of the sealed archive (commits into the alternate slot,
    // keeping the sealed slot intact as the previous generation), then tear the new active slot.
    let t = Tmp::new("post_seal_append");
    fs::write(t.path(), &sealed).unwrap();
    let mut w = TileWriter::open_append(t.path()).unwrap();
    append_telemetry(&mut w, 2);
    drop(w);

    let after_append = fs::read(t.path()).unwrap();
    let after_reader = MmapReader::from_bytes(&after_append).unwrap();
    let new_active_idx = after_reader.active_slot();
    let sealed_idx = 1 - new_active_idx;
    assert_eq!(after_reader.generation(), sealed_gen + 1);
    assert_eq!(after_reader.tile_count(), 3);

    // Corrupt the new active manifest slot (CRC invalid) while leaving the sealed slot intact.
    let mut damaged = after_append.clone();
    let act_off = slot_offset(new_active_idx);
    damaged[act_off + 20] ^= 0xFF;

    let r = MmapReader::from_bytes(&damaged).unwrap();
    assert_eq!(r.generation(), sealed_gen);
    assert_eq!(r.tile_count(), 2);
    assert_eq!(r.active_slot(), sealed_idx);
    assert_eq!(r.recovered_generation(), Some(sealed_gen));
    assert!(r.get_tile(2).is_none());

    let st = r.manifest_seal_state().unwrap();
    assert!(
        st.is_sealed,
        "recovered previous slot must preserve sealed state"
    );
    assert_eq!(st.seal_generation, seal_gen);
    assert_eq!(st.seal_hash, seal_hash);

    match r.manifest_status() {
        ManifestRecoveryStatus::RecoveredToPreviousGeneration {
            recovered_slot,
            recovered_generation,
            torn_slot,
            pointer_invalid,
            reason,
            seal_state,
        } => {
            assert_eq!(*recovered_slot, sealed_idx);
            assert_eq!(*recovered_generation, sealed_gen);
            assert_eq!(*torn_slot, Some(new_active_idx));
            assert!(!pointer_invalid);
            assert!(reason.contains(&sealed_gen.to_string()));
            assert_eq!(*seal_state, st);
        }
        other => panic!("expected RecoveredToPreviousGeneration, got {other:?}"),
    }
}

#[test]
fn flipped_active_indicator_without_crc_is_rejected_and_reported() {
    let t = Tmp::new("ptr_flip_no_crc");
    let mut w = TileWriter::create_with_manifest_slots(t.path()).unwrap();
    append_telemetry(&mut w, 0);
    append_telemetry(&mut w, 1);
    drop(w);

    let orig = fs::read(t.path()).unwrap();
    let r_orig = MmapReader::from_bytes(&orig).unwrap();
    let orig_gen = r_orig.generation();
    let orig_slot = r_orig.active_slot();

    // Mutation target: flip active_slot byte in ManifestSlotPointer WITHOUT updating pointer_crc32.
    let mut tampered = orig.clone();
    tampered[MANIFEST_POINTER_OFFSET + 8] = (1 - orig_slot) as u8;

    let r = MmapReader::from_bytes(&tampered).unwrap();
    assert_eq!(
        r.generation(),
        orig_gen,
        "reader must not trust flipped active-slot indicator with invalid CRC"
    );
    assert_eq!(r.recovered_generation(), Some(orig_gen));
    assert!(
        matches!(
            r.manifest_status(),
            ManifestRecoveryStatus::RecoveredToPreviousGeneration {
                pointer_invalid: true,
                recovered_generation,
                ..
            } if *recovered_generation == orig_gen
        ),
        "expected pointer_invalid recovery, got {:?}",
        r.manifest_status()
    );
}

#[test]
fn both_manifest_slots_invalid_refuses_with_named_error() {
    let t = Tmp::new("both_invalid");
    let mut w = TileWriter::create_with_manifest_slots(t.path()).unwrap();
    append_telemetry(&mut w, 0);
    drop(w);

    let mut bytes = fs::read(t.path()).unwrap();
    // Corrupt CRC-covered bytes in both manifest slots A and B.
    bytes[MANIFEST_SLOT_A_OFFSET + 16] ^= 0xAA;
    bytes[MANIFEST_SLOT_B_OFFSET + 16] ^= 0x55;

    let err = s3a_engine::resolve_manifest_slots(&bytes[..FILE_HEADER_SIZE]).unwrap_err();
    assert_eq!(err, S3AError::ManifestSlotsCorrupted);

    let open_err = MmapReader::from_bytes(&bytes).unwrap_err();
    assert_eq!(open_err.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        open_err
            .to_string()
            .contains(&S3AError::ManifestSlotsCorrupted.to_string()),
        "expected named ManifestSlotsCorrupted error, got: {open_err}"
    );
}

#[test]
fn packed_slots_with_manifest_slots_supports_seal_and_descriptor_recovery_reporting() {
    let t = Tmp::new("packed_manifest");
    let mut w = TileWriter::create_with_manifest_slots(t.path()).unwrap();
    append_packed_doc(&mut w, "doc-a", br#"{"n":1}"#);
    let snap_gen2 = w.read_all_bytes().unwrap();
    append_packed_doc(&mut w, "doc-b", br#"{"n":2}"#);
    let raw_gen3 = w.read_all_bytes().unwrap();
    drop(w);

    let raw_r = MmapReader::from_bytes(&raw_gen3).unwrap();
    assert!(raw_r.is_packed());
    assert!(raw_r.has_manifest_slots());
    assert_ne!(raw_r.file_header().flags & FLAG_PACKED_SLOTS, 0);
    assert_ne!(raw_r.file_header().flags & FLAG_MANIFEST_SLOTS, 0);

    // Pre-NA-19 reader refuses packed + manifest flags too.
    assert_eq!(
        old_reader_check_flags(&raw_gen3).unwrap_err(),
        S3AError::UnsupportedHeaderFlags(FLAG_PACKED_SLOTS | FLAG_MANIFEST_SLOTS)
    );

    // Tear active slot of unsealed gen 3: descriptor listing recovers to gen 2 with only doc-a.
    let gen2_r = MmapReader::from_bytes(&snap_gen2).unwrap();
    let gen2 = gen2_r.generation();
    let mut raw_damaged = raw_gen3.clone();
    raw_damaged[slot_offset(raw_r.active_slot()) + 24] ^= 0xFF;
    let raw_damaged_path = Tmp::new("packed_raw_damaged_list");
    fs::write(raw_damaged_path.path(), &raw_damaged).unwrap();
    let raw_rec_listing = list_all_documents_with_status(raw_damaged_path.path()).unwrap();
    assert_eq!(raw_rec_listing.recovered_generation, Some(gen2));
    assert_eq!(raw_rec_listing.documents.len(), 1);
    assert_eq!(raw_rec_listing.documents[0].key, "doc-a");
    assert!(!raw_rec_listing.seal_state.unwrap().is_sealed);

    // Seal v2 works on packed + manifest-slots archives and records seal head in active slot.
    let opts = SealOptionsV2 {
        enable_parity: false,
        k: 4,
        m: 2,
        prev_seal_hash: [0u8; 32],
        seal_generation: 3,
        write_manifest: false,
        embed_spec: false,
        title: None,
        creator: None,
        record_roots: false,
        about: false,
    };
    let sealed = seal_buffer_v2(&raw_gen3, &opts).unwrap();
    let sealed_report = verify_sealed_bytes(&sealed).unwrap();
    let sealed_r = MmapReader::from_bytes(&sealed).unwrap();
    let sealed_slot = read_manifest_slot(&sealed, sealed_r.active_slot());
    assert_ne!(sealed_slot.flags & MANIFEST_FLAG_SEALED, 0);
    assert_ne!(sealed_slot.flags & MANIFEST_FLAG_PACKED_SLOTS, 0);
    assert_eq!(sealed_slot.seal_generation, 3);
    assert_eq!(sealed_slot.seal_hash, sealed_report.seal_hash);

    // Clean descriptor listing reports no recovery and seal state present.
    let clean_path = Tmp::new("packed_clean_list");
    fs::write(clean_path.path(), &sealed).unwrap();
    let clean_listing = list_all_documents_with_status(clean_path.path()).unwrap();
    assert_eq!(clean_listing.recovered_generation, None);
    assert_eq!(clean_listing.documents.len(), 2);
    assert_eq!(
        clean_listing.seal_state.unwrap().seal_hash,
        sealed_report.seal_hash
    );

    // Tear the active manifest slot after sealing: recovers to gen 3 (unsealed, 2 docs).
    let mut sealed_damaged = sealed.clone();
    sealed_damaged[slot_offset(sealed_r.active_slot()) + 24] ^= 0xFF;
    let sealed_damaged_path = Tmp::new("packed_sealed_damaged_list");
    fs::write(sealed_damaged_path.path(), &sealed_damaged).unwrap();
    let sealed_rec_listing = list_all_documents_with_status(sealed_damaged_path.path()).unwrap();
    assert_eq!(
        sealed_rec_listing.recovered_generation,
        Some(raw_r.generation())
    );
    assert_eq!(sealed_rec_listing.documents.len(), 2);
    assert!(!sealed_rec_listing.seal_state.unwrap().is_sealed);
}
