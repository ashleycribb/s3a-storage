//! Phase 2 acceptance tests for `s3a-pack-food`.
//!
//! Cookbook fixture: *Favorite Recipes*, Brunswick Electric Women's Committee,
//! Original p. 1 (`tests/fixtures/brunswick_favorite_recipes.txt`).
//! USDA-shaped foods in this file are small synthetic test records, not a
//! FoodData Central dump.
//!
//! Do NOT edit these tests to make them pass.

use s3a_core::ADDON_FOOD;
use s3a_pack_food::{
    subject_content_hash, EvidenceClass, FilterState, FoodArchive, FoodAssertion, FoodDict,
    FoodError, FoodPack, FoodRecord, FoodTileType, IdentityStatus, NutrientValue, QueryOptions,
    Recipe, RecipeIngredient, SealRole, SealState, SourceTier, ZeroKind,
    ASSUMED_ZERO_POLICY_VERSION, ENERGY_PRECEDENCE, NUTRIENT_CARB, NUTRIENT_ENERGY_ATWATER_GENERAL,
    NUTRIENT_ENERGY_ATWATER_SPECIFIC, NUTRIENT_ENERGY_KCAL, NUTRIENT_FAT, NUTRIENT_FIBER,
    NUTRIENT_PROTEIN, NUTRIENT_SODIUM, NUTRIENT_SUGAR, RETENTION_FORMULA_VERSION,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const COOKBOOK: &str = include_str!("fixtures/brunswick_favorite_recipes.txt");

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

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

fn assumed_zero(id: u32, unit: &str, source: &str, policy_version: u32) -> NutrientValue {
    NutrientValue {
        nutrient_id: id,
        amount: Some(0.0),
        unit: unit.to_string(),
        zero_kind: ZeroKind::AssumedZero { policy_version },
        source_code: source.to_string(),
    }
}

fn food(
    n: u8,
    identity_key: &str,
    fdc_id: u32,
    ndb: Option<u32>,
    description: &str,
    tier: SourceTier,
    source_code: &str,
    release: &str,
    status: IdentityStatus,
    nutrients: Vec<NutrientValue>,
) -> FoodRecord {
    let payload = format!("{identity_key}|{fdc_id}|{description}|{release}|{source_code}");
    FoodRecord {
        identity_key: identity_key.to_string(),
        fdc_id,
        ndb_number: ndb,
        description: description.to_string(),
        source_tier: tier,
        source_code: source_code.to_string(),
        release: release.to_string(),
        status,
        nutrients,
        source_id: source_id(n),
        content_hash: sha256(payload.as_bytes()),
        origin_ptr: origin_ptr(),
    }
}

fn sealed_assertion(
    food: &FoodRecord,
    subject: &str,
    claim: &str,
    evidence: EvidenceClass,
    role: SealRole,
    sealed_by: &str,
    state: SealState,
) -> FoodAssertion {
    FoodAssertion {
        identity_key: food.identity_key.clone(),
        subject: subject.to_string(),
        claim: claim.to_string(),
        evidence_class: evidence,
        seal_role: role,
        sealed_by: sealed_by.to_string(),
        alg: "sha256".to_string(),
        alg_version: 1,
        seal_state: state,
        verified_against_content_hash: subject_content_hash(food, subject),
        carried_from_release: None,
        needs_reverification: false,
    }
}

fn temp_pair(tag: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let raw = dir.path().join(format!("{tag}.s3a"));
    let sealed = dir.path().join(format!("{tag}.sealed.s3a"));
    (dir, raw, sealed)
}

fn write_seal_open(
    raw: &Path,
    sealed: &Path,
    release: &str,
    foods: &[FoodRecord],
    assertions: &[FoodAssertion],
    dict: &FoodDict,
) -> FoodArchive {
    FoodPack::write_catalog(raw, release, foods, assertions, dict).expect("write catalog");
    FoodPack::seal(raw, sealed).expect("seal catalog");
    FoodPack::open(sealed).expect("open sealed catalog")
}

fn staple_nutrients(source: &str) -> Vec<NutrientValue> {
    vec![
        measured(NUTRIENT_PROTEIN, 8.0, "G", source),
        measured(NUTRIENT_FAT, 3.0, "G", source),
        measured(NUTRIENT_CARB, 70.0, "G", source),
        measured(NUTRIENT_FIBER, 4.0, "G", source),
        measured(NUTRIENT_SUGAR, 1.0, "G", source),
        measured(NUTRIENT_SODIUM, 10.0, "MG", source),
        measured(NUTRIENT_ENERGY_KCAL, 360.0, "KCAL", source),
    ]
}

fn corn_meal() -> FoodRecord {
    food(
        1,
        "ndb:20020",
        168867,
        Some(20020),
        "Corn meal, whole-grain, yellow",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("SR"),
    )
}

fn enriched_flour() -> FoodRecord {
    food(
        2,
        "ndb:20081",
        168894,
        Some(20081),
        "Wheat flour, white, all-purpose, enriched",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("SR"),
    )
}

fn salt() -> FoodRecord {
    let mut n = staple_nutrients("SR");
    n.retain(|v| v.nutrient_id != NUTRIENT_SODIUM);
    n.push(measured(NUTRIENT_SODIUM, 38758.0, "MG", "SR"));
    food(
        3,
        "ndb:2047",
        173468,
        Some(2047),
        "Salt, table",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        n,
    )
}

fn baking_powder() -> FoodRecord {
    food(
        4,
        "ndb:18369",
        172803,
        Some(18369),
        "Leavening agents, baking powder, double-acting",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("SR"),
    )
}

fn egg() -> FoodRecord {
    food(
        5,
        "ndb:1123",
        171287,
        Some(1123),
        "Egg, whole, raw, fresh",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("FOUNDATION"),
    )
}

fn milk() -> FoodRecord {
    food(
        6,
        "ndb:1077",
        171265,
        Some(1077),
        "Milk, whole, 3.25% milkfat",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("FOUNDATION"),
    )
}

fn onion() -> FoodRecord {
    food(
        7,
        "ndb:11282",
        170000,
        Some(11282),
        "Onions, raw",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("FOUNDATION"),
    )
}

fn self_rising_corn_meal() -> FoodRecord {
    food(
        8,
        "ndb:20022",
        168869,
        Some(20022),
        "Corn meal, self-rising, bolted, plain",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("SR"),
    )
}

fn self_rising_flour() -> FoodRecord {
    food(
        9,
        "ndb:20082",
        168895,
        Some(20082),
        "Wheat flour, white, all-purpose, self-rising, enriched",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        staple_nutrients("SR"),
    )
}

fn water() -> FoodRecord {
    food(
        10,
        "ndb:14411",
        173647,
        Some(14411),
        "Water, tap",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        vec![
            measured(NUTRIENT_PROTEIN, 0.0, "G", "SR"),
            measured(NUTRIENT_FAT, 0.0, "G", "SR"),
            measured(NUTRIENT_CARB, 0.0, "G", "SR"),
            measured(NUTRIENT_FIBER, 0.0, "G", "SR"),
            measured(NUTRIENT_SUGAR, 0.0, "G", "SR"),
            measured(NUTRIENT_SODIUM, 4.0, "MG", "SR"),
            measured(NUTRIENT_ENERGY_KCAL, 0.0, "KCAL", "SR"),
        ],
    )
}

fn frying_oil() -> FoodRecord {
    food(
        11,
        "ndb:4513",
        171413,
        Some(4513),
        "Oil, vegetable, soybean",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        vec![
            measured(NUTRIENT_PROTEIN, 0.0, "G", "SR"),
            measured(NUTRIENT_FAT, 100.0, "G", "SR"),
            measured(NUTRIENT_CARB, 0.0, "G", "SR"),
            measured(NUTRIENT_FIBER, 0.0, "G", "SR"),
            measured(NUTRIENT_SUGAR, 0.0, "G", "SR"),
            measured(NUTRIENT_SODIUM, 0.0, "MG", "SR"),
            measured(NUTRIENT_ENERGY_KCAL, 884.0, "KCAL", "SR"),
        ],
    )
}

fn cookbook_foods() -> Vec<FoodRecord> {
    vec![
        corn_meal(),
        enriched_flour(),
        salt(),
        baking_powder(),
        egg(),
        milk(),
        onion(),
        self_rising_corn_meal(),
        self_rising_flour(),
        water(),
        frying_oil(),
    ]
}

fn allergen_assertions(foods: &[FoodRecord]) -> Vec<FoodAssertion> {
    let mut out = Vec::new();
    for food in foods {
        let wheat = matches!(food.identity_key.as_str(), "ndb:20081" | "ndb:20082");
        let egg = food.identity_key == "ndb:1123";
        let milk = food.identity_key == "ndb:1077";
        let gluten = wheat;
        for (subject, present) in [
            ("allergen:wheat", wheat),
            ("allergen:gluten", gluten),
            ("allergen:eggs", egg),
            ("allergen:milk", milk),
        ] {
            out.push(sealed_assertion(
                food,
                subject,
                if present {
                    "contains"
                } else {
                    "does_not_contain"
                },
                EvidenceClass::LabTested,
                SealRole::DomainReviewer,
                "Ada Reviewer",
                SealState::Sealed,
            ));
        }
    }
    out
}

fn never_fail_hush_puppies() -> Recipe {
    Recipe {
        name: "Never Fail Hush Puppies".to_string(),
        ingredients: vec![
            RecipeIngredient {
                identity_key: "ndb:20020".into(),
                grams: Some(138.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:20081".into(),
                grams: Some(125.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:2047".into(),
                grams: Some(6.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:18369".into(),
                grams: Some(16.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:1123".into(),
                grams: Some(50.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:1077".into(),
                grams: Some(366.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:11282".into(),
                grams: Some(150.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:4513".into(),
                grams: None,
                amount_kind: ZeroKind::NotMeasured,
            },
        ],
    }
}

fn hush_puppies() -> Recipe {
    Recipe {
        name: "Hush Puppies".to_string(),
        ingredients: vec![
            RecipeIngredient {
                identity_key: "ndb:20022".into(),
                grams: Some(138.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:20082".into(),
                grams: Some(125.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:2047".into(),
                grams: None,
                amount_kind: ZeroKind::NotMeasured,
            },
            RecipeIngredient {
                identity_key: "ndb:14411".into(),
                grams: Some(120.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:4513".into(),
                grams: None,
                amount_kind: ZeroKind::NotMeasured,
            },
        ],
    }
}

fn corn_bread() -> Recipe {
    Recipe {
        name: "Corn Bread".to_string(),
        ingredients: vec![
            RecipeIngredient {
                identity_key: "ndb:20022".into(),
                grams: Some(276.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:2047".into(),
                grams: None,
                amount_kind: ZeroKind::NotMeasured,
            },
            RecipeIngredient {
                identity_key: "ndb:14411".into(),
                grams: Some(240.0),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:20082".into(),
                grams: Some(4.6),
                amount_kind: ZeroKind::Measured,
            },
            RecipeIngredient {
                identity_key: "ndb:1077".into(),
                grams: Some(61.0),
                amount_kind: ZeroKind::Measured,
            },
        ],
    }
}

fn allergen_state(eval: &s3a_pack_food::RecipeEval, subject: &str) -> FilterState {
    eval.allergens
        .iter()
        .find(|(s, _)| s == subject)
        .map(|(_, st)| *st)
        .unwrap_or(FilterState::Unknown)
}

fn nutrient_eval<'a>(
    eval: &'a s3a_pack_food::RecipeEval,
    id: u32,
) -> &'a s3a_pack_food::NutrientEval {
    eval.nutrients
        .iter()
        .find(|n| n.nutrient_id == id)
        .unwrap_or_else(|| panic!("recipe eval missing nutrient {id}"))
}

#[test]
fn pack_ids_match_phase1_reservation() {
    assert_eq!(ADDON_FOOD, 0x0800);
    assert_eq!(FoodTileType::FOOD_DICT, 53);
    assert_eq!(FoodTileType::FOOD_IDENTITY, 54);
    assert_eq!(FoodTileType::FOOD_HOT, 55);
    assert_eq!(FoodTileType::FOOD_FULL, 56);
    assert_eq!(FoodTileType::FOOD_ARCHIVE, 57);
    assert_eq!(FoodTileType::FOOD_ASSERTION, 58);
    assert_eq!(FoodTileType::FOOD_INDEX, 59);
    assert_eq!(ENERGY_PRECEDENCE, [2048, 2047, 1008]);
}

#[test]
fn energy_precedence_2048_2047_1008() {
    let mut all = corn_meal();
    all.nutrients.push(measured(
        NUTRIENT_ENERGY_ATWATER_SPECIFIC,
        111.0,
        "KCAL",
        "SR",
    ));
    all.nutrients.push(measured(
        NUTRIENT_ENERGY_ATWATER_GENERAL,
        222.0,
        "KCAL",
        "SR",
    ));
    assert_eq!(FoodPack::energy_kcal(&all).unwrap(), Some(111.0));

    let mut general = corn_meal();
    general
        .nutrients
        .retain(|n| n.nutrient_id != NUTRIENT_ENERGY_KCAL);
    general.nutrients.push(measured(
        NUTRIENT_ENERGY_ATWATER_GENERAL,
        222.0,
        "KCAL",
        "SR",
    ));
    general
        .nutrients
        .push(measured(NUTRIENT_ENERGY_KCAL, 333.0, "KCAL", "SR"));
    assert_eq!(FoodPack::energy_kcal(&general).unwrap(), Some(222.0));

    let legacy = corn_meal();
    assert_eq!(FoodPack::energy_kcal(&legacy).unwrap(), Some(360.0));

    let mut skipped = corn_meal();
    skipped
        .nutrients
        .push(not_measured(NUTRIENT_ENERGY_ATWATER_SPECIFIC, "KCAL", "SR"));
    skipped.nutrients.push(measured(
        NUTRIENT_ENERGY_ATWATER_GENERAL,
        222.0,
        "KCAL",
        "SR",
    ));
    assert_eq!(FoodPack::energy_kcal(&skipped).unwrap(), Some(222.0));
}

#[test]
fn identity_single_current() {
    let foundation = food(
        20,
        "ndb:90001",
        90001,
        Some(90001),
        "Test Foundation food",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2024-04",
        IdentityStatus::Current,
        vec![measured(NUTRIENT_PROTEIN, 5.0, "G", "FOUNDATION")],
    );
    let sr = food(
        21,
        "ndb:90001",
        90002,
        Some(90001),
        "Test SR food",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        vec![
            measured(NUTRIENT_PROTEIN, 9.0, "G", "SR"),
            measured(NUTRIENT_FAT, 2.0, "G", "SR"),
        ],
    );
    let resolved = FoodPack::resolve_canonical(&[foundation.clone(), sr.clone()]).unwrap();
    let current: Vec<_> = resolved
        .iter()
        .filter(|f| f.status == IdentityStatus::Current)
        .collect();
    assert_eq!(
        current.len(),
        1,
        "exactly one canonical current per identity_key"
    );
    assert_eq!(current[0].source_tier, SourceTier::T0Foundation);
    let fat = current[0]
        .nutrients
        .iter()
        .find(|n| n.nutrient_id == NUTRIENT_FAT)
        .expect("Foundation missing fat must backfill from current SR");
    assert_eq!(fat.amount, Some(2.0));
    assert_eq!(fat.source_code, "SR");

    let plural = FoodPack::resolve_canonical(&[foundation.clone(), foundation.clone()]);
    assert!(
        matches!(plural, Err(FoodError::PluralCurrent { .. })),
        "plural current Foundation rows must be rejected, got {plural:?}"
    );

    let superseded_foundation = food(
        22,
        "ndb:90001",
        90000,
        Some(90001),
        "Superseded Foundation food",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2023-10",
        IdentityStatus::Superseded,
        vec![measured(NUTRIENT_SODIUM, 99.0, "MG", "FOUNDATION")],
    );
    let foundation_missing_sodium = food(
        23,
        "ndb:90001",
        90003,
        Some(90001),
        "Current Foundation missing sodium",
        SourceTier::T0Foundation,
        "FOUNDATION",
        "2024-04",
        IdentityStatus::Current,
        vec![measured(NUTRIENT_PROTEIN, 5.0, "G", "FOUNDATION")],
    );
    let sr_no_sodium = food(
        24,
        "ndb:90001",
        90004,
        Some(90001),
        "Current SR missing sodium",
        SourceTier::T1SrLegacy,
        "SR",
        "2024-04",
        IdentityStatus::Current,
        vec![measured(NUTRIENT_PROTEIN, 9.0, "G", "SR")],
    );
    let resolved = FoodPack::resolve_canonical(&[
        superseded_foundation,
        foundation_missing_sodium,
        sr_no_sodium,
    ])
    .unwrap();
    let current = resolved
        .iter()
        .find(|f| f.status == IdentityStatus::Current)
        .unwrap();
    assert!(
        current
            .nutrients
            .iter()
            .all(|n| n.nutrient_id != NUTRIENT_SODIUM),
        "must not silently backfill from a superseded Foundation version"
    );
}

#[test]
fn superseded_excluded_by_default() {
    let (_dir, raw, sealed) = temp_pair("superseded");
    let current = corn_meal();
    let mut old = corn_meal();
    old.fdc_id = 1;
    old.release = "2023-10".into();
    old.status = IdentityStatus::Superseded;
    old.description = "Corn meal, superseded".into();
    let dict = FoodPack::default_dict();
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &[current.clone(), old.clone()],
        &[],
        &dict,
    );

    let hit = archive.lookup_identity("ndb:20020").unwrap();
    assert_eq!(hit.status, IdentityStatus::Current);
    assert_eq!(hit.fdc_id, current.fdc_id);

    assert!(
        archive.lookup_fdc(1).is_err()
            || archive.lookup_fdc(1).unwrap().status != IdentityStatus::Superseded
    );

    let hits = archive.search("corn meal").unwrap();
    assert!(hits.iter().all(|f| f.status == IdentityStatus::Current));
    assert!(hits.iter().all(|f| f.fdc_id != 1));

    let report = archive.filter_condition("sodium_diabetes").unwrap();
    assert_eq!(report.total_current, 1);

    let recipe = Recipe {
        name: "corn meal only".into(),
        ingredients: vec![RecipeIngredient {
            identity_key: "ndb:20020".into(),
            grams: Some(100.0),
            amount_kind: ZeroKind::Measured,
        }],
    };
    let eval = archive
        .evaluate_recipe(&recipe, &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(eval.name, "corn meal only");

    let archived = archive.archive_record("ndb:20020", "2023-10").unwrap();
    assert_eq!(archived.status, IdentityStatus::Superseded);
    let as_of = archive.as_of("2023-10").unwrap();
    assert!(as_of.iter().any(|f| f.fdc_id == 1));
}

#[test]
fn not_measured_not_zero() {
    let (_dir, raw, sealed) = temp_pair("notmeasured");
    let mut food = corn_meal();
    food.nutrients.retain(|n| {
        n.nutrient_id != NUTRIENT_CARB
            && n.nutrient_id != NUTRIENT_FIBER
            && n.nutrient_id != NUTRIENT_SUGAR
    });
    food.nutrients.push(not_measured(NUTRIENT_CARB, "G", "SR"));
    food.nutrients.push(not_measured(NUTRIENT_FIBER, "G", "SR"));
    food.nutrients.push(not_measured(NUTRIENT_SUGAR, "G", "SR"));
    food.nutrients.push(assumed_zero(
        NUTRIENT_FAT,
        "G",
        "SR",
        ASSUMED_ZERO_POLICY_VERSION,
    ));
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &[food.clone()],
        &[],
        &FoodPack::default_dict(),
    );
    let recipe = Recipe {
        name: "diabetic probe".into(),
        ingredients: vec![RecipeIngredient {
            identity_key: food.identity_key.clone(),
            grams: Some(100.0),
            amount_kind: ZeroKind::Measured,
        }],
    };
    let eval = archive
        .evaluate_recipe(&recipe, &QueryOptions::storage_default())
        .unwrap();
    let carb = nutrient_eval(&eval, NUTRIENT_CARB);
    assert_eq!(carb.zero_kind, ZeroKind::NotMeasured);
    assert_eq!(carb.state, FilterState::Unknown);
    assert_ne!(carb.amount, Some(0.0));
    let sugar = nutrient_eval(&eval, NUTRIENT_SUGAR);
    assert_eq!(sugar.state, FilterState::Unknown);
    assert_eq!(sugar.zero_kind, ZeroKind::NotMeasured);

    let net = archive.filter_condition("net_carb_diabetes").unwrap();
    assert_eq!(net.unknown, 1);
    assert_eq!(net.pass, 0);

    let stored = archive.lookup_identity(&food.identity_key).unwrap();
    let fat = stored
        .nutrients
        .iter()
        .find(|n| n.nutrient_id == NUTRIENT_FAT)
        .unwrap();
    match fat.zero_kind {
        ZeroKind::AssumedZero { policy_version } => {
            assert_eq!(policy_version, ASSUMED_ZERO_POLICY_VERSION);
        }
        other => panic!("AssumedZero must carry policy_version, got {other:?}"),
    }
}

#[test]
fn gluten_unknown_never_passes() {
    let food = enriched_flour();
    let heuristic = sealed_assertion(
        &food,
        "allergen:gluten",
        "contains",
        EvidenceClass::HeuristicKeyword,
        SealRole::DomainReviewer,
        "Ada Reviewer",
        SealState::Sealed,
    );
    assert_ne!(
        FoodPack::assertion_filter_state(&heuristic),
        FilterState::Pass,
        "HeuristicKeyword cannot emit Pass"
    );

    let (_dir, raw, sealed) = temp_pair("gluten");
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &[food],
        &[heuristic],
        &FoodPack::default_dict(),
    );
    let report = archive.filter_condition("gluten_free").unwrap();
    assert_eq!(report.pass, 0, "Unknown never counts as Pass");
    assert_eq!(report.unknown + report.fail, report.total_current);
}

#[test]
fn diabetes_sodium_three_state() {
    let (_dir, raw, sealed) = temp_pair("sodium");
    let low = {
        let mut f = onion();
        f.identity_key = "ndb:low-na".into();
        f.fdc_id = 1;
        f.nutrients.retain(|n| n.nutrient_id != NUTRIENT_SODIUM);
        f.nutrients
            .push(measured(NUTRIENT_SODIUM, 5.0, "MG", "FOUNDATION"));
        f
    };
    let high = {
        let mut f = salt();
        f.identity_key = "ndb:high-na".into();
        f.fdc_id = 2;
        f
    };
    let unknown = {
        let mut f = water();
        f.identity_key = "ndb:unk-na".into();
        f.fdc_id = 3;
        f.nutrients.retain(|n| n.nutrient_id != NUTRIENT_SODIUM);
        f.nutrients.push(not_measured(NUTRIENT_SODIUM, "MG", "SR"));
        f
    };
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &[low, high, unknown],
        &[],
        &FoodPack::default_dict(),
    );
    let report = archive.filter_condition("sodium_diabetes").unwrap();
    assert_eq!(
        report.pass + report.fail + report.unknown,
        report.total_current
    );
    assert_eq!(report.total_current, 3);
    assert_eq!(report.pass, 1);
    assert_eq!(report.fail, 1);
    assert_eq!(report.unknown, 1);
}

#[test]
fn rerelease_hash_invalidates_assertion() {
    let food_v1 = corn_meal();
    let assertion = sealed_assertion(
        &food_v1,
        "allergen:gluten",
        "does_not_contain",
        EvidenceClass::LabTested,
        SealRole::DomainReviewer,
        "Ada Reviewer",
        SealState::Sealed,
    );

    let mut unchanged = food_v1.clone();
    unchanged.release = "2024-10".into();
    let carried = FoodPack::rerelease_assertions(
        &[food_v1.clone()],
        &[unchanged.clone()],
        &[assertion.clone()],
        "2024-10",
    )
    .unwrap();
    assert_eq!(carried.len(), 1);
    assert_eq!(carried[0].carried_from_release.as_deref(), Some("2024-04"));
    assert!(!carried[0].needs_reverification);
    assert_eq!(
        FoodPack::assertion_filter_state(&carried[0]),
        FilterState::Pass
    );

    let mut changed = food_v1.clone();
    changed.release = "2024-10".into();
    changed.description = "Corn meal, changed composition".into();
    changed.content_hash = sha256(b"changed-subject-bytes");
    let demoted =
        FoodPack::rerelease_assertions(&[food_v1], &[changed], &[assertion], "2024-10").unwrap();
    assert!(demoted.iter().any(|a| a.needs_reverification));
    let current = demoted.iter().find(|a| a.needs_reverification).unwrap();
    assert_eq!(
        FoodPack::assertion_filter_state(current),
        FilterState::Unknown
    );
}

#[test]
fn unsealed_claim_rejected_for_pass() {
    let food = milk();
    let unsealed = sealed_assertion(
        &food,
        "allergen:milk",
        "contains",
        EvidenceClass::LabTested,
        SealRole::DomainReviewer,
        "Ada Reviewer",
        SealState::Unsealed,
    );
    assert_ne!(
        FoodPack::assertion_filter_state(&unsealed),
        FilterState::Pass
    );

    let flagged = sealed_assertion(
        &food,
        "clinical:sugar",
        "estimated",
        EvidenceClass::LabelText,
        SealRole::DomainReviewer,
        "Ada Reviewer",
        SealState::FlaggedEstimate,
    );
    assert_ne!(
        FoodPack::assertion_filter_state(&flagged),
        FilterState::Pass
    );

    let steward = sealed_assertion(
        &food,
        "allergen:milk",
        "contains",
        EvidenceClass::LabTested,
        SealRole::ReleaseSteward,
        "Riley Steward",
        SealState::Sealed,
    );
    assert_ne!(
        FoodPack::assertion_filter_state(&steward),
        FilterState::Pass
    );

    let empty_human = sealed_assertion(
        &food,
        "allergen:milk",
        "contains",
        EvidenceClass::LabTested,
        SealRole::DomainReviewer,
        "",
        SealState::Sealed,
    );
    assert_ne!(
        FoodPack::assertion_filter_state(&empty_human),
        FilterState::Pass
    );
}

#[test]
fn hot_has_no_assertion_summary() {
    let (_dir, raw, sealed) = temp_pair("hot");
    let food = corn_meal();
    let assertion = sealed_assertion(
        &food,
        "allergen:gluten",
        "does_not_contain",
        EvidenceClass::LabTested,
        SealRole::DomainReviewer,
        "Ada Reviewer",
        SealState::Sealed,
    );
    let mut archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &[food.clone()],
        &[assertion.clone()],
        &FoodPack::default_dict(),
    );
    let before = archive.hot_payload_hash().unwrap();
    let mut updated = assertion;
    updated.claim = "contains".into();
    archive.replace_assertions(&[updated]).unwrap();
    let after = archive.hot_payload_hash().unwrap();
    assert_eq!(
        before, after,
        "updating assertions must leave food_hot payload hash unchanged"
    );
}

#[test]
fn absence_warning_then_tombstone() {
    let food = corn_meal();
    let (after_one, report) = FoodPack::apply_release(&[food.clone()], &[], "2024-10").unwrap();
    assert_eq!(after_one.len(), 1);
    assert_eq!(after_one[0].status, IdentityStatus::Absent1Release);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.identity_key == food.identity_key
                && w.status == IdentityStatus::Absent1Release),
        "first absent release must emit Absent1Release warning"
    );

    let (after_two, _) = FoodPack::apply_release(&after_one, &[], "2025-04").unwrap();
    assert_eq!(after_two[0].status, IdentityStatus::Tombstoned);

    let (_dir, raw, sealed) = temp_pair("tombstone");
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2025-04",
        &after_two,
        &[],
        &FoodPack::default_dict(),
    );
    assert!(archive.lookup_identity("ndb:20020").is_err());
    let archived = archive.archive_record("ndb:20020", "2025-04").unwrap();
    assert_eq!(archived.status, IdentityStatus::Tombstoned);
}

#[test]
fn retention_factor_opt_in_only() {
    let (_dir, raw, sealed) = temp_pair("retention");
    let food = corn_meal();
    let mut dict = FoodPack::default_dict();
    dict.retention_enabled_in_storage = false;
    dict.retention_factors.push(s3a_pack_food::RetentionFactor {
        food_identity_key: food.identity_key.clone(),
        nutrient_id: NUTRIENT_PROTEIN,
        factor: 0.5,
        formula_version: RETENTION_FORMULA_VERSION,
    });
    let archive = write_seal_open(&raw, &sealed, "2024-04", &[food.clone()], &[], &dict);

    let stored = archive
        .nutrient_for_query(&food, NUTRIENT_PROTEIN, &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(stored.amount, Some(8.0), "retention is OFF by default");

    let opted = archive
        .nutrient_for_query(
            &food,
            NUTRIENT_PROTEIN,
            &QueryOptions {
                apply_retention: true,
            },
        )
        .unwrap();
    assert_eq!(opted.amount, Some(4.0));

    let recipe = Recipe {
        name: "retention probe".into(),
        ingredients: vec![RecipeIngredient {
            identity_key: food.identity_key.clone(),
            grams: Some(100.0),
            amount_kind: ZeroKind::Measured,
        }],
    };
    let default_eval = archive
        .evaluate_recipe(&recipe, &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(default_eval.retention_formula_version, None);
    let opt_eval = archive
        .evaluate_recipe(
            &recipe,
            &QueryOptions {
                apply_retention: true,
            },
        )
        .unwrap();
    assert_eq!(
        opt_eval.retention_formula_version,
        Some(RETENTION_FORMULA_VERSION)
    );
}

#[test]
fn phone_minimal_tier_works_without_full_or_archive() {
    let (_dir, raw, sealed) = temp_pair("phone");
    let foods = vec![corn_meal(), onion()];
    let assertions = allergen_assertions(&foods);
    FoodPack::write_phone_minimal(
        &raw,
        "2024-04",
        &foods,
        &assertions,
        &FoodPack::default_dict(),
    )
    .unwrap();
    FoodPack::seal(&raw, &sealed).unwrap();
    let archive = FoodPack::open(&sealed).unwrap();
    assert!(
        archive.as_of("2024-04").is_err(),
        "phone-minimal pack must not require or expose food_archive"
    );
    let hit = archive.lookup_identity("ndb:20020").unwrap();
    assert_eq!(hit.description, "Corn meal, whole-grain, yellow");
    let search = archive.search("onion").unwrap();
    assert_eq!(search.len(), 1);
    let report = archive.filter_condition("sodium_diabetes").unwrap();
    assert_eq!(report.total_current, 2);
    let recipe = Recipe {
        name: "phone corn".into(),
        ingredients: vec![RecipeIngredient {
            identity_key: "ndb:20020".into(),
            grams: Some(50.0),
            amount_kind: ZeroKind::Measured,
        }],
    };
    archive
        .evaluate_recipe(&recipe, &QueryOptions::storage_default())
        .unwrap();
}

#[test]
fn cookbook_three_recipe_fixture_roundtrip() {
    assert!(COOKBOOK.contains("Never Fail Hush Puppies"));
    assert!(COOKBOOK.contains("Hush Puppies"));
    assert!(COOKBOOK.contains("Corn Bread"));
    assert!(COOKBOOK.contains("Brunswick Electric Women's Committee"));

    let (_dir, raw, sealed) = temp_pair("cookbook");
    let foods = cookbook_foods();
    let assertions = allergen_assertions(&foods);
    let archive = write_seal_open(
        &raw,
        &sealed,
        "2024-04",
        &foods,
        &assertions,
        &FoodPack::default_dict(),
    );

    let nf = archive
        .evaluate_recipe(&never_fail_hush_puppies(), &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(allergen_state(&nf, "allergen:wheat"), FilterState::Pass);
    assert_eq!(allergen_state(&nf, "allergen:gluten"), FilterState::Pass);
    assert_eq!(allergen_state(&nf, "allergen:eggs"), FilterState::Pass);
    assert_eq!(allergen_state(&nf, "allergen:milk"), FilterState::Pass);
    let nf_fat = nutrient_eval(&nf, NUTRIENT_FAT);
    assert_eq!(nf_fat.state, FilterState::Unknown);
    assert_eq!(nf_fat.zero_kind, ZeroKind::NotMeasured);
    assert_ne!(nf_fat.amount, Some(0.0));
    assert!(
        nf.completeness_notes
            .iter()
            .any(|n| n.to_lowercase().contains("notmeasured")
                || n.to_lowercase().contains("not measured")
                || n.to_lowercase().contains("frying")),
        "unstated frying oil must produce a fail-closed completeness note, got {:?}",
        nf.completeness_notes
    );

    let hp = archive
        .evaluate_recipe(&hush_puppies(), &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(allergen_state(&hp, "allergen:wheat"), FilterState::Pass);
    assert_eq!(allergen_state(&hp, "allergen:gluten"), FilterState::Pass);
    assert_eq!(allergen_state(&hp, "allergen:eggs"), FilterState::Fail);
    assert_eq!(allergen_state(&hp, "allergen:milk"), FilterState::Fail);
    let hp_sodium = nutrient_eval(&hp, NUTRIENT_SODIUM);
    assert_eq!(hp_sodium.state, FilterState::Unknown);
    assert_eq!(hp_sodium.zero_kind, ZeroKind::NotMeasured);

    let cb = archive
        .evaluate_recipe(&corn_bread(), &QueryOptions::storage_default())
        .unwrap();
    assert_eq!(allergen_state(&cb, "allergen:wheat"), FilterState::Pass);
    assert_eq!(allergen_state(&cb, "allergen:gluten"), FilterState::Pass);
    assert_eq!(allergen_state(&cb, "allergen:eggs"), FilterState::Fail);
    assert_eq!(allergen_state(&cb, "allergen:milk"), FilterState::Pass);
    let cb_sodium = nutrient_eval(&cb, NUTRIENT_SODIUM);
    assert_eq!(cb_sodium.state, FilterState::Unknown);
    assert_ne!(cb_sodium.amount, Some(0.0));
}
