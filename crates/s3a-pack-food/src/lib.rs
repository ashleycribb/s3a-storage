//! S3A Domain Pack for USDA FoodData Central records (`s3a-pack-food`).
//!
//! Tiles 53..=59, addon bit `ADDON_FOOD` (`0x0800`).
//!
//! Phone-minimal packs contain `food_dict`, `food_hot`, `food_assertion`,
//! and `food_index` and do not require `food_full` or `food_archive`.
//! Mutable assertion summaries are stored only on `food_assertion`.

mod archive;
mod assertion;
mod codec;
mod error;
mod identity;
mod pack;
mod types;

pub use archive::FoodArchive;
pub use assertion::{assertion_filter_state, rerelease_assertions, subject_content_hash};
pub use error::FoodError;
pub use pack::{register_pack_types, FoodPackMeta, FoodTileType, FOOD_DESCRIPTORS};
pub use types::{
    default_dict, EvidenceClass, FilterReport, FilterState, FoodAssertion, FoodDict, FoodRecord,
    IdentityStatus, ImpactReport, ImpactWarning, NutrientEval, NutrientValue, QueryOptions, Recipe,
    RecipeEval, RecipeIngredient, RetentionFactor, SealRole, SealState, SourceTier, UiSourceLabel,
    ZeroKind, ASSUMED_ZERO_POLICY_VERSION, ENERGY_PRECEDENCE, NUTRIENT_CARB,
    NUTRIENT_ENERGY_ATWATER_GENERAL, NUTRIENT_ENERGY_ATWATER_SPECIFIC, NUTRIENT_ENERGY_KCAL,
    NUTRIENT_FAT, NUTRIENT_FIBER, NUTRIENT_PROTEIN, NUTRIENT_SODIUM, NUTRIENT_SUGAR,
    RETENTION_FORMULA_VERSION,
};

use std::path::Path;

/// Public write/query facade used by acceptance tests.
pub struct FoodPack;

impl FoodPack {
    pub fn write_catalog<P: AsRef<Path>>(
        path: P,
        release: &str,
        foods: &[FoodRecord],
        assertions: &[FoodAssertion],
        dict: &FoodDict,
    ) -> Result<(), FoodError> {
        archive::write_catalog(path, release, foods, assertions, dict, false)
    }

    /// Phone-minimal pack: `food_dict` + `food_hot` + `food_assertion` + `food_index`.
    pub fn write_phone_minimal<P: AsRef<Path>>(
        path: P,
        release: &str,
        foods: &[FoodRecord],
        assertions: &[FoodAssertion],
        dict: &FoodDict,
    ) -> Result<(), FoodError> {
        archive::write_catalog(path, release, foods, assertions, dict, true)
    }

    pub fn seal<P: AsRef<Path>, Q: AsRef<Path>>(input: P, output: Q) -> Result<(), FoodError> {
        archive::seal_catalog(input, output)
    }

    pub fn open<P: AsRef<Path>>(path: P) -> Result<FoodArchive, FoodError> {
        FoodArchive::open(path)
    }

    pub fn resolve_canonical(foods: &[FoodRecord]) -> Result<Vec<FoodRecord>, FoodError> {
        identity::resolve_canonical(foods)
    }

    pub fn energy_kcal(food: &FoodRecord) -> Result<Option<f64>, FoodError> {
        identity::energy_kcal(food, &types::ENERGY_PRECEDENCE)
    }

    pub fn apply_release(
        previous: &[FoodRecord],
        incoming: &[FoodRecord],
        new_release: &str,
    ) -> Result<(Vec<FoodRecord>, ImpactReport), FoodError> {
        identity::apply_release(previous, incoming, new_release)
    }

    pub fn rerelease_assertions(
        previous_foods: &[FoodRecord],
        new_foods: &[FoodRecord],
        assertions: &[FoodAssertion],
        new_release: &str,
    ) -> Result<Vec<FoodAssertion>, FoodError> {
        assertion::rerelease_assertions(previous_foods, new_foods, assertions, new_release)
    }

    pub fn assertion_filter_state(assertion: &FoodAssertion) -> FilterState {
        assertion::assertion_filter_state(assertion)
    }

    pub fn default_dict() -> FoodDict {
        types::default_dict()
    }
}
