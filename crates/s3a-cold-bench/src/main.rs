//! CLI for NA-20 cold-reader point-lookup benchmark (`s3a-cold-bench`).
//!
//! Subcommands:
//! - `lookup`: child-process single-trial lookup entrypoint (emits one JSON `LookupResult`).
//! - `bench`: generates deterministic fixtures at 3 scales (100 / 10,000 / 100,000 records),
//!   spawns fresh cold processes for every trial, runs labeled warm comparison & baselines,
//!   and emits versioned JSON receipt + generated Markdown report.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use s3a_cold_bench::{
    compute_percentiles, generate_fixture, lookup_full_unpack, lookup_jsonl_scan, lookup_s3a,
    render_markdown_report, ArchiveLayout, BenchConfigEntry, BenchReceipt, CacheStateReport,
    FixtureInfo, FixtureOptions, LookupKey, LookupOutcome, LookupResult, MachineInfo,
    PercentileSummary, RECEIPT_SCHEMA, RECEIPT_SCHEMA_VERSION,
};

fn parse_flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn run_lookup_cmd(args: &[String]) -> Result<(), String> {
    let archive = PathBuf::from(parse_flag(args, "--archive").ok_or("missing --archive")?);
    let mode_s = parse_flag(args, "--mode").ok_or("missing --mode")?;
    let by = parse_flag(args, "--by").ok_or("missing --by")?;
    let target = parse_flag(args, "--target").ok_or("missing --target")?;
    let verify = !args.iter().any(|a| a == "--no-verify");

    let key = match by.as_str() {
        "key" => LookupKey::PaperId(target.parse::<u64>().map_err(|e| e.to_string())?),
        "doi" => LookupKey::Doi(target),
        other => return Err(format!("unknown --by value: {other}")),
    };

    let res = match mode_s.as_str() {
        "local_file" | "range_sim" => lookup_s3a(&archive, &key, verify),
        "full_unpack" => lookup_full_unpack(&archive, &key, verify),
        "jsonl_scan" => lookup_jsonl_scan(&archive, &key),
        other => return Err(format!("unknown --mode value: {other}")),
    }
    .map_err(|e| e.to_string())?;

    println!(
        "{}",
        serde_json::to_string(&res).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn probe_cpu_model() -> String {
    #[cfg(unix)]
    {
        fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("model name"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|v| v.trim().to_string())
            })
            .unwrap_or_else(|| "unknown".to_string())
    }
    #[cfg(not(unix))]
    {
        "unknown".to_string()
    }
}

fn probe_filesystem() -> String {
    #[cfg(unix)]
    {
        Command::new("df")
            .args(["-T", "."])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                s.lines()
                    .nth(1)
                    .and_then(|l| l.split_whitespace().nth(1))
                    .map(|v| v.to_string())
            })
            .unwrap_or_else(|| "unknown".to_string())
    }
    #[cfg(not(unix))]
    {
        "unknown".to_string()
    }
}

fn probe_machine_info() -> MachineInfo {
    let cpu_model = probe_cpu_model();

    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);

    let filesystem = probe_filesystem();

    let rustc_version = Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            Command::new("rustc")
                .env("RUSTUP_TOOLCHAIN", "stable")
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "unknown".to_string());

    let build_profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
    .to_string();

    MachineInfo {
        os: env::consts::OS.to_string(),
        arch: env::consts::ARCH.to_string(),
        cpu_model,
        cpu_cores,
        filesystem,
        storage_note: "virtualized devbox volume (underlying NVMe/SSD model unknown)".to_string(),
        build_profile,
        rustc_version,
    }
}

fn probe_cache_state() -> CacheStateReport {
    #[cfg(unix)]
    {
        let writable = fs::OpenOptions::new()
            .write(true)
            .open("/proc/sys/vm/drop_caches")
            .is_ok();
        if writable {
            CacheStateReport {
                label: "cold process, drop_caches writable (not invoked automatically)".to_string(),
                drop_caches_available: true,
                note: "fresh OS process per trial; benchmark leaves host cache untouched"
                    .to_string(),
            }
        } else {
            CacheStateReport {
                label: "cold process, warm-or-unknown OS cache".to_string(),
                drop_caches_available: false,
                note: "/proc/sys/vm/drop_caches is not writable by non-root; each cold trial spawns a fresh OS process".to_string(),
            }
        }
    }
    #[cfg(not(unix))]
    {
        CacheStateReport {
            label: "cold process, warm-or-unknown OS cache".to_string(),
            drop_caches_available: false,
            note: "OS page-cache drop is unavailable on this platform; each cold trial spawns a fresh OS process".to_string(),
        }
    }
}

fn utc_iso8601_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = tod / 3_600;
    let min = (tod % 3_600) / 60;
    let sec = tod % 60;
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    utc_iso8601_from_unix(secs)
}

struct TrialSpec<'a> {
    name: &'a str,
    category: &'a str,
    layout: &'a str,
    access_path: &'a str,
    lookup_by: &'a str,
    position: &'a str,
    verify: bool,
    archive: &'a Path,
    target: &'a str,
    expected_outcome: LookupOutcome,
    record_count: usize,
    trials: usize,
    note: &'a str,
}

fn run_cold_trials(exe: &Path, spec: &TrialSpec<'_>) -> Result<BenchConfigEntry, String> {
    let mut wall_samples = Vec::with_capacity(spec.trials);
    let mut internal_samples = Vec::with_capacity(spec.trials);
    let mut open_samples = Vec::with_capacity(spec.trials);
    let mut skip_samples = Vec::with_capacity(spec.trials);
    let mut extract_samples = Vec::with_capacity(spec.trials);
    let mut verify_samples = Vec::with_capacity(spec.trials);
    let mut failed_trials = 0usize;
    let mut last_res: Option<LookupResult> = None;

    for _ in 0..spec.trials {
        let mut cmd = Command::new(exe);
        cmd.args([
            "lookup",
            "--archive",
            &spec.archive.to_string_lossy(),
            "--mode",
            spec.access_path,
            "--by",
            spec.lookup_by,
            "--target",
            spec.target,
        ]);
        if !spec.verify {
            cmd.arg("--no-verify");
        }
        let t0 = Instant::now();
        let output = cmd.output().map_err(|e| format!("spawn child: {e}"))?;
        let wall_us = t0.elapsed().as_micros() as u64;
        wall_samples.push(wall_us);

        if !output.status.success() {
            failed_trials += 1;
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let res: LookupResult = match serde_json::from_str(stdout.trim()) {
            Ok(r) => r,
            Err(_) => {
                failed_trials += 1;
                continue;
            }
        };
        if !res.ok || res.outcome != spec.expected_outcome {
            failed_trials += 1;
        }
        internal_samples.push(res.internal_total_us);
        open_samples.push(res.open_us);
        skip_samples.push(res.skip_us);
        extract_samples.push(res.extract_us);
        verify_samples.push(res.verify_us);
        last_res = Some(res);
    }

    let sample = last_res.ok_or_else(|| format!("all trials failed for {}", spec.name))?;
    let zero_p = PercentileSummary {
        trials: 0,
        min_us: 0,
        median_us: 0,
        p90_us: 0,
        p99_us: 0,
        max_us: 0,
    };

    Ok(BenchConfigEntry {
        name: spec.name.to_string(),
        category: spec.category.to_string(),
        layout: spec.layout.to_string(),
        access_path: spec.access_path.to_string(),
        lookup_by: spec.lookup_by.to_string(),
        position: spec.position.to_string(),
        verify: spec.verify,
        cache_mode: "cold_process_unknown_os_cache".to_string(),
        record_count: spec.record_count,
        archive_bytes: sample.archive_bytes,
        trials: spec.trials,
        failed_trials,
        bytes_read: sample.bytes_read,
        range_requests: sample.range_requests,
        slabs_total: sample.slabs_total,
        slabs_touched: sample.slabs_touched,
        slabs_skipped: sample.slabs_skipped,
        wall_process_us: compute_percentiles(&wall_samples).unwrap_or_else(|| zero_p.clone()),
        internal_total_us: compute_percentiles(&internal_samples).unwrap_or_else(|| zero_p.clone()),
        open_us: compute_percentiles(&open_samples),
        skip_us: compute_percentiles(&skip_samples),
        extract_us: compute_percentiles(&extract_samples),
        verify_us: compute_percentiles(&verify_samples),
        note: spec.note.to_string(),
    })
}

fn run_warm_trials(
    name: &str,
    layout: &str,
    fx: &FixtureInfo,
    record_count: usize,
    trials: usize,
) -> Result<BenchConfigEntry, String> {
    let key = LookupKey::PaperId(fx.middle_record.0);
    // Prime once, then repeat in-process to illustrate warm buffer-cache world.
    let _ = lookup_s3a(&fx.archive_path, &key, true).map_err(|e| e.to_string())?;
    let mut internal_samples = Vec::with_capacity(trials);
    let mut open_samples = Vec::with_capacity(trials);
    let mut skip_samples = Vec::with_capacity(trials);
    let mut extract_samples = Vec::with_capacity(trials);
    let mut verify_samples = Vec::with_capacity(trials);
    let mut failed_trials = 0usize;
    let mut last_res = None;

    for _ in 0..trials {
        let res = lookup_s3a(&fx.archive_path, &key, true).map_err(|e| e.to_string())?;
        if !res.ok || res.outcome != LookupOutcome::Found {
            failed_trials += 1;
        }
        internal_samples.push(res.internal_total_us);
        open_samples.push(res.open_us);
        skip_samples.push(res.skip_us);
        extract_samples.push(res.extract_us);
        verify_samples.push(res.verify_us);
        last_res = Some(res);
    }
    let sample = last_res.ok_or("no warm samples")?;
    let internal_p = compute_percentiles(&internal_samples).unwrap();
    Ok(BenchConfigEntry {
        name: name.to_string(),
        category: "s3a_warm".to_string(),
        layout: layout.to_string(),
        access_path: "local_file".to_string(),
        lookup_by: "key".to_string(),
        position: "middle".to_string(),
        verify: true,
        cache_mode: "warm_in_process".to_string(),
        record_count,
        archive_bytes: sample.archive_bytes,
        trials,
        failed_trials,
        bytes_read: sample.bytes_read,
        range_requests: sample.range_requests,
        slabs_total: sample.slabs_total,
        slabs_touched: sample.slabs_touched,
        slabs_skipped: sample.slabs_skipped,
        wall_process_us: internal_p.clone(),
        internal_total_us: internal_p,
        open_us: compute_percentiles(&open_samples),
        skip_us: compute_percentiles(&skip_samples),
        extract_us: compute_percentiles(&extract_samples),
        verify_us: compute_percentiles(&verify_samples),
        note: "same-process repeated lookup (warm contrast, not cold-process headline)".to_string(),
    })
}

fn find_sqlite_bin(explicit: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        let pb = PathBuf::from(p);
        return pb.exists().then_some(pb);
    }
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        for name in ["sqlite3", "sqlite3.exe"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn build_sqlite_db(sqlite_bin: &Path, jsonl_path: &Path, db_path: &Path) -> Result<(), String> {
    let _ = fs::remove_file(db_path);
    let sql_path = db_path.with_extension("sql");
    let raw = fs::read_to_string(jsonl_path).map_err(|e| e.to_string())?;
    let mut sql = String::from(
        "CREATE TABLE papers (paper_id INTEGER PRIMARY KEY, doi TEXT NOT NULL, doi_hash INTEGER NOT NULL, content_sha256 TEXT NOT NULL, fetched_at INTEGER NOT NULL, withheld INTEGER NOT NULL);\nBEGIN;\n",
    );
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let pid = v["paper_id"].as_u64().unwrap();
        let doi = v["doi"].as_str().unwrap().replace('\'', "''");
        let doi_hash = v["doi_hash"].as_u64().unwrap() as i64;
        let sha = v["content_sha256"].as_str().unwrap();
        let ts = v["fetched_at"].as_u64().unwrap();
        let withheld = if v["withheld"].as_bool().unwrap() {
            1
        } else {
            0
        };
        sql.push_str(&format!(
            "INSERT INTO papers VALUES ({pid}, '{doi}', {doi_hash}, '{sha}', {ts}, {withheld});\n"
        ));
    }
    sql.push_str("COMMIT;\nCREATE INDEX idx_papers_doi ON papers(doi);\n");
    fs::write(&sql_path, sql).map_err(|e| e.to_string())?;

    let status = Command::new(sqlite_bin)
        .arg(db_path)
        .stdin(fs::File::open(&sql_path).map_err(|e| e.to_string())?)
        .status()
        .map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&sql_path);
    if !status.success() {
        return Err("sqlite3 DB import failed".to_string());
    }
    Ok(())
}

fn run_sqlite_cold_trials(
    sqlite_bin: &Path,
    db_path: &Path,
    record_count: usize,
    target_key: u64,
    trials: usize,
) -> Result<BenchConfigEntry, String> {
    let db_bytes = fs::metadata(db_path).map_err(|e| e.to_string())?.len();
    let query = format!("SELECT paper_id, withheld FROM papers WHERE paper_id = {target_key};");
    let mut wall_samples = Vec::with_capacity(trials);
    let mut failed_trials = 0usize;

    for _ in 0..trials {
        let t0 = Instant::now();
        let out = Command::new(sqlite_bin)
            .args([db_path.to_string_lossy().as_ref(), &query])
            .output()
            .map_err(|e| e.to_string())?;
        wall_samples.push(t0.elapsed().as_micros() as u64);
        let stdout = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || !stdout.contains(&target_key.to_string()) {
            failed_trials += 1;
        }
    }
    let wall = compute_percentiles(&wall_samples).unwrap();
    Ok(BenchConfigEntry {
        name: format!("baseline_sqlite_key_mid_{record_count}"),
        category: "baseline".to_string(),
        layout: "sqlite_indexed".to_string(),
        access_path: "local_file".to_string(),
        lookup_by: "key".to_string(),
        position: "middle".to_string(),
        verify: false,
        cache_mode: "cold_process_unknown_os_cache".to_string(),
        record_count,
        archive_bytes: db_bytes,
        trials,
        failed_trials,
        bytes_read: 0,
        range_requests: 0,
        slabs_total: 0,
        slabs_touched: 0,
        slabs_skipped: 0,
        wall_process_us: wall.clone(),
        internal_total_us: wall,
        open_us: None,
        skip_us: None,
        extract_us: None,
        verify_us: None,
        note: "native sqlite3 CLI subprocess (zero new Cargo deps); internal bytes/pages not exposed by CLI".to_string(),
    })
}

fn run_bench_cmd(args: &[String]) -> Result<(), String> {
    let trials = parse_flag(args, "--trials")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(15);
    let out_json = PathBuf::from(
        parse_flag(args, "--out-json")
            .unwrap_or_else(|| "reports/na-20-cold-reader-receipt.json".to_string()),
    );
    let out_md = PathBuf::from(
        parse_flag(args, "--out-md")
            .unwrap_or_else(|| "docs/benchmarks/NA-20-cold-reader.md".to_string()),
    );
    let sqlite_flag = parse_flag(args, "--sqlite-bin");
    let sqlite_bin = find_sqlite_bin(sqlite_flag.as_deref());

    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let temp_root = env::temp_dir().join(format!("s3a_na20_bench_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_root);
    fs::create_dir_all(&temp_root).map_err(|e| e.to_string())?;

    let mut entries = Vec::new();
    let scales = [
        (100usize, 10usize),
        (10_000usize, 100usize),
        (100_000usize, 500usize),
    ];
    let seed = 0x53A_2026u64;

    // 1. Scale axis (packed_sealed_v2, key, middle, range_sim) + baselines at every scale.
    for &(count, per_tile) in &scales {
        let dir = temp_root.join(format!("scale_{count}"));
        let fx = generate_fixture(
            &dir,
            &FixtureOptions {
                seed,
                record_count: count,
                records_per_tile: per_tile,
                layout: ArchiveLayout::PackedSealedV2,
            },
        )
        .map_err(|e| e.to_string())?;

        let mid_key = fx.middle_record.0.to_string();
        entries.push(run_cold_trials(
            &exe,
            &TrialSpec {
                name: &format!("s3a_packed_sealed_v2_key_mid_{count}"),
                category: "s3a",
                layout: "packed_sealed_v2",
                access_path: "range_sim",
                lookup_by: "key",
                position: "middle",
                verify: true,
                archive: &fx.archive_path,
                target: &mid_key,
                expected_outcome: LookupOutcome::Found,
                record_count: count,
                trials,
                note: "range_sim counts logical byte-range requests/bytes, not network latency",
            },
        )?);

        entries.push(run_cold_trials(
            &exe,
            &TrialSpec {
                name: &format!("s3a_packed_sealed_v2_doi_mid_{count}"),
                category: "s3a",
                layout: "packed_sealed_v2",
                access_path: "range_sim",
                lookup_by: "doi",
                position: "middle",
                verify: true,
                archive: &fx.archive_path,
                target: &fx.middle_record.1,
                expected_outcome: LookupOutcome::Found,
                record_count: count,
                trials,
                note: "DOI lookup skips slabs via 960-bit blocked-Bloom filter after reading 512B tile headers",
            },
        )?);

        entries.push(run_cold_trials(
            &exe,
            &TrialSpec {
                name: &format!("baseline_full_unpack_key_mid_{count}"),
                category: "baseline",
                layout: "packed_sealed_v2",
                access_path: "full_unpack",
                lookup_by: "key",
                position: "middle",
                verify: true,
                archive: &fx.archive_path,
                target: &mid_key,
                expected_outcome: LookupOutcome::Found,
                record_count: count,
                trials,
                note: "full-archive read baseline (copying world)",
            },
        )?);

        entries.push(run_cold_trials(
            &exe,
            &TrialSpec {
                name: &format!("baseline_jsonl_scan_key_mid_{count}"),
                category: "baseline",
                layout: "jsonl",
                access_path: "jsonl_scan",
                lookup_by: "key",
                position: "middle",
                verify: false,
                archive: &fx.jsonl_path,
                target: &mid_key,
                expected_outcome: LookupOutcome::Found,
                record_count: count,
                trials,
                note: "linear JSONL scan baseline (no-format world)",
            },
        )?);

        if let Some(ref sq) = sqlite_bin {
            let db_path = dir.join(format!("papers_{count}.sqlite"));
            build_sqlite_db(sq, &fx.jsonl_path, &db_path)?;
            entries.push(run_sqlite_cold_trials(
                sq,
                &db_path,
                count,
                fx.middle_record.0,
                trials,
            )?);
        }

        // Extra axes at the middle scale (10,000 records) one variable at a time.
        if count == 10_000 {
            let first_key = fx.first_record.0.to_string();
            let last_key = fx.last_record.0.to_string();
            // Position axis (first, last, miss, withheld)
            for (pos, tgt, exp) in [
                ("first", first_key.as_str(), LookupOutcome::Found),
                ("last", last_key.as_str(), LookupOutcome::Found),
                ("miss", "999999999", LookupOutcome::NotFound),
            ] {
                entries.push(run_cold_trials(
                    &exe,
                    &TrialSpec {
                        name: &format!("s3a_packed_sealed_v2_key_{pos}_10000"),
                        category: "s3a_pos",
                        layout: "packed_sealed_v2",
                        access_path: "range_sim",
                        lookup_by: "key",
                        position: pos,
                        verify: true,
                        archive: &fx.archive_path,
                        target: tgt,
                        expected_outcome: exp,
                        record_count: count,
                        trials,
                        note: "range_sim simulation",
                    },
                )?);
            }
            let wh_key = fx.withheld_key.to_string();
            entries.push(run_cold_trials(
                &exe,
                &TrialSpec {
                    name: "s3a_packed_sealed_v2_key_withheld_10000",
                    category: "s3a_consent",
                    layout: "packed_sealed_v2",
                    access_path: "range_sim",
                    lookup_by: "key",
                    position: "withheld",
                    verify: true,
                    archive: &fx.archive_path,
                    target: &wh_key,
                    expected_outcome: LookupOutcome::Withheld,
                    record_count: count,
                    trials,
                    note: "consent-withheld record stays withheld; no payload returned",
                },
            )?);

            // Local file access path & no-verify labeled contrast
            entries.push(run_cold_trials(
                &exe,
                &TrialSpec {
                    name: "s3a_packed_sealed_v2_local_key_mid_10000",
                    category: "s3a_access",
                    layout: "packed_sealed_v2",
                    access_path: "local_file",
                    lookup_by: "key",
                    position: "middle",
                    verify: true,
                    archive: &fx.archive_path,
                    target: &mid_key,
                    expected_outcome: LookupOutcome::Found,
                    record_count: count,
                    trials,
                    note: "local file selective read with full verification",
                },
            )?);
            entries.push(run_cold_trials(
                &exe,
                &TrialSpec {
                    name: "s3a_packed_sealed_v2_noverify_key_mid_10000",
                    category: "s3a_noverify",
                    layout: "packed_sealed_v2",
                    access_path: "range_sim",
                    lookup_by: "key",
                    position: "middle",
                    verify: false,
                    archive: &fx.archive_path,
                    target: &mid_key,
                    expected_outcome: LookupOutcome::Found,
                    record_count: count,
                    trials,
                    note: "no-verify variant (labeled contrast only; NOT the headline)",
                },
            )?);

            // Warm in-process contrast
            entries.push(run_warm_trials(
                "s3a_warm_packed_sealed_v2_key_mid_10000",
                "packed_sealed_v2",
                &fx,
                count,
                trials,
            )?);

            // Layout axis at 10,000 records
            for layout in [
                ArchiveLayout::StrideUnsealed,
                ArchiveLayout::StrideSealedV2,
                ArchiveLayout::PackedUnsealed,
                ArchiveLayout::ManifestSlotsUnsealed,
                ArchiveLayout::ManifestSlotsPackedSealedV2,
            ] {
                let ldir = temp_root.join(format!("layout_{}", layout.as_str()));
                let lfx = generate_fixture(
                    &ldir,
                    &FixtureOptions {
                        seed,
                        record_count: count,
                        records_per_tile: per_tile,
                        layout,
                    },
                )
                .map_err(|e| e.to_string())?;
                let lm = lfx.middle_record.0.to_string();
                entries.push(run_cold_trials(
                    &exe,
                    &TrialSpec {
                        name: &format!("s3a_{}_key_mid_10000", layout.as_str()),
                        category: "s3a_layout",
                        layout: layout.as_str(),
                        access_path: "range_sim",
                        lookup_by: "key",
                        position: "middle",
                        verify: true,
                        archive: &lfx.archive_path,
                        target: &lm,
                        expected_outcome: LookupOutcome::Found,
                        record_count: count,
                        trials,
                        note: "layout comparison (range_sim simulation)",
                    },
                )?);
            }
        }
    }

    let sqlite_baseline_note = match sqlite_bin {
        Some(ref p) => {
            let ver = Command::new(p)
                .arg("--version")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            format!("measured via native sqlite3 CLI `{}` ({ver}); zero new Cargo dependencies", p.display())
        }
        None => "skipped: no sqlite3 CLI binary found on PATH and zero new Cargo dependencies policy forbids adding rusqlite".to_string(),
    };

    let receipt = BenchReceipt {
        schema: RECEIPT_SCHEMA.to_string(),
        schema_version: RECEIPT_SCHEMA_VERSION,
        generated_utc: utc_now_iso(),
        machine: probe_machine_info(),
        cache_state: probe_cache_state(),
        sqlite_baseline_note,
        entries,
    };

    if let Some(parent) = out_json.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Some(parent) = out_md.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(
        &out_json,
        serde_json::to_string_pretty(&receipt).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(&out_md, render_markdown_report(&receipt)).map_err(|e| e.to_string())?;

    let _ = fs::remove_dir_all(&temp_root);
    eprintln!(
        "Wrote JSON receipt to {} and Markdown report to {}",
        out_json.display(),
        out_md.display()
    );
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    let res = match args.get(1).map(|s| s.as_str()) {
        Some("lookup") => run_lookup_cmd(&args[2..]),
        Some("bench") => run_bench_cmd(&args[2..]),
        _ => Err("usage: s3a-cold-bench <lookup|bench> [flags]".to_string()),
    };
    if let Err(e) = res {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
    Ok(())
}
