//! Write, seal, open, and query a USDA Food Pack archive through `s3a-engine`.

use crate::assertion::{assertion_filter_state, subject_content_hash};
use crate::codec::{
    decode_assertions, decode_dict, decode_foods, decode_index, encode_assertions, encode_dict,
    encode_foods, encode_identity, encode_index, payload_hash, FoodIndexEntry,
};
use crate::error::FoodError;
use crate::identity::{energy_kcal, resolve_canonical};
use crate::pack::FoodTileType;
use crate::types::{
    FilterReport, FilterState, FoodAssertion, FoodDict, FoodRecord, IdentityStatus, NutrientEval,
    NutrientValue, QueryOptions, Recipe, RecipeEval, ZeroKind, NUTRIENT_CARB, NUTRIENT_ENERGY_KCAL,
    NUTRIENT_FAT, NUTRIENT_FIBER, NUTRIENT_PROTEIN, NUTRIENT_SODIUM, NUTRIENT_SUGAR,
    SODIUM_DIABETES_MG_PER_100G,
};
use s3a_core::{HyperTileHeader, ADDON_FOOD};
use s3a_engine::{seal_archive_v2, MmapReader, S3ACrudEngine, SealOptionsV2, TileWriter};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn write_tile(writer: &mut TileWriter, tile_type: u32, payload: &[u8]) -> Result<(), FoodError> {
    let mut hdr = HyperTileHeader::new(0, tile_type);
    hdr.record_layout_version = 1;
    hdr.payload_bytes = payload.len() as u32;
    hdr.data_crc32 = crc32c::crc32c(payload);
    writer.write_raw_hyper_tile(&hdr, payload)?;
    Ok(())
}

fn visible(food: &FoodRecord) -> bool {
    food.status.visible_by_default()
}

fn archived(food: &FoodRecord) -> bool {
    matches!(
        food.status,
        IdentityStatus::Superseded | IdentityStatus::Tombstoned
    )
}

pub fn write_catalog<P: AsRef<Path>>(
    path: P,
    release: &str,
    foods: &[FoodRecord],
    assertions: &[FoodAssertion],
    dict: &FoodDict,
    phone_minimal: bool,
) -> Result<(), FoodError> {
    if release.is_empty() {
        return Err(FoodError::MissingField("release"));
    }
    if dict.retention_enabled_in_storage {
        return Err(FoodError::Decode(
            "retention factors must stay OFF in storage".into(),
        ));
    }
    let resolved = resolve_canonical(foods)?;
    let path = path.as_ref();
    let engine = S3ACrudEngine::open_or_create(path)?;
    engine.enable_addon(ADDON_FOOD)?;
    let mut writer = TileWriter::open_append(path)?;

    write_tile(
        &mut writer,
        FoodTileType::FOOD_DICT,
        &encode_dict(FoodTileType::FOOD_DICT, dict),
    )?;

    let hot: Vec<FoodRecord> = resolved.iter().filter(|f| visible(f)).cloned().collect();
    if !phone_minimal {
        write_tile(
            &mut writer,
            FoodTileType::FOOD_IDENTITY,
            &encode_identity(FoodTileType::FOOD_IDENTITY, &resolved),
        )?;
    }
    write_tile(
        &mut writer,
        FoodTileType::FOOD_HOT,
        &encode_foods(FoodTileType::FOOD_HOT, &hot),
    )?;
    if !phone_minimal {
        write_tile(
            &mut writer,
            FoodTileType::FOOD_FULL,
            &encode_foods(FoodTileType::FOOD_FULL, &hot),
        )?;
        let archive_rows: Vec<FoodRecord> =
            resolved.iter().filter(|f| archived(f)).cloned().collect();
        write_tile(
            &mut writer,
            FoodTileType::FOOD_ARCHIVE,
            &encode_foods(FoodTileType::FOOD_ARCHIVE, &archive_rows),
        )?;
    }
    write_tile(
        &mut writer,
        FoodTileType::FOOD_ASSERTION,
        &encode_assertions(FoodTileType::FOOD_ASSERTION, assertions),
    )?;
    write_tile(
        &mut writer,
        FoodTileType::FOOD_INDEX,
        &encode_index(FoodTileType::FOOD_INDEX, &resolved),
    )?;
    Ok(())
}

pub fn seal_catalog<P: AsRef<Path>, Q: AsRef<Path>>(input: P, output: Q) -> Result<(), FoodError> {
    seal_archive_v2(input, output, &SealOptionsV2::default())?;
    Ok(())
}

type FoodIndexMaps = (HashMap<String, usize>, HashMap<u32, usize>);

pub struct FoodArchive {
    path: PathBuf,
    dict: FoodDict,
    hot: Vec<FoodRecord>,
    archive_rows: Vec<FoodRecord>,
    assertions: Vec<FoodAssertion>,
    hot_payload: Vec<u8>,
    has_archive_tile: bool,
    index: Vec<FoodIndexEntry>,
    identity_to_hot: HashMap<String, usize>,
    fdc_to_hot: HashMap<u32, usize>,
}

impl FoodArchive {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, FoodError> {
        let path = path.as_ref().to_path_buf();
        let reader = MmapReader::open(&path)?;
        let mut dict = None;
        let mut hot = Vec::new();
        let mut full = Vec::new();
        let mut archive_rows = Vec::new();
        let mut assertions = Vec::new();
        let mut hot_payload = Vec::new();
        let mut has_archive_tile = false;
        let mut saw_hot = false;
        let mut saw_dict = false;
        let mut saw_assertion = false;
        let mut decoded_index: Option<Vec<FoodIndexEntry>> = None;

        for i in 0..reader.tile_count() as usize {
            let Some((header, payload)) = reader.get_tile(i) else {
                return Err(FoodError::Decode(format!("unreadable tile index {i}")));
            };
            match header.tile_type {
                FoodTileType::FOOD_DICT => {
                    dict = Some(decode_dict(FoodTileType::FOOD_DICT, payload)?);
                    saw_dict = true;
                }
                FoodTileType::FOOD_IDENTITY => {}
                FoodTileType::FOOD_HOT => {
                    hot = decode_foods(FoodTileType::FOOD_HOT, payload)?;
                    hot_payload = payload.to_vec();
                    saw_hot = true;
                }
                FoodTileType::FOOD_FULL => {
                    full = decode_foods(FoodTileType::FOOD_FULL, payload)?;
                }
                FoodTileType::FOOD_ARCHIVE => {
                    archive_rows = decode_foods(FoodTileType::FOOD_ARCHIVE, payload)?;
                    has_archive_tile = true;
                }
                FoodTileType::FOOD_ASSERTION => {
                    assertions = decode_assertions(FoodTileType::FOOD_ASSERTION, payload)?;
                    saw_assertion = true;
                }
                FoodTileType::FOOD_INDEX => {
                    if decoded_index.is_some() {
                        return Err(FoodError::Decode("duplicate food_index tile".into()));
                    }
                    decoded_index = Some(decode_index(FoodTileType::FOOD_INDEX, payload)?);
                }
                _ => {}
            }
        }

        if !saw_dict {
            return Err(FoodError::MissingField("food_dict"));
        }
        if !saw_hot {
            return Err(FoodError::MissingField("food_hot"));
        }
        if !saw_assertion {
            return Err(FoodError::MissingField("food_assertion"));
        }
        let index = decoded_index.ok_or(FoodError::MissingField("food_index"))?;
        let dict = dict.ok_or(FoodError::MissingField("food_dict"))?;
        if hot.is_empty() && !full.is_empty() {
            hot = full;
        }

        let (identity_to_hot, fdc_to_hot) = Self::validate_and_map_index(&hot, &index)?;

        Ok(Self {
            path,
            dict,
            hot,
            archive_rows,
            assertions,
            hot_payload,
            has_archive_tile,
            index,
            identity_to_hot,
            fdc_to_hot,
        })
    }

    fn validate_and_map_index(
        hot: &[FoodRecord],
        index: &[FoodIndexEntry],
    ) -> Result<FoodIndexMaps, FoodError> {
        let mut visible_by_id: HashMap<&str, (usize, &FoodRecord)> = HashMap::new();
        for (hot_idx, food) in hot.iter().enumerate() {
            if visible(food)
                && visible_by_id
                    .insert(food.identity_key.as_str(), (hot_idx, food))
                    .is_some()
            {
                return Err(FoodError::Decode(format!(
                    "duplicate visible identity_key '{}' in food records",
                    food.identity_key
                )));
            }
        }

        let mut identity_to_hot = HashMap::new();
        let mut fdc_to_hot = HashMap::new();
        for entry in index {
            if identity_to_hot.contains_key(&entry.identity_key) {
                return Err(FoodError::Decode(format!(
                    "duplicate identity_key '{}' in food_index",
                    entry.identity_key
                )));
            }
            let Some(&(hot_idx, food)) = visible_by_id.get(entry.identity_key.as_str()) else {
                return Err(FoodError::Decode(format!(
                    "food_index references unknown or non-visible identity_key '{}'",
                    entry.identity_key
                )));
            };
            if food.fdc_id != entry.fdc_id || food.description != entry.description {
                return Err(FoodError::Decode(format!(
                    "food_index mismatch for '{}': expected (fdc={}, desc='{}'), got (fdc={}, desc='{}')",
                    entry.identity_key,
                    food.fdc_id,
                    food.description,
                    entry.fdc_id,
                    entry.description
                )));
            }
            identity_to_hot.insert(entry.identity_key.clone(), hot_idx);
            fdc_to_hot.entry(entry.fdc_id).or_insert(hot_idx);
        }

        if identity_to_hot.len() != visible_by_id.len() {
            return Err(FoodError::Decode(format!(
                "food_index count mismatch: indexed {} visible foods, archive has {}",
                identity_to_hot.len(),
                visible_by_id.len()
            )));
        }

        Ok((identity_to_hot, fdc_to_hot))
    }

    fn resolve_indexed_food(&self, entry: &FoodIndexEntry) -> Result<FoodRecord, FoodError> {
        let &hot_idx = self
            .identity_to_hot
            .get(&entry.identity_key)
            .ok_or_else(|| {
                FoodError::Decode(format!(
                    "food_index missing map entry for '{}'",
                    entry.identity_key
                ))
            })?;
        let food = self.hot.get(hot_idx).ok_or_else(|| {
            FoodError::Decode(format!(
                "food_index position {hot_idx} out of bounds for '{}'",
                entry.identity_key
            ))
        })?;
        if !visible(food)
            || food.identity_key != entry.identity_key
            || food.fdc_id != entry.fdc_id
            || food.description != entry.description
        {
            return Err(FoodError::Decode(format!(
                "food_index record mismatch at hot[{hot_idx}] for '{}'",
                entry.identity_key
            )));
        }
        Ok(food.clone())
    }

    fn current_foods_inner(&self) -> Result<Vec<FoodRecord>, FoodError> {
        let mut out = Vec::with_capacity(self.index.len());
        for entry in &self.index {
            out.push(self.resolve_indexed_food(entry)?);
        }
        Ok(out)
    }

    pub fn current_foods(&self) -> Result<Vec<FoodRecord>, FoodError> {
        self.current_foods_inner()
    }

    pub fn lookup_identity(&self, identity_key: &str) -> Result<FoodRecord, FoodError> {
        let Some(&hot_idx) = self.identity_to_hot.get(identity_key) else {
            return Err(FoodError::NotFound);
        };
        let food = self.hot.get(hot_idx).ok_or_else(|| {
            FoodError::Decode(format!(
                "food_index position {hot_idx} out of bounds for identity '{identity_key}'"
            ))
        })?;
        if !visible(food) || food.identity_key != identity_key {
            return Err(FoodError::Decode(format!(
                "food_index identity mismatch at hot[{hot_idx}] for '{identity_key}'"
            )));
        }
        Ok(food.clone())
    }

    pub fn lookup_fdc(&self, fdc_id: u32) -> Result<FoodRecord, FoodError> {
        let Some(&hot_idx) = self.fdc_to_hot.get(&fdc_id) else {
            return Err(FoodError::NotFound);
        };
        let food = self.hot.get(hot_idx).ok_or_else(|| {
            FoodError::Decode(format!(
                "food_index position {hot_idx} out of bounds for fdc_id {fdc_id}"
            ))
        })?;
        if !visible(food) || food.fdc_id != fdc_id {
            return Err(FoodError::Decode(format!(
                "food_index fdc_id mismatch at hot[{hot_idx}] for {fdc_id}"
            )));
        }
        Ok(food.clone())
    }

    pub fn search(&self, query: &str) -> Result<Vec<FoodRecord>, FoodError> {
        if query.is_empty() {
            return Err(FoodError::MissingField("query"));
        }
        let q = query.to_lowercase();
        let mut out = Vec::new();
        for entry in &self.index {
            if entry.description.to_lowercase().contains(&q) {
                out.push(self.resolve_indexed_food(entry)?);
            }
        }
        Ok(out)
    }

    fn nutrient(food: &FoodRecord, id: u32) -> Option<&NutrientValue> {
        food.nutrients.iter().find(|n| n.nutrient_id == id)
    }

    fn sodium_state(food: &FoodRecord) -> FilterState {
        match Self::nutrient(food, NUTRIENT_SODIUM) {
            None => FilterState::Unknown,
            Some(n) => match n.zero_kind {
                ZeroKind::NotMeasured => FilterState::Unknown,
                ZeroKind::Measured | ZeroKind::MeasuredZero | ZeroKind::AssumedZero { .. } => {
                    match n.amount {
                        Some(v) if v <= SODIUM_DIABETES_MG_PER_100G => FilterState::Pass,
                        Some(_) => FilterState::Fail,
                        None => FilterState::Unknown,
                    }
                }
            },
        }
    }

    fn net_carb_state(food: &FoodRecord) -> FilterState {
        let carb = Self::nutrient(food, NUTRIENT_CARB);
        let fiber = Self::nutrient(food, NUTRIENT_FIBER);
        match (carb, fiber) {
            (Some(c), Some(f))
                if c.zero_kind != ZeroKind::NotMeasured && f.zero_kind != ZeroKind::NotMeasured =>
            {
                match (c.amount, f.amount) {
                    (Some(cv), Some(fv)) => {
                        if cv - fv <= 15.0 {
                            FilterState::Pass
                        } else {
                            FilterState::Fail
                        }
                    }
                    _ => FilterState::Unknown,
                }
            }
            _ => FilterState::Unknown,
        }
    }

    fn gluten_free_state(&self, food: &FoodRecord) -> FilterState {
        let assertion = self
            .assertions
            .iter()
            .find(|a| a.identity_key == food.identity_key && a.subject == "allergen:gluten");
        match assertion {
            None => FilterState::Unknown,
            Some(a) => {
                let claim_state = assertion_filter_state(a);
                match (claim_state, a.claim.as_str()) {
                    (FilterState::Unknown, _) => FilterState::Unknown,
                    (_, "does_not_contain") => FilterState::Pass,
                    (_, "contains") => FilterState::Fail,
                    _ => FilterState::Unknown,
                }
            }
        }
    }

    pub fn filter_condition(&self, condition: &str) -> Result<FilterReport, FoodError> {
        let foods = self.current_foods_inner()?;
        let mut pass = 0;
        let mut fail = 0;
        let mut unknown = 0;
        for food in &foods {
            let state = match condition {
                "sodium_diabetes" => Self::sodium_state(food),
                "net_carb_diabetes" => Self::net_carb_state(food),
                "gluten_free" => self.gluten_free_state(food),
                _ => return Err(FoodError::Decode(format!("unknown condition {condition}"))),
            };
            match state {
                FilterState::Pass => pass += 1,
                FilterState::Fail => fail += 1,
                FilterState::Unknown => unknown += 1,
            }
        }
        Ok(FilterReport {
            pass,
            fail,
            unknown,
            total_current: foods.len() as u32,
        })
    }

    fn apply_retention_amount(
        &self,
        food: &FoodRecord,
        nutrient: &NutrientValue,
        options: &QueryOptions,
    ) -> (NutrientValue, Option<u32>) {
        if !options.apply_retention {
            return (nutrient.clone(), None);
        }
        if let Some(factor) = self.dict.retention_factors.iter().find(|f| {
            f.food_identity_key == food.identity_key && f.nutrient_id == nutrient.nutrient_id
        }) {
            let mut adjusted = nutrient.clone();
            if let Some(amount) = adjusted.amount {
                if adjusted.zero_kind != ZeroKind::NotMeasured {
                    adjusted.amount = Some(amount * factor.factor);
                }
            }
            (adjusted, Some(factor.formula_version))
        } else {
            (nutrient.clone(), None)
        }
    }

    pub fn nutrient_for_query(
        &self,
        food: &FoodRecord,
        nutrient_id: u32,
        options: &QueryOptions,
    ) -> Result<NutrientValue, FoodError> {
        let nutrient = Self::nutrient(food, nutrient_id).ok_or(FoodError::NotFound)?;
        Ok(self.apply_retention_amount(food, nutrient, options).0)
    }

    fn recipe_allergen(&self, recipe: &Recipe, subject: &str) -> FilterState {
        let mut saw_contains = false;
        let mut all_absent = true;
        for ingredient in &recipe.ingredients {
            let assertion = self
                .assertions
                .iter()
                .find(|a| a.identity_key == ingredient.identity_key && a.subject == subject);
            match assertion {
                None => {
                    all_absent = false;
                }
                Some(a) => {
                    let state = assertion_filter_state(a);
                    if state == FilterState::Unknown {
                        all_absent = false;
                    } else if a.claim == "contains" {
                        saw_contains = true;
                    } else if a.claim != "does_not_contain" {
                        all_absent = false;
                    }
                }
            }
        }
        if saw_contains {
            FilterState::Pass
        } else if all_absent {
            FilterState::Fail
        } else {
            FilterState::Unknown
        }
    }

    pub fn evaluate_recipe(
        &self,
        recipe: &Recipe,
        options: &QueryOptions,
    ) -> Result<RecipeEval, FoodError> {
        if recipe.name.is_empty() {
            return Err(FoodError::MissingField("recipe.name"));
        }
        let nutrient_ids = [
            NUTRIENT_PROTEIN,
            NUTRIENT_FAT,
            NUTRIENT_CARB,
            NUTRIENT_FIBER,
            NUTRIENT_SUGAR,
            NUTRIENT_SODIUM,
            NUTRIENT_ENERGY_KCAL,
        ];
        let mut notes = Vec::new();
        let mut retention_version = None;
        let mut nutrients = Vec::new();

        for nutrient_id in nutrient_ids {
            let mut total = 0.0;
            let mut unknown = false;
            let mut assumed_policy = None;
            for ingredient in &recipe.ingredients {
                if ingredient.amount_kind == ZeroKind::NotMeasured || ingredient.grams.is_none() {
                    unknown = true;
                    notes.push(format!(
                        "ingredient {} amount is NotMeasured; dependent nutrients stay Unknown",
                        ingredient.identity_key
                    ));
                    continue;
                }
                let food = self.lookup_identity(&ingredient.identity_key)?;
                let grams = ingredient.grams.ok_or(FoodError::MissingField("grams"))?;
                let raw = match Self::nutrient(&food, nutrient_id) {
                    Some(n) => n.clone(),
                    None => {
                        unknown = true;
                        continue;
                    }
                };
                if raw.zero_kind == ZeroKind::NotMeasured {
                    unknown = true;
                    continue;
                }
                let (adjusted, version) = self.apply_retention_amount(&food, &raw, options);
                if let Some(v) = version {
                    retention_version = Some(v);
                }
                if let ZeroKind::AssumedZero { policy_version } = adjusted.zero_kind {
                    assumed_policy = Some(policy_version);
                }
                match adjusted.amount {
                    Some(amount) => total += amount * grams / 100.0,
                    None => unknown = true,
                }
            }
            if unknown {
                nutrients.push(NutrientEval {
                    nutrient_id,
                    amount: None,
                    zero_kind: ZeroKind::NotMeasured,
                    state: FilterState::Unknown,
                });
            } else {
                let zero_kind = if let Some(policy_version) = assumed_policy {
                    ZeroKind::AssumedZero { policy_version }
                } else if total == 0.0 {
                    ZeroKind::MeasuredZero
                } else {
                    ZeroKind::Measured
                };
                nutrients.push(NutrientEval {
                    nutrient_id,
                    amount: Some(total),
                    zero_kind,
                    state: FilterState::Pass,
                });
            }
        }

        if recipe
            .ingredients
            .iter()
            .any(|i| i.amount_kind == ZeroKind::NotMeasured || i.grams.is_none())
        {
            notes.push(
                "fail-closed completeness: NotMeasured ingredient amounts are never treated as 0"
                    .into(),
            );
            if recipe
                .ingredients
                .iter()
                .any(|i| i.identity_key == "ndb:4513" && i.grams.is_none())
            {
                notes.push("frying oil amount is NotMeasured".into());
            }
        }

        let allergens = [
            "allergen:wheat",
            "allergen:gluten",
            "allergen:eggs",
            "allergen:milk",
        ]
        .into_iter()
        .map(|subject| (subject.to_string(), self.recipe_allergen(recipe, subject)))
        .collect();

        Ok(RecipeEval {
            name: recipe.name.clone(),
            nutrients,
            allergens,
            completeness_notes: notes,
            retention_formula_version: if options.apply_retention {
                retention_version.or(Some(crate::types::RETENTION_FORMULA_VERSION))
            } else {
                None
            },
        })
    }

    pub fn archive_record(
        &self,
        identity_key: &str,
        release: &str,
    ) -> Result<FoodRecord, FoodError> {
        if !self.has_archive_tile {
            return Err(FoodError::MissingField("food_archive"));
        }
        self.archive_rows
            .iter()
            .chain(self.hot.iter())
            .find(|f| f.identity_key == identity_key && f.release == release && archived(f))
            .cloned()
            .ok_or(FoodError::NotFound)
    }

    pub fn as_of(&self, release: &str) -> Result<Vec<FoodRecord>, FoodError> {
        if !self.has_archive_tile {
            return Err(FoodError::MissingField("food_archive"));
        }
        let mut rows: Vec<FoodRecord> = self
            .hot
            .iter()
            .chain(self.archive_rows.iter())
            .filter(|f| f.release == release)
            .cloned()
            .collect();
        if rows.is_empty() {
            return Err(FoodError::NotFound);
        }
        rows.sort_by(|a, b| a.identity_key.cmp(&b.identity_key));
        Ok(rows)
    }

    pub fn hot_payload_hash(&self) -> Result<[u8; 32], FoodError> {
        Ok(payload_hash(&self.hot_payload))
    }

    pub fn replace_assertions(&mut self, assertions: &[FoodAssertion]) -> Result<(), FoodError> {
        self.assertions = assertions.to_vec();
        Ok(())
    }

    pub fn energy_kcal(&self, food: &FoodRecord) -> Result<Option<f64>, FoodError> {
        energy_kcal(food, &self.dict.energy_precedence)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn subject_hash(food: &FoodRecord, subject: &str) -> [u8; 32] {
        subject_content_hash(food, subject)
    }
}

#[cfg(test)]
#[path = "archive_index_tests_054.rs"]
mod index_054_tests;
