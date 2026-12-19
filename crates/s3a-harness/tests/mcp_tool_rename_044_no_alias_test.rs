//! Prompt 044 acceptance test: the two old scholar MCP tool names, and the
//! Rust argument types named after them, are gone from the workspace source,
//! fixtures and current docs. No alias entry, no second match arm, no
//! forwarding shim. `CHANGELOG.md` files are history and are not scanned.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/mcp_tool_rename_044_no_alias_test.rs`.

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
                Some("rs" | "json" | "md" | "toml")
            )
        {
            out.push(p);
        }
    }
}

#[test]
fn old_tool_names_are_gone() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("docs"), &mut files);
    files.push(root.join("README.md"));
    assert!(files.len() > 100, "scan found only {} files", files.len());
    let needles = [
        concat!("list_academic", "_verbs"),
        concat!("get_researcher", "_timeline"),
        concat!("ListAcademic", "VerbsArgs"),
        concat!("GetResearcher", "TimelineArgs"),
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
        "old names still present:\n{}",
        hits.join("\n")
    );
}
