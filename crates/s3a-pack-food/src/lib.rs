//! S3A Domain Pack for USDA FoodData Central records (`s3a-pack-food`).
//!
//! Tiles 53..=59, addon bit `ADDON_FOOD` (`0x0800`).
//!
//! Phase 2 fail-first skeleton: public types and APIs exist so tests compile.
//! Implementations land after the tests are committed and observed to fail.

use std::path::Path;

/// Tile type IDs allocated exclusively to the USDA Food Pack.
pub struct FoodTileType;

impl FoodTileType {
    pub const FOOD_DICT: u32 = 53;
    pub const FOOD_IDENTITY: u32 = 54;
    pub const FOOD_HOT: u32 = 55;
    pub const FOOD_FULL: u32 = 56;
    pub const FOOD_ARCHIVE: u32 = 57;
    pub const FOOD_ASSERTION: u32 = 58;
    pub const FOOD_INDEX: u32 = 59;
}

pub const NUTRIENT_ENERGY_ATWATER_SPECIFIC: u32 = 2048;
pub const NUTRIENT_ENERGY_ATWATER_GENERAL: u32 = 2047;
pub const NUTRIENT_ENERGY_KCAL: u32 = 1008;
pub const NUTRIENT_PROTEIN: u32 = 1003;
pub const NUTRIENT_FAT: u32 = 1004;
pub const NUTRIENT_CARB: u32 = 1005;
pub const NUTRIENT_FIBER: u32 = 1079;
pub const NUTRIENT_SUGAR: u32 = 2000;
pub const NUTRIENT_SODIUM: u32 = 1093;

pub const ENERGY_PRECEDENCE: [u32; 3] = [
    NUTRIENT_ENERGY_ATWATER_SPECIFIC,
    NUTRIENT_ENERGY_ATWATER_GENERAL,
    NUTRIENT_ENERGY_KCAL,
];

pub const RETENTION_FORMULA_VERSION: u32 = 1;
pub const ASSUMED_ZERO_POLICY_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoodError {
    Unimplemented,
    MissingField(&'static str),
    PluralCurrent { identity_key: String },
    NotFound,
    Io(String),
    Decode(String),
}

impl std::fmt::Display for FoodError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FoodError::Unimplemented => write!(f, "s3a-pack-food is not implemented yet"),
            FoodError::MissingField(name) => write!(f, "missing required field: {name}"),
            FoodError::PluralCurrent { identity_key } => {
                write!(f, "plural current version for identity_key {identity_key}")
            }
            FoodError::NotFound => write!(f, "record not found"),
            FoodError::Io(msg) => write!(f, "{msg}"),
            FoodError::Decode(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for FoodError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceTier {
    T0Foundation,
    T1SrLegacy,
    T2Survey,
    T3Manufacturer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZeroKind {
    Measured,
    MeasuredZero,
    AssumedZero { policy_version: u32 },
    NotMeasured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityStatus {
    Current,
    Superseded,
    Absent1Release,
    Tombstoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceClass {
    HeuristicKeyword,
    LabelText,
    LabTested,
    HumanVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealRole {
    ReleaseSteward,
    DomainReviewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealState {
    Unsealed,
    Sealed,
    FlaggedEstimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterState {
    Pass,
    Fail,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSourceLabel {
    LabTested,
    UsdaStandard,
    UsdaSurvey,
    ManufacturerLabel,
    CuratedNote,
}

impl UiSourceLabel {
    pub fn as_str(self) -> &'static str {
        match self {
            UiSourceLabel::LabTested => "Lab-tested",
            UiSourceLabel::UsdaStandard => "USDA Standard",
            UiSourceLabel::UsdaSurvey => "USDA Survey",
            UiSourceLabel::ManufacturerLabel => "Manufacturer Label",
            UiSourceLabel::CuratedNote => "Curated Note",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NutrientValue {
    pub nutrient_id: u32,
    pub amount: Option<f64>,
    pub unit: String,
    pub zero_kind: ZeroKind,
    pub source_code: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FoodRecord {
    pub identity_key: String,
    pub fdc_id: u32,
    pub ndb_number: Option<u32>,
    pub description: String,
    pub source_tier: SourceTier,
    pub source_code: String,
    pub release: String,
    pub status: IdentityStatus,
    pub nutrients: Vec<NutrientValue>,
    pub source_id: [u8; 16],
    pub content_hash: [u8; 32],
    pub origin_ptr: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoodAssertion {
    pub identity_key: String,
    pub subject: String,
    pub claim: String,
    pub evidence_class: EvidenceClass,
    pub seal_role: SealRole,
    pub sealed_by: String,
    pub alg: String,
    pub alg_version: u32,
    pub seal_state: SealState,
    pub verified_against_content_hash: [u8; 32],
    pub carried_from_release: Option<String>,
    pub needs_reverification: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetentionFactor {
    pub food_identity_key: String,
    pub nutrient_id: u32,
    pub factor: f64,
    pub formula_version: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FoodDict {
    pub version: u32,
    pub energy_precedence: Vec<u32>,
    pub retention_factors: Vec<RetentionFactor>,
    pub retention_enabled_in_storage: bool,
    pub ui_source_labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeIngredient {
    pub identity_key: String,
    pub grams: Option<f64>,
    pub amount_kind: ZeroKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub ingredients: Vec<RecipeIngredient>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueryOptions {
    pub apply_retention: bool,
}

impl QueryOptions {
    pub fn storage_default() -> Self {
        Self {
            apply_retention: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NutrientEval {
    pub nutrient_id: u32,
    pub amount: Option<f64>,
    pub zero_kind: ZeroKind,
    pub state: FilterState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeEval {
    pub name: String,
    pub nutrients: Vec<NutrientEval>,
    pub allergens: Vec<(String, FilterState)>,
    pub completeness_notes: Vec<String>,
    pub retention_formula_version: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterReport {
    pub pass: u32,
    pub fail: u32,
    pub unknown: u32,
    pub total_current: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactWarning {
    pub identity_key: String,
    pub status: IdentityStatus,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactReport {
    pub warnings: Vec<ImpactWarning>,
}

pub struct FoodPack;

impl FoodPack {
    pub fn write_catalog<P: AsRef<Path>>(
        _path: P,
        _release: &str,
        _foods: &[FoodRecord],
        _assertions: &[FoodAssertion],
        _dict: &FoodDict,
    ) -> Result<(), FoodError> {
        Err(FoodError::Unimplemented)
    }

    /// Phone-minimal pack: `food_dict` + `food_hot` + `food_assertion` + `food_index`.
    /// Does not write `food_full` or `food_archive`.
    pub fn write_phone_minimal<P: AsRef<Path>>(
        _path: P,
        _release: &str,
        _foods: &[FoodRecord],
        _assertions: &[FoodAssertion],
        _dict: &FoodDict,
    ) -> Result<(), FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn seal<P: AsRef<Path>, Q: AsRef<Path>>(_input: P, _output: Q) -> Result<(), FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn open<P: AsRef<Path>>(_path: P) -> Result<FoodArchive, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn resolve_canonical(foods: &[FoodRecord]) -> Result<Vec<FoodRecord>, FoodError> {
        let _ = foods;
        Err(FoodError::Unimplemented)
    }

    pub fn energy_kcal(food: &FoodRecord) -> Result<Option<f64>, FoodError> {
        let _ = food;
        Err(FoodError::Unimplemented)
    }

    pub fn apply_release(
        previous: &[FoodRecord],
        incoming: &[FoodRecord],
        new_release: &str,
    ) -> Result<(Vec<FoodRecord>, ImpactReport), FoodError> {
        let _ = (previous, incoming, new_release);
        Err(FoodError::Unimplemented)
    }

    pub fn rerelease_assertions(
        previous_foods: &[FoodRecord],
        new_foods: &[FoodRecord],
        assertions: &[FoodAssertion],
        new_release: &str,
    ) -> Result<Vec<FoodAssertion>, FoodError> {
        let _ = (previous_foods, new_foods, assertions, new_release);
        Err(FoodError::Unimplemented)
    }

    pub fn assertion_filter_state(assertion: &FoodAssertion) -> FilterState {
        let _ = assertion;
        FilterState::Pass
    }

    pub fn default_dict() -> FoodDict {
        FoodDict {
            version: 1,
            energy_precedence: ENERGY_PRECEDENCE.to_vec(),
            retention_factors: Vec::new(),
            retention_enabled_in_storage: false,
            ui_source_labels: vec![
                UiSourceLabel::LabTested.as_str().to_string(),
                UiSourceLabel::UsdaStandard.as_str().to_string(),
                UiSourceLabel::UsdaSurvey.as_str().to_string(),
                UiSourceLabel::ManufacturerLabel.as_str().to_string(),
                UiSourceLabel::CuratedNote.as_str().to_string(),
            ],
        }
    }
}

pub struct FoodArchive;

impl FoodArchive {
    pub fn lookup_identity(&self, _identity_key: &str) -> Result<FoodRecord, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn lookup_fdc(&self, _fdc_id: u32) -> Result<FoodRecord, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn search(&self, _query: &str) -> Result<Vec<FoodRecord>, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn filter_condition(&self, _condition: &str) -> Result<FilterReport, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn evaluate_recipe(
        &self,
        _recipe: &Recipe,
        _options: &QueryOptions,
    ) -> Result<RecipeEval, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn archive_record(
        &self,
        _identity_key: &str,
        _release: &str,
    ) -> Result<FoodRecord, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn as_of(&self, _release: &str) -> Result<Vec<FoodRecord>, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn hot_payload_hash(&self) -> Result<[u8; 32], FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn replace_assertions(&mut self, _assertions: &[FoodAssertion]) -> Result<(), FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn current_foods(&self) -> Result<Vec<FoodRecord>, FoodError> {
        Err(FoodError::Unimplemented)
    }

    pub fn nutrient_for_query(
        &self,
        _food: &FoodRecord,
        _nutrient_id: u32,
        _options: &QueryOptions,
    ) -> Result<NutrientValue, FoodError> {
        Err(FoodError::Unimplemented)
    }
}

pub fn subject_content_hash(food: &FoodRecord, subject: &str) -> [u8; 32] {
    let _ = (food, subject);
    [0u8; 32]
}

pub fn register_pack_types(
    _reg: &mut s3a_core::registry::TileTypeRegistry,
) -> Result<(), s3a_core::registry::RegistryError> {
    Err(s3a_core::registry::RegistryError::UnregisteredTileType(53))
}
