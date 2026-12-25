//! Fail-first tests for NA-20 cold-reader point-lookup benchmark harness (`s3a-cold-bench`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_cold_bench::{
    compute_percentiles, generate_fixture, lookup_jsonl_scan, lookup_s3a, render_markdown_report,
    sha256_file, ArchiveLayout, BenchConfigEntry, BenchReceipt, CacheStateReport, FixtureOptions,
    LookupKey, LookupMode, LookupOutcome, MachineInfo, PercentileSummary, RangeReader,
    RECEIPT_SCHEMA, RECEIPT_SCHEMA_VERSION,
};
use s3a_core::FILE_HEADER_SIZE;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TmpDir(PathBuf);
impl TmpDir {
    fn new(tag: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("s3a_na20_{}_{}_{}", tag, std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TmpDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn percentile_math_known_distributions_and_denominator() {
    assert!(compute_percentiles(&[]).is_none());

    let single = compute_percentiles(&[42]).unwrap();
    assert_eq!(single.trials, 1);
    assert_eq!(single.min_us, 42);
    assert_eq!(single.median_us, 42);
    assert_eq!(single.p90_us, 42);
    assert_eq!(single.p99_us, 42);
    assert_eq!(single.max_us, 42);

    // Unsorted 1..=100
    let mut vals: Vec<u64> = (1..=100).rev().collect();
    let p = compute_percentiles(&vals).unwrap();
    assert_eq!(p.trials, 100);
    assert_eq!(p.min_us, 1);
    assert_eq!(p.median_us, 50);
    assert_eq!(p.p90_us, 90);
    assert_eq!(p.p99_us, 99);
    assert_eq!(p.max_us, 100);

    // Input order must not matter.
    vals.sort();
    assert_eq!(compute_percentiles(&vals).unwrap(), p);
}

#[test]
fn range_reader_counts_exact_ranges_and_flags_full_read() {
    let dir = TmpDir::new("range");
    let path = dir.path().join("sample.bin");
    let payload: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
    fs::write(&path, &payload).unwrap();

    let mut rr = RangeReader::open(&path).unwrap();
    assert_eq!(rr.file_len(), 4096);
    assert_eq!(rr.range_requests(), 0);
    assert_eq!(rr.bytes_read(), 0);

    let first = rr.read_range(0, 512).unwrap();
    let tail = rr.read_range(4032, 64).unwrap();
    assert_eq!(first, payload[0..512]);
    assert_eq!(tail, payload[4032..4096]);
    assert_eq!(rr.range_requests(), 2);
    assert_eq!(rr.bytes_read(), 576);
    assert!(
        rr.is_selective(),
        "576 / 4096 bytes must count as selective"
    );

    // Reading the whole file must fail the selective-read assertion.
    let mut full = RangeReader::open(&path).unwrap();
    let all = full.read_range(0, 4096).unwrap();
    assert_eq!(all.len(), 4096);
    assert_eq!(full.range_requests(), 1);
    assert_eq!(full.bytes_read(), 4096);
    assert!(
        !full.is_selective(),
        "reading the full file must be flagged non-selective"
    );
}

#[test]
fn deterministic_fixture_generation_same_seed_same_sha256() {
    let dir_a = TmpDir::new("det_a");
    let dir_b = TmpDir::new("det_b");

    for layout in [
        ArchiveLayout::StrideUnsealed,
        ArchiveLayout::PackedUnsealed,
        ArchiveLayout::ManifestSlotsUnsealed,
    ] {
        let opts = FixtureOptions {
            seed: 0x53A_2026,
            record_count: 100,
            records_per_tile: 10,
            layout,
        };
        let fa = generate_fixture(dir_a.path(), &opts).unwrap();
        let fb = generate_fixture(dir_b.path(), &opts).unwrap();

        assert_eq!(
            sha256_file(&fa.archive_path).unwrap(),
            sha256_file(&fb.archive_path).unwrap(),
            "layout {layout:?} must be byte-for-byte deterministic from seed"
        );
        assert_eq!(
            sha256_file(&fa.jsonl_path).unwrap(),
            sha256_file(&fb.jsonl_path).unwrap(),
            "JSONL baseline for {layout:?} must be byte-for-byte deterministic"
        );
        assert_eq!(fa.withheld_key, fb.withheld_key);
        assert_eq!(fa.withheld_doi, fb.withheld_doi);
    }
}

#[test]
fn lookup_key_doi_miss_withheld_and_tampered_archive() {
    let dir = TmpDir::new("correctness");
    let opts = FixtureOptions {
        seed: 0xA11CE,
        record_count: 100,
        records_per_tile: 10,
        layout: ArchiveLayout::PackedSealedV2,
    };
    let fx = generate_fixture(dir.path(), &opts).unwrap();

    // First, middle, last by key and DOI.
    for &(paper_id, ref doi) in &[
        fx.first_record.clone(),
        fx.middle_record.clone(),
        fx.last_record.clone(),
    ] {
        let by_key = lookup_s3a(
            &fx.archive_path,
            LookupMode::RangeSim,
            &LookupKey::PaperId(paper_id),
            true,
        )
        .unwrap();
        assert!(by_key.ok);
        assert_eq!(by_key.outcome, LookupOutcome::Found);
        assert_eq!(by_key.matched_paper_id, Some(paper_id));

        let by_doi = lookup_s3a(
            &fx.archive_path,
            LookupMode::RangeSim,
            &LookupKey::Doi(doi.clone()),
            true,
        )
        .unwrap();
        assert!(by_doi.ok);
        assert_eq!(by_doi.outcome, LookupOutcome::Found);
        assert_eq!(by_doi.matched_paper_id, Some(paper_id));

        // JSONL baseline agrees.
        let jsonl_key = lookup_jsonl_scan(&fx.jsonl_path, &LookupKey::PaperId(paper_id)).unwrap();
        assert_eq!(jsonl_key.outcome, LookupOutcome::Found);
        assert_eq!(jsonl_key.matched_paper_id, Some(paper_id));
    }

    // Absent key and absent DOI.
    let miss_key = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::PaperId(999_999_999),
        true,
    )
    .unwrap();
    assert!(miss_key.ok);
    assert_eq!(miss_key.outcome, LookupOutcome::NotFound);

    let miss_doi = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::Doi("10.9999/does-not-exist".to_string()),
        true,
    )
    .unwrap();
    assert!(miss_doi.ok);
    assert_eq!(miss_doi.outcome, LookupOutcome::NotFound);

    // Consent-withheld record stays withheld under both key and DOI and JSONL baseline.
    let withheld_key = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::PaperId(fx.withheld_key),
        true,
    )
    .unwrap();
    assert!(withheld_key.ok);
    assert_eq!(withheld_key.outcome, LookupOutcome::Withheld);
    assert_eq!(withheld_key.matched_paper_id, None);

    let withheld_doi = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::Doi(fx.withheld_doi.clone()),
        true,
    )
    .unwrap();
    assert!(withheld_doi.ok);
    assert_eq!(withheld_doi.outcome, LookupOutcome::Withheld);
    assert_eq!(withheld_doi.matched_paper_id, None);

    let withheld_jsonl =
        lookup_jsonl_scan(&fx.jsonl_path, &LookupKey::PaperId(fx.withheld_key)).unwrap();
    assert_eq!(withheld_jsonl.outcome, LookupOutcome::Withheld);
    assert_eq!(withheld_jsonl.matched_paper_id, None);

    // Tampered archive: flip a byte inside the first tile payload. Verification must catch it.
    let tampered = dir.path().join("tampered.s3a");
    let mut bytes = fs::read(&fx.archive_path).unwrap();
    bytes[FILE_HEADER_SIZE + 512 + 4] ^= 0xFF;
    fs::write(&tampered, &bytes).unwrap();

    let bad = lookup_s3a(
        &tampered,
        LookupMode::RangeSim,
        &LookupKey::PaperId(fx.first_record.0),
        true,
    )
    .unwrap();
    assert!(
        !bad.ok,
        "tampered archive must fail verification in the timed path"
    );
    assert_eq!(bad.outcome, LookupOutcome::VerifyFailed);
}

#[test]
fn selective_lookup_skips_non_candidate_slabs_and_reads_fraction_of_file() {
    let dir = TmpDir::new("selective");
    let opts = FixtureOptions {
        seed: 0xBEEF,
        record_count: 100,
        records_per_tile: 10,
        layout: ArchiveLayout::StrideSealedV2,
    };
    let fx = generate_fixture(dir.path(), &opts).unwrap();

    let res = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::PaperId(fx.middle_record.0),
        true,
    )
    .unwrap();
    assert!(res.ok);
    assert_eq!(res.outcome, LookupOutcome::Found);
    assert!(
        res.slabs_skipped >= 8,
        "expected >= 8 of 10 data slabs skipped via zonemap, got skipped={} total={} touched={}",
        res.slabs_skipped,
        res.slabs_total,
        res.slabs_touched
    );
    assert!(
        res.bytes_read < res.archive_bytes / 2,
        "selective lookup must read far less than full file (read {} of {})",
        res.bytes_read,
        res.archive_bytes
    );

    // Miss on key outside range skips every data slab.
    let miss = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::PaperId(999_999_999),
        true,
    )
    .unwrap();
    assert!(miss.ok);
    assert_eq!(miss.outcome, LookupOutcome::NotFound);
    assert_eq!(miss.slabs_touched, 0);
}

#[test]
fn manifest_slots_archive_cold_lookup_works_with_seal_v2() {
    let dir = TmpDir::new("manifest_slots");
    let opts = FixtureOptions {
        seed: 0xC0DE,
        record_count: 100,
        records_per_tile: 10,
        layout: ArchiveLayout::ManifestSlotsPackedSealedV2,
    };
    let fx = generate_fixture(dir.path(), &opts).unwrap();

    let res = lookup_s3a(
        &fx.archive_path,
        LookupMode::RangeSim,
        &LookupKey::PaperId(fx.last_record.0),
        true,
    )
    .unwrap();
    assert!(res.ok);
    assert_eq!(res.outcome, LookupOutcome::Found);
    assert_eq!(res.matched_paper_id, Some(fx.last_record.0));
    assert!(res.slabs_skipped >= 8);
}

#[test]
fn receipt_and_markdown_table_contain_schema_denominators_and_cache_state() {
    let p = PercentileSummary {
        trials: 15,
        min_us: 100,
        median_us: 200,
        p90_us: 300,
        p99_us: 350,
        max_us: 400,
    };
    let receipt = BenchReceipt {
        schema: RECEIPT_SCHEMA.to_string(),
        schema_version: RECEIPT_SCHEMA_VERSION,
        generated_utc: "2026-12-21T00:00:00Z".to_string(),
        machine: MachineInfo {
            os: "Linux".to_string(),
            arch: "x86_64".to_string(),
            cpu_model: "test-cpu".to_string(),
            cpu_cores: 4,
            filesystem: "overlay".to_string(),
            storage_note: "unknown virtual disk".to_string(),
            build_profile: "release".to_string(),
            rustc_version: "rustc 1.100.0".to_string(),
        },
        cache_state: CacheStateReport {
            label: "cold process, warm-or-unknown OS cache".to_string(),
            drop_caches_available: false,
            note: "drop_caches is not writable by non-root".to_string(),
        },
        sqlite_baseline_note: "skipped: sqlite3 not supplied".to_string(),
        entries: vec![BenchConfigEntry {
            name: "s3a_packed_sealed_v2_key_mid".to_string(),
            category: "s3a".to_string(),
            layout: "packed_sealed_v2".to_string(),
            access_path: "range_sim".to_string(),
            lookup_by: "key".to_string(),
            position: "middle".to_string(),
            verify: true,
            cache_mode: "cold_process_unknown_os_cache".to_string(),
            record_count: 100,
            archive_bytes: 20_000,
            trials: 15,
            failed_trials: 0,
            bytes_read: 4_000,
            range_requests: 4,
            slabs_total: 11,
            slabs_touched: 1,
            slabs_skipped: 9,
            wall_process_us: p.clone(),
            internal_total_us: p.clone(),
            open_us: Some(p.clone()),
            skip_us: Some(p.clone()),
            extract_us: Some(p.clone()),
            verify_us: Some(p),
            note: "range_sim measures request count and bytes, not network latency".to_string(),
        }],
    };

    let json = serde_json::to_string_pretty(&receipt).unwrap();
    assert!(json.contains(RECEIPT_SCHEMA));
    assert!(json.contains("\"trials\": 15"));
    assert!(json.contains("\"failed_trials\": 0"));
    assert!(json.contains("cold process, warm-or-unknown OS cache"));

    let md = render_markdown_report(&receipt);
    assert!(md.contains("15"), "markdown must include trial denominator");
    assert!(md.contains("cold process, warm-or-unknown OS cache"));
    assert!(md.contains("simulation"));
    assert!(md.contains("sub-millisecond"));
}

#[test]
fn runtime_walk_of_crate_src_finds_modules() {
    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    for entry in fs::read_dir(&src_dir).expect("read s3a-cold-bench/src") {
        let p = entry.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            rs_files.push(p);
        }
    }
    rs_files.sort();
    assert!(
        rs_files.len() >= 2,
        "expected at least lib.rs and main.rs in {}, found {rs_files:?}",
        src_dir.display()
    );
}

fn crate_src(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn header_resolution_reuses_engine_and_drops_discarded_verify() {
    let lib = crate_src("lib.rs");
    assert!(
        lib.contains("resolve_header_and_manifest"),
        "cold-bench must reuse s3a-engine NA-19 header/manifest resolution"
    );
    assert!(
        !lib.contains("let _ = verify_manifest_slot"),
        "discarded verify_manifest_slot no-op must be removed"
    );
    assert!(
        !lib.contains("fn resolve_active_header_with_recovery"),
        "duplicated NA-19 header/manifest reconstruction must not remain in cold-bench"
    );
}

#[test]
fn lookup_s3a_does_not_take_unused_mode() {
    let lib = crate_src("lib.rs");
    assert!(
        !lib.contains("let _ = mode"),
        "lookup_s3a must not discard an unused mode parameter"
    );
    let start = lib
        .find("pub fn lookup_s3a(")
        .expect("lookup_s3a must remain public");
    let sig = &lib[start..start + 180];
    assert!(
        !sig.contains("LookupMode"),
        "lookup_s3a shares RangeReader for LocalFile and RangeSim; mode is a CLI/receipt label, not a lookup input: {sig}"
    );
}

#[test]
fn cli_probes_are_windows_portable() {
    let main = crate_src("main.rs");
    for needle in ["Command::new(\"which\")", "Command::new(\"date\")"] {
        assert!(
            !main.contains(needle),
            "Unix-only CLI probe {needle} must be replaced with portable Rust"
        );
    }
    assert!(
        !main.contains("Command::new(\"df\")") || main.contains("#[cfg(unix)]"),
        "df filesystem probe must be unix-gated; non-Unix receipts label filesystem unknown"
    );
    assert!(
        !main.contains("/proc/cpuinfo") || main.contains("#[cfg(unix)]"),
        "/proc/cpuinfo must be unix-gated; non-Unix receipts label cpu_model unknown"
    );
    assert!(
        !main.contains("/proc/sys/vm/drop_caches") || main.contains("#[cfg(unix)]"),
        "drop_caches probe must be unix-gated; non-Unix receipts label cache state unknown"
    );
    assert!(
        main.contains("split_paths"),
        "sqlite3 discovery must walk PATH with std::env::split_paths"
    );
}

#[test]
fn module_docs_keep_honesty_labels_without_prompt_narration() {
    let lib = crate_src("lib.rs");
    let docs: String = lib
        .lines()
        .take_while(|l| l.starts_with("//!") || l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !docs.contains("Measures cold-process point lookup stages"),
        "module docs must be an API contract, not prompt-restating narration"
    );
    assert!(docs.contains("range_sim"), "receipt honesty label range_sim must remain");
    assert!(
        docs.contains("drop_caches"),
        "receipt honesty label for cache state must remain"
    );
    assert!(
        docs.contains("sub-millisecond") || docs.contains("Sub-millisecond"),
        "receipt honesty label for the sub-millisecond bar must remain"
    );
}
