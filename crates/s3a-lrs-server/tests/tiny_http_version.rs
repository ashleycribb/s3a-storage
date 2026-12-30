//! Verifies the workspace Cargo.lock does not pin a vulnerable tiny_http (< 0.12.2).
//! Fixes RUSTSEC-2026-0729 (CRLF header injection) and RUSTSEC-2026-0730 (Transfer-Encoding handling).

use std::path::Path;

const MIN_TINY_HTTP: (u64, u64, u64) = (0, 12, 2);

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    major: u64,
    minor: u64,
    patch: u64,
    has_prerelease: bool,
}

fn parse_version(raw: &str) -> Result<ParsedVersion, String> {
    let without_build = raw.split('+').next().unwrap_or(raw);
    let (core, has_prerelease) = match without_build.split_once('-') {
        Some((c, _pre)) => (c, true),
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .ok_or_else(|| format!("missing major version in '{raw}'"))?
        .parse::<u64>()
        .map_err(|e| format!("invalid major version in '{raw}': {e}"))?;
    let minor = parts
        .next()
        .ok_or_else(|| format!("missing minor version in '{raw}'"))?
        .parse::<u64>()
        .map_err(|e| format!("invalid minor version in '{raw}': {e}"))?;
    let patch = parts
        .next()
        .ok_or_else(|| format!("missing patch version in '{raw}'"))?
        .parse::<u64>()
        .map_err(|e| format!("invalid patch version in '{raw}': {e}"))?;
    if parts.next().is_some() {
        return Err(format!("unexpected extra version segment in '{raw}'"));
    }
    Ok(ParsedVersion {
        major,
        minor,
        patch,
        has_prerelease,
    })
}

fn is_tiny_http_version_allowed(raw: &str) -> Result<bool, String> {
    let v = parse_version(raw)?;
    let tuple = (v.major, v.minor, v.patch);
    if tuple > MIN_TINY_HTTP {
        return Ok(true);
    }
    if tuple < MIN_TINY_HTTP {
        return Ok(false);
    }
    Ok(!v.has_prerelease)
}

fn parse_quoted_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_tiny_http_versions(lockfile_text: &str) -> Result<Vec<String>, String> {
    let mut versions = Vec::new();
    let mut in_package = false;
    let mut pkg_name: Option<String> = None;
    let mut pkg_version: Option<String> = None;

    let flush = |name: &mut Option<String>,
                 version: &mut Option<String>,
                 out: &mut Vec<String>|
     -> Result<(), String> {
        if name.as_deref() == Some("tiny_http") {
            let v = version
                .take()
                .ok_or_else(|| "tiny_http package entry is missing a version field".to_string())?;
            out.push(v);
        } else {
            version.take();
        }
        name.take();
        Ok(())
    };

    for raw_line in lockfile_text.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            if in_package {
                flush(&mut pkg_name, &mut pkg_version, &mut versions)?;
            }
            in_package = true;
            continue;
        }
        if !in_package {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut pkg_name, &mut pkg_version, &mut versions)?;
            in_package = false;
            continue;
        }
        if let Some(name) = parse_quoted_value(line, "name") {
            pkg_name = Some(name);
        } else if let Some(version) = parse_quoted_value(line, "version") {
            pkg_version = Some(version);
        }
    }
    if in_package {
        flush(&mut pkg_name, &mut pkg_version, &mut versions)?;
    }
    Ok(versions)
}

fn validate_lockfile_tiny_http(lockfile_text: &str) -> Result<Vec<String>, String> {
    let versions = extract_tiny_http_versions(lockfile_text)?;
    if versions.is_empty() {
        return Err("no tiny_http package entry found in Cargo.lock".to_string());
    }
    let mut failing = Vec::new();
    for version in &versions {
        if !is_tiny_http_version_allowed(version)? {
            failing.push(version.clone());
        }
    }
    if !failing.is_empty() {
        return Err(format!(
            "vulnerable tiny_http version(s) in Cargo.lock (must be >= 0.12.2): {}",
            failing.join(", ")
        ));
    }
    Ok(versions)
}

#[test]
fn workspace_cargo_lock_pins_safe_tiny_http_version() {
    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("Cargo.lock");
    let text = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", lock_path.display()));
    let versions = validate_lockfile_tiny_http(&text)
        .unwrap_or_else(|e| panic!("Cargo.lock tiny_http check failed: {e}"));
    assert!(
        !versions.is_empty(),
        "expected at least one tiny_http entry in {}",
        lock_path.display()
    );
}

#[test]
fn version_parser_accepts_safe_and_rejects_vulnerable_versions() {
    for allowed in [
        "0.12.2",
        "0.12.3",
        "0.12.10",
        "0.13.0",
        "1.0.0",
        "0.12.2+build.1",
    ] {
        assert_eq!(
            is_tiny_http_version_allowed(allowed),
            Ok(true),
            "expected {allowed} to be accepted"
        );
    }
    for rejected in [
        "0.12.0",
        "0.12.1",
        "0.11.9",
        "0.0.1",
        "0.12.2-rc.1",
        "0.12.2-alpha",
    ] {
        assert_eq!(
            is_tiny_http_version_allowed(rejected),
            Ok(false),
            "expected {rejected} to be rejected"
        );
    }
    for malformed in ["", "0.12", "0.12.x", "0.12.2.1"] {
        assert!(
            is_tiny_http_version_allowed(malformed).is_err(),
            "expected {malformed} to fail parsing"
        );
    }
}

#[test]
fn lockfile_parser_rejects_missing_and_mixed_vulnerable_entries() {
    let missing = r#"
[[package]]
name = "serde"
version = "1.0.0"
"#;
    let err = validate_lockfile_tiny_http(missing).expect_err("missing tiny_http must fail");
    assert!(
        err.contains("no tiny_http package entry"),
        "unexpected error: {err}"
    );

    let mixed = r#"
[[package]]
name = "tiny_http"
version = "0.12.2"

[[package]]
name = "tiny_http"
version = "0.12.0"
"#;
    let err = validate_lockfile_tiny_http(mixed).expect_err("mixed lockfile with 0.12.0 must fail");
    assert!(err.contains("0.12.0"), "unexpected error: {err}");

    let no_version = r#"
[[package]]
name = "tiny_http"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;
    let err = validate_lockfile_tiny_http(no_version).expect_err("entry without version must fail");
    assert!(err.contains("missing a version"), "unexpected error: {err}");

    let ok_single = r#"
[[package]]
name = "tiny_http"
version = "0.12.2"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;
    assert_eq!(
        validate_lockfile_tiny_http(ok_single),
        Ok(vec!["0.12.2".to_string()])
    );
}
