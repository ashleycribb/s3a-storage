//! Prompt 042 acceptance test: the old store method names are gone from
//! every Rust source in the workspace. No alias, no forwarding wrapper,
//! no `#[deprecated]` shim, and no caller left on the old name.
//!
//! The two MCP tool *names* (JSON strings served by `tools/list`) are out
//! of scope here; prompt 044 renames them. This test therefore looks only
//! for the method forms `<name>(`, which a string literal does not contain.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type().expect("file type").is_dir() {
            if name == "target" || name.starts_with('.') || name == "node_modules" {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn old_store_method_names_are_gone() {
    // Built with concat! so this file never matches its own needles.
    let needles = [
        concat!("list_academic", "_verbs("),
        concat!("get_researcher", "_timeline("),
    ];
    let mut files = Vec::new();
    rust_files(&workspace_root().join("crates"), &mut files);
    assert!(
        files.len() > 50,
        "walked too few Rust files ({}); wrong root?",
        files.len()
    );
    let mut hits = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).unwrap_or_default();
        for (i, line) in text.lines().enumerate() {
            for n in needles {
                if line.contains(n) {
                    hits.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "old store method names still present (no aliases allowed):\n{}",
        hits.join("\n")
    );
}

#[test]
fn new_store_method_names_are_declared_on_the_trait() {
    let store_rs = workspace_root()
        .join("crates")
        .join("s3a-harness")
        .join("src")
        .join("store.rs");
    let text = fs::read_to_string(&store_rs).expect("read store.rs");
    let trait_start = text.find("pub trait Store").expect("Store trait");
    let trait_body = &text[trait_start..];
    let trait_end = trait_body.find("\n}").expect("end of Store trait");
    let trait_body = &trait_body[..trait_end];
    assert!(trait_body.contains("fn list_verbs("));
    assert!(trait_body.contains("fn get_actor_timeline("));
    // Exactly the four store operations; no extra forwarding method.
    assert_eq!(trait_body.matches("fn ").count(), 4, "{trait_body}");
}
