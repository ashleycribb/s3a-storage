//! Prompt 039: lock the meaning of the two existing test files that `cargo fmt`
//! will reformat. Whitespace, comments and trailing commas may change; test
//! names, assertion counts and the rustfmt-stable token stream must not.

use sha2::{Digest, Sha256};
use std::path::PathBuf;

const FILES: [FileLock; 2] = [
    FileLock {
        rel: "crates/s3a-cli/tests/folder_pack_extract.rs",
        tests: &[
            "test_pack_extract_round_trips_tree",
            "test_symlink_is_stored_as_link_not_followed",
            "test_path_traversal_fails_closed",
            "test_extract_refuses_to_overwrite",
            "test_pack_extract_seal_verify",
            "test_empty_tree_and_empty_dir_only",
        ],
        asserts: 42,
        token_sha256: "614ab16620774bdc004b77a9e0c8a7b0c64fed0d3d635cb993472d5dbdcf1650",
    },
    FileLock {
        rel: "crates/s3a-pack-scholar/tests/scholar_schema_contract.rs",
        tests: &["scholar_pack_v1_schema_matches_rust_layouts"],
        asserts: 17,
        token_sha256: "0c685cc8003ec3e963dd6b4fdbbed2031d62d36f3eafdf1bb336ed344dcdbcd5",
    },
];

struct FileLock {
    rel: &'static str,
    tests: &'static [&'static str],
    asserts: usize,
    token_sha256: &'static str,
}

fn repo_file(rel: &str) -> String {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    for part in rel.split('/') {
        p.push(part);
    }
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {}", p.display(), e))
}

fn hex_lower(bytes: &[u8]) -> String {
    const H: &[u8] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 0xf) as usize] as char);
    }
    s
}

fn fingerprint(toks: &[String]) -> String {
    let mut h = Sha256::new();
    for t in toks {
        h.update((t.len() as u64).to_le_bytes());
        h.update(t.as_bytes());
    }
    hex_lower(&h.finalize())
}

fn tokenize(src: &str) -> Vec<String> {
    let b: Vec<char> = src.chars().collect();
    let n = b.len();
    let mut i = 0;
    let mut out: Vec<String> = Vec::new();
    let starts_ident = |c: char| c.is_ascii_alphabetic() || c == '_';
    let cont_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';

    while i < n {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < n && b[i + 1] == '/' {
            i += 2;
            while i < n && b[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && b[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }

        // byte / raw / ordinary strings: b"…"  r"…"  r#"…"#  br#"…"#  br##"…"##
        let mut k = i;
        let mut is_byte = false;
        if k < n && b[k] == 'b' {
            is_byte = true;
            k += 1;
        }
        if k < n && b[k] == 'r' {
            let mut h = k + 1;
            let mut hashes = 0;
            while h < n && b[h] == '#' {
                hashes += 1;
                h += 1;
            }
            if h < n && b[h] == '"' {
                h += 1;
                let close: Vec<char> = std::iter::once('"')
                    .chain(std::iter::repeat('#').take(hashes))
                    .collect();
                while h + close.len() <= n && b[h..h + close.len()] != close[..] {
                    h += 1;
                }
                h = (h + close.len()).min(n);
                out.push(b[i..h].iter().collect());
                i = h;
                continue;
            }
        }
        if k < n && b[k] == '"' && (is_byte || !starts_ident(c)) {
            // ordinary or byte string (b already consumed into k)
            let mut j = k + 1;
            while j < n {
                if b[j] == '\\' && j + 1 < n {
                    j += 2;
                    continue;
                }
                if b[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(b[i..j].iter().collect());
            i = j;
            continue;
        }
        // " starts a string when we did not take the raw/byte path
        if c == '"' {
            let mut j = i + 1;
            while j < n {
                if b[j] == '\\' && j + 1 < n {
                    j += 2;
                    continue;
                }
                if b[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(b[i..j].iter().collect());
            i = j;
            continue;
        }

        // byte char b'x' or char 'x' / lifetime 'a / '_
        let mut p = i;
        if p < n && b[p] == 'b' && p + 1 < n && b[p + 1] == '\'' {
            p += 1;
        }
        if p < n && b[p] == '\'' {
            let q = p + 1;
            if q < n && b[q] == '\\' {
                // char with escape: '\n'  '\x41'  '\u{0}'
                let mut j = q + 1;
                while j < n && b[j] != '\'' {
                    j += 1;
                }
                if j < n {
                    j += 1;
                }
                out.push(b[i..j].iter().collect());
                i = j;
                continue;
            }
            if q < n && (starts_ident(b[q]) || b[q] == '_') {
                let mut j = q + 1;
                while j < n && cont_ident(b[j]) {
                    j += 1;
                }
                // 'x' is a char literal; 'a or 'ab or '_ is a lifetime
                if j == q + 1 && j < n && b[j] == '\'' {
                    j += 1;
                    out.push(b[i..j].iter().collect());
                    i = j;
                    continue;
                }
                out.push(b[i..j].iter().collect());
                i = j;
                continue;
            }
        }

        if starts_ident(c) || (c == 'r') {
            // r#ident raw identifier
            if c == 'r' && i + 1 < n && b[i + 1] == '#' && i + 2 < n && starts_ident(b[i + 2]) {
                let mut j = i + 3;
                while j < n && cont_ident(b[j]) {
                    j += 1;
                }
                out.push(b[i..j].iter().collect());
                i = j;
                continue;
            }
            let mut j = i + 1;
            while j < n && cont_ident(b[j]) {
                j += 1;
            }
            out.push(b[i..j].iter().collect());
            i = j;
            continue;
        }

        if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == '_' || b[j] == '.') {
                j += 1;
            }
            out.push(b[i..j].iter().collect());
            i = j;
            continue;
        }

        out.push(c.to_string());
        i += 1;
    }

    // Drop trailing commas (a comma immediately before ) ] }) so rustfmt
    // wrapping a call and adding a trailing comma does not change the stream.
    let mut stable = Vec::with_capacity(out.len());
    let mut idx = 0;
    while idx < out.len() {
        if out[idx] == ","
            && idx + 1 < out.len()
            && matches!(out[idx + 1].as_str(), ")" | "]" | "}")
        {
            idx += 1;
            continue;
        }
        stable.push(out[idx].clone());
        idx += 1;
    }
    stable
}

fn test_names(toks: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while i + 4 < toks.len() {
        if toks[i] == "#" && toks[i + 1] == "[" && toks[i + 2] == "test" && toks[i + 3] == "]" {
            let mut j = i + 4;
            while j + 1 < toks.len() && toks[j] == "#" && toks[j + 1] == "[" {
                j += 2;
                while j < toks.len() && toks[j] != "]" {
                    j += 1;
                }
                if j < toks.len() {
                    j += 1;
                }
            }
            if j + 1 < toks.len() && toks[j] == "fn" {
                names.push(toks[j + 1].clone());
            }
        }
        i += 1;
    }
    names
}

fn assert_count(toks: &[String]) -> usize {
    let mut n = 0;
    for w in toks.windows(2) {
        if w[0].starts_with("assert") && w[1] == "!" {
            n += 1;
        }
    }
    n
}

#[test]
fn locked_test_files_keep_their_token_stream_and_assertions() {
    for f in FILES {
        let src = repo_file(f.rel);
        let toks = tokenize(&src);
        let names = test_names(&toks);
        let asserts = assert_count(&toks);
        let fp = fingerprint(&toks);
        assert_eq!(
            names, f.tests,
            "{}: test function names changed (formatting must not add, remove or rename tests)",
            f.rel
        );
        assert_eq!(
            asserts, f.asserts,
            "{}: assertion count changed (was {}, now {})",
            f.rel, f.asserts, asserts
        );
        assert_eq!(
            fp, f.token_sha256,
            "{}: rustfmt-stable token fingerprint changed (expected {}, got {}). \
             A semantic edit (identifier, literal, operator) is not allowed; formatting only.",
            f.rel, f.token_sha256, fp
        );
    }
}
