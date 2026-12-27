//! Canonical identity, precedence, backfill, and the two-release absence rule.

use crate::error::FoodError;
use crate::types::{FoodRecord, IdentityStatus, ImpactReport, ImpactWarning, SourceTier};
use std::collections::{BTreeMap, BTreeSet};

fn nutrient_ids(food: &FoodRecord) -> BTreeSet<u32> {
    food.nutrients.iter().map(|n| n.nutrient_id).collect()
}

fn last_nutrient_wins(food: &mut FoodRecord) {
    let mut seen = BTreeSet::new();
    let mut kept = Vec::new();
    for nutrient in food.nutrients.iter().rev() {
        if seen.insert(nutrient.nutrient_id) {
            kept.push(nutrient.clone());
        }
    }
    kept.reverse();
    food.nutrients = kept;
}

fn backfill_from_sr(winner: &mut FoodRecord, sr: &FoodRecord) {
    let have = nutrient_ids(winner);
    for nutrient in &sr.nutrients {
        if !have.contains(&nutrient.nutrient_id) {
            winner.nutrients.push(nutrient.clone());
        }
    }
}

/// Resolve one canonical current row per `identity_key`.
///
/// Precedence is `T0 > T1 > T2 > T3`. Plural current rows at the winning
/// tier are rejected. Missing Foundation fields may be filled from the
/// current SR row and keep the SR `source_code`. Superseded Foundation
/// rows are never used as a backfill source.
pub fn resolve_canonical(foods: &[FoodRecord]) -> Result<Vec<FoodRecord>, FoodError> {
    let mut by_key: BTreeMap<String, Vec<FoodRecord>> = BTreeMap::new();
    for food in foods {
        if food.identity_key.is_empty() {
            return Err(FoodError::MissingField("identity_key"));
        }
        if food.source_id == [0u8; 16] {
            return Err(FoodError::MissingField("source_id"));
        }
        if food.content_hash == [0u8; 32] {
            return Err(FoodError::MissingField("content_hash"));
        }
        let mut food = food.clone();
        last_nutrient_wins(&mut food);
        by_key
            .entry(food.identity_key.clone())
            .or_default()
            .push(food);
    }

    let mut out = Vec::new();
    for (identity_key, group) in by_key {
        let currents: Vec<&FoodRecord> = group
            .iter()
            .filter(|f| f.status == IdentityStatus::Current)
            .collect();
        if currents.is_empty() {
            out.extend(group);
            continue;
        }
        let best_rank = currents
            .iter()
            .map(|f| f.source_tier.rank())
            .min()
            .expect("currents is non-empty");
        let winners: Vec<&FoodRecord> = currents
            .iter()
            .copied()
            .filter(|f| f.source_tier.rank() == best_rank)
            .collect();
        if winners.len() > 1 {
            return Err(FoodError::PluralCurrent { identity_key });
        }
        let mut winner = winners[0].clone();
        if winner.source_tier == SourceTier::T0Foundation {
            if let Some(sr) = currents
                .iter()
                .copied()
                .find(|f| f.source_tier == SourceTier::T1SrLegacy)
            {
                backfill_from_sr(&mut winner, sr);
            }
        }
        for food in group {
            if food.status == IdentityStatus::Current
                && food.fdc_id == winner.fdc_id
                && food.source_tier == winner.source_tier
            {
                out.push(winner.clone());
            } else if food.status == IdentityStatus::Current {
                let mut superseded = food;
                superseded.status = IdentityStatus::Superseded;
                out.push(superseded);
            } else {
                out.push(food);
            }
        }
    }
    Ok(out)
}

pub fn apply_release(
    previous: &[FoodRecord],
    incoming: &[FoodRecord],
    new_release: &str,
) -> Result<(Vec<FoodRecord>, ImpactReport), FoodError> {
    if new_release.is_empty() {
        return Err(FoodError::MissingField("release"));
    }
    let incoming_resolved = resolve_canonical(incoming)?;
    let incoming_keys: BTreeSet<String> = incoming_resolved
        .iter()
        .filter(|f| f.status.visible_by_default())
        .map(|f| f.identity_key.clone())
        .collect();

    let mut out = incoming_resolved;
    let mut warnings = Vec::new();

    for prev in previous {
        if incoming_keys.contains(&prev.identity_key) {
            if prev.status.visible_by_default() {
                let mut superseded = prev.clone();
                superseded.status = IdentityStatus::Superseded;
                out.push(superseded);
            } else {
                out.push(prev.clone());
            }
            continue;
        }
        match prev.status {
            IdentityStatus::Current => {
                let mut absent = prev.clone();
                absent.status = IdentityStatus::Absent1Release;
                absent.release = new_release.to_string();
                warnings.push(ImpactWarning {
                    identity_key: absent.identity_key.clone(),
                    status: IdentityStatus::Absent1Release,
                    message: format!(
                        "identity {} absent for one release; still visible",
                        absent.identity_key
                    ),
                });
                out.push(absent);
            }
            IdentityStatus::Absent1Release => {
                let mut tomb = prev.clone();
                tomb.status = IdentityStatus::Tombstoned;
                tomb.release = new_release.to_string();
                out.push(tomb);
            }
            IdentityStatus::Superseded | IdentityStatus::Tombstoned => {
                out.push(prev.clone());
            }
        }
    }
    Ok((out, ImpactReport { warnings }))
}

pub fn energy_kcal(food: &FoodRecord, precedence: &[u32]) -> Result<Option<f64>, FoodError> {
    if precedence.is_empty() {
        return Err(FoodError::MissingField("energy_precedence"));
    }
    for id in precedence {
        if let Some(n) = food.nutrients.iter().find(|n| n.nutrient_id == *id) {
            match n.zero_kind {
                crate::types::ZeroKind::NotMeasured => continue,
                crate::types::ZeroKind::Measured
                | crate::types::ZeroKind::MeasuredZero
                | crate::types::ZeroKind::AssumedZero { .. } => {
                    return Ok(n.amount);
                }
            }
        }
    }
    Ok(None)
}
