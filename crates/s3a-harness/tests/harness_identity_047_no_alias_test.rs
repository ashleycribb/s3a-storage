//! Prompt 047 acceptance test: the old harness identity strings are gone
//! from workspace source, tests, fixtures, configs and current docs. No
//! alias server name, no fallback db file name. `CHANGELOG.md` files are
//! history and are not scanned.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name == "target" || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            walk(&p, out);
        } else if name != "CHANGELOG.md"
            && matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("rs" | "json" | "md" | "toml" | "yml" | "yaml" | "ps1" | "sh")
            )
        {
            out.push(p);
        }
    }
}

#[test]
fn old_identity_strings_are_gone() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("docs"), &mut files);
    walk(&root.join(".github"), &mut files);
    files.push(root.join("README.md"));
    assert!(files.len() > 100, "scan found only {} files", files.len());
    let needles = [
        concat!("s3a-academic", "-harness"),
        concat!("scholar", "_lab.s3a"),
        concat!("Publishable research", "-agent harness"),
    ];
    let mut hits = Vec::new();
    for f in &files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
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
        "old identity still present:\n{}",
        hits.join("\n")
    );
}
