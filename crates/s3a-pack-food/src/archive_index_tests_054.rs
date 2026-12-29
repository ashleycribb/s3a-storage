use super::*;
use crate::types::{default_dict, IdentityStatus, SourceTier};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

fn make_test_food(n: u8, identity_key: &str, fdc_id: u32, description: &str) -> FoodRecord {
    let mut source_id = [0u8; 16];
    source_id[0] = 0xf0;
    source_id[15] = n;
    let mut origin_ptr = [0u8; 16];
    origin_ptr[0] = 0xfd;
    origin_ptr[15] = 0xc1;
    let payload = format!("{identity_key}|{fdc_id}|{description}|2025-04|FDC");
    FoodRecord {
        identity_key: identity_key.to_string(),
        fdc_id,
        ndb_number: Some(1000 + u32::from(n)),
        description: description.to_string(),
        source_tier: SourceTier::T0Foundation,
        source_code: "FDC".to_string(),
        release: "2025-04".to_string(),
        status: IdentityStatus::Current,
        nutrients: Vec::new(),
        source_id,
        content_hash: Sha256::digest(payload.as_bytes()).into(),
        origin_ptr,
    }
}

#[test]
fn food_queries_use_decoded_index() {
    let dir = TempDir::new().unwrap();
    let dict = default_dict();
    let alpha = make_test_food(1, "food:alpha", 101, "Alpha Apple");
    let beta = make_test_food(2, "food:beta", 102, "Beta Banana");

    let path = dir.path().join("indexed_queries.s3a");
    write_catalog(&path, "2025-04", &[alpha, beta], &[], &dict, false).unwrap();

    let mut arch = FoodArchive::open(&path).unwrap();
    let beta_idx = *arch.identity_to_hot.get("food:beta").unwrap();
    let alpha_idx = *arch.identity_to_hot.get("food:alpha").unwrap();

    // 1. Removing the decoded-index mapping for food:alpha must NOT fall back to linear scan of hot.
    arch.identity_to_hot.remove("food:alpha");
    assert!(
        matches!(arch.lookup_identity("food:alpha"), Err(FoodError::NotFound)),
        "lookup_identity must not fall back to linear scan"
    );

    // 2. Pointing the mapping to a mismatched record must fail closed with FoodError::Decode.
    arch.identity_to_hot
        .insert("food:alpha".to_string(), beta_idx);
    assert!(
        matches!(
            arch.lookup_identity("food:alpha"),
            Err(FoodError::Decode(_))
        ),
        "mismatched identity_to_hot mapping must return FoodError::Decode"
    );

    // 3. Removing fdc_to_hot mapping must NOT fall back to linear scan.
    arch.fdc_to_hot.remove(&102);
    assert!(
        matches!(arch.lookup_fdc(102), Err(FoodError::NotFound)),
        "lookup_fdc must not fall back to linear scan"
    );

    // 4. Pointing fdc_to_hot to a mismatched record must fail closed with FoodError::Decode.
    arch.fdc_to_hot.insert(102, alpha_idx);
    assert!(
        matches!(arch.lookup_fdc(102), Err(FoodError::Decode(_))),
        "mismatched fdc_to_hot mapping must return FoodError::Decode"
    );
}
