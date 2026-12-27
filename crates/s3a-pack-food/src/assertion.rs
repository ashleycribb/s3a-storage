//! Curated assertions, content hashes, and fail-closed Pass rules.

use crate::types::{
    is_clinical_subject, EvidenceClass, FilterState, FoodAssertion, FoodRecord, SealRole, SealState,
};
use sha2::{Digest, Sha256};

/// SHA-256 over canonical subject-dependent bytes.
pub fn subject_content_hash(food: &FoodRecord, subject: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(food.identity_key.as_bytes());
    hasher.update([0xff]);
    hasher.update(subject.as_bytes());
    hasher.update([0xff]);
    hasher.update(food.content_hash);
    hasher.update(food.description.as_bytes());
    hasher.update([0xff]);
    let mut nutrients = food.nutrients.clone();
    nutrients.sort_by_key(|n| n.nutrient_id);
    for n in nutrients {
        hasher.update(n.nutrient_id.to_le_bytes());
        hasher.update([n.zero_kind.as_u8()]);
        match n.amount {
            Some(v) => {
                hasher.update([1]);
                hasher.update(v.to_le_bytes());
            }
            None => hasher.update([0]),
        }
        hasher.update(n.source_code.as_bytes());
        hasher.update([0xfe]);
    }
    hasher.finalize().into()
}

/// Fail-closed: only a sealed, named, allowed-role, sufficient-evidence
/// claim can emit Pass. Heuristic, unsealed, flagged, empty sealer, or a
/// ReleaseSteward seal on a clinical/allergen subject never emit Pass.
/// Pass here means the claim is verified; callers interpret `contains`
/// versus `does_not_contain` separately.
pub fn assertion_filter_state(assertion: &FoodAssertion) -> FilterState {
    if assertion.needs_reverification {
        return FilterState::Unknown;
    }
    if assertion.seal_state != SealState::Sealed {
        return FilterState::Unknown;
    }
    if assertion.sealed_by.trim().is_empty() {
        return FilterState::Unknown;
    }
    if assertion.evidence_class == EvidenceClass::HeuristicKeyword {
        return FilterState::Unknown;
    }
    if is_clinical_subject(&assertion.subject) && assertion.seal_role != SealRole::DomainReviewer {
        return FilterState::Unknown;
    }
    if assertion.claim.is_empty() {
        return FilterState::Unknown;
    }
    FilterState::Pass
}

pub fn rerelease_assertions(
    previous_foods: &[FoodRecord],
    new_foods: &[FoodRecord],
    assertions: &[FoodAssertion],
    new_release: &str,
) -> Result<Vec<FoodAssertion>, crate::error::FoodError> {
    if new_release.is_empty() {
        return Err(crate::error::FoodError::MissingField("release"));
    }
    let mut out = Vec::new();
    for assertion in assertions {
        let prev = previous_foods
            .iter()
            .find(|f| f.identity_key == assertion.identity_key);
        let next = new_foods
            .iter()
            .find(|f| f.identity_key == assertion.identity_key && f.status.visible_by_default());
        match (prev, next) {
            (Some(prev_food), Some(next_food)) => {
                let old_hash = subject_content_hash(prev_food, &assertion.subject);
                let new_hash = subject_content_hash(next_food, &assertion.subject);
                if old_hash == assertion.verified_against_content_hash && old_hash == new_hash {
                    let mut carried = assertion.clone();
                    carried.carried_from_release = Some(prev_food.release.clone());
                    carried.needs_reverification = false;
                    out.push(carried);
                } else {
                    let mut historical = assertion.clone();
                    historical.needs_reverification = false;
                    out.push(historical);
                    let mut demoted = assertion.clone();
                    demoted.needs_reverification = true;
                    demoted.verified_against_content_hash = new_hash;
                    demoted.carried_from_release = None;
                    demoted.seal_state = SealState::Unsealed;
                    out.push(demoted);
                }
            }
            _ => {
                let mut demoted = assertion.clone();
                demoted.needs_reverification = true;
                demoted.seal_state = SealState::Unsealed;
                out.push(demoted);
            }
        }
    }
    Ok(out)
}
