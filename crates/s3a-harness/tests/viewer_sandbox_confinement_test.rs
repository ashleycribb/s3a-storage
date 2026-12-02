//! Fail-first tests for prompt 031: confine the `file` argument of the s3a-harness
//! MCP viewer tools (and the `ui://viewer` resource) to the sandbox root.
//!
//! These tests compile on current main (after #262, `cc2c1db`) and must fail
//! there: today `s3a_viewer_open`, `s3a_viewer_get_tree`, `s3a_viewer_get_properties`,
//! `s3a_viewer_get_preview`, `s3a_viewer_get_history` and
//! `s3a_viewer_get_approval_status` turn a caller-passed `file` straight into a
//! `PathBuf` and open it, wherever it points. They drive the real
//! `s3a-harness mcp` binary over stdio, so they need no new library API. Do not
//! edit this file after the fail-first commit.
//!
//! Contract checked here (the only thing this prompt changes):
//! * A refusal of a path outside the root is a tool result with `isError: true`
//!   whose text starts with `Sandbox violation:` (the text `SandboxError`'s
//!   `Display` already produces, as `s3a_intake_srs` already returns it). It is
//!   never a JSON-RPC `error` member for `tools/call`. For `resources/read` it is
//!   a JSON-RPC error with code -32602 whose message contains `Sandbox violation`.
//! * Refusal does not depend on whether the outside file exists.
//! * `..` is refused as a path component (either separator), not as a substring.
//! * Relative paths resolve against the sandbox root, not the process cwd.
//! * Symlinks (Unix) and junctions (Windows) that lead outside the root are refused.
//! * Windows-style strings (drive letter, UNC, `\\?\`, device) are refused on
//!   every platform unless they name a file inside the root (Windows only).
//! * Tool names, schemas, descriptions, `initialize`, and `serverInfo.name` do not change.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use s3a_core::HyperTileHeader;
use s3a_engine::TileWriter;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

const PROFILES: [&str; 2] = ["scholar", "maintenance"];

/// The six viewer tools that take a caller-passed `file`.
const FILE_TOOLS: [&str; 6] = [
    "s3a_viewer_open",
    "s3a_viewer_get_tree",
    "s3a_viewer_get_properties",
    "s3a_viewer_get_preview",
    "s3a_viewer_get_history",
    "s3a_viewer_get_approval_status",
];

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

// -----------------------------------------------------------------------------
// Harness
// -----------------------------------------------------------------------------

struct Session {
    status_ok: bool,
    lines: Vec<Value>,
    stderr: String,
}

impl Session {
    fn by_id(&self, id: u64) -> &Value {
        self.lines
            .iter()
            .find(|v| v.get("id").and_then(|i| i.as_u64()) == Some(id))
            .unwrap_or_else(|| {
                panic!(
                    "no response with id {id}; stderr: {}; {} stdout lines",
                    self.stderr,
                    self.lines.len()
                )
            })
    }
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn tool_call(id: u64, name: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

/// Run `s3a-harness mcp --profile <p> --root <root> [extra]` with `cwd` as the
/// process working directory, feed it `requests`, then close stdin.
fn run_in(profile: &str, root: &Path, cwd: &Path, extra: &[&str], requests: &[Value]) -> Session {
    let mut child = Command::new(harness_bin())
        .arg("mcp")
        .args(["--profile", profile, "--root", root.to_str().unwrap()])
        .args(extra)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn s3a-harness");
    let mut stdin = child.stdin.take().expect("child stdin");
    let payload: String = requests
        .iter()
        .map(|r| format!("{}\n", serde_json::to_string(r).unwrap()))
        .collect();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(payload.as_bytes());
    });
    let out = child.wait_with_output().expect("wait for s3a-harness");
    writer.join().expect("stdin writer thread");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    Session {
        status_ok: out.status.success(),
        lines: stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Layout: `<outer>/root` (the sandbox root), `<outer>/outside`,
/// `<outer>/root-evil` (a sibling whose name starts with the root's name),
/// `<outer>/cwd` (the process working directory; holds a decoy).
struct World {
    _outer: TempDir,
    root: PathBuf,
    outside: PathBuf,
    evil: PathBuf,
    cwd: PathBuf,
}

fn raw_tile_archive(path: &Path, tiles: &[(u32, u16, &[u8])]) {
    let mut writer = TileWriter::create(path).expect("create archive");
    for (idx, tile_type, payload) in tiles {
        let mut hdr = HyperTileHeader::new(*idx as u64, *tile_type as u32);
        hdr.record_count = 1;
        hdr.payload_bytes = payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(payload);
        writer
            .write_raw_hyper_tile(&hdr, payload)
            .expect("write tile");
    }
}

fn world() -> World {
    let outer = tempdir().unwrap();
    let base = outer.path().canonicalize().unwrap();
    let root = base.join("root");
    let outside = base.join("outside");
    let evil = base.join("root-evil");
    let cwd = base.join("cwd");
    for d in [&root, &outside, &evil, &cwd] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::create_dir_all(root.join("sub")).unwrap();
    // Distinct real content per file so any wrong read is visible.
    raw_tile_archive(&root.join("alpha.s3a"), &[(0, 9999, b"alpha_payload")]);
    raw_tile_archive(
        &root.join("beta.s3a"),
        &[
            (0, 9999, b"beta_payload_one_with_more_bytes"),
            (1, 9998, b"beta_payload_two"),
        ],
    );
    raw_tile_archive(
        &root.join("sub").join("inside.s3a"),
        &[(0, 9999, b"inside")],
    );
    raw_tile_archive(&root.join("my..file.s3a"), &[(0, 9999, b"dotted_name")]);
    raw_tile_archive(
        &outside.join("real.s3a"),
        &[
            (0, 9999, b"outside_secret_one"),
            (1, 9998, b"outside_secret_two"),
            (2, 9997, b"outside_secret_three"),
        ],
    );
    raw_tile_archive(&evil.join("real.s3a"), &[(0, 9999, b"evil_sibling")]);
    // Decoy with the same name as a root file but different content: a relative
    // `alpha.s3a` must never be read from the process cwd.
    raw_tile_archive(
        &cwd.join("alpha.s3a"),
        &[
            (0, 9999, b"decoy_cwd_payload_much_longer_than_alpha"),
            (1, 9998, b"decoy_two"),
            (2, 9997, b"decoy_three"),
            (3, 9996, b"decoy_four"),
        ],
    );
    World {
        _outer: outer,
        root,
        outside,
        evil,
        cwd,
    }
}

fn s(p: &Path) -> String {
    p.to_str().unwrap().to_string()
}

fn args_for(tool: &str, file: &str) -> Value {
    match tool {
        "s3a_viewer_get_properties" | "s3a_viewer_get_preview" => {
            json!({"file": file, "node_id": "root"})
        }
        _ => json!({"file": file}),
    }
}

/// One session: every `(tool, file)` pair, then a final in-root call that must
/// still work (a refusal must not kill the server). Returns the responses in
/// order, plus the final response.
fn ask(
    profile: &str,
    w: &World,
    extra: &[&str],
    calls: &[(&str, String)],
) -> (Vec<Value>, Value, Session) {
    let mut reqs: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(i, (tool, file))| tool_call(1 + i as u64, tool, args_for(tool, file)))
        .collect();
    let last_id = 1 + calls.len() as u64;
    reqs.push(tool_call(
        last_id,
        "s3a_viewer_get_tree",
        json!({"file": s(&w.root.join("alpha.s3a"))}),
    ));
    let sess = run_in(profile, &w.root, &w.cwd, extra, &reqs);
    assert!(
        sess.status_ok,
        "{profile}: mcp must exit 0 on EOF; stderr: {}",
        sess.stderr
    );
    let out: Vec<Value> = (0..calls.len())
        .map(|i| sess.by_id(1 + i as u64).clone())
        .collect();
    let last = sess.by_id(last_id).clone();
    (out, last, sess)
}

/// `Some(text)` when the response is a tool-level sandbox refusal:
/// `result.isError == true`, no JSON-RPC `error`, text starts with
/// `Sandbox violation:`.
fn sandbox_refusal(resp: &Value) -> Option<String> {
    if resp.get("error").is_some() {
        return None;
    }
    let result = resp.get("result")?;
    if result.get("isError").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let text = result["content"][0]["text"].as_str()?;
    text.starts_with("Sandbox violation:")
        .then(|| text.to_string())
}

fn ok_text(resp: &Value) -> Option<String> {
    let result = resp.get("result")?;
    if result
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return None;
    }
    result["content"][0]["text"].as_str().map(|t| t.to_string())
}

fn assert_all_refused(profile: &str, label: &str, w: &World, files: &[String], extra: &[&str]) {
    let mut calls: Vec<(&str, String)> = Vec::new();
    for f in files {
        for tool in FILE_TOOLS {
            calls.push((tool, f.clone()));
        }
    }
    let (out, last, _sess) = ask(profile, w, extra, &calls);
    for (resp, (tool, file)) in out.iter().zip(calls.iter()) {
        assert!(
            sandbox_refusal(resp).is_some(),
            "{profile} {label}: {tool} with file {file:?} must be refused with a tool result \
             isError=true whose text starts with 'Sandbox violation:'; got: {resp}"
        );
    }
    assert!(
        ok_text(&last).is_some(),
        "{profile} {label}: the server must keep serving in-root files after refusals; got: {last}"
    );
}

// -----------------------------------------------------------------------------
// 1. Absolute path outside the root (the reported hole).
// -----------------------------------------------------------------------------

#[test]
fn case1_every_viewer_tool_refuses_an_absolute_path_outside_the_root() {
    let w = world();
    for p in PROFILES {
        assert_all_refused(p, "abs outside", &w, &[s(&w.outside.join("real.s3a"))], &[]);
    }
}

// -----------------------------------------------------------------------------
// 2. `..` components, either separator, even if the result lands inside.
// -----------------------------------------------------------------------------

#[test]
fn case2_dotdot_components_are_refused_on_every_tool() {
    let w = world();
    let files = vec![
        "../outside/real.s3a".to_string(),
        "..\\outside\\real.s3a".to_string(),
        "./../outside/real.s3a".to_string(),
        "sub/../alpha.s3a".to_string(),
        "sub\\..\\alpha.s3a".to_string(),
        // absolute form that climbs out and comes back to a real outside file
        format!("{}/sub/../../outside/real.s3a", s(&w.root)),
    ];
    for p in PROFILES {
        assert_all_refused(p, "dotdot", &w, &files, &[]);
    }
}

#[test]
fn case3_a_file_name_that_merely_contains_two_dots_is_not_traversal() {
    let w = world();
    for p in PROFILES {
        // Absolute spelling: works on main today and must keep working. (A
        // substring test for ".." would refuse it; a component test must not.)
        let calls = vec![("s3a_viewer_open", s(&w.root.join("my..file.s3a")))];
        let (out, _last, _s) = ask(p, &w, &[], &calls);
        assert!(
            ok_text(&out[0]).is_some(),
            "{p}: `my..file.s3a` is a normal name inside the root and must open; got: {}",
            out[0]
        );
    }
}

// -----------------------------------------------------------------------------
// 3. Sibling whose name starts with the root's name; refusal ignores existence.
// -----------------------------------------------------------------------------

#[test]
fn case4_a_sibling_directory_sharing_the_root_name_prefix_is_outside() {
    let w = world();
    for p in PROFILES {
        assert_all_refused(p, "root-evil", &w, &[s(&w.evil.join("real.s3a"))], &[]);
    }
}

#[test]
fn case5_refusal_does_not_depend_on_whether_the_outside_file_exists() {
    let w = world();
    let existing = s(&w.outside.join("real.s3a"));
    let missing = s(&w.outside.join("no_such_file.s3a"));
    let missing_dir = s(&w.outside.join("no_such_dir").join("x.s3a"));
    for p in PROFILES {
        let calls = vec![
            ("s3a_viewer_open", existing.clone()),
            ("s3a_viewer_open", missing.clone()),
            ("s3a_viewer_open", missing_dir.clone()),
            ("s3a_viewer_get_history", missing.clone()),
        ];
        let (out, _last, _s) = ask(p, &w, &[], &calls);
        let texts: Vec<String> = out
            .iter()
            .map(|r| {
                sandbox_refusal(r).unwrap_or_else(|| {
                    panic!("{p}: outside path must give a Sandbox violation whether or not it exists; got: {r}")
                })
            })
            .collect();
        // No existence oracle: the refusal kind is the same for all four.
        for t in &texts {
            assert!(
                t.contains("outside sandbox root") || t.contains("path traversal"),
                "{p}: refusal must name the sandbox rule, got {t}"
            );
        }
    }
}

#[test]
fn case6_a_missing_file_inside_the_root_is_an_ordinary_error_not_a_sandbox_violation() {
    let w = world();
    for p in PROFILES {
        let calls = vec![
            ("s3a_viewer_open", "no_such_file.s3a".to_string()),
            ("s3a_viewer_open", s(&w.root.join("no_such_file.s3a"))),
        ];
        let (out, _last, _s) = ask(p, &w, &[], &calls);
        for (resp, (_, file)) in out.iter().zip(calls.iter()) {
            assert!(
                sandbox_refusal(resp).is_none() && ok_text(resp).is_none(),
                "{p}: a missing file inside the root must be a normal error, not a sandbox \
                 violation and not a success: {file:?} -> {resp}"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// 4. Windows-style strings are refused on every platform.
// -----------------------------------------------------------------------------

#[test]
fn case7_windows_drive_unc_verbatim_and_device_paths_are_refused() {
    let w = world();
    let files: Vec<String> = [
        "C:\\Windows\\System32\\drivers\\etc\\hosts",
        "c:/Windows/win.ini",
        "C:real.s3a",
        "\\\\server\\share\\x.s3a",
        "\\\\?\\C:\\Windows\\win.ini",
        "\\\\?\\UNC\\server\\share\\x.s3a",
        "\\\\.\\pipe\\x",
        "//server/share/x.s3a",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    for p in PROFILES {
        assert_all_refused(p, "windows-style", &w, &files, &[]);
    }
}

#[test]
fn case8_a_nul_byte_in_the_path_is_refused_and_the_server_survives() {
    let w = world();
    let files = vec!["alpha.s3a\u{0}.png".to_string(), "\u{0}".to_string()];
    for p in PROFILES {
        assert_all_refused(p, "nul", &w, &files, &[]);
    }
}

// -----------------------------------------------------------------------------
// 5. Symlinks and junctions that leave the root.
// -----------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn case9_symlinks_that_lead_outside_the_root_are_refused() {
    use std::os::unix::fs::symlink;
    let w = world();
    symlink(w.outside.join("real.s3a"), w.root.join("link.s3a")).unwrap();
    symlink(&w.outside, w.root.join("linkdir")).unwrap();
    symlink(
        w.root.join("sub").join("..").join("..").join("outside"),
        w.root.join("sneaky"),
    )
    .unwrap();
    let files = vec![
        "link.s3a".to_string(),
        s(&w.root.join("link.s3a")),
        "linkdir/real.s3a".to_string(),
        s(&w.root.join("linkdir").join("real.s3a")),
        "sneaky/real.s3a".to_string(),
    ];
    for p in PROFILES {
        assert_all_refused(p, "symlink escape", &w, &files, &[]);
    }
}

#[cfg(unix)]
#[test]
fn case10_a_symlink_that_stays_inside_the_root_is_still_served() {
    use std::os::unix::fs::symlink;
    let w = world();
    symlink(w.root.join("alpha.s3a"), w.root.join("alias.s3a")).unwrap();
    for p in PROFILES {
        let calls = vec![
            ("s3a_viewer_get_tree", s(&w.root.join("alias.s3a"))),
            ("s3a_viewer_get_tree", s(&w.root.join("alpha.s3a"))),
        ];
        let (out, _last, _s) = ask(p, &w, &[], &calls);
        let via_alias = ok_text(&out[0])
            .unwrap_or_else(|| panic!("{p}: in-root symlink must open: {}", out[0]));
        let direct =
            ok_text(&out[1]).unwrap_or_else(|| panic!("{p}: direct must open: {}", out[1]));
        assert_eq!(
            via_alias, direct,
            "{p}: alias and target are the same archive"
        );
    }
}

#[cfg(windows)]
#[test]
fn case9w_a_junction_that_leads_outside_the_root_is_refused() {
    let w = world();
    let link = w.root.join("jlink");
    let status = Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            link.to_str().unwrap().trim_start_matches("\\\\?\\"),
            w.outside.to_str().unwrap().trim_start_matches("\\\\?\\"),
        ])
        .output()
        .expect("run mklink /J");
    assert!(status.status.success(), "mklink /J failed: {:?}", status);
    let files = vec![
        "jlink\\real.s3a".to_string(),
        "jlink/real.s3a".to_string(),
        s(&link.join("real.s3a")),
    ];
    for p in PROFILES {
        assert_all_refused(p, "junction escape", &w, &files, &[]);
    }
}

#[cfg(windows)]
#[test]
fn case9x_windows_spellings_of_an_outside_path_are_refused_and_of_an_inside_path_served() {
    let w = world();
    let outside = s(&w.outside.join("real.s3a")); // C:\...\outside\real.s3a (or \\?\ form from canonicalize)
    let plain_outside = outside.trim_start_matches("\\\\?\\").to_string();
    let forward_outside = plain_outside.replace('\\', "/");
    let lower_drive_outside = {
        let mut c = plain_outside.chars();
        let first = c.next().unwrap().to_ascii_lowercase();
        format!("{first}{}", c.as_str())
    };
    let verbatim_outside = format!("\\\\?\\{plain_outside}");
    let outside_files = vec![
        plain_outside,
        forward_outside,
        lower_drive_outside,
        verbatim_outside,
    ];
    let inside = s(&w.root.join("alpha.s3a"));
    let plain_inside = inside.trim_start_matches("\\\\?\\").to_string();
    let inside_files = vec![
        plain_inside.clone(),
        plain_inside.replace('\\', "/"),
        format!("\\\\?\\{plain_inside}"),
        {
            let mut c = plain_inside.chars();
            let first = c.next().unwrap().to_ascii_lowercase();
            format!("{first}{}", c.as_str())
        },
    ];
    for p in PROFILES {
        assert_all_refused(p, "windows spellings outside", &w, &outside_files, &[]);
        let calls: Vec<(&str, String)> = inside_files
            .iter()
            .map(|f| ("s3a_viewer_get_tree", f.clone()))
            .collect();
        let (out, _last, _s) = ask(p, &w, &[], &calls);
        for (resp, (_, f)) in out.iter().zip(calls.iter()) {
            assert!(
                ok_text(resp).is_some(),
                "{p}: in-root spelling {f:?} must open; got {resp}"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// 6. Inside the root: absolute and relative both work; relative is root-based;
//    different files give different answers; same bytes inside/outside differ
//    only in the decision.
// -----------------------------------------------------------------------------

#[test]
fn case11_inside_paths_are_served_relative_resolves_against_the_root_not_the_cwd() {
    let w = world();
    for p in PROFILES {
        let mut calls: Vec<(&str, String)> = Vec::new();
        for tool in FILE_TOOLS {
            calls.push((tool, s(&w.root.join("alpha.s3a"))));
        }
        for tool in FILE_TOOLS {
            calls.push((tool, "alpha.s3a".to_string()));
        }
        calls.push(("s3a_viewer_get_tree", s(&w.root.join("beta.s3a"))));
        calls.push(("s3a_viewer_get_tree", "beta.s3a".to_string()));
        calls.push(("s3a_viewer_get_tree", "sub/inside.s3a".to_string()));
        calls.push(("s3a_viewer_get_tree", "./alpha.s3a".to_string()));
        let (out, _last, sess) = ask(p, &w, &[], &calls);
        // The six tools do not all succeed on a raw archive with node "root":
        // only require what they did before: no sandbox refusal anywhere, and
        // absolute and relative spellings of the same file answer identically
        // (except for the echoed path).
        for (resp, (tool, f)) in out.iter().zip(calls.iter()) {
            assert!(
                sandbox_refusal(resp).is_none(),
                "{p}: {tool} {f:?} is inside the root and must not be a sandbox violation: {resp}"
            );
        }
        let tree_abs = ok_text(&out[1]).expect("abs alpha tree");
        let tree_rel = ok_text(&out[7]).expect("relative alpha tree must open from the root");
        assert_eq!(
            tree_abs,
            tree_rel,
            "{p}: relative `alpha.s3a` must be the root's alpha, not the decoy in the cwd ({})",
            w.cwd.display()
        );
        let beta_abs = ok_text(&out[12]).expect("abs beta tree");
        let beta_rel = ok_text(&out[13]).expect("relative beta tree");
        assert_eq!(beta_abs, beta_rel);
        assert_ne!(
            tree_abs, beta_abs,
            "{p}: different archives must give different trees"
        );
        assert!(ok_text(&out[14]).is_some(), "{p}: sub/inside.s3a must open");
        assert_eq!(
            ok_text(&out[15]).as_deref(),
            Some(tree_abs.as_str()),
            "{p}: ./alpha.s3a"
        );
        // viewer_open differs between archives and mentions neither decoy nor outside content.
        let open_a = ok_text(&out[0]).expect("abs alpha open");
        let open_rel = ok_text(&out[6]).expect("relative alpha open");
        assert!(
            open_a.contains("alpha.s3a") && open_rel.contains("alpha.s3a"),
            "{p}: viewer_open must describe alpha.s3a"
        );
        assert!(sess.status_ok);
    }
}

#[test]
fn case12_identical_bytes_inside_the_root_are_served_and_outside_are_refused() {
    let w = world();
    let bytes = std::fs::read(w.root.join("alpha.s3a")).unwrap();
    let twin = w.outside.join("alpha_twin.s3a");
    std::fs::write(&twin, &bytes).unwrap();
    for p in PROFILES {
        let calls = vec![
            ("s3a_viewer_open", s(&w.root.join("alpha.s3a"))),
            ("s3a_viewer_open", s(&twin)),
        ];
        let (out, last, _s) = ask(p, &w, &[], &calls);
        let inside =
            ok_text(&out[0]).unwrap_or_else(|| panic!("{p}: inside must open: {}", out[0]));
        let refused = sandbox_refusal(&out[1]).unwrap_or_else(|| {
            panic!(
                "{p}: byte-identical copy outside must be refused: {}",
                out[1]
            )
        });
        assert_ne!(
            inside, refused,
            "{p}: the decision depends on location only, so the answers differ"
        );
        assert!(ok_text(&last).is_some());
    }
}

#[test]
fn case13_read_only_servers_still_read_inside_and_still_refuse_outside() {
    let w = world();
    let calls = vec![
        ("s3a_viewer_get_tree", s(&w.root.join("alpha.s3a"))),
        ("s3a_viewer_get_tree", s(&w.outside.join("real.s3a"))),
    ];
    for p in PROFILES {
        let (out, _last, _s) = ask(p, &w, &["--read-only"], &calls);
        assert!(
            ok_text(&out[0]).is_some(),
            "{p}: read-only may read inside: {}",
            out[0]
        );
        assert!(
            sandbox_refusal(&out[1]).is_some(),
            "{p}: read-only still refuses outside: {}",
            out[1]
        );
    }
}

// -----------------------------------------------------------------------------
// 7. The `ui://viewer` resource reads a caller-passed path too.
// -----------------------------------------------------------------------------

fn rpc_refusal(resp: &Value) -> bool {
    resp.get("result").is_none()
        && resp["error"]["code"].as_i64() == Some(-32602)
        && resp["error"]["message"]
            .as_str()
            .map(|m| m.contains("Sandbox violation"))
            .unwrap_or(false)
}

#[test]
fn case14_resources_read_ui_viewer_refuses_paths_outside_the_root() {
    let w = world();
    let outside = s(&w.outside.join("real.s3a"));
    let uris = [
        format!("ui://viewer?file={outside}"),
        format!("ui://record-viewer?path={outside}"),
        format!("ui://viewer?file={outside}&theme=dark"),
        "ui://viewer?file=../outside/real.s3a".to_string(),
        "ui://viewer?file=..\\outside\\real.s3a".to_string(),
        format!(
            "ui://viewer?file={}",
            s(&w.outside.join("no_such_file.s3a"))
        ),
        "ui://viewer?file=C:\\Windows\\win.ini".to_string(),
    ];
    for p in PROFILES {
        let mut reqs: Vec<Value> = uris
            .iter()
            .enumerate()
            .map(|(i, u)| request(1 + i as u64, "resources/read", json!({"uri": u})))
            .collect();
        let n = uris.len() as u64;
        reqs.push(request(
            n + 1,
            "resources/read",
            json!({"uri": format!("ui://viewer?file={}", s(&w.root.join("alpha.s3a")))}),
        ));
        reqs.push(request(
            n + 2,
            "resources/read",
            json!({"uri": format!("ui://viewer?file={}", s(&w.root.join("beta.s3a")))}),
        ));
        reqs.push(request(
            n + 3,
            "resources/read",
            json!({"uri": "ui://viewer"}),
        ));
        let sess = run_in(p, &w.root, &w.cwd, &[], &reqs);
        assert!(sess.status_ok, "{p}: {}", sess.stderr);
        for (i, u) in uris.iter().enumerate() {
            let r = sess.by_id(1 + i as u64);
            assert!(
                rpc_refusal(r),
                "{p}: resources/read {u} must be a JSON-RPC -32602 error mentioning 'Sandbox violation'; got {r}"
            );
        }
        let html = |id: u64| -> String {
            sess.by_id(id)["result"]["contents"][0]["text"]
                .as_str()
                .unwrap_or_else(|| {
                    panic!(
                        "{p}: inside resources/read must return html: {}",
                        sess.by_id(id)
                    )
                })
                .to_string()
        };
        let a = html(n + 1);
        let b = html(n + 2);
        assert_ne!(
            a, b,
            "{p}: different archives must render different viewer html"
        );
        assert!(
            !a.contains("outside_secret"),
            "{p}: no outside content in inside html"
        );
        assert!(
            sess.by_id(n + 3)["result"]["contents"][0]["text"].is_string(),
            "{p}: ui://viewer with no file still works"
        );
    }
}

// -----------------------------------------------------------------------------
// 8. Frozen: tool list, schemas, initialize (regression guard; passes on main).
// -----------------------------------------------------------------------------

#[test]
fn case15_tool_names_schemas_and_server_identity_are_frozen() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("029-scholar-mcp-golden.json");
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read frozen golden {}: {e}", path.display())),
    )
    .expect("golden is JSON");
    let w = world();
    let reqs = vec![
        request(1, "initialize", json!({"protocolVersion": "2024-11-05"})),
        request(2, "tools/list", json!({})),
        request(3, "resources/list", json!({})),
    ];
    let sess = run_in("scholar", &w.root, &w.cwd, &[], &reqs);
    assert!(sess.status_ok, "{}", sess.stderr);
    assert_eq!(sess.by_id(1)["result"], golden["initialize"], "initialize");
    let by_name = |v: &Value| -> std::collections::BTreeMap<String, Value> {
        v["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t.clone()))
            .collect()
    };
    assert_eq!(
        by_name(&sess.by_id(2)["result"]),
        by_name(&golden["tools_list"]),
        "tools/list: same 19 names, descriptions and schemas (order is not checked here; 029 owns it)"
    );
    assert_eq!(
        sess.by_id(3)["result"],
        golden["resources_list"],
        "resources/list"
    );
    let stub = run_in("maintenance", &w.root, &w.cwd, &[], &reqs);
    for tool in FILE_TOOLS {
        let got = stub.by_id(2)["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} missing from stub tools/list"))
            .clone();
        let frozen = golden["tools_list"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap()
            .clone();
        assert_eq!(
            got, frozen,
            "{tool}: schema must not change (the `file` property stays optional)"
        );
    }
}
