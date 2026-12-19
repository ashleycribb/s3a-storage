//! Prompt 045 acceptance test: there is no default tool registry. Every
//! registry is built for an explicit profile, so no caller can get the
//! scholar literature tools without selecting the scholar profile.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/tool_packs_045_source_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_default_tool_registry_remains() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for sub in ["src", "tests", "examples", "benches"] {
        walk(&crate_dir.join(sub), &mut files);
    }
    assert!(files.len() > 30, "scan found only {} files", files.len());
    let needles = [
        concat!("new", "_default("),
        concat!("impl Default for ", "ToolRegistry"),
        concat!("ToolRegistry::", "default("),
    ];
    let mut hits = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).unwrap();
        for (i, line) in text.lines().enumerate() {
            for needle in needles {
                if line.contains(needle) {
                    hits.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "default registry still used:\n{}",
        hits.join("\n")
    );
}
