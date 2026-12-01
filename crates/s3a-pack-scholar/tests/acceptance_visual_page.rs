//! Acceptance tests for s3a-pack-scholar tile 97 (`visual_page`).
//!
//! Tile 97 holds one 3Pass visual page: render image bytes, a positioned
//! text layer, page class/markers, and held-overlay refs, each carrying
//! provenance (source PDF content hash, 0-based page index, source record
//! id). It is a Scholar pack type in the pack band (>= 64) because
//! `10..=32` is full. Tile 18, tile 96, and scholar_pack_v1 layouts are
//! not changed.
//!
//! Image bytes may exceed one hyper-tile payload and MUST be stored as
//! continuation chunks of tile 97 (same pattern as academic paper blobs).
//! Domain codec lives in this pack, not in s3a-core.
//!
//! Do NOT edit these tests to make them pass.

use s3a_core::{
    registry::{TileTypeFlags, TileTypeRegistry},
    required_addon_for_tile, S3AAddon, ADDON_EDU, HYPER_TILE_PAYLOAD_SIZE,
};
use s3a_engine::S3ACrudEngine;
use s3a_pack_scholar::{
    read_visual_page, read_visual_pages, register_pack_types, write_visual_page, ScholarPack,
    ScholarTileType, VisualHeldOverlay, VisualPage, VisualPageError, VisualTextSpan,
    PAGE_CLASS_BLANK, PAGE_CLASS_BORN_DIGITAL, PAGE_CLASS_SCANNED, VISUAL_FLAG_HAS_OCR_HELD,
    VISUAL_FLAG_HAS_TEXT_LAYER, VISUAL_FLAG_HAS_VECTOR, VISUAL_MARKER_BLANK, VISUAL_MARKER_NONE,
    VISUAL_MARKER_SCANNED_NO_TEXT_LAYER, VISUAL_PAGE_LAYOUT_V1,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

const SCHEMA_JSON: &str = include_str!("../../../docs/spec/scholar_pack_v1.schema.json");

fn source_id(n: u8) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[0] = 0x3f;
    id[1] = 0xa5;
    id[15] = n;
    id
}

fn pdf_hash(tag: &[u8]) -> [u8; 32] {
    Sha256::digest(tag).into()
}

fn temp_archive(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "s3a_test_visual_page_{}_{}_{}.s3a",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn pin_page() -> VisualPage {
    VisualPage {
        source_pdf_sha256: pdf_hash(b"synthetic-pin-pdf"),
        page_index: 1,
        source_record_id: source_id(1),
        page_class: PAGE_CLASS_BORN_DIGITAL,
        flags: VISUAL_FLAG_HAS_TEXT_LAYER,
        marker: VISUAL_MARKER_NONE,
        render_width_px: 200,
        render_height_px: 80,
        render_scale_milli: 2000,
        render_image: b"\x89PNG\r\n\x1a\nPIN-RENDER".to_vec(),
        text_spans: vec![VisualTextSpan {
            left_micro: 100_000,
            top_micro: 400_000,
            right_micro: 900_000,
            bottom_micro: 600_000,
            font_size_milli: 12_000,
            text: "PIN: 076880-000".to_string(),
        }],
        held_overlays: vec![],
    }
}

fn open_edu_archive(path: &PathBuf) -> S3ACrudEngine {
    let engine = S3ACrudEngine::open_or_create(path).expect("create archive");
    engine
        .enable_addon(ADDON_EDU)
        .expect("enable ADDON_EDU");
    engine
}

/// AT-VP-01: tile 97 is a new Scholar pack type in the pack band.
#[test]
fn at_vp_01_tile_97_is_visual_page_in_scholar_pack() {
    assert_eq!(ScholarTileType::VISUAL_PAGE, 97);
    assert_eq!(VISUAL_PAGE_LAYOUT_V1, 1);
    assert_eq!(PAGE_CLASS_BORN_DIGITAL, 1);
    assert_eq!(PAGE_CLASS_SCANNED, 2);
    assert_eq!(PAGE_CLASS_BLANK, 3);
    assert_eq!(VISUAL_FLAG_HAS_VECTOR, 1);
    assert_eq!(VISUAL_FLAG_HAS_TEXT_LAYER, 2);
    assert_eq!(VISUAL_FLAG_HAS_OCR_HELD, 4);
    assert_eq!(VISUAL_MARKER_NONE, 0);
    assert_eq!(VISUAL_MARKER_SCANNED_NO_TEXT_LAYER, 1);
    assert_eq!(VISUAL_MARKER_BLANK, 2);

    let pack = ScholarPack;
    assert_eq!(pack.addon_id(), ADDON_EDU);
    assert_eq!(pack.tile_range(), 10..=32);
    assert_eq!(ScholarPack::pack_band_tile_range(), 96..=97);
    assert!(!pack.tile_range().contains(&97));
    assert!(ScholarPack::pack_band_tile_range().contains(&96));
    assert!(ScholarPack::pack_band_tile_range().contains(&97));

    let mut reg = TileTypeRegistry::new();
    register_pack_types(&mut reg).expect("scholar pack types must register");
    let desc = reg.get(97).expect("tile 97 must be registered");
    assert_eq!(desc.name, "visual_page");
    assert_eq!(desc.record_size, 0);
    assert_eq!(desc.required_addon, Some(ADDON_EDU));
    assert_eq!(desc.owner_pack, "Scholar Pack");
    assert_eq!(desc.current_layout_version, VISUAL_PAGE_LAYOUT_V1);
    assert!(desc.flags.contains(TileTypeFlags::VARIABLE_PAYLOAD));
    assert!(desc.flags.contains(TileTypeFlags::COPY_THROUGH_COMPACT));

    let (name, mask) = required_addon_for_tile(97).expect("tile 97 must require ADDON_EDU");
    assert_eq!(name, "Scholar Pack");
    assert_eq!(mask, ADDON_EDU);
}

/// AT-VP-02: frozen items (tile 18, tile 96, scholar_pack_v1) stay put.
#[test]
fn at_vp_02_frozen_items_are_untouched() {
    assert_eq!(ScholarTileType::AGENT_REGISTRY, 18);
    assert_eq!(ScholarTileType::COMMITTEE_DECISION, 96);
    assert_eq!(ScholarPack.tile_range(), 10..=32);

    let mut reg = TileTypeRegistry::new();
    register_pack_types(&mut reg).expect("scholar pack types must register");
    let t18 = reg.get(18).expect("tile 18 still registered");
    assert_eq!(t18.name, "agent_registry");
    // Pack no longer requires ADDON_EDU to write tile 18.
    assert_eq!(t18.required_addon, None);
    let t96 = reg.get(96).expect("tile 96 still registered");
    assert_eq!(t96.name, "committee_decision");
    assert_eq!(t96.record_size, 160);
    assert_eq!(t96.required_addon, Some(ADDON_EDU));

    let doc: serde_json::Value = serde_json::from_str(SCHEMA_JSON).expect("valid JSON");
    let tiles = doc["tiles"].as_object().unwrap();
    assert!(tiles.contains_key("10"));
    assert!(tiles.contains_key("15"));
    assert!(tiles.contains_key("20"));
    assert!(
        !tiles.contains_key("97"),
        "scholar_pack_v1 layouts must stay frozen; tile 97 must not be added there"
    );
}

/// AT-VP-03: writing tile 97 without ADDON_EDU is denied.
#[test]
fn at_vp_03_write_without_addon_edu_is_denied() {
    let path = temp_archive("no_addon");
    let _engine = S3ACrudEngine::open_or_create(&path).expect("create archive");
    let page = pin_page();
    let err = write_visual_page(&path, &page).expect_err("write must fail closed");
    assert!(
        matches!(err, VisualPageError::AddonRequired { .. })
            || err.to_string().to_ascii_lowercase().contains("addon"),
        "expected addon denial, got {err:?}"
    );
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-04: provenance fields are required; no invented defaults.
#[test]
fn at_vp_04_write_rejects_missing_provenance() {
    let path = temp_archive("no_prov");
    let _engine = open_edu_archive(&path);

    let mut zero_hash = pin_page();
    zero_hash.source_pdf_sha256 = [0u8; 32];
    let err = write_visual_page(&path, &zero_hash).expect_err("zero PDF hash must be rejected");
    assert!(
        matches!(err, VisualPageError::MissingProvenance { .. })
            || err.to_string().to_ascii_lowercase().contains("provenance")
            || err.to_string().to_ascii_lowercase().contains("hash"),
        "expected missing provenance, got {err:?}"
    );

    let mut zero_id = pin_page();
    zero_id.source_record_id = [0u8; 16];
    let err = write_visual_page(&path, &zero_id).expect_err("zero source record id must be rejected");
    assert!(
        matches!(err, VisualPageError::MissingProvenance { .. })
            || err.to_string().to_ascii_lowercase().contains("provenance")
            || err.to_string().to_ascii_lowercase().contains("record"),
        "expected missing provenance, got {err:?}"
    );

    let mut zero_scale = pin_page();
    zero_scale.render_scale_milli = 0;
    let err = write_visual_page(&path, &zero_scale).expect_err("scale 0 must be rejected");
    assert!(
        matches!(err, VisualPageError::InvalidScale { .. })
            || err.to_string().to_ascii_lowercase().contains("scale"),
        "expected invalid scale, got {err:?}"
    );

    let mut bad_class = pin_page();
    bad_class.page_class = 99;
    let err = write_visual_page(&path, &bad_class).expect_err("unknown class must be rejected");
    assert!(
        matches!(err, VisualPageError::InvalidPageClass { .. })
            || err.to_string().to_ascii_lowercase().contains("class"),
        "expected invalid page class, got {err:?}"
    );

    let mut empty = pin_page();
    empty.render_image.clear();
    let err = write_visual_page(&path, &empty).expect_err("empty render must be rejected");
    assert!(
        matches!(err, VisualPageError::EmptyRender { .. })
            || err.to_string().to_ascii_lowercase().contains("render")
            || err.to_string().to_ascii_lowercase().contains("image"),
        "expected empty render, got {err:?}"
    );
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-05: a sparse born-digital page (PIN, 15 chars) round-trips.
#[test]
fn at_vp_05_sparse_born_digital_page_roundtrips() {
    let path = temp_archive("pin");
    let _engine = open_edu_archive(&path);
    let page = pin_page();
    write_visual_page(&path, &page).expect("write pin page");

    let got = read_visual_page(
        &path,
        &page.source_pdf_sha256,
        page.page_index,
        &page.source_record_id,
    )
    .expect("read")
    .expect("page must be present");
    assert_eq!(got, page);
    assert_eq!(got.text_spans[0].text, "PIN: 076880-000");
    assert_eq!(got.page_class, PAGE_CLASS_BORN_DIGITAL);
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-06: scanned, blank, and vector markers round-trip independently.
#[test]
fn at_vp_06_page_class_and_markers_roundtrip() {
    let path = temp_archive("classes");
    let _engine = open_edu_archive(&path);
    let pdf = pdf_hash(b"synthetic-kinds-pdf");

    let scanned = VisualPage {
        source_pdf_sha256: pdf,
        page_index: 0,
        source_record_id: source_id(10),
        page_class: PAGE_CLASS_SCANNED,
        flags: VISUAL_FLAG_HAS_OCR_HELD,
        marker: VISUAL_MARKER_SCANNED_NO_TEXT_LAYER,
        render_width_px: 100,
        render_height_px: 100,
        render_scale_milli: 2000,
        render_image: b"SCAN-RENDER".to_vec(),
        text_spans: vec![],
        held_overlays: vec![],
    };
    let blank = VisualPage {
        source_pdf_sha256: pdf,
        page_index: 1,
        source_record_id: source_id(11),
        page_class: PAGE_CLASS_BLANK,
        flags: 0,
        marker: VISUAL_MARKER_BLANK,
        render_width_px: 100,
        render_height_px: 100,
        render_scale_milli: 2000,
        render_image: b"BLANK-RENDER".to_vec(),
        text_spans: vec![],
        held_overlays: vec![],
    };
    let vector = VisualPage {
        source_pdf_sha256: pdf,
        page_index: 2,
        source_record_id: source_id(12),
        page_class: PAGE_CLASS_BORN_DIGITAL,
        flags: VISUAL_FLAG_HAS_VECTOR | VISUAL_FLAG_HAS_TEXT_LAYER,
        marker: VISUAL_MARKER_NONE,
        render_width_px: 400,
        render_height_px: 300,
        render_scale_milli: 2000,
        render_image: b"VECTOR-RENDER".to_vec(),
        text_spans: vec![VisualTextSpan {
            left_micro: 0,
            top_micro: 0,
            right_micro: 500_000,
            bottom_micro: 100_000,
            font_size_milli: 10_000,
            text: "THE METRIC SYSTEM AND EQUIVALENTS".to_string(),
        }],
        held_overlays: vec![],
    };

    write_visual_page(&path, &scanned).unwrap();
    write_visual_page(&path, &blank).unwrap();
    write_visual_page(&path, &vector).unwrap();

    let all = read_visual_pages(&path, Some(&pdf)).expect("read all");
    assert_eq!(all.len(), 3);
    assert_eq!(all[0], scanned);
    assert_eq!(all[1], blank);
    assert_eq!(all[2], vector);
    assert!(all[2].flags & VISUAL_FLAG_HAS_VECTOR != 0);
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-07: a render larger than one hyper-tile payload round-trips via chunks.
#[test]
fn at_vp_07_multi_chunk_image_roundtrips() {
    let path = temp_archive("chunked");
    let _engine = open_edu_archive(&path);
    let mut page = pin_page();
    page.source_record_id = source_id(20);
    // Bigger than one payload so the writer must emit continuation tiles.
    page.render_image = vec![0x5A; HYPER_TILE_PAYLOAD_SIZE + 4096];
    write_visual_page(&path, &page).expect("write large page");

    let got = read_visual_page(
        &path,
        &page.source_pdf_sha256,
        page.page_index,
        &page.source_record_id,
    )
    .expect("read")
    .expect("large page must reassemble");
    assert_eq!(got.render_image.len(), page.render_image.len());
    assert_eq!(got, page);

    let reader = s3a_engine::MmapReader::open(&path).expect("mmap");
    let visual_tiles = (0..reader.tile_count() as usize)
        .filter(|i| {
            reader
                .try_get_tile_unverified(*i)
                .map(|(h, _)| h.tile_type == ScholarTileType::VISUAL_PAGE)
                .unwrap_or(false)
        })
        .count();
    assert!(
        visual_tiles >= 2,
        "large render must span at least two tile 97 hyper-tiles, got {visual_tiles}"
    );
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-08: held-overlay refs (block id, reason, box) round-trip with the page.
#[test]
fn at_vp_08_held_overlay_refs_roundtrip() {
    let path = temp_archive("held");
    let _engine = open_edu_archive(&path);
    let mut page = pin_page();
    page.source_record_id = source_id(30);
    page.held_overlays = vec![VisualHeldOverlay {
        left_micro: 50_000,
        top_micro: 700_000,
        right_micro: 950_000,
        bottom_micro: 900_000,
        origin: 1,
        reason: "held table pending human sign-off".to_string(),
        block_id: "held-block-17".to_string(),
    }];
    write_visual_page(&path, &page).unwrap();
    let got = read_visual_page(
        &path,
        &page.source_pdf_sha256,
        page.page_index,
        &page.source_record_id,
    )
    .unwrap()
    .unwrap();
    assert_eq!(got.held_overlays.len(), 1);
    assert_eq!(got.held_overlays[0].block_id, "held-block-17");
    assert_eq!(got, page);
    let _ = std::fs::remove_file(&path);
}

/// AT-VP-09: pages of the same PDF are keyed by page index and source record id.
#[test]
fn at_vp_09_pages_are_keyed_by_provenance() {
    let path = temp_archive("keys");
    let _engine = open_edu_archive(&path);
    let pdf = pdf_hash(b"synthetic-two-page-pdf");
    let p0 = VisualPage {
        source_pdf_sha256: pdf,
        page_index: 0,
        source_record_id: source_id(40),
        page_class: PAGE_CLASS_BORN_DIGITAL,
        flags: VISUAL_FLAG_HAS_TEXT_LAYER,
        marker: VISUAL_MARKER_NONE,
        render_width_px: 10,
        render_height_px: 10,
        render_scale_milli: 1000,
        render_image: b"P0".to_vec(),
        text_spans: vec![],
        held_overlays: vec![],
    };
    let mut p1 = p0.clone();
    p1.page_index = 1;
    p1.source_record_id = source_id(41);
    p1.render_image = b"P1".to_vec();
    write_visual_page(&path, &p0).unwrap();
    write_visual_page(&path, &p1).unwrap();

    let got0 = read_visual_page(&path, &pdf, 0, &source_id(40))
        .unwrap()
        .unwrap();
    let got1 = read_visual_page(&path, &pdf, 1, &source_id(41))
        .unwrap()
        .unwrap();
    assert_eq!(got0.render_image, b"P0");
    assert_eq!(got1.render_image, b"P1");
    assert!(read_visual_page(&path, &pdf, 0, &source_id(41))
        .unwrap()
        .is_none());
    let _ = std::fs::remove_file(&path);
}
