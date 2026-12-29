use s3a_core::{
    HyperTileHeader, ADDON_FOOD, FILE_HEADER_SIZE, HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE,
};
use s3a_engine::{MmapReader, S3ACrudEngine, TileWriter};
use s3a_pack_food::{
    default_dict, subject_content_hash, EvidenceClass, FoodArchive, FoodAssertion, FoodError,
    FoodPack, FoodRecord, FoodTileType, IdentityStatus, NutrientValue, SealRole, SealState,
    SourceTier, ZeroKind, NUTRIENT_CARB, NUTRIENT_FIBER, NUTRIENT_SODIUM,
};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use tempfile::TempDir;

const FOOD_MAGIC: &[u8; 8] = b"S3AFD01\0";
const FOOD_LAYOUT_VERSION: u32 = 1;

fn source_id(n: u8) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[0] = 0xf0;
    id[1] = 0x0d;
    id[15] = n;
    id
}

fn origin_ptr() -> [u8; 16] {
    let mut p = [0u8; 16];
    p[0] = 0xfd;
    p[15] = 0xc1;
    p
}

fn measured(id: u32, amount: f64, unit: &str, source: &str) -> NutrientValue {
    NutrientValue {
        nutrient_id: id,
        amount: Some(amount),
        unit: unit.to_string(),
        zero_kind: if amount == 0.0 {
            ZeroKind::MeasuredZero
        } else {
            ZeroKind::Measured
        },
        source_code: source.to_string(),
    }
}

fn not_measured(id: u32, unit: &str, source: &str) -> NutrientValue {
    NutrientValue {
        nutrient_id: id,
        amount: None,
        unit: unit.to_string(),
        zero_kind: ZeroKind::NotMeasured,
        source_code: source.to_string(),
    }
}

fn make_food(
    n: u8,
    identity_key: &str,
    fdc_id: u32,
    description: &str,
    status: IdentityStatus,
    nutrients: Vec<NutrientValue>,
) -> FoodRecord {
    let payload = format!("{identity_key}|{fdc_id}|{description}|2025-04|FDC");
    FoodRecord {
        identity_key: identity_key.to_string(),
        fdc_id,
        ndb_number: Some(1000 + u32::from(n)),
        description: description.to_string(),
        source_tier: SourceTier::T0Foundation,
        source_code: "FDC".to_string(),
        release: "2025-04".to_string(),
        status,
        nutrients,
        source_id: source_id(n),
        content_hash: Sha256::digest(payload.as_bytes()).into(),
        origin_ptr: origin_ptr(),
    }
}

fn make_gluten_assertion(food: &FoodRecord, claim: &str, sealed: bool) -> FoodAssertion {
    FoodAssertion {
        identity_key: food.identity_key.clone(),
        subject: "allergen:gluten".to_string(),
        claim: claim.to_string(),
        evidence_class: EvidenceClass::LabTested,
        seal_role: SealRole::DomainReviewer,
        sealed_by: "curator-1".to_string(),
        alg: "sha256".to_string(),
        alg_version: 1,
        seal_state: if sealed {
            SealState::Sealed
        } else {
            SealState::Unsealed
        },
        verified_against_content_hash: subject_content_hash(food, "allergen:gluten"),
        carried_from_release: None,
        needs_reverification: false,
    }
}

fn write_raw_tile(writer: &mut TileWriter, tile_type: u32, payload: &[u8]) {
    let mut hdr = HyperTileHeader::new(0, tile_type);
    hdr.record_layout_version = 1;
    hdr.payload_bytes = payload.len() as u32;
    hdr.data_crc32 = crc32c::crc32c(payload);
    writer.write_raw_hyper_tile(&hdr, payload).unwrap();
}

fn encode_custom_index(tile_type: u32, entries: &[(&str, u32, &str)]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(FOOD_MAGIC);
    buf.extend_from_slice(&FOOD_LAYOUT_VERSION.to_le_bytes());
    buf.extend_from_slice(&tile_type.to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (id, fdc, desc) in entries {
        buf.extend_from_slice(&(id.len() as u32).to_le_bytes());
        buf.extend_from_slice(id.as_bytes());
        buf.extend_from_slice(&fdc.to_le_bytes());
        buf.extend_from_slice(&(desc.len() as u32).to_le_bytes());
        buf.extend_from_slice(desc.as_bytes());
    }
    buf
}

/// Rewrites `base_archive` into `dest_archive`, replacing or duplicating `FOOD_INDEX`
/// payloads, or omitting `FOOD_INDEX` if `replacement_indexes` is empty.
fn rewrite_with_custom_indexes(
    base_archive: &Path,
    dest_archive: &Path,
    replacement_indexes: &[Vec<u8>],
) {
    let reader = MmapReader::open(base_archive).unwrap();
    let mut non_index_tiles: Vec<(u32, Vec<u8>)> = Vec::new();
    for i in 0..reader.tile_count() as usize {
        let (h, p) = reader.get_tile(i).unwrap();
        if h.tile_type != FoodTileType::FOOD_INDEX {
            non_index_tiles.push((h.tile_type, p.to_vec()));
        }
    }
    drop(reader);

    let engine = S3ACrudEngine::open_or_create(dest_archive).unwrap();
    engine.enable_addon(ADDON_FOOD).unwrap();
    drop(engine);

    let mut writer = TileWriter::open_append(dest_archive).unwrap();
    for (tile_type, payload) in non_index_tiles {
        write_raw_tile(&mut writer, tile_type, &payload);
    }
    for idx_payload in replacement_indexes {
        write_raw_tile(&mut writer, FoodTileType::FOOD_INDEX, idx_payload);
    }
}

#[test]
fn food_index_roundtrip_full_and_phone() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();
    let apple = make_food(
        1,
        "food:apple",
        1001,
        "Red Apple, raw",
        IdentityStatus::Current,
        vec![measured(NUTRIENT_SODIUM, 1.0, "mg", "FDC")],
    );
    let oats = make_food(
        2,
        "food:oats",
        1002,
        "Rolled Oats, dry",
        IdentityStatus::Current,
        vec![measured(NUTRIENT_SODIUM, 2.0, "mg", "FDC")],
    );
    let foods = vec![apple.clone(), oats.clone()];

    let full_path = dir.path().join("full.s3a");
    let full_sealed = dir.path().join("full_sealed.s3a");
    let phone_path = dir.path().join("phone.s3a");
    let phone_sealed = dir.path().join("phone_sealed.s3a");

    FoodPack::write_catalog(&full_path, "2025-04", &foods, &[], &dict).unwrap();
    FoodPack::seal(&full_path, &full_sealed).unwrap();
    FoodPack::write_phone_minimal(&phone_path, "2025-04", &foods, &[], &dict).unwrap();
    FoodPack::seal(&phone_path, &phone_sealed).unwrap();

    for p in [&full_path, &full_sealed, &phone_path, &phone_sealed] {
        let arch = FoodArchive::open(p).unwrap();
        assert_eq!(arch.lookup_identity("food:apple").unwrap().fdc_id, 1001);
        assert_eq!(arch.lookup_fdc(1002).unwrap().identity_key, "food:oats");
        let hits = arch.search("apple").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].identity_key, "food:apple");
    }

    // Empty catalog must open with a valid empty index.
    let empty_path = dir.path().join("empty.s3a");
    FoodPack::write_catalog(&empty_path, "2025-04", &[], &[], &dict).unwrap();
    let empty_arch = FoodArchive::open(&empty_path).unwrap();
    assert!(empty_arch.current_foods().unwrap().is_empty());
    assert!(matches!(
        empty_arch.lookup_identity("food:apple"),
        Err(FoodError::NotFound)
    ));
    assert!(matches!(
        empty_arch.lookup_fdc(1001),
        Err(FoodError::NotFound)
    ));
    assert!(empty_arch.search("apple").unwrap().is_empty());
}

#[test]
fn food_index_different_catalogs_differ() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();

    let mango = make_food(
        1,
        "food:mango",
        2001,
        "Mango, fresh",
        IdentityStatus::Current,
        vec![],
    );
    let quinoa = make_food(
        2,
        "food:quinoa",
        2002,
        "Quinoa, cooked",
        IdentityStatus::Current,
        vec![],
    );

    let p1 = dir.path().join("cat1.s3a");
    let p2 = dir.path().join("cat2.s3a");
    FoodPack::write_catalog(&p1, "2025-04", &[mango], &[], &dict).unwrap();
    FoodPack::write_catalog(&p2, "2025-04", &[quinoa], &[], &dict).unwrap();

    let a1 = FoodArchive::open(&p1).unwrap();
    let a2 = FoodArchive::open(&p2).unwrap();

    assert_eq!(a1.lookup_identity("food:mango").unwrap().fdc_id, 2001);
    assert_eq!(a1.lookup_fdc(2001).unwrap().identity_key, "food:mango");
    assert_eq!(a1.search("Mango").unwrap().len(), 1);
    assert!(matches!(
        a1.lookup_identity("food:quinoa"),
        Err(FoodError::NotFound)
    ));
    assert!(matches!(a1.lookup_fdc(2002), Err(FoodError::NotFound)));
    assert!(a1.search("Quinoa").unwrap().is_empty());

    assert_eq!(a2.lookup_identity("food:quinoa").unwrap().fdc_id, 2002);
    assert_eq!(a2.lookup_fdc(2002).unwrap().identity_key, "food:quinoa");
    assert_eq!(a2.search("Quinoa").unwrap().len(), 1);
    assert!(matches!(
        a2.lookup_identity("food:mango"),
        Err(FoodError::NotFound)
    ));
    assert!(matches!(a2.lookup_fdc(2001), Err(FoodError::NotFound)));
    assert!(a2.search("Mango").unwrap().is_empty());
}

#[test]
fn food_index_corruption_fails_closed() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();
    let apple = make_food(
        1,
        "food:apple",
        1001,
        "Red Apple",
        IdentityStatus::Current,
        vec![],
    );
    let base = dir.path().join("base.s3a");
    FoodPack::write_catalog(&base, "2025-04", &[apple], &[], &dict).unwrap();

    // 1. Corrupt on-disk index bytes without fixing CRCs.
    let corrupt_crc = dir.path().join("corrupt_crc.s3a");
    std::fs::copy(&base, &corrupt_crc).unwrap();
    let idx_tile_pos = {
        let r = MmapReader::open(&corrupt_crc).unwrap();
        (0..r.tile_count() as usize)
            .find(|&i| r.get_tile(i).unwrap().0.tile_type == FoodTileType::FOOD_INDEX)
            .expect("food_index tile must exist")
    };
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&corrupt_crc)
            .unwrap();
        let off =
            (FILE_HEADER_SIZE + idx_tile_pos * HYPER_TILE_SIZE + HYPER_TILE_HEADER_SIZE) as u64;
        f.seek(SeekFrom::Start(off)).unwrap();
        let mut b = [0u8; 1];
        f.read_exact(&mut b).unwrap();
        b[0] ^= 0xFF;
        f.seek(SeekFrom::Start(off)).unwrap();
        f.write_all(&b).unwrap();
        f.sync_all().unwrap();
    }
    assert!(
        FoodArchive::open(&corrupt_crc).is_err(),
        "corrupt on-disk food_index must fail open"
    );

    // 2. Missing food_index must still return MissingField("food_index").
    let missing = dir.path().join("missing_index.s3a");
    rewrite_with_custom_indexes(&base, &missing, &[]);
    assert!(matches!(
        FoodArchive::open(&missing),
        Err(FoodError::MissingField("food_index"))
    ));

    // 3. Valid outer CRCs with malformed index payloads -> FoodError::Decode.
    let valid_idx = encode_custom_index(
        FoodTileType::FOOD_INDEX,
        &[("food:apple", 1001, "Red Apple")],
    );

    // 3a. Truncated
    let mut truncated = valid_idx.clone();
    truncated.truncate(valid_idx.len() - 3);
    let p_trunc = dir.path().join("trunc.s3a");
    rewrite_with_custom_indexes(&base, &p_trunc, &[truncated]);
    assert!(
        matches!(FoodArchive::open(&p_trunc), Err(FoodError::Decode(_))),
        "truncated food_index must return FoodError::Decode"
    );

    // 3b. Bad magic
    let mut bad_magic = valid_idx.clone();
    bad_magic[0] = b'X';
    let p_magic = dir.path().join("bad_magic.s3a");
    rewrite_with_custom_indexes(&base, &p_magic, &[bad_magic]);
    assert!(
        matches!(FoodArchive::open(&p_magic), Err(FoodError::Decode(_))),
        "bad magic in food_index must return FoodError::Decode"
    );

    // 3c. Wrong tile type in payload header
    let wrong_type =
        encode_custom_index(FoodTileType::FOOD_HOT, &[("food:apple", 1001, "Red Apple")]);
    let p_type = dir.path().join("wrong_type.s3a");
    rewrite_with_custom_indexes(&base, &p_type, &[wrong_type]);
    assert!(
        matches!(FoodArchive::open(&p_type), Err(FoodError::Decode(_))),
        "wrong tile_type in food_index must return FoodError::Decode"
    );

    // 3d. Trailing bytes
    let mut trailing = valid_idx;
    trailing.extend_from_slice(&[0xDE, 0xAD]);
    let p_trail = dir.path().join("trailing.s3a");
    rewrite_with_custom_indexes(&base, &p_trail, &[trailing]);
    assert!(
        matches!(FoodArchive::open(&p_trail), Err(FoodError::Decode(_))),
        "trailing bytes in food_index must return FoodError::Decode"
    );
}

#[test]
fn food_index_mismatch_fails_closed() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();
    let apple = make_food(
        1,
        "food:apple",
        1001,
        "Red Apple",
        IdentityStatus::Current,
        vec![],
    );
    let banana = make_food(
        2,
        "food:banana",
        1002,
        "Yellow Banana",
        IdentityStatus::Current,
        vec![],
    );
    let base = dir.path().join("base_mismatch.s3a");
    FoodPack::write_catalog(&base, "2025-04", &[apple, banana], &[], &dict).unwrap();

    let cases: [(&str, Vec<Vec<u8>>); 7] = [
        (
            "removed_entry",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[("food:apple", 1001, "Red Apple")],
            )],
        ),
        (
            "duplicated_entry",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[
                    ("food:apple", 1001, "Red Apple"),
                    ("food:apple", 1001, "Red Apple"),
                    ("food:banana", 1002, "Yellow Banana"),
                ],
            )],
        ),
        (
            "added_entry",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[
                    ("food:apple", 1001, "Red Apple"),
                    ("food:banana", 1002, "Yellow Banana"),
                    ("food:carrot", 1003, "Orange Carrot"),
                ],
            )],
        ),
        (
            "changed_identity",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[
                    ("food:pear", 1001, "Red Apple"),
                    ("food:banana", 1002, "Yellow Banana"),
                ],
            )],
        ),
        (
            "changed_fdc",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[
                    ("food:apple", 9999, "Red Apple"),
                    ("food:banana", 1002, "Yellow Banana"),
                ],
            )],
        ),
        (
            "changed_description",
            vec![encode_custom_index(
                FoodTileType::FOOD_INDEX,
                &[
                    ("food:apple", 1001, "Green Apple"),
                    ("food:banana", 1002, "Yellow Banana"),
                ],
            )],
        ),
        (
            "duplicate_index_tile",
            vec![
                encode_custom_index(
                    FoodTileType::FOOD_INDEX,
                    &[
                        ("food:apple", 1001, "Red Apple"),
                        ("food:banana", 1002, "Yellow Banana"),
                    ],
                ),
                encode_custom_index(
                    FoodTileType::FOOD_INDEX,
                    &[
                        ("food:apple", 1001, "Red Apple"),
                        ("food:banana", 1002, "Yellow Banana"),
                    ],
                ),
            ],
        ),
    ];

    for (name, indexes) in cases {
        let p = dir.path().join(format!("{name}.s3a"));
        rewrite_with_custom_indexes(&base, &p, &indexes);
        assert!(
            FoodArchive::open(&p).is_err(),
            "mismatch case '{name}' must fail FoodArchive::open"
        );
    }
}

#[test]
fn food_filters_preserve_results() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();

    // f1: low sodium (Pass), low net carb (Pass), sealed gluten-free (Pass)
    let f1 = make_food(
        1,
        "food:spinach",
        3001,
        "Spinach Salad",
        IdentityStatus::Current,
        vec![
            measured(NUTRIENT_SODIUM, 40.0, "mg", "FDC"),
            measured(NUTRIENT_CARB, 4.0, "g", "FDC"),
            measured(NUTRIENT_FIBER, 2.0, "g", "FDC"),
        ],
    );
    // f2: high sodium (Fail), high net carb (Fail), sealed contains gluten (Fail)
    let f2 = make_food(
        2,
        "food:bread",
        3002,
        "White Bread Salad Croutons",
        IdentityStatus::Current,
        vec![
            measured(NUTRIENT_SODIUM, 450.0, "mg", "FDC"),
            measured(NUTRIENT_CARB, 50.0, "g", "FDC"),
            measured(NUTRIENT_FIBER, 2.0, "g", "FDC"),
        ],
    );
    // f3: not measured sodium (Unknown), not measured carb (Unknown), no gluten assertion (Unknown)
    let f3 = make_food(
        3,
        "food:water",
        3003,
        "Sparkling Water",
        IdentityStatus::Current,
        vec![
            not_measured(NUTRIENT_SODIUM, "mg", "FDC"),
            not_measured(NUTRIENT_CARB, "g", "FDC"),
        ],
    );
    // f4: superseded -> must not appear in current_foods, search, or filter_condition
    let f4 = make_food(
        4,
        "food:old_salad",
        3004,
        "Old Salad",
        IdentityStatus::Superseded,
        vec![measured(NUTRIENT_SODIUM, 10.0, "mg", "FDC")],
    );

    let assertions = vec![
        make_gluten_assertion(&f1, "does_not_contain", true),
        make_gluten_assertion(&f2, "contains", true),
    ];

    let path = dir.path().join("filters.s3a");
    FoodPack::write_catalog(&path, "2025-04", &[f1, f2, f3, f4], &assertions, &dict).unwrap();

    let arch = FoodArchive::open(&path).unwrap();

    let hits = arch.search("salad").unwrap();
    let hit_keys: Vec<&str> = hits.iter().map(|f| f.identity_key.as_str()).collect();
    assert_eq!(hit_keys, vec!["food:bread", "food:spinach"]);

    for cond in ["sodium_diabetes", "net_carb_diabetes", "gluten_free"] {
        let rep = arch.filter_condition(cond).unwrap();
        assert_eq!(rep.pass, 1, "{cond} pass");
        assert_eq!(rep.fail, 1, "{cond} fail");
        assert_eq!(rep.unknown, 1, "{cond} unknown");
        assert_eq!(rep.total_current, 3, "{cond} total_current");
    }
}
