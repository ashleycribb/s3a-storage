//! Prompt 043 acceptance test: `store.rs` no longer hardwires the scholar
//! rules. The scholar validator, seeded agents and verb list are reached
//! only through the selected profile.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_profile_rules_043_source_test.rs`.

use std::fs;
use std::path::PathBuf;

/// Production code of a harness source file: everything before the first
/// `#[cfg(test)]` (in-crate unit tests may name the scholar profile).
fn harness_src(file: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(file);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    let cut = text.find("#[cfg(test)]").unwrap_or(text.len());
    let prod = text[..cut].to_string();
    assert!(
        prod.contains("pub trait Store") && prod.contains("impl Store for LocalStore"),
        "source scan did not find the store code in {}",
        p.display()
    );
    prod
}

#[test]
fn store_rs_does_not_name_scholar_rules() {
    let text = harness_src("store.rs");
    for needle in [
        concat!("validate_scholar", "_profile"),
        concat!("seed_default", "_agents"),
        concat!("SCHOLAR", "_VERBS"),
    ] {
        let hits: Vec<String> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains(needle))
            .map(|(i, l)| format!("store.rs:{}: {}", i + 1, l.trim()))
            .collect();
        assert!(
            hits.is_empty(),
            "{needle} still in store.rs:\n{}",
            hits.join("\n")
        );
    }
}

#[test]
fn store_constructors_have_no_profile_default() {
    // No store code may pick a profile by itself: no parse of a literal
    // profile id and no use of the scholar id constant in store.rs
    // production code.
    let text = harness_src("store.rs");
    for needle in [
        concat!("PROFILE_ID", "_SCHOLAR"),
        concat!("parse_profile", "_id("),
        "\"scholar\"",
    ] {
        assert!(!text.contains(needle), "store.rs contains {needle}");
    }
}
