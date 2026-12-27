//! Domain types for USDA Food Pack tiles 53..=59.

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
pub const SODIUM_DIABETES_MG_PER_100G: f64 = 140.0;
pub const LAYOUT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceTier {
    T0Foundation,
    T1SrLegacy,
    T2Survey,
    T3Manufacturer,
}

impl SourceTier {
    pub fn rank(self) -> u8 {
        match self {
            SourceTier::T0Foundation => 0,
            SourceTier::T1SrLegacy => 1,
            SourceTier::T2Survey => 2,
            SourceTier::T3Manufacturer => 3,
        }
    }

    pub fn as_u8(self) -> u8 {
        self.rank()
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(SourceTier::T0Foundation),
            1 => Some(SourceTier::T1SrLegacy),
            2 => Some(SourceTier::T2Survey),
            3 => Some(SourceTier::T3Manufacturer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZeroKind {
    Measured,
    MeasuredZero,
    AssumedZero { policy_version: u32 },
    NotMeasured,
}

impl ZeroKind {
    pub fn as_u8(self) -> u8 {
        match self {
            ZeroKind::Measured => 1,
            ZeroKind::MeasuredZero => 2,
            ZeroKind::AssumedZero { .. } => 3,
            ZeroKind::NotMeasured => 4,
        }
    }

    pub fn from_u8(v: u8, policy_version: u32) -> Option<Self> {
        match v {
            1 => Some(ZeroKind::Measured),
            2 => Some(ZeroKind::MeasuredZero),
            3 => Some(ZeroKind::AssumedZero { policy_version }),
            4 => Some(ZeroKind::NotMeasured),
            _ => None,
        }
    }

    pub fn policy_version(self) -> u32 {
        match self {
            ZeroKind::AssumedZero { policy_version } => policy_version,
            ZeroKind::Measured | ZeroKind::MeasuredZero | ZeroKind::NotMeasured => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityStatus {
    Current,
    Superseded,
    Absent1Release,
    Tombstoned,
}

impl IdentityStatus {
    pub fn as_u8(self) -> u8 {
        match self {
            IdentityStatus::Current => 1,
            IdentityStatus::Superseded => 2,
            IdentityStatus::Absent1Release => 3,
            IdentityStatus::Tombstoned => 4,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(IdentityStatus::Current),
            2 => Some(IdentityStatus::Superseded),
            3 => Some(IdentityStatus::Absent1Release),
            4 => Some(IdentityStatus::Tombstoned),
            _ => None,
        }
    }

    pub fn visible_by_default(self) -> bool {
        match self {
            IdentityStatus::Current | IdentityStatus::Absent1Release => true,
            IdentityStatus::Superseded | IdentityStatus::Tombstoned => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceClass {
    HeuristicKeyword,
    LabelText,
    LabTested,
    HumanVerified,
}

impl EvidenceClass {
    pub fn as_u8(self) -> u8 {
        match self {
            EvidenceClass::HeuristicKeyword => 1,
            EvidenceClass::LabelText => 2,
            EvidenceClass::LabTested => 3,
            EvidenceClass::HumanVerified => 4,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(EvidenceClass::HeuristicKeyword),
            2 => Some(EvidenceClass::LabelText),
            3 => Some(EvidenceClass::LabTested),
            4 => Some(EvidenceClass::HumanVerified),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealRole {
    ReleaseSteward,
    DomainReviewer,
}

impl SealRole {
    pub fn as_u8(self) -> u8 {
        match self {
            SealRole::ReleaseSteward => 1,
            SealRole::DomainReviewer => 2,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(SealRole::ReleaseSteward),
            2 => Some(SealRole::DomainReviewer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealState {
    Unsealed,
    Sealed,
    FlaggedEstimate,
}

impl SealState {
    pub fn as_u8(self) -> u8 {
        match self {
            SealState::Unsealed => 1,
            SealState::Sealed => 2,
            SealState::FlaggedEstimate => 3,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(SealState::Unsealed),
            2 => Some(SealState::Sealed),
            3 => Some(SealState::FlaggedEstimate),
            _ => None,
        }
    }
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

pub fn is_clinical_subject(subject: &str) -> bool {
    subject.starts_with("allergen:") || subject.starts_with("clinical:")
}
