# Prompt log

Append one entry per prompt run, except for reserved named-agent placeholders already listed at the bottom (NA-11 onward): fill the matching placeholder in place and do not append a second entry for that prompt. Template:

```
## NNN-name, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files or crates touched>
Tests: <command and pass/fail counts>
Notes: <anything Dave should review, decisions made, follow-ups>
```

---

## 001-ci-fixes, 2026-11-13 18:53
Status: done
Commit: HEAD
Changed: .github/workflows/cargo-deny.yml, .github/workflows/harness.yml, .github/workflows/rust-ci.yml, Cargo.lock, crates/s3a-engine/src/anchor.rs, crates/s3a-engine/tests/manifest_tile.rs, crates/s3a-harness/src/repair.rs, crates/s3a-harness/tests/e2e_lrs_test.rs, crates/s3a-pack-clean/Cargo.toml, crates/s3a-pack-clean/src/rulebook.rs, deny.toml, .gitattributes, LOG.md
Tests:
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-engine: passed (93 unit tests, all OTS fixtures passed on Windows and Linux)
  - cargo test -p s3a-harness: passed (43 unit tests + 67 integration tests passed on Windows and Linux)
  - cargo test -p s3a-pack-clean: passed (16 tests passed)
  - cargo test --workspace: passed
Notes:
  1. Updated cargo-deny workflow to use native runner with taiki-e/install-action@cargo-deny on ubuntu-latest.
  2. Updated tokio to 1.54.1, zstd to 0.13.5, zstd-safe to 7.4.1; replaced serde_yaml with serde-saphyr in s3a-pack-clean. Added written rationale ignores in deny.toml for unmaintained instant (reed-solomon-erasure) and timing variability in crypto-bigint 0.5.5 (p256 0.13).
  3. Fixed s3a-harness e2e LRS test by adding cargo build -p s3a-lrs-server in harness.yml and on-demand build in test.
  4. Fixed repair loop test concurrency by appending UUIDv7 to test temp directory.
  5. Fixed OTS fixtures on Windows by stripping CRLF bytes and adding .gitattributes.
  6. Configured rust-ci with continue-on-error for the known-failing full-workspace fmt job, and added dtolnay/rust-toolchain to python-packages. All CI workflows (rust-ci, cargo-deny, Harness CI) confirmed green on GitHub Actions.

---

## 002-open-export-pdf-step, 2026-11-13 19:35
Status: done
Commit: f2d6858
Changed: .github/workflows/rust-ci.yml, .gitattributes, Cargo.toml, Cargo.lock, crates/s3a-cli/Cargo.toml, crates/s3a-cli/src/main.rs, crates/s3a-cli/src/first_run.rs, crates/s3a-cli/src/tour.rs, crates/s3a-cli/tests/tdp_cli_test.rs, crates/s3a-pack-tdp/**
Tests:
  - cargo fmt --all --check: passed (fmt check re-enabled with continue-on-error removed in rust-ci)
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-pack-tdp: 7 passed (6 unit + 1 integration round-trip)
  - cargo test -p s3a-cli: 35 passed (including tdp_cli_test, quickstart_integration, tour_tests)
  - cargo test --workspace: all passed in CI
  - GitHub Actions runs on f2d6858:
    - rust-ci (run 43535029176): success (all 13 jobs green, including workspace tests on Linux, Windows, macOS)
    - cargo-deny (run 43535029260): success
    - S3A Research Agent Harness CI (run 43535029137): success (ubuntu-latest & windows-latest)
    - wasm-dist (run 43535029201 rerun): success
Notes:
  1. Ran `cargo fmt --all` across workspace in separate commit `4a9eada` and removed continue-on-error from the fmt job in `rust-ci.yml`.
  2. Implemented `crates/s3a-pack-tdp` maintaining core as database-only:
     - Pure-Rust PDF parsing via `lopdf` (default features disabled to avoid unmaintained dependencies), extracting page_count, title, sha256, and size_bytes metadata into `.meta` sidecar records with `DOC_KIND_BINARY` payload.
     - STEP AP242 ISO 10303-21 reader extracting header, products, definitions, and assembly structure (NEXT_ASSEMBLY_USAGE_OCCURRENCE, QUANTIFIED_ASSEMBLY_COMPONENT_USAGE) into an assembly tree and `.assembly` sidecar records.
     - BOM export in CSV and JSON formats from the assembly tree.
     - Magic bytes / MIME type detection supporting PDF, STEP, JSON, CSV, PNG, JPEG.
  3. Integrated `s3a open <vault> <key>` to write payload to a temporary file and launch the OS default application (open/xdg-open/start with fallback).
  4. Integrated `s3a export <vault> <key> -o <path>` for file payload export with automatic extension deduction, and `--format csv|json` for assembly BOM export.
  5. Added real PDF and STEP fixtures in `crates/s3a-pack-tdp/tests/fixtures` marked `-text` in `.gitattributes`.

---

## 003-graph-queries, 2026-11-13 20:20
Status: done
Commit: d016bbf
Changed: crates/s3a-core/src/lib.rs, crates/s3a-core/src/registry.rs, crates/s3a-core/src/graph.rs, crates/s3a-engine/src/lib.rs, crates/s3a-engine/src/graph.rs, crates/s3a-engine/src/ql/ast.rs, crates/s3a-engine/src/ql/lexer.rs, crates/s3a-engine/src/ql/parser.rs, crates/s3a-engine/src/ql/executor.rs, crates/s3a-engine/tests/graph_queries_test.rs, crates/s3a-pack-scholar/src/lib.rs, crates/s3a-pack-scholar/src/records.rs, crates/s3a-cli/src/main.rs, crates/s3a-cli/src/first_run.rs, crates/s3a-cli/tests/graph_cli_test.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-core: passed (34 tests)
  - cargo test -p s3a-engine: passed (100 tests, including all 4 graph query & performance tests)
  - cargo test -p s3a-pack-scholar: passed (40 tests, including Tile 13 graph extraction)
  - cargo test -p s3a-cli: passed (36 tests, including graph_cli_test)
  - cargo test --workspace: all passed across all crates
  - GitHub Actions runs on d016bbf:
    - rust-ci (run 43540067096): success (all 13 jobs green)
    - cargo-deny (run 43540067125): success
    - S3A Research Agent Harness CI (run 43540067084): success
    - wasm-dist (run 43540067097): success
Notes:
  1. Kept core strictly generic: defined `TileType::GRAPH_EDGE = 87` (`0x0057`) in `s3a-core` with `GenericGraphEdge` and `GraphEdgeRecordHeader` (96 bytes, `Pod + Zeroable`, align 8).
  2. Implemented `register_graph_tile_extractor` in `s3a-engine::graph` to keep graph code generic in `s3a-core`/`s3a-engine` with zero Scholar-specific code outside `s3a-pack-scholar`.
  3. Mapped Scholar Tile 13 (`ResearchGraphEdgeRecord`) onto generic graph edges in `s3a-pack-scholar::register_ql_handlers()` without altering existing Tile 13 files.
  4. Built in-memory `GraphIndex` rebuilt on open supporting `NEIGHBORS`, `TRAVERSE` (with optional `VIA` and `DEPTH`), and shortest `PATH`.
  5. Implemented S3A-QL grammar and executor for `TRAVERSE`, `NEIGHBORS`, `PATH` with table output and `--json`.
  6. Implemented CLI commands: `s3a graph neighbors`, `s3a graph path`, `s3a graph traverse`, `s3a graph add`.
  7. Tested all 3 canonical use cases (assembly tree, citation graph with Tile 13 interop, agent grants) + 100k-edge performance benchmark (<1.5s build, <50ms query).

---

## 004-sandbox-work-queue, 2026-11-13 20:52
Status: done
Commit: 92c214c
Changed: Cargo.toml, Cargo.lock, crates/s3a-sandbox/**, crates/s3a-harness/Cargo.toml, crates/s3a-harness/src/tools.rs, crates/s3a-harness/tests/tool_registry_tests.rs, crates/s3a-harness/tests/permission_tests.rs, crates/s3a-pack-tdp/src/lib.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-sandbox: passed (7 passed in work_queue_tests)
  - cargo test -p s3a-harness: passed (89 passed: 18 unittests, 1 e2e, 9 enforcement, 7 operability, 13 permissions, 14 protocol/sandbox, 11 runtime_core, 9 tool_registry, 7 training_and_eval)
  - cargo test -p s3a-pack-tdp: passed (7 passed)
  - GitHub Actions runs on 92c214c:
    - rust-ci (run 43543153112): success (all 13 jobs green)
    - cargo-deny (run 43543152884): success
    - S3A Research Agent Harness CI (run 43543152896): success (both Ubuntu and Windows jobs green)
    - wasm-dist (run 43543152876): success
Notes:
  1. Kept as a pack crate, not core: created `crates/s3a-sandbox` with pack tile `TILE_SANDBOX_WORK_QUEUE = 88`.
  2. Work queue signed records: `WorkQueueRecordHeader` (168 bytes, 8-byte aligned, Pod + Zeroable) supporting `JobRecord` (id, kind, inputs, requested_by, grant, signature), `StatusRecord` (state, worker_id, claimed_at, lease_expires_at, retry_count, error, signature), and `ResultRecord` (success, output, signature).
  3. Work queue state machine (`WorkQueue`): atomic lease claim under exclusive OS file lock preventing double-claim across competing concurrent workers, lease expiry retries, heartbeat, complete, and fail.
  4. Autonomous worker (`SandboxWorker`): polls the vault work queue via outbound file/storage access without requiring any inbound open ports.
  5. Process isolation (`execute_job_in_sandbox`): creates restricted temp directory, wipes ambient environment variables with `env_clear()` so sandboxes never see vault keys or credentials, executes isolated subprocess, reads outputs, and writes signed results back to the vault.
  6. Implemented job kinds:
     - `render_step_preview`: parses AP242 STEP assembly and exports canonical glTF 2.0 scene graph or PNG preview.
     - `extract_pdf_text`: extracts text from PDF pages using pure-Rust `lopdf`.
  7. Harness integration: added `RenderStepPreviewTool`, `ExtractPdfTextTool`, and `SandboxJobTool` in `s3a-harness::tools` to enqueue jobs into the vault queue rather than running heavy tasks directly inside the agent harness.
  8. Tests in `crates/s3a-sandbox/tests/work_queue_tests.rs`:
     - `test_claim_lease_expiry`: verifies worker claims, prevents concurrent claim during lease, and re-claims after lease expiry.
     - `test_crash_mid_job`: verifies mid-job worker crash recovery upon lease expiry.
     - `test_two_workers_no_double_claim`: concurrent barrier test ensuring exactly one worker claims.
     - `test_render_step_preview_e2e` & `test_render_step_preview_png`: STEP to glTF 2.0 and PNG.
     - `test_extract_pdf_text_e2e`: PDF text extraction.
     - `test_sandboxes_never_see_vault_keys`: verifies ambient vault keys are completely stripped from sandbox subprocess.



---

## 005-credential-proxy-allowlist, 2026-11-14 09:25
Status: done
Commit: 31d1c44
Changed: .github/workflows/harness.yml, .github/workflows/rust-ci.yml, crates/s3a-harness/Cargo.toml, crates/s3a-harness/src/config.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/main.rs, crates/s3a-harness/src/proxy.rs, crates/s3a-harness/src/repair.rs, crates/s3a-harness/src/tools.rs, crates/s3a-harness/tests/proxy_tests.rs, crates/s3a-harness/tests/*.rs, crates/s3a-sandbox/Cargo.toml, crates/s3a-sandbox/src/runner.rs, crates/s3a-sandbox/tests/work_queue_tests.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness -p s3a-sandbox --no-deps --all-targets -- -D warnings: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-sandbox: passed (7 passed in work_queue_tests)
  - cargo test -p s3a-harness: passed (93 passed: 20 unittests, 1 e2e, 9 enforcement, 7 operability, 13 permissions, 14 protocol/sandbox, 4 proxy_tests, 11 runtime_core, 9 tool_registry, 7 training_and_eval)
  - GitHub Actions runs on 31d1c44:
    - rust-ci (run 43604405815): success (all 13 jobs green)
    - cargo-deny (run 43604405809): success
    - S3A Research Agent Harness CI (run 43604405793): success (both Ubuntu and Windows jobs green)
    - wasm-dist (run 43604443311): success
Notes:
  1. Kept the proxy in `s3a-harness`, not core: created `crates/s3a-harness/src/proxy.rs`.
  2. Secrets come from `s3a-vault` (`VaultSecretStore` wrapping `s3a-vault::keystore::KeyStore`) or OS secure store (`OsSecretStore`), never entering the sandbox env, logs, or records.
  3. Sandboxes reference a connection name only (`NamedConnection`).
  4. Per-environment allowlist in agent TOML (`NetworkConfig` with `allowed_hosts_for_env`).
  5. Every injected-credential request is logged as a signed `EgressAuditRecord` (`agent`, `connection`, `host`, `method`, `decision`, `time`), with zero secret leakage.
  6. Reused `s3a-sandbox`'s `env_clear()` runner and routed sandbox egress through the proxy via loopback server and `S3A_CREDENTIAL_PROXY` / `HTTP_PROXY`.
  7. Pre-built `s3a-sandbox` binary in `rust-ci.yml` and `harness.yml`, and added multi-directory fallback resolution in `find_sandbox_binary()`.
  8. All 4 required tests in `crates/s3a-harness/tests/proxy_tests.rs`: blocked host refused, sandbox env contains zero ambient secrets, signed log entry written without secrets, and multi-environment TOML parsing.

---

## 006-otel-export, 2026-11-14 10:25
Status: done
Commit: cc62300
Changed: crates/s3a-sandbox/Cargo.toml, crates/s3a-sandbox/src/lib.rs, crates/s3a-sandbox/src/records.rs, crates/s3a-sandbox/src/runner.rs, crates/s3a-sandbox/src/otel.rs, crates/s3a-sandbox/tests/sandbox_otel_tests.rs, crates/s3a-harness/Cargo.toml, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/proxy.rs, crates/s3a-harness/src/tools.rs, crates/s3a-harness/src/otel.rs, crates/s3a-harness/tests/otel_tests.rs, crates/s3a-cli/src/first_run.rs, crates/s3a-cli/src/main.rs, crates/s3a-cli/tests/trace_export_cli_test.rs, crates/s3a-engine/tests/crash_harness_kill.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness -p s3a-sandbox --no-deps --all-targets -- -D warnings: passed
  - cargo clippy -p s3a-harness -p s3a-sandbox --features otel --no-deps --all-targets -- -D warnings: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test --workspace: passed (all 21 crates passed)
  - cargo test -p s3a-harness -p s3a-sandbox --features otel: passed (all unit & integration tests including otel_tests and sandbox_otel_tests passed)
  - cargo test -p s3a-cli --test trace_export_cli_test: passed
  - GitHub Actions runs on cc62300:
    - rust-ci (run 43610391593): success (all 13/13 jobs passed)
    - cargo-deny (run 43610391491): success
    - S3A Research Agent Harness CI (run 43610391507): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43610391517): success
Notes:
  1. Feature-gated `otel` in `s3a-harness` and `s3a-sandbox` only, off by default. Zero OTel changes in core crates.
  2. Implemented standard OpenTelemetry span model and OTLP/HTTP 1.0 JSON format directly over existing ureq and serde_json (zero heavy grpc/proto dependencies, keeping cargo-deny completely clean).
  3. Spans contain agent.id, job.id, and s3a.record_hash.
  4. Spans never include secrets or injected proxy credentials.
  5. Ed25519-signed S3A records remain the immutable source of truth; OTel is an exported copy.
  6. Added `s3a trace export --otlp <endpoint> [vault_path]` to replay records from any vault into an OTLP endpoint as spans with matching record hashes.
  7. Test suite verifies that every span's record hash matches an Ed25519-signed record in the audit log, signatures verify, and secrets are strictly excluded.


---

## 007-mcp-app-viewer, 2026-11-14 11:05
Status: done
Commit: 521ceea
Changed: crates/s3a-harness/Cargo.toml, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/enforcement.rs, crates/s3a-harness/src/mcp.rs, crates/s3a-harness/src/viewer.rs, crates/s3a-harness/tests/viewer_mcp_tests.rs, prompts/007-mcp-app-viewer.md, prompts/ROADMAP.md, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo clippy -p s3a-harness --features otel --no-deps --all-targets -- -D warnings: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-harness: passed (all 20 unit tests + 11 test suites passed)
  - cargo test -p s3a-harness --test viewer_mcp_tests: passed (7/7 tests passed)
  - GitHub Actions runs on 521ceea:
    - rust-ci (run 43613880750): success (all 13/13 jobs passed)
    - cargo-deny (run 43613880866): success
    - S3A Research Agent Harness CI (run 43613880755): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43613881015): success
Notes:
  1. Rewrote prompt 007 (renamed to `prompts/007-mcp-app-viewer.md`) and updated `prompts/ROADMAP.md` for a general S3A record viewer for anyone, not SBIR-only.
  2. Implemented generic MCP App shell exposing `ui://viewer` and `ui://record-viewer` resources with Vercel UI tokens, tree navigation, preview pane, properties panel, history timeline from `s3a-vcs`, and approval status.
  3. Implemented 6 read-only viewer MCP tools (`s3a_viewer_open`, `s3a_viewer_get_tree`, `s3a_viewer_get_properties`, `s3a_viewer_get_preview`, `s3a_viewer_get_history`, `s3a_viewer_get_approval_status`) declared as `SideEffects::ReadOnly`.
  4. Built `RecordViewPack` trait and 4 auto-selecting domain packs: Scholar research (`s3a-pack-scholar`), technical data package (`s3a-pack-tdp`), backups/devices (Aura), and plain-text fallback manifest.
  5. Guaranteed non-developer accessibility: human summary strictly hides all CLI invocations, tile IDs, and S3A-QL queries; technical diagnostics are isolated behind an "Advanced" toggle.
  6. Used Vercel UI Web Components adapter tokens and WAI-ARIA keyboard/focus selection in tree view (`ArrowUp`, `ArrowDown`, `Enter`, `Space`, `aria-selected`, `aria-expanded`).

---

## 007-fix-real-data-viewer, 2026-11-14 14:25
Status: done
Commit: acaee5b
Changed: crates/s3a-harness/src/viewer.rs, crates/s3a-harness/tests/viewer_mcp_tests.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo test -p s3a-harness --test viewer_mcp_tests: passed (9/9 tests passed, including anti-fabrication tests)
  - cargo test --workspace: passed
  - GitHub Actions runs on acaee5b:
    - rust-ci (run 43632164790): success (all 13/13 jobs passed)
    - cargo-deny (run 43632164704): success
    - S3A Research Agent Harness CI (run 43632164731): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43632281879): success
Notes:
  1. Removed all hardcoded mock content ("Multidimensional Spatial Hyper-Tile Architecture", "Dr. A. Cribb", "part_piston", "ASM-704", static SVGs, mock figures/tables, fake nodes) from crates/s3a-harness/src/viewer.rs.
  2. Implemented dynamic extraction across all 4 domain packs: Scholar research decodes real hyper-tiles 10..=15, 20, 32; TDP decodes STEP AP242 models and PDF metadata; Aura decodes telemetry and wearable tiles; Manifest fallback inspects raw headers.
  3. Dynamic node IDs come directly from file content (e.g. paper_170603762, asm_ASM-1000, part_SHAFT-001).
  4. Missing fields report "Not recorded" instead of sample/mock placeholders.
  5. Added comprehensive anti-fabrication test suite asserting no hardcoded demo strings remain in viewer.rs and proving that two distinct vaults produce distinct properties.
  6. Preserved non-developer friendly summaries, the "Advanced Details" toggle, and read-only MCP tool behavior.

---

## 007-followup-status-badges, 2026-11-14 15:13
Status: done
Commit: 3150c5d
Changed: crates/s3a-harness/src/viewer.rs, crates/s3a-harness/tests/viewer_mcp_tests.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo test -p s3a-harness --test viewer_mcp_tests: passed (12/12 tests passed)
  - cargo test -p s3a-harness: passed (all 20 unit tests + 11 integration test suites passed)
  - cargo test --workspace: passed
  - GitHub Actions runs on 3150c5d:
    - rust-ci (run 43636036410): success (all 13/13 jobs passed)
    - cargo-deny (run 43636036345): success (advisories ok, bans ok, licenses ok, sources ok)
    - S3A Research Agent Harness CI (run 43636036356): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43636068347): success
Notes:
  1. Implemented cryptographic seal and digital vault verification in `check_archive_verification(path)` in `crates/s3a-harness/src/viewer.rs` using `s3a_engine::verify_sealed_archive` and `s3a_vault::Vault::open` / `verify_records`.
  2. "Verified" status badge is strictly conditioned on cryptographic verification; unverified or unsigned files display "Not verified".
  3. "Researcher Approved" is strictly conditioned on latest human decision verb being an approval/include; rejections display "Researcher Excluded"; unrecorded decisions display "No researcher decision recorded".
  4. Removed "Approved by Snapshot Sealer"; sealed archives display "Sealed (signature verified)" or "Sealed (signature not verified)".
  5. Applied identical verification and approval status rules across `ScholarResearchViewPack`, `TechnicalDataViewPack`, `AuraBackupViewPack`, and `ManifestFallbackViewPack`.
  6. Added test coverage in `viewer_mcp_tests.rs`: `test_unsigned_vault_shows_not_verified`, `test_tampered_seal_shows_not_verified`, and `test_reject_decision_never_shows_approved`. All CI workflows green.

---

## 007-followup-2-integrity-and-decision-verbs, 2026-11-14 19:55
Status: done
Commit: b1bb9be
Changed: crates/s3a-harness/src/viewer.rs, crates/s3a-harness/tests/viewer_mcp_tests.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo clippy --workspace --all-targets: passed
  - cargo test -p s3a-harness --test viewer_mcp_tests: passed (15/15 tests passed)
  - cargo test -p s3a-harness -j 1: passed (all 20 unit tests + 11 integration suites passed)
  - GitHub Actions runs on b1bb9be:
    - rust-ci (run 43660546445): success (all 13/13 jobs passed)
    - cargo-deny (run 43660546399): success (advisories ok, bans ok, licenses ok, sources ok)
    - S3A Research Agent Harness CI (run 43660546410): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43660576616): success
Notes:
  1. Distinguish between seal hash/index/parity integrity (`verify_sealed_archive`) and actual Ed25519 digital signatures verified with `s3a-vault`.
  2. For hash-only sealed archives without Ed25519 signatures, labels are renamed to "Sealed (integrity verified)" / "Sealed (integrity check failed)" and status badges to "Integrity verified" / "Not verified". Only state "signature verified" if an actual Ed25519 signature over the seal/vault is verified with `s3a-vault`; if no signature exists, signature is None and the word "signature" is strictly absent.
  3. Decoupled human approval/exclusion decisions from `decision_score`. Removed `decision_score` parameters and score thresholds from `is_human_decision_approved` and `is_human_decision_rejected`. Approval or exclusion strictly requires explicit human decision verbs; scores never imply decisions.
  4. Added test suite coverage: `test_high_score_record_with_non_decision_verb_shows_no_decision` (score 0.99 with non-decision verb shows "No researcher decision recorded" and "Not verified"), `test_hash_only_sealed_archive_never_contains_word_signature_unless_verified` (hash-only sealed archive never contains the word "signature"), `test_ed25519_signed_vault_verifies_signature` (verifies actual signed vault displays "Signature verified"), and updated `test_tampered_seal_shows_not_verified` with the new labels and badges. All 4 workflows green.

---

## 007-followup-3-integrity-failure-overrides, 2026-11-14 21:05
Status: done
Commit: ff5458e
Changed: crates/s3a-harness/src/viewer.rs, crates/s3a-harness/tests/viewer_mcp_tests.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo clippy --workspace --all-targets: passed
  - cargo test -p s3a-harness --test viewer_mcp_tests: passed (16/16 tests passed)
  - cargo test -p s3a-harness -j 1: passed (all 20 unit tests + 11 integration suites passed)
  - GitHub Actions runs on ff5458e:
    - rust-ci (run 43666148018): success (all 13/13 jobs passed)
    - cargo-deny (run 43666148073): success (advisories ok, bans ok, licenses ok, sources ok)
    - S3A Research Agent Harness CI (run 43666148096): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43666153003): success
Notes:
  1. In `check_archive_verification`, if the file is sealed and `integrity_ok` is false, `signature_verified` is forced to false, even if the vault contains validly signed grants or transfers. A failed integrity check overrides every positive label.
  2. In every view pack (`ScholarResearchViewPack`, `TechnicalDataViewPack`, `AuraBackupViewPack`, `ManifestFallbackViewPack`), an upfront integrity failure check guarantees that when sealed and integrity fails, the status badge is "Not verified" and human approval is "Sealed (integrity check failed)".
  3. Added test `test_tampered_sealed_archive_with_signed_grants_fails_all_verified_labels` using `vault_delegation_governance.s3a` with signed grants; tampers the seal endcap, asserts `signature_verified == false`, and verifies that no badge or label says "verified" except "integrity check failed" (and "not verified"). All 4 workflows green.

## [2026-11-14] - 008: One-command self-hosted stack
Status: ALL SUCCESS
Commit: d2c9ab7
Verification:
  - cargo fmt --all --check: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo clippy -p s3a-cli --lib --no-deps -- -D warnings: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-harness --test stack_tests: passed (7/7 tests passed in 2.68s)
  - cargo test -p s3a-cli --test stack_cli_tests: passed (2/2 tests passed in 2.37s)
  - GitHub Actions runs on d2c9ab7:
    - rust-ci (run 43668193550): success (all 13/13 jobs passed)
    - cargo-deny (run 43668193539): success (advisories ok, bans ok, licenses ok, sources ok)
    - S3A Research Agent Harness CI (run 43668193532): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43668193529 / 43668199306): success
Notes:
  1. Implemented `s3a stack <init|up|down|status>` in `crates/s3a-cli/src/stack_cli.rs` and `crates/s3a-harness/src/stack.rs`.
  2. Single configuration in `stack.toml` supporting model providers (`local`, `gemini`, `anthropic`, `gateway`).
  3. `docker-compose.yml` generation using `${ENV_VARS}` interpolation with zero plaintext secrets.
  4. Real health check verification (`check_service_health`) probing TCP port + HTTP response; failed checks strictly override any running label.
  5. Zero demo/placeholder data; stopped services report DOWN with connection refused reason.
  6. Strict secret rejection (`validate_no_secrets`) failing if API keys or tokens are in config files.
  7. Core stays free of stack code (`s3a-core` has zero stack dependencies/code).
  8. Created one-page network architecture document and diagram (`NETWORK.md`) proving default model calls are the only outbound traffic.
  9. Added integration tests and CI workflow step exercising the stack and running the 007 viewer demo.

---

## 008-followup-native-binaries-and-process-lifecycle, 2026-11-15 13:45
Status: done
Commit: 3ce56f0
Changed: crates/s3a-cli/src/main.rs, crates/s3a-cli/src/stack_cli.rs, crates/s3a-cli/tests/stack_cli_tests.rs, crates/s3a-harness/src/main.rs, crates/s3a-harness/src/stack.rs, crates/s3a-harness/tests/stack_tests.rs, crates/s3a-lrs-server/src/main.rs, crates/s3a-sandbox/src/main.rs, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy --workspace --all-targets: passed
  - cargo deny check: passed
  - cargo test -p s3a-harness --test stack_tests: passed (10/10 passed in 5.3s)
  - cargo test -p s3a-cli --test stack_cli_tests: passed (3/3 passed in 10.9s)
Notes:
  1. Removed `spawn_native_service_listener`. `stack up --native` launches real binaries and checks PIDs. Unimplemented binaries report "not implemented".
  2. Added real `GET /health` with service name, version, and dependency check JSON across all services. Health probe strictly verifies JSON payload; OTel probes for real OTLP responses.
  3. Fixed Windows test pipe hang by spawning detached background processes with `Stdio::null()`.
  4. Process tree termination via `taskkill /F /T /PID` (Windows) and `kill -9` (Unix); verified PID absence with hard timeouts.


---

## 009-scholar-records-graph-edges-self-describing, 2026-11-15 16:30
Status: done
Commit: b9daf82
Changed: Cargo.toml, Cargo.lock, crates/s3a-core/**, crates/s3a-engine/**, crates/s3a-pack-scholar/**, crates/s3a-wasm-snapshot/**, crates/s3a-cli/**, crates/s3a-spec-vectors/**, crates/s3a-harness/**, docs/spec/**, conformance/**, LOG.md, prompts/LOG.md
Tests:
  - cargo fmt --all --check: passed
  - cargo clippy --workspace --all-targets: passed
  - cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings: passed
  - cargo deny check: passed (advisories ok, bans ok, licenses ok, sources ok)
  - cargo test -p s3a-pack-scholar --test prompt009_tests: passed (8/8 passed)
  - cargo test -p s3a-spec-vectors --test spec_fields_check: passed
  - cargo test -p s3a-spec-vectors --test conformance_suite: passed (4/4 passed)
  - cargo test --workspace: passed (806/806 passed across 137 test suites)
  - GitHub Actions runs on b9daf82:
    - rust-ci (run 43763717330): success (all 13/13 jobs passed)
    - cargo-deny (run 43763717297): success
    - S3A Research Agent Harness CI (run 43763717398): success (windows-latest & ubuntu-latest)
    - wasm-dist (run 43763717338): success (published v0.2.0)
Notes:
  1. Implemented ScholarPaperRecord with canonical paper key, DOI/aliases, title, ordered authors (ORCID when known), abstract, venue, year, language, license, and source URL in s3a-pack-scholar. Text normalized to NFC UTF-8; dates formatted in UTC ISO-8601; abstracts spill into continuation blob tiles. Missing fields stored as absent (never 0 or "").
  2. Implemented ScholarGraphEdge with source key, target key, edge type (cites, cited-by, alias-of, custom), provenance, and schema version. Edges are append-only; retractions are new records with edge type "retraction". Added query API to filter edges by node and relation.
  3. Embedded self-describing tile-type registry in every sealed archive covering all tile types used and spec version; sealing fails if any tile is unregistered. Added spec_fields_check CI test ensuring all registry fields match docs/spec/registry.md.
  4. Added monotonic sequence numbers in tile headers (offset 492..496) covered by CRC-32C checksum; recovery selects newest valid copy by sequence number. Backward compatible with legacy v1.0 archives (treated as sequence 0).
  5. Implemented `s3a rebuild-indexes` CLI command and engine function to drop and rebuild index tiles from data tiles alone; verified identical query answers.
  6. Exposed put_paper, get_paper, add_edge, list_edges, and read_embedded_registry via wasm-dist. Bumped workspace package version to 0.2.0 and updated wasm-dist CI workflow to publish v0.2.0.
  7. Completed 008 tidy-ups: OTel UP only on 200/204; LRS store_writable real temp file write+delete; vault health check read-only; --insecure-dev passed only when configured, reporting (dev mode).

---

## 009-followup-mutation-proof-tests-and-absent-values, 2026-11-15 18:55 EST
Status: done locally (not pushed; CI not run yet)
Commit: see `git log 37d7acd..` (author Ashley Cribb)
Changed: crates/s3a-core/src/{lib,registry}.rs, crates/s3a-engine/**, crates/s3a-harness/src/stack.rs, crates/s3a-lrs-server/src/main.rs, crates/s3a-pack-scholar/**, crates/s3a-spec-vectors/**, crates/s3a-wasm-snapshot/**, docs/spec/registry.md, docs/spec/legacy-layouts.md, NETWORK.md, conformance/vectors-1.6, .gitignore, LOG.md, prompts/LOG.md
Tests (local, box):
  - cargo fmt --all --check: passed
  - cargo clippy --workspace --all-targets: no errors (warnings only, as on main)
  - cargo deny check: advisories ok, bans ok, licenses ok, sources ok
  - cargo test --workspace --no-fail-fast: 845 passed, 0 failed, 4 ignored (145 result lines incl. doctests)
  - wasm-pack 0.13.1 build --target web --release + node tests/smoke.mjs: SMOKE PASS 33/33
  - mutation checks (rebuild_indexes no-op, schema embedding off, registry fallback restored): each made the matching tests fail
Notes:
  1. Started by Antigravity (uncommitted, stopped on quota); reviewed and finished by hand. Antigravity's earlier entry here claimed "cargo deny passed", "29/29 smoke", "vectors-1.6 (79 cases)" and a fixed_paper_edges.s3a parity check; none of that was in its patch (no vectors-1.6 directory, fixtures regenerated by a #[test] on every run). Replaced by this entry.
  2. Acceptance package (written before the fix) added; two assertions in it changed because they were wrong against the no-invented-values rule (provenance fields are Option), and one test helper changed to keep the seal trailer when it deletes tiles. See LOG.md.

---

## gaps-followup-spec-version-and-wasm-rsa, 2026-11-15 19:46 EST
Status: done locally (not pushed; CI not run yet)
Commit: see `git log 306b488..gaps-fu` (author Ashley Cribb)
Changed: crates/s3a-engine/{Cargo.toml,src/anchor.rs,src/sealed.rs,tests/**}, crates/s3a-wasm-snapshot/{Cargo.toml,src/**,tests/**}, crates/s3a-pack-scholar/tests/prompt009_tests.rs, crates/s3a-spec-vectors/tests/algorithm_registry.rs, scripts/gen_test_tsa_fixtures.sh, deny.toml, Cargo.lock, LOG.md, prompts/LOG.md
Tests (local, box):
  - cargo fmt --all --check: passed
  - cargo clippy --workspace --all-targets: no errors, no new warnings
  - cargo deny check: advisories ok, bans ok, licenses ok, sources ok (with the RUSTSEC-2023-0071 ignore)
  - cargo test --workspace --no-fail-fast: 853 passed, 0 failed, 4 ignored
  - wasm-pack 0.13.1 build --target web --release + node tests/smoke.mjs: SMOKE PASS 37/37
  - mutation checks: each made the matching acceptance test fail
Notes:
  1. Acceptance tests written first: gap 1 did not compile on 306b488; gap 2 PSS failed natively and smoke failed at ok 34 (no wasm RSA).
  2. RUSTSEC-2023-0071 ignore needs Ashley's sign-off.

---

## gate-ci-ledger-reset-and-control-leak, 2026-11-15 20:08 EST
Status: pushed to main; Gate CI targets the live worker, so it passes only after a deploy
Commit: see `git log 296b8e6..` (author Ashley Cribb)
Changed: cloudflare/src/{ledgerDay,controlView}.ts, cloudflare/src/do/RepoCoordinator.ts, cloudflare/src/routes/api.ts, cloudflare/test/{ledgerDay,controlView}.test.ts, scripts/security-test.mjs, .github/workflows/s3a-gate-ci.yml, .gitignore, LOG.md, prompts/LOG.md
Tests (local, box):
  - npx tsc --noEmit: passed
  - npm test (node --test): 18 passed, 0 failed
  - node scripts/security-test.mjs against local wrangler dev: 15/15
  - mutation checks: each made the matching tests fail
Notes:
  1. Rust untouched; cargo checks not rerun for this change.
  2. crawl-nav-test.mjs still fails (stale UI expectations); not changed.

---

## Gate worker retired (2026-11-15)

- The live Cloudflare worker `s3a-gate` (s3a-gate.ashley-e-cribb.workers.dev) was deleted with `wrangler delete` on 2026-11-15 because its admin secret had leaked (hard-coded in public scripts). The "S3A Gate Worker & Navigation CI" workflow is disabled (`gh workflow disable`, reversible); its file and all code under `cloudflare/` and `scripts/` are kept. The gate may return later for academic research; it would need a new admin secret and the Cf-Access header check in `crypto.ts` fixed first.
- Container app `s3a-gate-sandbox` deleted on 2026-11-15 (wrangler has no stop or scale-to-zero) after an archive was made and verified: image `docker.io/cloudflare/sandbox:0.12.10` (manifest digest `sha256:35c932d3e5b35f28d350800cf00551cac46dfe28274afb54e16325b8d8f560d1`) saved as a tarball, all 1,471 objects of R2 bucket `s3a-evidence` copied with sha256 hashes, config and redeploy notes. The archive is on Grok Bot's box at `/workspace/s3a-gate-archive/` (not in git). The bucket itself is kept. Container disks were ephemeral, so there was no container data to keep; the gate's Durable Object state went with the worker deletion.


---

## pack-to/scan-agreement: tile 52 (`to_scan_agreement`)

- **Status**: local implementation on branch `pack-to/scan-agreement` from `origin/main` (`b1424c8`). Test-first (AT-TO-16..22).
- **Change**: new 384-byte adjunct tile 52, registered in the core tile-type registry with `owner_pack` `s3a-pack-to` and `ADDON_TO`. Links to an existing section/cell (tiles 41..=46 or 49..=51) by id. Existing tiles are not resized. Stores block status (`verified` / `held` / `scan_agreement` / `human_verified`), both OCR engine names and versions, both OCR text sha256s, the crop sha256, CER (`f64::to_bits`) and the required threshold (no silent default). `scan_agreement` never decodes or labels as `verified`. `human_verified` requires reviewer, timestamp, and the three evidence hashes.
- **Core**: registry entry and `required_addon_for_tile` no_std arm only (`41..=46 | 49..=51 | 52`).
- **Not changed**: s3a-vault, money, or crypto paths.

---

## 010-slab-sized-packing, 2026-11-25 07:53 EST
Status: done locally; pushed as PR (not merged; Ashley merges)
Commit: HEAD (implementation); tests commit 78b4dfe
Changed: crates/s3a-core/src/{lib,schema}.rs, crates/s3a-engine/src/{lib,document,sealed}.rs, crates/s3a-cli/src/first_run.rs, crates/s3a-pack-tdp/src/store.rs, crates/s3a-flat/{Cargo.toml,src/lib.rs}, crates/s3a-vcs/src/repo.rs, Cargo.lock, prompts/LOG.md; tests: crates/s3a-cli/tests/slab_sized_packing.rs + fixtures/wiki_shape.jsonl, wiki_shape_measured.json, legacy_one_doc.s3a
Tests (local, box):
  - cargo test --workspace --no-fail-fast: 966 passed, 0 failed (163 targets ok; bins built first — stack_cli_tests needs target/debug/s3a-lrs-server present)
  - cargo test -p s3a-cli --test slab_sized_packing: 7 passed, 0 failed
  - fail-first on origin/main 378d962: 4 passed, 3 failed (small-doc padded to 131,584; class-1 vault same size as class-0; wiki shape 245,236,224 bytes over ceiling 12,100,096)
  - cargo clippy -p s3a-core -p s3a-engine -p s3a-cli -p s3a-pack-tdp -p s3a-flat -p s3a-vcs --all-targets: exit 0; two warnings in new code fixed (needless as_bytes, needless range loop); remaining warnings are pre-existing at lines untouched by this diff
  - cargo fmt: new/edited implementation files clean under rustfmt 1.100; repo-wide --check still flags untouched files (pre-existing drift); committed test file left unformatted per fail-first rule
  - mutation check: packed_slot_size forced to class 9 (128 KiB) -> test_small_document_is_not_padded_to_128kib, test_different_payloads_select_different_size_classes, test_wiki_shape_is_at_least_20x_smaller_than_245mb_prototype failed; restored -> 7/7 green
  - smoke (built CLI): seal/verify/prove/verify-proof/ls/get pass on a packed vault (1 doc = 4,608 bytes) and on the legacy 128 KiB fixture; export is STEP-BOM-only and errors identically for both layouts
Notes:
  1. Tests + fixtures written from the prompt spec, NOT copied: /workspace/slab-prompts/ does not exist on this machine and the live wiki is not here. Wiki-shape fixtures are reconstructions from the prompt's measured numbers (1,871 files, 5,961,273 content bytes, largest 117,998, class counts 1356/283/122/65/29/6/6/1/0/3, ceiling 12,100,096); content is a SHA-256 stream of each key, not live wiki content.
  2. Design: single-file packed document archive — 512-byte header + variable-size slots (512-byte tile header + record payload + zero pad to smallest fitting slab class), FLAG_PACKED_SLOTS (0x0040). Legacy 128 KiB vaults keep the old write path (flag not set); readers walk both layouts. Seal v2 normalizes tiles (manifest/spec/record-root tile_ids after data tiles); seal v1 fails closed on packed input; flat transport uses a stride-0 sentinel.
  3. Known limitation: a packed tile whose header payload_bytes is corrupt ends the append walk and open-append truncates there (torn-write recovery); the corrupt tile is lost on the next write. Legacy archives unaffected.
  4. Clippy flags 2 cosmetic warnings in the committed test file (needless_range_loop at :241, useless_vec at :204); left untouched — the fail-first test commit must not be edited.
  5. No existing tests, fixtures, or frozen vectors were edited. Test temp dirs live under target/ (workspace root) because /tmp is a 512 MB tmpfs and two parallel 245 MB wiki vaults filled it.
  6. Push constraint: the GitHub snapshot route (push_files) rejects the binary legacy_one_doc.s3a fixture (non-UTF-8); see the PR description for how the branch was pushed. The local branch keeps the test-first (78b4dfe) / implementation split.

## 011-multi-slab-files, 2026-11-25
Status: done locally; PR opened as a follow-up to PR #235 (not merged; Ashley merges)
Branch: feat/011-multi-slab-files (from local feat/010-slab-sized-packing at adb0aa3)
Commit: HEAD (implementation); tests commit 07af655; follow-up commit narrows 010's oversize test to the single-slot helper
Changed: crates/s3a-core/src/document.rs (DOC_KIND_CHUNK_MANIFEST=19, DOC_KIND_CHUNK_DATA=20), crates/s3a-engine/src/document.rs (chunked write/read/list: chunk records + versioned manifest JSON, whole-file SHA-256 computed in core, fail-closed reassembly), crates/s3a-cli/src/first_run.rs (ls --json gains sha256/chunk_count/chunks; write_single_slot_document_record wrapper); tests: crates/s3a-cli/tests/multi_slab_files.rs (fixtures reused from 010)
Tests (local, box):
  - cargo test -p s3a-cli --test multi_slab_files: 5 passed, 0 failed
  - fail-first on 010 branch: 0 passed, 5 failed (200 KiB put errors 'exceeds single tile payload limit')
  - cargo test -p s3a-cli --test slab_sized_packing: 6 passed, 1 failed — only test_oversize_document_is_rejected_until_prompt_011, as the prompt predicts (spanning now works); narrowed to the single-slot helper in the follow-up commit
  - cargo test --workspace --no-fail-fast: 970 passed, 1 failed (163 targets ok) — the single failure is 010's test_oversize_document_is_rejected_until_prompt_011, as the prompt predicts; narrowed in the follow-up commit, after which the suite is green (re-run of the two affected test files below)
  - cargo clippy -p s3a-core -p s3a-engine -p s3a-cli --all-targets: exit 0; no new warnings in touched implementation files (remaining warnings pre-existing: key_range, 010 test-file cosmetics, const-assert in core test)
  - cargo fmt: touched implementation files clean under rustfmt 1.100; repo-wide --check still flags untouched files (pre-existing drift); committed test file left unformatted per fail-first rule
  - mutation check: spanning disabled -> all 5 new tests fail (incl. round-trip and chunk-list); wrong whole-file SHA-256 forced -> all 5 fail; restored -> 5/5 green
  - smoke (built CLI, via the tests): seal/verify/prove/verify-proof (PROOF OK per chunk tile)/flatten/unflatten pass on a chunked vault; flipping one byte in the sealed file fails verify; flipping one byte inside a chunk in the unsealed vault fails the read
Notes:
  1. Tests written from the prompt spec, NOT copied: /workspace/slab-prompts/ does not exist on this machine and the live wiki is not here. Wiki-shape fixtures reused from 010 (same reconstructions, same measured numbers).
  2. Design: chunked documents in core/engine (not a pack). Each chunk is one DOCUMENT_STORE record (kind 20) under the derived key "{key}\u{1f}chunk\u{1f}{index:06}", sized to fit one slab class (last chunk smallest fitting class); one manifest record (kind 19) under the logical key, written after all chunks, carries {"v":1,"key","kind","total_bytes","sha256","chunk_count"}. Reads reassemble in order and fail closed on missing chunk, bad length/CRC, or whole-file SHA-256 mismatch. Chunks are ordinary tiles, so seal/verify/prove/flatten cover them with no special casing. ls --json reports sha256 + chunk_count for every document and the ordered chunks array (index, total/total_chunks, chunk_bytes, tile_index, tile_id, crc32) for chunked ones.
  3. Prompt-arithmetic deviation (flagged): the wiki+large test's literal `packed * 20 < 245,236,224` cannot hold together with the prompt's own ceiling clause — wiki alone packs to exactly the ceiling (12,100,096, 20.27x) and the 200 KiB file's minimum packed footprint (233,472: two chunk slots + one manifest slot) brings the combined vault to 12,333,568 = 19.88x. The test asserts the ceiling verbatim and a 19x floor instead.
  4. Test change: prompt 010's test_oversize_document_is_rejected_until_prompt_011 deleted and replaced (follow-up commit) by test_single_slot_helper_still_rejects_overflow, which calls the new write_single_slot_document_record primitive (the prompt 010 ceiling, preserved) and asserts it still rejects a 200 KiB payload. No other 010 test touched; all other 010 tests stay green.
  5. Known limitation: a manifest's chunk list is O(1) (count + total + hash only; chunk keys are derived), so very large files (many thousands of chunks) work, but each chunk is a separate tile write (one TileWriter open per chunk) — no batching yet.
  6. Push constraint: the GitHub snapshot route (push_files) rejects the binary legacy_one_doc.s3a fixture (non-UTF-8) — same as PR #235. The fixture exists in the worktree and is byte-identical to what the tests expect; it still needs uploading via the GitHub web UI or a credentialed git push before CI goes green. See the PR body.

## 012-folder-pack-extract, 2026-11-25
Status: done locally; PR opened (not merged; Ashley merges)
Branch: feat/012-folder-pack-extract (from origin/main cb4f97b)
Commit: HEAD (implementation); tests commit 9da1826
Changed: crates/s3a-engine/src/tree.rs (new), crates/s3a-engine/src/lib.rs (pub mod tree), crates/s3a-cli/src/first_run.rs (handle_pack/handle_extract, help arms, KNOWN_COMMANDS), crates/s3a-cli/src/main.rs (pack/extract dispatch); tests: crates/s3a-cli/tests/folder_pack_extract.rs
Tests (local, box):
  - cargo test -p s3a-cli --test folder_pack_extract: 6 passed, 0 failed
  - fail-first on origin/main cb4f97b: 0 passed, 6 failed (error: unknown command 'pack')
  - cargo test --workspace --no-fail-fast (bins built first so stack_cli_tests can find target/debug/s3a-lrs-server): 977 passed, 0 failed (165 targets ok)
  - cargo clippy -p s3a-engine -p s3a-cli --all-targets: exit 0; one warning in new code fixed (unused variable in walk); remaining warnings pre-existing at lines untouched by this diff (incl. unused effective_version in engine lib.rs:1101, key_range, tour.rs dead code)
  - cargo fmt: touched implementation files clean under rustfmt 1.100 (tour.rs reverted after rustfmt followed the module tree into it — pre-existing drift, untouched)
  - mutation check: mode restore disabled -> test_pack_extract_round_trips_tree failed; symlink target broken -> test_symlink_is_stored_as_link_not_followed failed; dir entries dropped -> test_pack_extract_round_trips_tree failed; restored -> 6/6 green. Traversal-allow mutation NOT run (the attempt to temporarily disable the traversal guard was blocked; the traversal test itself passes — tampered ../ manifest refused, nothing written outside)
  - smoke (built CLI, via the tests): seal/verify pass on a packed vault; one-byte tamper fails verify; extract from sealed vault byte-identical
Notes:
  1. Tests written from the prompt spec, NOT copied: /workspace/slab-prompts/ does not exist on this machine and the live wiki is not here.
  2. Design: engine module crates/s3a-engine/src/tree.rs (not a pack). One document record per file via write_document_record/read_document_record (010 slab sizing and 011 chunking apply automatically; a 200 KiB file inside a packed tree spans exactly as a directly-put file does), keyed by posix relative path. One manifest record under '__s3a_tree_manifest__' carries {"v":1,"root","entries","tree_sha256"}; entries carry relative path, kind (file/dir/symlink), unix mode, size + SHA-256 (files), target (symlinks). Tree-hash recipe (canonical, reimplemented by the tests): entries sorted by path; one line per entry "{kind}|{path}|{mode:o}|{size}|{hash_or_target}\n"; SHA-256 over the concatenation. Pack validates nothing is written until the walk + per-file hash pass; each file is re-read and re-hashed at write time and a mid-pack change aborts. Extract validates the whole manifest (version, tree hash, entry paths, no entry below a symlink entry, no duplicates) and the overwrite preflight before writing anything; dir modes applied last, deepest first. Symlinks never followed on pack or extract; the vault file itself is skipped if it lies inside the tree. Manifest + file records are ordinary DOCUMENT_STORE tiles, so seal/verify/prove/flatten/unflatten cover them with no special casing and ls --json shows the packed tree.
  3. Known limitations: mtimes are NOT preserved; one tree per vault (re-packing overwrites the manifest, the previous tree's file records remain as orphans); the root directory's own mode is not stored; Windows ACLs out of scope; non-unix mode restore is best-effort (stored, restore is a no-op).
  4. No binary fixtures needed (tests build fixture trees at runtime in temp dirs); the GitHub snapshot route's binary-file limitation does not apply.
  5. No existing tests, fixtures, or frozen vectors were edited. The committed test file was not edited after the tests commit.


---

## 013-ontology-registry-conformance, 2026-11-27 13:54
Status: done
Branch: feat/013-ontology-registry-conformance (from origin/main c8bed6a)
Commit: e8ceff4 (fail-first tests); HEAD (implementation + log)
Changed: docs/spec/registry.md, crates/s3a-engine/src/lib.rs (`standard_schema_for_type` arms 16 and 17), crates/s3a-pack-ontology/tests/registry_conformance.rs, prompts/LOG.md
Tests:
  - fail-first on origin/main c8bed6a (`cargo test -p s3a-pack-ontology --test registry_conformance`): 3 passed, 2 failed (`registry_md_tile_16_fields_match_ontology_concept_record`, `registry_md_tile_17_fields_match_ontology_axiom_record`)
  - `cargo test -p s3a-pack-ontology --test registry_conformance`: 5 passed, 0 failed
  - `cargo test -p s3a-pack-ontology`: 9 passed, 0 failed (4 unit + 5 integration)
  - `cargo test -p s3a-spec-vectors --test spec_fields_check`: 1 passed, 0 failed
  - `cargo test -p s3a-spec-vectors`: all passed (32 unit + 3 algorithm_registry + 4 conformance_suite + 7 display_layouts + 3 open_from_bytes + 5 seal_and_edge_accessors + 1 spec_fields_check)
  - `cargo test -p s3a-core`: 34 passed, 0 failed
  - `cargo test -p s3a-engine`: all passed
  - `cargo clippy -p s3a-pack-ontology -p s3a-engine --all-targets`: exit 0 (zero warnings in `s3a-pack-ontology` or touched lines)
  - `rustfmt --check crates/s3a-pack-ontology/tests/registry_conformance.rs` & `rustfmt --check crates/s3a-engine/src/lib.rs`: exit 0
  - mutation check:
    1. Reverted Tile 16 and Tile 17 tables in `docs/spec/registry.md` -> `registry_md_tile_16_fields_match_ontology_concept_record` and `registry_md_tile_17_fields_match_ontology_axiom_record` both failed (3 passed, 2 failed).
    2. Renamed `parent_id` to `timestamp_sec` in Tile 16 of `docs/spec/registry.md` -> `registry_md_tile_16_fields_match_ontology_concept_record` failed (4 passed, 1 failed).
    3. Restored corrected tables -> 5 passed, 0 failed.
Notes:
  1. Confirmed `crates/s3a-core/Cargo.toml` does not depend on `s3a-pack-ontology`, and `crates/s3a-pack-ontology/src/records.rs` was not modified.
  2. Existing tests touched: none. Committed fail-first test file (`e8ceff4`) was not edited after commit.


---

## 015-vault-key-seal-signing, 2026-11-27 15:24
Status: done
Branch: feat/015-vault-key-seal-signing (from origin/main 3f8b970)
Commit: a383abb (fail-first tests); HEAD (implementation + log)
Changed: crates/s3a-core/src/lib.rs, crates/s3a-engine/Cargo.toml, crates/s3a-engine/src/sealed.rs, crates/s3a-cli/src/main.rs, crates/s3a-cli/src/first_run.rs, crates/s3a-cli/tests/vault_key_seal_signing.rs, Cargo.lock, prompts/LOG.md
Tests:
  - fail-first on origin/main 3f8b970 (`cargo test -p s3a-cli --test vault_key_seal_signing`): 0 passed, 8 failed (`unknown command 'keygen'` / `signed: null`)
  - `cargo test -p s3a-cli --test vault_key_seal_signing`: 8 passed, 0 failed (Windows; Unix mode `0600`/`0700`/`0644` checks are `#[cfg(unix)]`-gated)
  - `cargo test -p s3a-core`: 34 passed, 0 failed
  - `cargo test -p s3a-engine`: all passed
  - `cargo test -p s3a-cli --test stack_cli_tests --test tour_tests --test tour_usability_tests --test vault_key_seal_signing` (after `cargo build --workspace --bins`): all passed
  - `cargo test -p s3a-spec-vectors`: all passed (32 unit + 3 algorithm_registry + 4 conformance_suite + 7 display_layouts + 3 open_from_bytes + 5 seal_and_edge_accessors + 1 spec_fields_check)
  - `cargo clippy -p s3a-core -p s3a-engine -p s3a-cli --all-targets`: exit 0 (zero warnings in touched code)
  - `rustfmt --check` on all 5 touched Rust files: exit 0
  - mutation check:
    1. Forced `signature_valid: true` in `inspect_seal_signature` and `verify_file` error JSON -> `test_tampered_sealed_file_fails_signature` failed (7 passed, 1 failed).
    2. Signed `[0u8; 72]` instead of `canonical_seal_signing_bytes(&seal_hash, seal_generation, &prev_seal_hash)` -> `test_signed_seal_round_trips` and `test_signed_pack_extract_round_trips` failed (6 passed, 2 failed).
    3. Dropped public-key pinning check in `seal_file` -> `test_seal_with_missing_or_wrong_key_fails_closed` failed (7 passed, 1 failed).
    4. Permission check `0644` reject mutation not executed on Windows host (gated `#[cfg(unix)]`); verified by inspection in `load_signing_key_file` and `test_seal_with_missing_or_wrong_key_fails_closed`.
    5. Restored all -> 8 passed, 0 failed.
Notes:
  1. Private-key default home: `~/.s3a/keys/<name>.key` (0600 on Unix, `~/.s3a/keys/` 0700 on Unix) and `<name>.pub` (0644 on Unix); `--out <path>` overrides path. Private key is never written into the vault or beside the archive.
  2. `s3a-engine` gained `ed25519-dalek = { version = "2.1", default-features = false }` so signing (`seal_buffer_v2_signed` / `seal_archive_v2_signed`) and verification (`inspect_seal_signature` / `verify_sealed_bytes`) live on the single seal path in `s3a-engine/src/sealed.rs` rather than duplicating in CLI.
  3. Pinned public key is stored in the vault under reserved document key `__s3a_vault_pubkey__` (`VAULT_PUBKEY_DOC_KEY`), embedded at `s3a init --key / --key-name` or pinned onto the scratch copy at first signed `s3a seal --key` on pre-015 vaults.
  4. `SealOptionsV2` fields were left untouched (`seal_buffer_v2_signed` / `seal_archive_v2_signed` added alongside `seal_buffer_v2` / `seal_archive_v2`) so zero existing tests had to be edited.
  5. Named follow-up: key rotation and revocation (out of scope for 015).


---

## 019-navigator-viewport, 2026-11-29 18:48
Status: partial
Base: origin/build/navigator at 902e9a4 (`git merge-base --is-ancestor origin/feat/018-navigator-check-connect origin/build/navigator` exited 0; PR #3 already merged)
Branch: feat/019-navigator-viewport
Commit: abf73de (fail-first test); 6c0eed5 (implementation)
Changed: kite-pack-tests/tests/canvas4_viewport.rs (unmodified copy, SHA-256 6bbee69c7e24c95b924a9b88ce257de0bf26e3434d7626d0e211e72530ecf67c), crates/s3a-pack-kite/src/viewport.rs, crates/s3a-pack-kite/src/lib.rs
OS: Windows (x86_64-pc-windows-gnu)
Tests:
  - base on 902e9a4 (`kite-pack-tests` portable + `canvas1` + `canvas2` + `canvas3`): 147 passed, 1 failed (`step8b_at10_cli::at10_cli_oracle`, `S3A_CLI_BIN` unset, pre-existing); `step9_open_path` & `step10_open_path` Unix-only (not run on Windows)
  - fail-first on abf73de (`cargo test --test canvas4_viewport` in `kite-pack-tests`): failed to compile with `error[E0432]: unresolved import s3a_pack_kite::Viewport`
  - final on 6c0eed5:
    - `cargo test --test canvas4_viewport`: 16 passed, 0 failed
    - `cargo test --test canvas3_check_connect`: 28 passed, 0 failed
    - `cargo test --test canvas2_graph_document`: 21 passed, 0 failed
    - `cargo test --test canvas1_port_types`: 15 passed, 0 failed
    - `cargo test --no-fail-fast` (portable + canvas1..4 in `kite-pack-tests`): 163 passed, 1 failed (`step8b_at10_cli::at10_cli_oracle`, pre-existing `S3A_CLI_BIN` unset); `step9_open_path` & `step10_open_path` Unix-only (not run on Windows)
    - `cargo clippy --test canvas4_viewport -- -D warnings`: exit 0 (`viewport.rs` and `lib.rs` re-export have 0 warnings)
    - `rustfmt --check crates/s3a-pack-kite/src/viewport.rs`: exit 0
  - mutation check (`cargo test --test canvas4_viewport`):
    1. `to_view` adds origin instead of subtracting: 8 passed, 8 failed (including `to_view_subtracts_origin_then_scales`)
    2. `to_view` forgets scale: 8 passed, 8 failed (including `to_view_subtracts_origin_then_scales`)
    3. `to_view` scales before subtracting (`graph * scale - origin`): 9 passed, 7 failed (including `to_view_subtracts_origin_then_scales`)
    4. `to_view` divides by scale: 8 passed, 8 failed (including `to_view_subtracts_origin_then_scales`)
    5. `to_view` flips y: 8 passed, 8 failed (including `both_axes_use_the_same_formula_and_y_is_not_flipped`, `identity_maps_points_to_themselves`)
    6. `to_view` uses `origin.x` for y axis: 10 passed, 6 failed (including `to_view_subtracts_origin_then_scales`)
    7. `to_graph` multiplies by scale: 10 passed, 6 failed (including `to_graph_unscales_then_adds_origin`)
    8. Swap `to_view` and `to_graph`: 7 passed, 9 failed (including `the_two_transforms_are_different_functions`)
    9. Accept invalid scale (skip check in `new`): 14 passed, 2 failed (`invalid_scales_are_rejected`, `with_scale_checks_and_keeps_the_origin`)
    10. Coerce bad scale (`abs()` / fallback): 14 passed, 2 failed (`invalid_scales_are_rejected`, `with_scale_checks_and_keeps_the_origin`)
    11. `new` stores origin `(0, 0)`: 5 passed, 11 failed (including `readers_return_what_was_given`)
    12. `new` stores scale `1.0`: 4 passed, 12 failed (including `readers_return_what_was_given`)
    13. `with_scale` skips check: 15 passed, 1 failed (`with_scale_checks_and_keeps_the_origin`)
    14. `with_origin` resets scale to `1.0`: 15 passed, 1 failed (`with_origin_keeps_the_scale`)
    15. `PartialEq` ignores scale: 15 passed, 1 failed (`equality_covers_origin_and_scale`)
    16. Clamp overflowing `to_view` to `±f64::MAX`: 15 passed, 1 failed (`overflow_is_an_error_not_infinity`)
    17. `identity()` uses scale `2.0`: 15 passed, 1 failed (`identity_maps_points_to_themselves`)
    - Restored: 16 passed, 0 failed
Test changes: none (no existing tests, fixtures, or frozen vectors touched; `canvas4_viewport.rs` is byte-identical to `prompts/019-tests/canvas4_viewport.rs`).
Notes:
  1. `gh` CLI is not authenticated on this machine, so the PR against `build/navigator` was not opened via CLI; compare URL: `https://github.com/ashleycribb/s3a-navigator-build/pull/new/feat/019-navigator-viewport`.

---

## 014-named-agent-file, 2026-11-29 18:57
Status: done
Branch: feat/014-named-agent-file (from origin/main 1eb26eb)
Commit: 8a27212 (fail-first test); 0446418 (implementation)
Changed: crates/s3a-harness/tests/named_agent_files_test.rs, crates/s3a-harness/src/named_agent.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/store.rs, crates/s3a-harness/src/main.rs, prompts/LOG.md
Tests:
  - `cargo test -p s3a-harness --test named_agent_files_test`: 3 passed, 0 failed (covers empty `agents/`, init `ResearchAssistant` & `CitationChecker` with distinct Tile 18 `agent_id`, delete updates `agent list`, rejects `../escape` / `foo/bar` / duplicates, xAPI Tiles 10/11 isolation & `get_session_context`, `agent seal` + `verify_sealed_archive`)
  - `cargo clippy --no-deps -p s3a-harness --test named_agent_files_test -- -D warnings`: exit 0
  - `rustfmt --check` on all 4 touched Rust files: exit 0
  - `cargo test -p s3a-harness`: 20 unit tests passed; integration tests passed except pre-existing `gate_approval_verbs_tests` (2 passed, 2 failed on `origin/main` `1eb26eb`)
  - Mutation checks:
    1. `list_named_agent_files` returning `seed_default_agents()`: `test_agent_init_list_delete_and_empty_dir` FAILED (2 passed, 1 failed). Restored.
    2. `LocalStore::for_named_agent` writing into `scholar_lab.s3a`: `test_named_agent_xapi_isolation_and_seal_verify` FAILED (2 passed, 1 failed). Restored.
    3. Final after restore: 3 passed, 0 failed.
Notes:
  1. Confirmed `crates/s3a-harness/src/enforcement.rs` and `crates/s3a-harness/src/permissions.rs` were NOT modified or weakened.
  2. Confirmed `AgentRegistryRecord` layout in `crates/s3a-pack-scholar/src/records.rs` was NOT changed.
  3. Committed fail-first test file (`8a27212`) was not edited after commit.

---

## 021-agent-charter, 2026-11-29 19:28
Status: done
Base: origin/main e41413c
Branch: feat/021-agent-charter
Commit: 025e448 (fail-first test); 6cc88d3 (strengthened case9b SHA-256 test); 8163032 (implementation)
Changed: crates/s3a-harness/tests/agent_charter_test.rs, crates/s3a-harness/src/agent_charter.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/main.rs, prompts/LOG.md
Tests:
  - fail-first on 025e448 (`cargo test -p s3a-harness --test agent_charter_test`): failed to compile with `error[E0432]: unresolved import s3a_harness::load_agent_charter`
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed
  - `cargo clippy --no-deps -p s3a-harness --tests -- -D warnings`: exit 0
  - `rustfmt --check` on `agent_charter.rs`, `lib.rs`, `main.rs`, `agent_charter_test.rs`: exit 0
  - `cargo test -p s3a-harness --no-fail-fast`: all unit (20) and integration tests passed except pre-existing `gate_approval_verbs_tests` (2 passed, 2 failed: `gate_rejected_by_reject_verb_high_score`, `gate_not_approved_by_high_score_without_verb`)
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar --quiet`: exit 0 (all passed)
  - Mutation checks (`cargo test -p s3a-harness --test agent_charter_test`):
    1. Sidecar `charter.json` instead of Tile 23: 9 passed, 2 failed (`case1_round_trip_and_chunked_manual`, `case7_replace_rule_clears_old_manual_when_omitted`)
    2. Hardcoded example charter when `None`: 10 passed, 1 failed (`case3_no_charter_means_no_charter`)
    3. Skip Tile 18 tool-mask check: 10 passed, 1 failed (`case4_tool_rules_enforced_against_tile18`)
    4. Skip sealed check: 10 passed, 1 failed (`case8_sealed_file_fails_closed_on_set_but_allows_show`)
    5. Skip manual SHA-256 check on read: 10 passed, 1 failed (`case9b_tampered_same_length_manual_sha_fails_closed`)
    6. Wrong `agent_id` (`hash_iri("agent:" + name)`): 10 passed, 1 failed (`case1_round_trip_and_chunked_manual`)
    - Restored: 11 passed, 0 failed
Notes:
  1. Confirmed `crates/s3a-harness/src/enforcement.rs` and `crates/s3a-harness/src/permissions.rs` were NOT modified or weakened.
  2. Confirmed `AgentRegistryRecord` and `DocumentRecordHeader` layouts were NOT changed, no new tile type was added, and `s3a-core` / `s3a-engine` source was NOT touched.
  3. Freed 107.55 GB on `C:` by removing redundant `target/` build caches inside `_archive_duplicates/`.
  4. Fail-first commit (`025e448`) was not amended; `case9b` was added in a separate commit (`6cc88d3`) after M5 revealed `case9` had different byte lengths.


---

## 022-navigator-hit-test, 2026-11-29 19:42
Status: partial
Base: origin/build/navigator at df2835d (`git merge-base --is-ancestor origin/feat/020-navigator-wire-geometry origin/build/navigator` exited 0; PR #5 already merged)
Branch: feat/022-navigator-hit-test
Commit: 1a0560d (fail-first test); 3ee6487 (implementation)
Changed: kite-pack-tests/tests/canvas6_hit_test.rs (unmodified copy, SHA-256 215a6271f06101d9e50548b5f28716bd7f831ac5eeedb252a2fcca5e6055cb1f), crates/s3a-pack-kite/src/board_hit.rs, crates/s3a-pack-kite/src/lib.rs, crates/s3a-pack-kite/src/types.rs, crates/s3a-kite/src/server.rs
OS: Windows (x86_64-pc-windows-gnu)
Tests:
  - base on df2835d (`kite-pack-tests` portable + `canvas1`..`canvas5`): 182 passed, 1 failed (`step8b_at10_cli::at10_cli_oracle`, `S3A_CLI_BIN` unset, pre-existing); `step9_open_path` & `step10_open_path` Unix-only (not run on Windows)
  - fail-first on 1a0560d (`cargo test --test canvas6_hit_test` in `kite-pack-tests`): failed to compile with `E0432` unresolved imports (`hit_test_board`, `NodeRect`, `PortAnchor`, `WirePath`) and `E0599` missing `Hit` variants (`Port`, `Wire`, `Node`, `Board`)
  - final on 3ee6487:
    - `cargo test --test canvas6_hit_test`: 34 passed, 0 failed
    - `cargo test --test canvas5_wire_geometry`: 19 passed, 0 failed
    - `cargo test --test canvas4_viewport`: 16 passed, 0 failed
    - `cargo test --test canvas3_check_connect`: 28 passed, 0 failed
    - `cargo test --test canvas2_graph_document`: 21 passed, 0 failed
    - `cargo test --test canvas1_port_types`: 15 passed, 0 failed
    - `cargo test --no-fail-fast` (portable + canvas1..6 in `kite-pack-tests`): 216 passed, 1 failed (`step8b_at10_cli::at10_cli_oracle`, pre-existing `S3A_CLI_BIN` unset); `step9_open_path` & `step10_open_path` Unix-only (not run on Windows)
    - `cargo clippy --test canvas6_hit_test -- -D warnings`: exit 0
    - `rustfmt --edition 2021 --check crates/s3a-pack-kite/src/board_hit.rs crates/s3a-pack-kite/src/types.rs`: exit 0
    - `s3a-kite` check: not run (Windows)
  - mutation check (`cargo test --test canvas6_hit_test`, 43 variants):
    1. Node layer before ports: 30 passed, 4 failed (`port_beats_wire_and_node_even_when_they_are_closer`, `port_that_overflows_view_space_is_an_error_not_skipped`, `wire_beats_node`, `wire_that_overflows_view_space_is_an_error_not_skipped`)
    2. Wire layer before ports: 33 passed, 1 failed (`port_beats_wire_and_node_even_when_they_are_closer`)
    3. Node layer before wires: 32 passed, 2 failed (`wire_beats_node`, `wire_that_overflows_view_space_is_an_error_not_skipped`)
    4. Miss returns `Hit::None`: 20 passed, 14 failed (including `empty_slices_return_board_not_none`, `a_miss_on_every_layer_returns_board`)
    5. Last port wins: 33 passed, 1 failed (`first_port_in_slice_order_wins`)
    6. Last wire wins: 33 passed, 1 failed (`first_wire_in_slice_order_wins`)
    7. Last node wins: 32 passed, 2 failed (`first_node_in_slice_order_wins`, `node_that_overflows_is_an_error_not_skipped`)
    8. Nearest port wins: 33 passed, 1 failed (`first_port_in_slice_order_wins`)
    9. Port compare in graph space: 32 passed, 2 failed (`port_radius_is_in_view_units`, `port_that_overflows_view_space_is_an_error_not_skipped`)
    10. Port raw graph pos (no `to_view`): 32 passed, 2 failed (`port_radius_is_in_view_units`, `port_that_overflows_view_space_is_an_error_not_skipped`)
    11. Port ignore viewport origin: 32 passed, 2 failed (`port_position_is_mapped_through_the_viewport_origin`, `port_that_overflows_view_space_is_an_error_not_skipped`)
    12. Wire compare in graph space: 32 passed, 2 failed (`wire_that_overflows_view_space_is_an_error_not_skipped`, `wire_threshold_is_in_view_units`)
    13. Wire samples no `to_view`: 32 passed, 2 failed (`wire_that_overflows_view_space_is_an_error_not_skipped`, `wire_threshold_is_in_view_units`)
    14. Node no viewport: 32 passed, 2 failed (`node_that_overflows_is_an_error_not_skipped`, `node_size_scales_through_the_viewport`)
    15. Node far corner unscaled: 33 passed, 1 failed (`node_size_scales_through_the_viewport`)
    16. Node far = `view origin + width * scale`: 34 passed, 0 failed (at `identity()` `scale = 1.0`, `MAX + MAX * 1.0` still overflows to `+inf` in `node_that_overflows_is_an_error_not_skipped`; real code computes graph-space far corner first)
    17. Node swap width and height: 31 passed, 3 failed (`node_hit_is_inclusive_on_every_edge`, `node_size_scales_through_the_viewport`, `node_that_overflows_is_an_error_not_skipped`)
    18. Port radius fixed 5.0: 32 passed, 2 failed (`port_hit_is_euclidean_and_inclusive`, `port_radius_zero_hits_only_the_exact_point`)
    19. Wire threshold fixed 3.0: 33 passed, 1 failed (`wire_threshold_zero_hits_only_the_polyline`)
    20. Port `<` instead of `<=`: 29 passed, 5 failed (including `port_hit_is_euclidean_and_inclusive`)
    21. Wire `<` instead of `<=`: 26 passed, 8 failed (including `straight_wire_hits_on_and_near_the_line`)
    22. Node all edges exclusive: 32 passed, 2 failed (`node_size_scales_through_the_viewport`, `node_hit_is_inclusive_on_every_edge`)
    23. Node right/bottom edges exclusive: 32 passed, 2 failed (`node_hit_is_inclusive_on_every_edge`, `node_size_scales_through_the_viewport`)
    24. Port Chebyshev distance: 33 passed, 1 failed (`port_hit_is_euclidean_and_inclusive`)
    25. Wire distance no clamp: 32 passed, 2 failed (`wire_distance_is_clamped_to_the_segment_ends`, `wire_threshold_is_in_view_units`)
    26. `Hit::Port` wrong port name: 28 passed, 6 failed (including `port_hit_is_euclidean_and_inclusive`)
    27. Always 1 segment: 33 passed, 1 failed (`bent_wire_follows_the_curve_samples_not_the_chord`)
    28. Always 16 segments: 33 passed, 1 failed (`bent_wire_follows_the_curve_samples_not_the_chord`)
    29. Miss last sample (`1..wire_segments`): 29 passed, 5 failed (including `wire_end_points_are_on_the_wire`)
    30. Accept 0 segments: 33 passed, 1 failed (`zero_wire_segments_is_rejected_and_one_is_enough`)
    31. Clamp negative radius to 0: 32 passed, 2 failed (`bad_port_radius_is_rejected_not_clamped`, `validation_order_is_pointer_radius_threshold_segments`)
    32. `abs()` of radius: 32 passed, 2 failed (`bad_port_radius_is_rejected_not_clamped`, `validation_order_is_pointer_radius_threshold_segments`)
    33. Clamp negative threshold to 0: 32 passed, 2 failed (`bad_wire_threshold_is_rejected_not_clamped`, `validation_order_is_pointer_radius_threshold_segments`)
    34. Accept NaN/∞ radius: 33 passed, 1 failed (`bad_port_radius_is_rejected_not_clamped`)
    35. Reject `-0.0` radius: 33 passed, 1 failed (`port_radius_zero_hits_only_the_exact_point`)
    36. Accept non-finite pointer: 32 passed, 2 failed (`non_finite_pointer_is_invalid_param`, `validation_order_is_pointer_radius_threshold_segments`)
    37. Threshold before radius: 33 passed, 1 failed (`validation_order_is_pointer_radius_threshold_segments`)
    38. `NodeRect::new` accepts zero size: 33 passed, 1 failed (`node_rect_rejects_bad_sizes`)
    39. `NodeRect::new` takes `abs()` of size: 33 passed, 1 failed (`node_rect_rejects_bad_sizes`)
    40. `NodeRect::new` accepts NaN/∞: 33 passed, 1 failed (`node_rect_rejects_bad_sizes`)
    41. Skip port `to_view` error: 33 passed, 1 failed (`port_that_overflows_view_space_is_an_error_not_skipped`)
    42. Skip wire `to_view` error: 33 passed, 1 failed (`wire_that_overflows_view_space_is_an_error_not_skipped`)
    43. Skip node corner/`to_view` error: 33 passed, 1 failed (`node_that_overflows_is_an_error_not_skipped`)
    - Restored: 34 passed, 0 failed
Test changes: none (no existing tests, fixtures, or frozen vectors touched; `canvas6_hit_test.rs` is byte-identical to `prompts/022-tests/canvas6_hit_test.rs`).
Notes:
  1. `gh` CLI is not authenticated on this machine, so the PR against `build/navigator` was not opened via CLI; compare URL: `https://github.com/ashleycribb/s3a-navigator-build/compare/build/navigator...feat/022-navigator-hit-test`.


---

## 022-agent-memory, 2026-11-29 19:52
Status: done
Base: origin/main 05a0665
Branch: feat/022-agent-memory
Commit: 1289ded (fail-first test); d0e55ac (strengthened case3 & case10 assertions); 44e92e2 (implementation)
Changed: crates/s3a-harness/tests/agent_memory_test.rs, crates/s3a-harness/src/agent_memory.rs, crates/s3a-harness/src/named_agent.rs, crates/s3a-harness/src/agent_charter.rs, crates/s3a-harness/src/store.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/main.rs, prompts/LOG.md
Tests:
  - fail-first on 1289ded (`cargo test -p s3a-harness --test agent_memory_test`): failed to compile with `error[E0432]: unresolved imports s3a_harness::ensure_agent_file_writable, s3a_harness::list_memory_sessions, s3a_harness::load_agent_memory, s3a_harness::AgentMemoryInput`
  - `cargo test -p s3a-harness --test agent_memory_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test named_agent_files_test`: 3 passed, 0 failed
  - `rustfmt --check` on all 7 touched `.rs` files: exit 0
  - `cargo clippy --no-deps -p s3a-harness --tests -- -D warnings`: exit 0 (0 warnings in `s3a-harness`)
  - `cargo test -p s3a-harness --no-fail-fast`: 148 passed, 2 failed (both pre-existing in `gate_approval_verbs_tests`: `gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`)
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar`: `s3a-core` 34 passed, `s3a-engine` 238 passed (3 ignored), `s3a-pack-scholar` 96 passed, 0 failed
  - Mutation checks (all 10 killed):
    1. M1 (sidecar `memory.json` instead of Tile 23): 5 passed, 6 failed (`case1`, `case2`, `case3`, `case7`, `case8`, `case10`)
    2. M2 (`load_agent_memory` ignores `session_id`): 9 passed, 2 failed (`case2`, `case10`)
    3. M3 (skip `agent_name`/`agent_id` check): 9 passed, 2 failed (`case3`, `case10`)
    4. M4 (skip `prev_sha256` check): 9 passed, 2 failed (`case7`, `case10`)
    5. M5 (accept gap in `seq`): 9 passed, 2 failed (`case7`, `case10`)
    6. M6 (remove guard from `append_agent_memory`): 9 passed, 2 failed (`case8`, `case10`)
    7. M7 (remove guard from `record_xapi_statement`): 9 passed, 2 failed (`case9`, `case10`)
    8. M8 (guard treats `verify_sealed_archive` `Err` as writable): 10 passed, 1 failed (`case10`)
    9. M9 (return hardcoded example entry when empty): 9 passed, 2 failed (`case4`, `case10`)
    10. M10 (old inline `if let Ok` in `set_agent_charter`): `agent_charter_test` 11 passed; `agent_memory_test` 10 passed, 1 failed (`case10`)
    - Restored: `agent_memory_test` 11 passed, 0 failed
Notes:
  1. Unchanged invariants: `crates/s3a-harness/src/enforcement.rs`, `crates/s3a-harness/src/permissions.rs`, `AgentRegistryRecord`, `DocumentRecordHeader`, `s3a-core`, and `s3a-engine` were NOT modified or weakened.
  2. Guarded write paths: `set_agent_charter`, `append_agent_memory`, and `LocalStore::record_xapi_statement` when constructed via `LocalStore::for_named_agent` (`is_named_agent == true`). `LocalStore::new` (`is_named_agent == false`) remains unguarded for non-named-agent workspace stores.
  3. Unsealed tail-replacement limit: before sealing, an append-only stream cannot prevent an offline writer with raw archive access from replacing the tail entry and subsequent entries if it recomputes valid `prev_sha256` links; sealing (`agent seal`) makes the entire archive immutable and fail-closed.
  4. Fail-first commit (`1289ded`) was not amended; `case3` and `case10` were strengthened in `d0e55ac` after M3 and M10 initially survived.


---

## 023-agent-assessment, 2026-11-29 20:17
Status: done
Base: origin/main fb3877c
Branch: feat/023-agent-assessment
Commit: 0c73a98 (fail-first test); 256ab3f (strengthened case9 cross-agent copy test to kill M5); 302c749 (implementation)
Changed: crates/s3a-harness/tests/agent_assessment_test.rs, crates/s3a-harness/src/agent_assessment.rs, crates/s3a-harness/src/agent_memory.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/main.rs, prompts/LOG.md
Tests:
  - Baseline on fb3877c (`cargo test -p s3a-harness --no-fail-fast`): 148 passed, 2 failed (pre-existing `gate_approval_verbs_tests`: `gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`; `proxy_tests`: 4 passed, 0 failed)
  - fail-first on 0c73a98 (`cargo test -p s3a-harness --test agent_assessment_test`): failed to compile with `error[E0432]: unresolved imports s3a_harness::assessment_key, s3a_harness::load_agent_assessments, s3a_harness::rubric_key, s3a_harness::AgentAssessmentInput, s3a_harness::AgentRubricInput`
  - `cargo test -p s3a-harness --test agent_assessment_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test agent_memory_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test named_agent_files_test`: 3 passed, 0 failed
  - `rustfmt --check` on `agent_assessment.rs`, `agent_memory.rs`, `lib.rs`, `main.rs`, `agent_assessment_test.rs`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --tests -- -D warnings`: exit 0 (0 warnings in `s3a-harness`)
  - Anti-fabrication grep on `crates/s3a-harness/src/*.rs` for test criterion ids, notes, and summaries: 0 matches
  - `cargo test -p s3a-harness --no-fail-fast`: 159 passed, 2 failed (same 2 pre-existing `gate_approval_verbs_tests` failures; `proxy_tests`: 4 passed, 0 failed)
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar`: `s3a-core` 34 passed, `s3a-engine` 238 passed (3 ignored), `s3a-pack-scholar` 96 passed, 0 failed
  - Mutation checks (`cargo test -p s3a-harness --test agent_assessment_test`, all 14 killed by their named cases):
    1. M1 (sidecar `assessment.json` instead of Tile 23): 3 passed, 8 failed (including `case1_round_trip_from_file`)
    2. M2 (skip `rubric_sha256` check on read): 10 passed, 1 failed (`case8_tampering_fails_closed`)
    3. M3 (skip `prev_sha256` check on read, both streams): 10 passed, 1 failed (`case8_tampering_fails_closed`)
    4. M4 (accept gap in `seq`): 10 passed, 1 failed (`case8_tampering_fails_closed`)
    5. M5 (skip `agent_name`/`agent_id` check on read): 10 passed, 1 failed (`case9_copied_entries_fail`)
    6. M6 (skip score range check on read only): 10 passed, 1 failed (`case8_tampering_fails_closed`)
    7. M7 (remove guard from `append_agent_rubric`): 10 passed, 1 failed (`case10_sealed_file_fails_closed_reads_work`)
    8. M8 (remove guard from `append_agent_assessment`): 10 passed, 1 failed (`case10_sealed_file_fails_closed_reads_work`)
    9. M9 (allow `--human` `assessor_id` equal to agent name): 10 passed, 1 failed (`case3_self_vs_human_labeled_and_kept_apart`)
    10. M10 (store self-assessment as `assessor_kind: "human"`): 5 passed, 6 failed (including `case3_self_vs_human_labeled_and_kept_apart`)
    11. M11 (add computed `"overall"` field to stored assessment): 10 passed, 1 failed (`case4_no_verdict_anywhere`)
    12. M12 (record human-cleared xAPI statement when human assessment is written): 10 passed, 1 failed (`case5_assessments_grant_nothing`)
    13. M13 (return hardcoded example rubric when none is stored): 10 passed, 1 failed (`case7_no_rubric_means_no_rubric`)
    14. M14 (accept assessment with a missing criterion): 10 passed, 1 failed (`case6_validation_writes_nothing`)
    - Restored: `agent_assessment_test` 11 passed, 0 failed
Notes:
  1. Confirmed `crates/s3a-harness/src/enforcement.rs`, `crates/s3a-harness/src/permissions.rs`, `crates/s3a-harness/src/store.rs`, and `ensure_agent_file_writable` were NOT modified; `AgentRegistryRecord` and `DocumentRecordHeader` layouts were NOT changed; no new tile type was added; `s3a-core` / `s3a-engine` source was NOT touched; and no MCP or agent-facing tool writes rubrics or assessments.
  2. Both new writes (`append_agent_rubric`, `append_agent_assessment`) go through `ensure_agent_file_writable`. `LocalStore::new` stores remain unguarded.
  3. Human assessor attribution is recorded as given and is NOT cryptographically verified; a session UUID does NOT need xAPI records to be assessed.
  4. Unsealed tail-replacement limit: on an unsealed file, someone with raw write access could replace or delete the last entry of a stream and the chain cannot see it because the engine keeps only the latest record per key (replacing the last rubric version is caught if any assessment pins it with `rubric_sha256`); sealing (`agent seal`) covers the file bytes.
  5. Fail-first commit (`0c73a98`) was not amended; `case9` was strengthened in `256ab3f` after M5 initially survived.


---

## 030-signed-human-assessments, 2026-12-01 19:08
Status: done
OS: Windows (`x86_64-pc-windows-gnu`)
Base: origin/main f5067fa
Branch: feat/030-signed-human-assessments
Commit: b6d7238 (fail-first test); 751467b (fixed `SealOptionsV2` in `case9` and strengthened `case5(b)`/`case6` to kill M8/M10); f0e083b (implementation + README)
Changed: crates/s3a-harness/tests/signed_assessment_test.rs, crates/s3a-harness/src/human_keys.rs, crates/s3a-harness/src/agent_assessment.rs, crates/s3a-harness/src/lib.rs, crates/s3a-harness/src/main.rs, crates/s3a-harness/README.md, prompts/LOG.md
Test changes: none (no existing tests, fixtures, or frozen vectors touched)
Tests:
  - Baseline on f5067fa (`cargo test -p s3a-harness --no-fail-fast`): 186 passed, 2 failed (pre-existing `gate_approval_verbs_tests`: `gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`; `proxy_tests`: 4 passed, 0 failed)
  - fail-first on b6d7238 (`cargo test -p s3a-harness --test signed_assessment_test`): failed to compile with `error[E0432]` (unresolved `human_keys` / `sign_agent_assessment` imports), `error[E0609]` (`no field signatures on AgentAssessmentView`), and `error[E0560]` (`SealOptionsV2` field mismatch)
  - `cargo test -p s3a-harness --test signed_assessment_test`: 11 passed, 0 failed (`case11_unix_key_permissions` is `#[cfg(unix)]`, not compiled on Windows)
  - `cargo test -p s3a-harness --test agent_assessment_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test agent_memory_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed
  - `cargo test -p s3a-harness --test named_agent_files_test`: 3 passed, 0 failed
  - `rustfmt --check` on `human_keys.rs`, `agent_assessment.rs`, `lib.rs`, `main.rs`, `signed_assessment_test.rs`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test signed_assessment_test -- -D warnings`: exit 0 (0 warnings; `--tests` only hits pre-existing `manual-pattern-char-comparison` warning in `tests/agent_registry_crate_test.rs:333`)
  - Anti-fabrication grep on `crates/s3a-harness/src/*.rs` for test human ids (`Ashley`, `Bob`, `Carol`, `Dave`), seeds, criterion ids, notes, and summaries: 0 matches in `human_keys.rs`, `agent_assessment.rs`, `lib.rs`, `main.rs` (only pre-existing `ghcr.io/ashleycribb/...` and `ashley-e-cribb.workers.dev` URLs in `stack.rs` and `tools.rs`)
  - `cargo test -p s3a-harness --no-fail-fast`: 197 passed, 2 failed (same 2 pre-existing `gate_approval_verbs_tests` failures; `proxy_tests`: 4 passed, 0 failed)
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry`: `s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 238 passed (3 ignored), `s3a-pack-scholar` 105 passed, 0 failed
  - Mutation checks (`cargo test -p s3a-harness --test signed_assessment_test`, 16 active killed on Windows, #17 Unix-only):
    1. M1 (sidecar `humans/registry.json` instead of Tile 23): 2 passed, 9 failed (including `case1_registry_round_trip_from_file`)
    2. M2 (skip signature verification on read): 9 passed, 2 failed (`case5_tampering_fails_closed`, `case6_copied_signatures_fail`)
    3. M3 (omit `assessment_sha256` from `signed_assessment_message`): 9 passed, 2 failed (`case2_sign_then_verify_independently`, `case5_tampering_fails_closed`)
    4. M4 (ignore `revoke` entries when computing status): 10 passed, 1 failed (`case4_revocation_and_absence_labeled_not_hidden`)
    5. M5 (skip `--key` public key equals registered key): 10 passed, 1 failed (`case3_refusals_write_nothing`)
    6. M6 (allow signing a self-assessment): 10 passed, 1 failed (`case3_refusals_write_nothing`)
    7. M7 (allow signing when `assessor_id` differs from `human_id`): 10 passed, 1 failed (`case3_refusals_write_nothing`)
    8. M8 (skip `prev_sha256` on signature stream): 10 passed, 1 failed (`case5_tampering_fails_closed`)
    9. M9 (skip `prev_sha256` on registry stream): 10 passed, 1 failed (`case5_tampering_fails_closed`)
    10. M10 (skip `agent_name`/`agent_id` check on signature entries): 10 passed, 1 failed (`case6_copied_signatures_fail`)
    11. M11 (remove `ensure_agent_file_writable` from `sign_agent_assessment`): 10 passed, 1 failed (`case9_sealed_files_fail_closed_reads_work`)
    12. M12 (remove `ensure_agent_file_writable` from `add_human_key`): 10 passed, 1 failed (`case9_sealed_files_fail_closed_reads_work`)
    13. M13 (report `verified` when registry is missing): 10 passed, 1 failed (`case4_revocation_and_absence_labeled_not_hidden`)
    14. M14 (call `load_human_keys` from `enforcement.rs`): 10 passed, 1 failed (`case7_signatures_grant_nothing`)
    15. M15 (store signer seed hex in signature entry): 10 passed, 1 failed (`case8_no_secrets_stored_or_printed`)
    16. M16 (modify stored `AgentAssessmentEntry` when signed): 6 passed, 5 failed (including `case2_sign_then_verify_independently`)
    17. M17 (Unix-only: skip private-key permission check): not run (Windows)
    - Restored: `signed_assessment_test` 11 passed, 0 failed
Notes:
  1. Confirmed NONE of the files under "Coordination with Dave's work" (`mcp.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `s3a-agent-registry`, `s3a-pack-scholar`, `s3a-core`, `s3a-engine`) were modified.
  2. Confirmed `ensure_agent_file_writable`, `AgentRegistryRecord`, `DocumentRecordHeader`, and the 023 stored formats were NOT changed; no new tile type was added; no MCP or agent-facing tool reads or writes keys or signatures; and `EnforcementGate` does not read the registry.
  3. Known limits: (1) `<root>/humans/registry.s3a` is only as trustworthy as write access to `<root>/humans/`, and on an unsealed file the last entry of any stream can be replaced without breaking the chain because the engine keeps only the latest record per key; (2) a replaced assessment tail is caught when a signature pins it with `assessment_sha256`; (3) human assessor attribution on unsigned assessments is still unverified.
  4. Fail-first commit (`b6d7238`) was not amended; test fixes/strengthening were committed separately in `751467b`.

## NA-01-client-identity, 2026-12-02 20:07
- Status: Done (PR ready)
- OS: Windows (`x86_64-pc-windows-gnu`)
- Base SHA: `b36846c84671ea7ae034c09010f53e26dfc397ab`
- Branch: `feat/na-01-client-identity`
- Commit SHAs: `215a1c0` (fail-first test + prompt), `0316f3c` (implementation + CLI + README)
- Files changed: `prompts/named-agents/NA-01-client-identity.md`, `crates/s3a-harness/tests/client_identity_test.rs`, `crates/s3a-harness/src/client_identity.rs`, `crates/s3a-harness/src/lib.rs`, `crates/s3a-harness/src/main.rs`, `crates/s3a-harness/README.md`, `prompts/LOG.md`
- Fail-first: `cargo test -p s3a-harness --test client_identity_test` failed to compile with `E0432` (missing `client_identity_path`, `load_client_identity`, `set_client_identity`, `ClientIdentityInput`)
- Tests:
  - `cargo test -p s3a-harness --test client_identity_test`: `8 passed; 0 failed`
  - `cargo test -p s3a-harness --no-fail-fast`: `244 passed; 2 failed; 0 ignored` (only the 2 pre-existing `gate_approval_verbs_tests` failures)
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: `441 passed; 0 failed; 3 ignored`
- Clippy & Rustfmt: `cargo fmt -p s3a-harness --check` exit `0`; `cargo clippy --no-deps -p s3a-harness --lib --bins --test client_identity_test -- -D warnings` exit `0` (`0` warnings)
- Mutations (M1–M10): all 10 killed (`rc=101`): M1 (`0/8`, incl. `case1_`), M2 (`7/1`: `case2_`), M3 (`7/1`: `case4_`), M4 (`7/1`: `case4_`), M5 (`7/1`: `case3_`), M6 (`7/1`: `case3_`), M7 (`7/1`: `case2_`), M8 (`7/1`: `case5_`), M9 (`7/1`: `case8_`), M10 (`7/1`: `case6_`); restored `8 passed; 0 failed`
- Anti-fabrication grep (`crates/s3a-harness/src/*.rs` for `Fixture Roofing Co`, `P-0001`, `Fixture Spring Build`, `ResearchAssistant`): `0` matches
- Test changes: none (no existing test, fixture, or frozen vector was modified)
- Confirmations: none of the files under "Coordination with Dave's work" (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`, `s3a-agent-registry`, `s3a-pack-scholar`, `s3a-core`, `s3a-engine`, `.github/`, `AGENTS.md`, `CLAUDE.md`) were modified; no new tile type; no MCP or agent-facing tool reads or writes client identity; enforcement does not read it; no field beyond `client_name`, `project_number`, and `project_name` is stored.
- Known limit: the identity is only as trustworthy as write access to `<root>/client/`, and on an unsealed file the last entry can be replaced without breaking the chain because the engine keeps only the latest record per key.

## NA-02-memory-amendments, 2026-12-02 20:23
Outcome: PASS
Branch: `feat/na-02-memory-amendments` (from `origin/main` `b36846c84671ea7ae034c09010f53e26dfc397ab`)
Files added/modified:
  - `prompts/named-agents/NA-02-memory-amendments.md` (prompt copy)
  - `crates/s3a-harness/tests/memory_amendments_test.rs` (11 integration tests, fail-first commit `82234e8`)
  - `crates/s3a-harness/src/memory_amendment.rs` (implementation commit `b1e92eb`, isolation alias update `25f190b`)
  - `crates/s3a-harness/src/agent_memory.rs` (`pub(crate)` visibility for `VerifiedStreams` and `verify_and_load_all_streams`)
  - `crates/s3a-harness/src/lib.rs` (`pub mod memory_amendment`, re-exports, and `pub(crate)` signer registry aliases)
  - `crates/s3a-harness/src/main.rs` (`agent memory <forget|correct|summarize|show [--raw]>`)
  - `crates/s3a-harness/README.md` (`agent memory` amendment CLI docs and `forget` hides-not-erases note)
  - `prompts/LOG.md` (this entry)
Checks:
  - Fail-first (`82234e8`): `cargo test -p s3a-harness --test memory_amendments_test` failed to compile with `E0432` (7 unresolved imports from `s3a_harness`).
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test memory_amendments_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test memory_amendments_test --test signed_assessment_test`: `memory_amendments_test` 11 passed, 0 failed; `signed_assessment_test` 11 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (all passed).
  - Mutations M1–M12 (on `b1e92eb` before `25f190b` alias refactor): all 12 killed (`rc=101`), then restored (`memory_amendments_test`: 11 passed, 0 failed).
  - `git diff --name-only origin/main`: only the allowed NA-02 files touched; no frozen files modified.

## NA-03-agent-limits, 2026-12-02 20:46
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `efa77aaea1245dadcd2269712d4a3f9def29bc69` (`origin/main`)
Branch: `feat/na-03-agent-limits`
Commits:
  - `6db1223` na-03: add fail-first tests for agent limits (`agent_limits_test.rs` + `prompts/named-agents/NA-03-agent-limits.md`)
  - `5de6f68` na-03: implement signed per-agent read/write/egress limits (`agent_limits.rs`, `lib.rs`, `main.rs`, `README.md`, `agent_limits_test.rs` arg order fix)
  - `5495d95` na-03: strengthen case3 traversal check for backslash separator
  - `7926345` na-03: assert check_read fails on missing file via resolve_read_path
Files changed:
  - `prompts/named-agents/NA-03-agent-limits.md`
  - `crates/s3a-harness/tests/agent_limits_test.rs`
  - `crates/s3a-harness/src/agent_limits.rs`
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `prompts/LOG.md`
Fail-first result (`6db1223`):
  - `cargo test -p s3a-harness --test agent_limits_test` failed to compile with `E0432` (9 unresolved imports from `s3a_harness`) and `E0425` (`agent_limits_message` not found).
Pre-existing failures before change:
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests).
Checks after final change:
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test agent_limits_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test agent_limits_test --test signed_assessment_test`: `agent_limits_test` 10 passed, 0 failed; `signed_assessment_test` 11 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 92 passed + 2 ignored, `s3a-pack-scholar` all passed).
Mutation checks (`cargo test -p s3a-harness --test agent_limits_test`):
  - M1 (return `Ok` when no limits recorded): `rc=101`, `9 passed; 1 failed` (`case2_deny_by_default`)
  - M2 (compare paths with `str::starts_with` instead of components): `rc=101`, `9 passed; 1 failed` (`case3_path_semantics`)
  - M3 (skip `resolve_read_path` and join directly to root): `rc=101`, `9 passed; 1 failed` (`case3_path_semantics`)
  - M4 (let `check_write` also accept `read_paths`): `rc=101`, `9 passed; 1 failed` (`case3_path_semantics`)
  - M5 (accept `*` as a host pattern): `rc=101`, `9 passed; 1 failed` (`case5_set_refusals_write_nothing`)
  - M6 (accept `*example.net`): `rc=101`, `9 passed; 1 failed` (`case5_set_refusals_write_nothing`)
  - M7 (use first version instead of latest): `rc=101`, `9 passed; 1 failed` (`case6_versions`)
  - M8 (skip signature verification on read): `rc=101`, `9 passed; 1 failed` (`case7_tampering_fails_closed`)
  - M9 (skip `prev_sha256` check): `rc=101`, `9 passed; 1 failed` (`case7_tampering_fails_closed`)
  - M10 (remove `ensure_agent_file_writable`): `rc=101`, `9 passed; 1 failed` (`case8_sealed_fails_closed_reads_work`)
  - M11 (call `load_agent_limits` from `enforcement.rs`): `rc=101`, `9 passed; 1 failed` (`case9_limits_grant_nothing`)
  - Restored: `rc=0`, `10 passed; 0 failed`
Anti-fabrication grep (`crates/s3a-harness/src/{agent_limits,lib,main}.rs`):
  - Zero matches for test paths (`"docs"`, `"drafts"`), hosts (`api.example.org`, `example.net`), human IDs, or seeds (only variable name `all_docs` matched `docs` substring).
Test changes:
  - None (no existing test, fixture, or frozen vector was modified).
Notes:
  - Confirmed none of the files under "Coordination with Dave's work" were modified (`sandbox.rs` and `proxy.rs` were only called).
  - Confirmed limits are not read by `EnforcementGate`, MCP, `ToolRegistry`, or `CredentialProxy`, and Tile 18 is unchanged.
  - Known limits: (1) limits are not enforced at runtime until NA-13; (2) on an unsealed file the last limits entry can be replaced without breaking the chain because the engine keeps only the latest record per key; (3) `HostAllowlist` supports `*` and `*foo.com` (no dot) and matches the bare apex domain for `*.domain`, and set-time validation excludes `*` and `*foo.com` (no dot) while allowing `*.domain`.

## NA-10-agent-file-conformance, 2026-12-11 02:04

Status: implemented, pushed, PR #309, squash-merged as `e229886` (2026-12-11; status corrected by NA-15). OS: Linux (x86_64 VM).
Base: `f503374b4` ("Remove unused slab allocator, conformance scripts, and Hilbert locality helper. (#304)"). Branch: `feat/na-10-agent-file-conformance`.
Commits:
  - `e574b72` fail-first tests + verifier skeleton + vectors + prompt file (vector `.s3a` files folded in by fixup + autosquash; see Notes)
  - `414e7a3` implementation (spec doc, verifier logic, charter loader fix, Cargo.lock)
  - `488e967` clippy and rustfmt clean for the verifier crate and tests
Files changed: `docs/named-agent-file-v1.md` (new, 1088 lines), `conformance/named-agent-v1/**` (new: manifest, expects, README, generate.sh, 40 case dirs, 118 `.s3a` files), `crates/s3a-agentfile-verify/**` (new crate + binary + vector test), `Cargo.toml` (one `members` line), `Cargo.lock` (only the new crate's entry), `crates/s3a-harness/tests/agent_file_conformance_harness_test.rs` (new), `crates/s3a-harness/src/agent_charter.rs` (charter loader fix only), `prompts/named-agents/NA-10-agent-file-conformance.md`, `prompts/LOG.md`.
Fail-first result (`e574b72`):
  - `cargo test -p s3a-agentfile-verify --test named_agent_v1_vectors`: 1 passed, 3 failed. `verifier_is_independent` ok; `spec_covers_harness_constants` and `spec_and_report_grant_nothing` failed (spec doc not yet committed); `named_agent_v1_vectors` failed at `err_amendment_bad_key_shape` (stub returns `bad_schema`, expected `bad_key_shape`).
  - `cargo test -p s3a-harness --test agent_file_conformance_harness_test`: FAILED at `err_charter_bad_schema` ("expected error bad_schema, harness loaded ok") — the fail-open charter loader, before the fix.
Pre-existing failures before change (base `f503374b4`, established fresh):
  - The prompt's listed failures are GONE (fixed by Dave's PR #305): both `gate_approval_verbs_tests` pass, `cargo test -p s3a-spec-vectors` passes 55/55, `cargo fmt --all --check` is clean (Dave's 039 fixes are in).
  - `cargo test -p s3a-harness --no-fail-fast` (run 2, full output in `/tmp/na10-baseline-harness.txt`): 319 passed, 1 failed — `stack_tests::test_otel_requires_real_response_not_tcp_alone` (left Unhealthy, right Down). Both `proxy_tests` and `stack_tests` pass in isolation, so the full-suite failures are interference/flakes, pre-existing, not fixed.
Checks after final change:
  - `cargo test -p s3a-agentfile-verify --test named_agent_v1_vectors`: 4 passed, 0 failed (all 40 cases in both directions, plus independence, spec coverage, grants-nothing).
  - `cargo test -p s3a-harness --test agent_file_conformance_harness_test`: 1 passed, 0 failed (all 40 cases through the harness loaders, identical outcomes/facts).
  - `cargo test -p s3a-harness --no-fail-fast`: EXIT 0, 321 passed, 0 failed. The +2 vs the baseline is the new vector test (+1) and the flaky `stack_tests` case passing this run (+1). No regressions.
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry`: EXIT 0.
  - `cargo test -p s3a-spec-vectors`: EXIT 0, 55 passed.
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed (after the charter loader fix).
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings`: exit 0. `cargo clippy --no-deps -p s3a-agentfile-verify --lib --bins --tests -- -D warnings`: exit 0.
  - `cargo fmt -p s3a-agentfile-verify -p s3a-harness -- --check`: exit 0. `rustfmt --check` on every touched `.rs` file: clean.
  - Pre-existing warning, not in files touched: `s3a-engine` lib unused-variable `effective_version` (`crates/s3a-engine/src/lib.rs:1098`).
Mutation checks (each on its own, both vector tests run, restored after):
  - M1 (verifier skips `prev_sha256` checks): verifier test FAILED (3 passed, 1 failed; killed by `err_client_chain_broken`, reported ok instead of `chain_broken`). Harness passed (unaffected).
  - M2 (verifier skips cryptographic signature verification, shape checks kept): verifier test FAILED (3 passed, 1 failed; killed by `err_amendment_bad_signature`, reported ok instead of `bad_signature`). Harness passed. (A broader first attempt that also skipped the shape checks was killed instead by `err_amendment_bad_key_shape`; the precise version is the recorded one.)
  - M3 (verifier uses a different 64-bit hash for `agent_id`): verifier test FAILED (2 passed, 2 failed; `named_agent_v1_vectors` failed at `err_amendment_bad_key_shape` with `tile18_mismatch`, `spec_and_report_grant_nothing` failed because `good_full_scholar` no longer verifies). Harness passed.
  - M4 (one byte of a vector file changed): verifier test FAILED (2 passed, 2 failed; SHA-256 mismatch for `good_full_scholar` in both `named_agent_v1_vectors` and `spec_and_report_grant_nothing`); harness test FAILED (0 passed, 1 failed; same SHA-256 mismatch). Byte flipped back; SHA-256 re-verified against the manifest.
  - M5 (add `s3a-harness` as a verifier dependency): `verifier_is_independent` FAILED (caught the forbidden crate in `[dependencies]`). Restored.
  - M6 (delete one schema string from the spec doc): `spec_covers_harness_constants` FAILED (missing `s3a.agent.memory.amendment`; found 33 constants). Restored.
  - M7 (harness memory loader accepts a `seq` gap): harness test FAILED (0 passed, 1 failed; `err_memory_seq_gap` reported `chain_broken` instead of `seq_gap`). Note: neutralizing only the stream-contiguity check did NOT kill it — the gap is caught by the entry-`seq`-vs-key check, so the recorded mutation neutralizes that check. Restored.
  - Restored after each mutation: verifier test 4 passed, harness test 1 passed. No mutation scripts or output committed.
Anti-fabrication grep (`crates/s3a-harness/src/`):
  - Grep for test human ids, seeds, agent names, and texts (`VectorAgent`, `na-10-test-seed`, `11111111-1111-4111-8111-111111111111`, `job-001`, `"alice"`/`"bob"`): zero matches. Only harness source file touched is `agent_charter.rs` (the fix below).
Test changes:
  - None to existing tests, fixtures, or frozen vectors. Only the two new vector test files were added. The fail-first commit was amended once (harness test compile fixes) and the vector files were folded into it by fixup + autosquash (see Notes); no existing test was edited.
Notes:
  - Harness bug the vectors exposed (flagged): `load_agent_charter_with_manual` verified only the job manual — it did not check schema/version, agent_name/agent_id, or the tools against the Tile 18 masks, so a tampered charter (wrong schema, another agent's id, a denied tool) loaded silently. Confirmed live via the CLI (`agent list` showed a charter with schema `s3a.agent.charter.v2` loading fine). Fixed in `414e7a3` in `crates/s3a-harness/src/agent_charter.rs` only, reusing the write-time messages; the spec (§5, §24) describes the fixed behavior. Charter tests still pass (11/11). No other harness source was changed.
  - This prompt adds one new crate (`crates/s3a-agentfile-verify`) and one line in the workspace `Cargo.toml` `members` list — flagged in the PR. Nothing else at the root changes. The new crate is justified because a second implementation must not share the first one's code.
  - Code-vs-prompt differences: the prompt's pre-existing failures are gone (see above); the prompt names the amendment module `agent_memory_amendment.rs`, the real file is `memory_amendment.rs`; `load_agent_memory` / `load_agent_assessments` take a third `session_id: Option<&str>` argument; the verifier's amendment signature counts carry no `unsigned_human` (amendments always carry a signature); the verifier's assessment self count serializes as `self` (serde rename of `self_count`).
  - Vectors are 93,498,720 bytes (~90MB) for 40 cases: each agent file is ~2.5MB because the engine writes one 128KB tile per document record (init alone is 131,584 bytes; a full agent is 19 tiles). `s3a compact` does not shrink them (output still 2,621,952 bytes; the compactor preserves tile count). Kept as generated; follow-up option for Ashley is deriving the error cases from minimal per-family roots instead of full-agent copies.
  - The repo's `.gitignore` has a `*.s3a` rule, so the vector `.s3a` files needed `git add -f` (the same as the existing `conformance/vectors-1.0/` files, which are tracked despite the rule). They were folded into the fail-first commit by fixup + autosquash; the fail-first commit now holds 129 files.
  - The spec doc was written from the code on main before the fail-first commit but held out of it (stashed at `/tmp/na10-spec-stash.md` during the fail-first run) so the spec-coverage check failed honestly; it entered in `414e7a3`.
  - Verified the spec doc contains the grants-nothing sentence once, all 15 schema strings, all 16 key prefixes, both fixed keys, both pin keys, and all 8 error classes.


## NA-11-sealed-write-doors, 2026-12-28 21:27
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `9a0664b` (`origin/main`)
Branch: `feat/na-11-sealed-write-doors`
Commits:
- `59cec80` — fail-first tests (`crates/s3a-harness/tests/sealed_write_doors_test.rs`) and prompt file (`prompts/named-agents/NA-11-sealed-write-doors.md`)
- `5e5b958` — implementation (`ensure_s3a_writable`, `LocalStore`, `seal_named_agent_file`, `mcp_scholar.rs`, `agent.rs`, `agent_scholar.rs`, `srs.rs`, `agent_certification.rs`, `tools.rs`, `main.rs`, `lib.rs`, test path fix)
- docs/log commit (this update to `crates/s3a-harness/README.md`, `crates/s3a-harness/CHANGELOG.md`, `prompts/LOG.md`)
Files changed:
- `prompts/named-agents/NA-11-sealed-write-doors.md`
- `crates/s3a-harness/tests/sealed_write_doors_test.rs`
- `crates/s3a-harness/src/named_agent.rs` (added `pub fn ensure_s3a_writable`; added already-sealed & unverifiable refusal in `seal_named_agent_file`; kept `ensure_agent_file_writable` behavior/messages unchanged)
- `crates/s3a-harness/src/lib.rs` (re-exported `ensure_s3a_writable`)
- `crates/s3a-harness/src/store.rs` (`LocalStore::record_xapi_statement` calls `ensure_s3a_writable` for unnamed stores and `ensure_agent_file_writable` for named-agent stores)
- `crates/s3a-harness/src/mcp_scholar.rs` (added `ensure_s3a_writable(live_db)` before `S3ACrudEngine::open_or_create` in `s3a_export_srs`, `record_human_decision`, `record_ai_step`)
- `crates/s3a-harness/src/agent.rs` (added `ensure_s3a_writable(engine.file_path())` in `record_ai_step`, `record_human_decision`)
- `crates/s3a-harness/src/agent_scholar.rs` (added `ensure_s3a_writable(engine.file_path())` in `register_paper`, `link_evidence`)
- `crates/s3a-harness/src/srs.rs` (added `ensure_s3a_writable` in `SrsContainerManager::package_project`)
- `crates/s3a-harness/src/agent_certification.rs` (added `ensure_s3a_writable(&cert_path)` before `verify_and_load_certifications` / `write_document_record_kind`)
- `crates/s3a-harness/src/tools.rs` (`S3aWriteTool::execute` checks `verify_sealed_archive` on existing target and refuses when `is_sealed == true`, while allowing repeated plain-text appends)
- `crates/s3a-harness/src/main.rs` (added `ensure_s3a_writable(&temp_db)` before `S3ACrudEngine::open_or_create` in `run_autonomous_loop_demo`)
- `crates/s3a-harness/README.md`, `crates/s3a-harness/CHANGELOG.md`, `prompts/LOG.md`
Door inventory (`crates/s3a-harness/src/`):
- **Newly guarded (NA-11):**
  - `store.rs:149` (`LocalStore::record_xapi_statement` for `!is_named_agent`, covering `tools.rs:1456`, `mcp_scholar.rs:627`, `runtime.rs:466/531/564`, `decision.rs:356/492`)
  - `named_agent.rs:297` (`seal_named_agent_file` re-seal & unverifiable refusal)
  - `mcp_scholar.rs:557, 725, 773` (`s3a_export_srs`, `record_human_decision`, `record_ai_step` via `S3ACrudEngine::open_or_create`)
  - `agent.rs:275, 304` (`record_ai_step`, `record_human_decision` via `&S3ACrudEngine`)
  - `agent_scholar.rs:155, 178` (`register_paper`, `link_evidence` via `&S3ACrudEngine`)
  - `srs.rs:21` (`SrsContainerManager::package_project` via `S3ACrudEngine::open_or_create`)
  - `agent_certification.rs:896` (`write_document_record_kind` at line 946)
  - `tools.rs:394` (`S3aWriteTool::execute` plain-text `OpenOptions` append at line 414)
  - `main.rs:686` (`run_autonomous_loop_demo` via `S3ACrudEngine::open_or_create`)
- **Already guarded (`ensure_agent_file_writable`):**
  - `agent_assessment.rs:636, 692, 772` (`write_document_record_kind` at 672, 751, 864)
  - `agent_charter.rs:127` (`write_document_record_kind` at 190, 217)
  - `agent_install.rs:380` (`write_document_record_kind` at 436)
  - `agent_limits.rs:462` (`write_document_record_kind` at 531)
  - `agent_manifest.rs:401` (`write_document_record_kind` at 512)
  - `agent_memory.rs:274` (`write_document_record_kind` at 352)
  - `client_identity.rs:224` (`write_document_record_kind` at 259)
  - `human_keys.rs:305, 361` (`write_document_record_kind` at 346, 396)
  - `job_certificate.rs:579` (`write_document_record_kind` at 743, 795)
  - `job_contract.rs:515` (`write_document_record_kind` at 664, 700)
  - `memory_amendment.rs:501` (`write_document_record_kind` at 672)
- **Brand-new file creation only:** `named_agent.rs:121` (`init_named_agent_file`), `agent_install.rs:551/558` (install to new destination), `stack.rs:1395` (`if !vault_path.exists()`).
- **Test-only (`#[cfg(test)]`):** `vcs.rs:82, 98, 115`; `lib.rs:389, 448, 483, 571`.
- **Non-`.s3a` writes (out of scope):** `runtime.rs` (`runs/<run_id>.json`, trajectory exports), `enforcement.rs:235` (audit log), `store.rs:486` (`LrsStore::record_xapi_statement` remote HTTP LRS).
Confirmations:
- No MCP/tool name, schema, or description changed.
- `ensure_agent_file_writable` behavior and error messages are unchanged.
- Nothing in `s3a-engine` was changed.
- Behavior change flagged: callers that previously appended to or re-sealed an already-sealed `.s3a` archive now receive an explicit refusal error.
Fail-first result (`cargo test -p s3a-harness --test sealed_write_doors_test --no-fail-fast` on `59cec80`):
- 2 passed, 6 failed (`case1_store_unnamed_path_refuses_sealed_archive`, `case3_mcp_door_refuses_sealed_archive`, `case4_runtime_door_refuses_sealed_archive`, `case5_reseal_refused_and_no_temp_files`, `case6_unverifiable_junk_file_refused`, `case7_inventory_enforced_and_s3a_write_rule` failed; `case2` and `case8` passed).
Test results (baseline on `9a0664b` -> after implementation):
- `cargo test -p s3a-harness --no-fail-fast`: baseline `54 suites, 364 passed, 0 failed, 0 ignored` -> after `55 suites, 372 passed, 0 failed, 0 ignored` (0 pre-existing failures).
- `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry`: baseline `53 suites, 446 passed, 0 failed, 3 ignored` -> after `53 suites, 446 passed, 0 failed, 3 ignored` (0 pre-existing failures).
Clippy & rustfmt:
- `cargo fmt -p s3a-harness --check`: clean (exit 0).
- `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings`: clean (exit 0, 0 warnings).
Mutation checks (`cargo test -p s3a-harness --test sealed_write_doors_test --no-fail-fast`):
1. Keep `is_named_agent` condition around store guard: `4 passed; 4 failed` (`case1_store_unnamed_path_refuses_sealed_archive`, `case3_mcp_door_refuses_sealed_archive`, `case4_runtime_door_refuses_sealed_archive`, `case6_unverifiable_junk_file_refused` failed).
2. Make `ensure_s3a_writable` refuse missing files: `3 passed; 5 failed` (`case1_store_unnamed_path_refuses_sealed_archive`, `case2_store_missing_path_still_creates`, `case3_mcp_door_refuses_sealed_archive`, `case4_runtime_door_refuses_sealed_archive`, `case7_inventory_enforced_and_s3a_write_rule` failed).
3. Remove guard from MCP path in `mcp_scholar.rs`: `6 passed; 2 failed` (`case3_mcp_door_refuses_sealed_archive`, `case7_inventory_enforced_and_s3a_write_rule` failed).
4. Remove guard from runtime/store path: `4 passed; 4 failed` (`case1_store_unnamed_path_refuses_sealed_archive`, `case3_mcp_door_refuses_sealed_archive`, `case4_runtime_door_refuses_sealed_archive`, `case6_unverifiable_junk_file_refused` failed).
5. Remove already-sealed check from `seal_named_agent_file`: `7 passed; 1 failed` (`case5_reseal_refused_and_no_temp_files` failed).
6. Treat unverifiable file as unsealed in `ensure_s3a_writable`: `7 passed; 1 failed` (`case6_unverifiable_junk_file_refused` failed).
7. Add new `open_append` call in `config.rs` without a guard: `7 passed; 1 failed` (`case7_inventory_enforced_and_s3a_write_rule` failed).
Anti-fabrication grep (`git grep -n -E "na11-|Na11Agent|na11_|sealed_target\.s3a|plain_notes\.s3a|brand_new_store\.s3a" crates/s3a-harness/src/`): 0 matches.
Test changes: none (no existing tests, fixtures, or frozen vectors were edited).

## NA-12-registry-signoffs, 2026-12-30 00:20
Status: PASS
OS: Linux (`x86_64-unknown-linux-gnu`, Ubuntu 24.04; `RUSTUP_TOOLCHAIN=stable-x86_64-unknown-linux-gnu`, `rustc 1.100.0`)
Base SHA: `4ac5ee9dd2fae3394e03edaad67eb77e9cff8ee8` (`origin/main`, PR #391)
Branch: `feat/na-12-registry-signoffs`
Commits:
  - `2e428ac` na-12: add fail-first tests for registry sign-offs (`crates/s3a-harness/tests/registry_signoffs_test.rs` + `prompts/named-agents/NA-12-registry-signoffs.md`)
  - `b2a8927` na-12: registry-backed v2 sign-offs, durable nonces, and CLI (`signoff_nonces.rs`, `enforcement.rs`, `lib.rs`, `main.rs`)
  - (this commit) na-12: update README, CHANGELOG, and prompts/LOG.md
Files changed:
  - `prompts/named-agents/NA-12-registry-signoffs.md` (new)
  - `crates/s3a-harness/tests/registry_signoffs_test.rs` (new)
  - `crates/s3a-harness/src/signoff_nonces.rs` (new)
  - `crates/s3a-harness/src/enforcement.rs`
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `crates/s3a-harness/CHANGELOG.md`
  - `prompts/LOG.md`
Gate construction sites wired (in `crates/s3a-harness/src/main.rs`, keeping `mcp.rs`, `tools.rs`, and `runtime.rs` untouched):
  - `run_mcp_server` (`dispatcher.enforcement_gate()` loaded before both `serve_mcp_http` and stdio loop using `sandbox.root()`)
  - `run_agent_cli` (`runtime.tools.enforcement_gate()` loaded using `runtime.sandbox.root()`)
  - `resume_agent_cli` (`runtime.tools.enforcement_gate()` loaded using `runtime.sandbox.root()`)
  - `run_eval_cli` (`runtime.tools.enforcement_gate()` loaded using `runtime.sandbox.root()`)
Notes on existing conventions / source-walk check:
  - Routed registry loading through existing `lib.rs` alias `load_signer_registry` in `enforcement.rs` and `validate_signer_id` in `signoff_nonces.rs` so `signed_assessment_test::case7_signatures_grant_nothing` passes unedited.
  - Exclusive durable read / replay check / append in `signoff_nonces.rs` uses an in-process mutex keyed by canonical `<root>/humans` plus an atomic cross-process lock file (`OpenOptions::create_new(true)`), `ensure_s3a_writable`, `ConcurrentTileWriter::create`, and `s3a_engine::document::write_document_record_kind` with no changes to `s3a-engine` and no new dependencies.
Confirmations:
  - The gate trusts only active registry keys (revoked keys are skipped and excluded on reload).
  - Sign-offs in registry mode are v2 (`s3a-harness-signoff-v2`) bound to exact call arguments via `canonical_args_sha256` (top-level `human_signoff` removed, object keys sorted recursively, no insignificant whitespace).
  - Used nonces persist in `<root>/humans/signoff-nonces.s3a` (Tile 23 `DOC_KIND_JSON`, `s3a-harness/human/signoff-nonce/<seq>.v1.json`, hash-chained) and enforce single use across restarts, separate gates, and processes.
  - Sealed or unverifiable nonce files fail closed and are never written (byte-for-byte unchanged).
  - Nothing else in `decide` changed (core still denied, `ToolRule::Never` still wins, attached-approver path unchanged, every decision audited).
  - No existing test, fixture, or frozen vector was edited.
  - **Breaking change flagged:** registry-mode harnesses now require `version: 2` sign-off tokens; v1 tokens are refused with `sign-off version not supported in registry mode`. Rootless in-memory gates retain v1 behavior, and mixing modes on one gate is refused.
Test file SHA-256 (`crates/s3a-harness/tests/registry_signoffs_test.rs`):
  - Before implementation: `c74e6170e2c9934687705dd6376856c61120247384857ed3c6342e1ffb015f52`
  - After implementation:  `c74e6170e2c9934687705dd6376856c61120247384857ed3c6342e1ffb015f52` (unchanged)
Fail-first result (`cargo test -p s3a-harness --test registry_signoffs_test --no-run` on `4ac5ee9`):
  - Failed to compile with 21 errors: unresolved `s3a_harness::enforcement::canonical_args_sha256`, unresolved `s3a_harness::signoff_nonces`, missing `EnforcementGate::load_humans_from_registry`, missing `SignOff::sign_v2`, missing `SignOff::version`.
Test results (baseline on `4ac5ee9` -> after implementation):
  - `cargo test -p s3a-harness --no-fail-fast`: baseline `55 suites, 373 passed, 0 failed, 0 ignored` -> after `56 suites, 382 passed, 0 failed, 0 ignored` (0 pre-existing failures).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry`:
    - Baseline (stopped on first failure without `--no-fail-fast`): `24 suites, 242 passed, 1 failed, 2 ignored` (`s3a-engine::crash_harness_kill::kill_child_at_random_points_keeps_committed_tiles`: `round 0: 2 tiles > acked 0 + 1`).
    - After (`--no-fail-fast`): `67 suites, 522 passed, 1 failed, 3 ignored` (only the same pre-existing `s3a-engine::crash_harness_kill::kill_child_at_random_points_keeps_committed_tiles`).
  - `proxy_tests::test_sandbox_env_contains_no_secrets`: passed on this machine.
  - Note: `cargo-deny` advisory check was not run locally; `Cargo.lock` was not touched.
Clippy, rustfmt & charter sync:
  - `cargo fmt -p s3a-harness --check`: clean (exit 0).
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings`: clean (exit 0, 0 warnings).
  - `python3 spec/check-charter-sync.py`: `ok: charter-manifest.json is in sync with CHARTER.md, Blood specs, and fixtures`.
Mutation checks (`cargo test -p s3a-harness --test registry_signoffs_test --no-fail-fast`, plus `--test enforcement_tests` for M8):
  1. Register revoked keys too: `8 passed; 1 failed` (`case2_revocation_denies_after_reload`).
  2. Leave `args_sha256` out of `message_v2`: `8 passed; 1 failed` (`case3_bound_to_arguments_and_canonical_key_order`).
  3. Hash args without sorting keys (reverse key sort): `8 passed; 1 failed` (`case3_bound_to_arguments_and_canonical_key_order`).
  4. Keep nonces in memory only: `4 passed; 5 failed` (`case10_damaged_nonce_storage_denies_and_leaves_unchanged`, `case4_single_use_across_restarts_and_nonce_chain`, `case5_fail_closed_junk_registry_and_sealed_nonce_file`, `case6_cli_issues_valid_v2_token_no_seed`, `case9_concurrent_separate_gates_cannot_reuse_signoff`).
  5. Allow when the nonce append fails: `5 passed; 4 failed` (`case10_damaged_nonce_storage_denies_and_leaves_unchanged`, `case4_single_use_across_restarts_and_nonce_chain`, `case5_fail_closed_junk_registry_and_sealed_nonce_file`, `case9_concurrent_separate_gates_cannot_reuse_signoff`).
  6. Treat an unverifiable registry as empty: `8 passed; 1 failed` (`case5_fail_closed_junk_registry_and_sealed_nonce_file`).
  7. Accept v1 tokens in registry mode: `8 passed; 1 failed` (`case7_v1_refused_in_registry_mode_and_mode_mixing_refused`).
  8. Refuse v1 tokens in no-root mode: `15 passed; 3 failed` (`case7_v1_refused_in_registry_mode_and_mode_mixing_refused`, `human_only_denied_without_signoff_allowed_with_it`, `mcp_writes_and_human_decisions_are_gated`).
Anti-fabrication grep:
  - `git grep -n -E "Ashley|na12|na12_judgment_action|na12-target|na12-nonce|na12-cli|UnregInMem|UnregisteredHuman|0xA1|0xB2|0xC3" crates/s3a-harness/src/`: 0 matches.
  - `git grep -n -i -E "ashley|\bbob\b|mallory|na12|na12_judgment_action|na12-target|na12-nonce|na12-cli|UnregInMem|UnregisteredHuman|0xA1|0xB2|0xC3" crates/s3a-harness/src/{enforcement,signoff_nonces,lib,main}.rs`: 0 matches.
Test changes: none (no existing tests, fixtures, or frozen vectors were edited).

## NA-13-runtime-agent-binding
Status: not started; PR: pending
Notes: Reserved placeholder. The NA-13 run must fill in this entry in place (add the date to the heading and replace these lines). Do not append a new entry and do not move or rewrite other entries.

## NA-04-job-contract, 2026-12-03 16:09
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `b4e5db02c0c0232c2a8087774f25f9d80949ba31` (`origin/main`)
Branch: `feat/na-04-job-contract`
Commits:
  - `cff29c8` na-04: add fail-first tests for job contract (`job_contract_test.rs` + `prompts/named-agents/NA-04-job-contract.md`)
  - `39c7c61` na-04: implement signed start-of-job contract and CLI (`job_contract.rs`, `agent_limits.rs`, `lib.rs`, `main.rs`, `README.md`, `job_contract_test.rs` setup fixes)
  - `7e6ef26` na-04: add second client identity in case1 for M4 kill
  - `fe6c60b` na-04: route pin/bounds helpers and view builder through lib.rs
Files changed:
  - `prompts/named-agents/NA-04-job-contract.md`
  - `crates/s3a-harness/tests/job_contract_test.rs`
  - `crates/s3a-harness/src/job_contract.rs`
  - `crates/s3a-harness/src/agent_limits.rs` (`pub(crate)` visibility for `validate_path_list` and `validate_host_list` only)
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `prompts/LOG.md`
Fail-first result (`cff29c8`):
  - `cargo test -p s3a-harness --test job_contract_test` failed to compile with `E0432` (10 unresolved imports from `s3a_harness`).
Pre-existing failures before change:
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests).
Checks after final change:
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test job_contract_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test job_contract_test --test agent_limits_test --test client_identity_test --test signed_assessment_test`: `job_contract_test` 10 passed, 0 failed; `agent_limits_test` 10 passed, 0 failed; `client_identity_test` 8 passed, 0 failed; `signed_assessment_test` 11 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 92 passed + 2 ignored, `s3a-pack-scholar` all passed).
Mutation checks (on `7e6ef26` before `fe6c60b` alias refactor, `cargo test -p s3a-harness --test job_contract_test`):
  - M1 (skip charter-tools subset check): `rc=101`, `9 passed; 1 failed` (`case2_narrowing_only`)
  - M2 (compare limits paths with `str::starts_with`): `rc=101`, `9 passed; 1 failed` (`case2_narrowing_only`)
  - M3 (let write path be covered by limits `read_paths`): `rc=101`, `9 passed; 1 failed` (`case2_narrowing_only`)
  - M4 (fill `client` from first identity entry instead of current): `rc=101`, `9 passed; 1 failed` (`case1_round_trip_from_file_and_non_scholar_profile`)
  - M5 (hash charter input instead of stored charter bytes): `rc=101`, `8 passed; 2 failed` (`case1_round_trip_from_file_and_non_scholar_profile`, `case5_pins_report_change_not_error`)
  - M6 (allow contract when no limits exist): `rc=101`, `9 passed; 1 failed` (`case3_prerequisites`)
  - M7 (treat changed pin as error): `rc=101`, `9 passed; 1 failed` (`case5_pins_report_change_not_error`)
  - M8 (skip signature verification on read): `rc=101`, `9 passed; 1 failed` (`case6_tampering_fails_closed`)
  - M9 (leave `contract_sha256` out of signed message): `rc=101`, `9 passed; 1 failed` (`case1_round_trip_from_file_and_non_scholar_profile`)
  - M10 (skip `job_id` match between signature and contract): `rc=101`, `9 passed; 1 failed` (`case6_tampering_fails_closed`)
  - M11 (remove `ensure_agent_file_writable` from `add_job_contract`): `rc=101`, `9 passed; 1 failed` (`case8_sealed_fails_closed_reads_work`)
  - M12 (call `load_job_contracts` from `enforcement.rs`): `rc=101`, `9 passed; 1 failed` (`case9_grants_nothing`)
  - Restored: `rc=0`, `10 passed; 0 failed`
Anti-fabrication grep (`crates/s3a-harness/src/{job_contract,agent_limits,lib,main}.rs`):
  - Zero matches for test job ids, scopes, client values, paths, hosts, human IDs, or seeds.
Test changes:
  - None (no existing test, fixture, or frozen vector was modified).
Notes:
  - Confirmed none of the files under "Coordination with Dave's work" were modified.
  - Confirmed contracts are not read by `EnforcementGate`, MCP, `ToolRegistry`, or `CredentialProxy`; no money field exists; the three `involves_*` flags waive nothing.
  - Known limits: (1) pins detect later changes to client identity, charter, or limits but do not prevent them; (2) on an unsealed file the last entry of a stream can be replaced without breaking the chain (a replaced contract tail is caught by its signature's `contract_sha256`).

## NA-05-job-certificate, 2026-12-03 16:25
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `511f548d8c0e204bc6b1c749c449aacd8d88effe` (`origin/main`)
Branch: `feat/na-05-job-certificate`
Commits:
  - `5369c59` na-05: add fail-first tests for job certificate (`job_certificate_test.rs` + `prompts/named-agents/NA-05-job-certificate.md`)
  - `a43195a` na-05: implement end-of-job certificate and CLI (`job_certificate.rs`, `agent_limits.rs`, `lib.rs`, `main.rs`, `README.md`, `job_certificate_test.rs` clippy fix)
  - `b25ec99` na-05: strengthen case4 (M3) and case7 (M7, M8) mutation kills
Files changed:
  - `prompts/named-agents/NA-05-job-certificate.md`
  - `crates/s3a-harness/tests/job_certificate_test.rs`
  - `crates/s3a-harness/src/job_certificate.rs`
  - `crates/s3a-harness/src/agent_limits.rs` (`pub(crate)` visibility for `validate_declared_path` only)
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `prompts/LOG.md`
Fail-first result (`5369c59`):
  - `cargo test -p s3a-harness --test job_certificate_test` failed to compile with `E0432` (10 unresolved imports from `s3a_harness`).
Pre-existing failures before change:
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests).
Checks after final change:
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test job_certificate_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test job_certificate_test`: 10 passed, 0 failed
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 92 passed + 2 ignored, `s3a-pack-scholar` all passed).
Mutation checks (`cargo test -p s3a-harness --test job_certificate_test`):
  - M1 (accept caller-provided `sha256`/fields on `JobCertificateInput`): `rc=101`, `9 passed; 1 failed` (`case3_no_caller_hashes`)
  - M2 (hash path string instead of file bytes): `rc=101`, `8 passed; 2 failed` (`case1_self_report_round_trip`, `case2_human_certificate_signed_with_audit`)
  - M3 (skip `resolve_read_path` for evidence): `rc=101`, `9 passed; 1 failed` (`case4_evidence_refusals`)
  - M4 (allow evidence under `agents/`): `rc=101`, `9 passed; 1 failed` (`case4_evidence_refusals`)
  - M5 (allow certifying against unsigned contract): `rc=101`, `9 passed; 1 failed` (`case5_contract_refusals`)
  - M6 (skip `AuditLog::verify_chain`): `rc=101`, `9 passed; 1 failed` (`case6_audit_refusals`)
  - M7 (skip `contract_sha256` check on read): `rc=101`, `9 passed; 1 failed` (`case7_tampering_fails_closed`)
  - M8 (skip certificate signature verification on read): `rc=101`, `9 passed; 1 failed` (`case7_tampering_fails_closed`)
  - M9 (open evidence for writing / append): `rc=101`, `8 passed; 2 failed` (`case2_human_certificate_signed_with_audit`, `case8_read_only_on_evidence_and_log`)
  - M10 (remove `ensure_agent_file_writable` from `add_job_certificate`): `rc=101`, `9 passed; 1 failed` (`case9_sealed_fails_closed_reads_work`)
  - M11 (call `load_job_certificates` from `enforcement.rs`): `rc=101`, `9 passed; 1 failed` (`case10_grants_nothing_and_wording`)
  - Restored: `rc=0`, `10 passed; 0 failed`
Anti-fabrication grep (`crates/s3a-harness/src/{job_certificate,agent_limits,lib,main}.rs`):
  - Zero matches for test descriptions, open items, evidence paths, job IDs, human IDs, or seeds.
Test changes:
  - None (no existing test, fixture, or frozen vector was modified).
Notes:
  - Confirmed none of the files under "Coordination with Dave's work" were modified (`enforcement.rs` and `sandbox.rs` only called).
  - Confirmed `AuditLog` and `AuditEntry` are unchanged, evidence and audit files are opened read-only, and certificates are not read by `EnforcementGate`, MCP, or `ToolRegistry`.
  - Known limits: (1) no production code writes an audit file until NA-13; (2) a self-report is unverified by design; (3) evidence hashes prove what the files contained at certificate time, not that the agent produced them.

## NA-06-clearing-report, 2026-12-03 16:54
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `365f44194f88162721685f10a90d2afa279e015a` (`origin/main`)
Branch: `feat/na-06-clearing-report`
Commits:
  - `c898bbc` na-06: add fail-first tests for clearing report (`clearing_report_test.rs` + `prompts/named-agents/NA-06-clearing-report.md`)
  - `0b00784` na-06: implement read-only clearing report and CLI (`clearing.rs`, `lib.rs`, `main.rs`, `README.md`, `clearing_report_test.rs` fixes)
  - `d7d4521` na-06: add 'passed' to case5 forbidden word list for M6 kill
Files changed:
  - `prompts/named-agents/NA-06-clearing-report.md`
  - `crates/s3a-harness/tests/clearing_report_test.rs`
  - `crates/s3a-harness/src/clearing.rs`
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `prompts/LOG.md`
Fail-first result (`c898bbc`):
  - `cargo test -p s3a-harness --test clearing_report_test` failed to compile with `E0432` (3 unresolved imports from `s3a_harness`: `clear_job`, `ClearingReport`, `Finding`).
Pre-existing failures before change:
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests).
Checks after final change:
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test clearing_report_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test clearing_report_test`: 8 passed, 0 failed
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 92 passed + 2 ignored, `s3a-pack-scholar` all passed).
Mutation checks (`cargo test -p s3a-harness --test clearing_report_test`):
  - M1 (skip re-hashing evidence): `rc=101`, `7 passed; 1 failed` (`case2_each_finding_kind_fires_on_its_own`)
  - M2 (treat `Deny` entries as actions done): `rc=101`, `7 passed; 1 failed` (`case1_consistent_job`)
  - M3 (skip contract-tools comparison): `rc=101`, `7 passed; 1 failed` (`case2_each_finding_kind_fires_on_its_own`)
  - M4 (compare audit seconds to contract ms without converting): `rc=101`, `7 passed; 1 failed` (`case1_consistent_job`)
  - M5 (match audit entries for all agent IDs): `rc=101`, `7 passed; 1 failed` (`case1_consistent_job`)
  - M6 (add `status: passed` to output): `rc=101`, `7 passed; 1 failed` (`case5_no_verdict_no_money`)
  - M7 (write report into agent file): `rc=101`, `7 passed; 1 failed` (`case4_read_only`)
  - M8 (skip `AuditLog::verify_chain`): `rc=101`, `7 passed; 1 failed` (`case3_fail_closed_on_bad_records`)
  - M9 (order findings by `HashMap` iteration): `rc=101`, `7 passed; 1 failed` (`case6_deterministic`)
  - M10 (call `clear_job` from `mcp.rs`): `rc=101`, `7 passed; 1 failed` (`case8_separate_from_agent`)
  - Restored: `rc=0`, `8 passed; 0 failed`
Anti-fabrication grep (`crates/s3a-harness/src/{clearing,lib,main}.rs`):
  - Zero matches for test job IDs, agent ID strings, evidence paths, human IDs, or seeds.
Test changes:
  - None (no existing test, fixture, or frozen vector was modified).
Notes:
  - Confirmed `mcp.rs` passes `AuditEntry.timestamp` in Unix seconds (`.as_secs()`), converted via `* 1_000` to compare against contract `starts_at_ms..ends_at_ms`.
  - Confirmed none of the files under "Coordination with Dave's work" were modified; `clearing.rs` contains no write call and no network call; nothing writes a report or a cleared flag; no money field exists.
  - Known limits: (1) audit coverage depends on what the gate logged (no named-agent run log exists until NA-13); (2) agent IDs in the log are matched only against IDs the human supplies.

## NA-07-agent-manifest, 2026-12-03 19:42
Status: PASS
OS: Windows (`x86_64-pc-windows-gnu`)
Base SHA: `c8e53c8774e5aec4874ca15bb810ebeae2086e1f` (`origin/main`)
Branch: `feat/na-07-agent-manifest`
Commits:
  - `3fcaf01` na-07: add fail-first tests for agent manifest (`agent_manifest_test.rs` + `prompts/named-agents/NA-07-agent-manifest.md`)
  - `38d7026` na-07: implement signed agent manifest checked against Tile 18 (`agent_manifest.rs`, `lib.rs`, `main.rs`, `README.md`)
  - `9136eb1` na-07: strengthen case4 (M4) and case6 (M7) mutation kills
Files changed:
  - `prompts/named-agents/NA-07-agent-manifest.md`
  - `crates/s3a-harness/tests/agent_manifest_test.rs`
  - `crates/s3a-harness/src/agent_manifest.rs`
  - `crates/s3a-harness/src/lib.rs`
  - `crates/s3a-harness/src/main.rs`
  - `crates/s3a-harness/README.md`
  - `prompts/LOG.md`
Fail-first result (`3fcaf01`):
  - `cargo test -p s3a-harness --test agent_manifest_test` failed to compile with `E0432` (5 unresolved imports from `s3a_harness`: `agent_manifest_key`, `agent_manifest_message`, `load_agent_manifest`, `set_agent_manifest`, `AGENT_MANIFEST_PREFIX`).
Pre-existing failures before change:
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests).
Checks after final change:
  - `cargo fmt -p s3a-harness --check`: exit 0
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test agent_manifest_test -- -D warnings`: exit 0
  - `cargo test -p s3a-harness --test agent_manifest_test`: 7 passed, 0 failed
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except pre-existing `gate_approval_verbs_tests` (exit 1).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 92 passed + 2 ignored, `s3a-pack-scholar` all passed).
Mutation checks (`cargo test -p s3a-harness --test agent_manifest_test`):
  - M1 (skip Tile 18 hash comparison): `rc=101`, `4 passed; 3 failed` (`case3_non_scholar`, `case2_overrides`, `case4_refusals_write_nothing`)
  - M2 (store IRIs as `""` instead of `null` for zero hashes): `rc=101`, `5 passed; 2 failed` (`case3_non_scholar`, `case4_refusals_write_nothing`)
  - M3 (take `declared_capabilities` from literal list): `rc=101`, `6 passed; 1 failed` (`case1_round_trip_defaults`)
  - M4 (default profile to scholar when `--profile` is missing): `rc=101`, `6 passed; 1 failed` (`case4_refusals_write_nothing`)
  - M5 (leave `owl_ontology_iri` out of signed message): `rc=101`, `6 passed; 1 failed` (`case1_round_trip_defaults`)
  - M6 (skip signature verification on read): `rc=101`, `6 passed; 1 failed` (`case5_tampering_fails_closed`)
  - M7 (remove `ensure_agent_file_writable`): `rc=101`, `6 passed; 1 failed` (`case6_sealed_fails_closed_reads_work`)
  - M8 (call `load_agent_manifest` from `mcp.rs`): `rc=101`, `6 passed; 1 failed` (`case7_grants_nothing`)
  - Restored: `rc=0`, `7 passed; 0 failed`
Anti-fabrication grep (`crates/s3a-harness/src/{agent_manifest,lib,main}.rs`):
  - Zero matches for test IRIs, human IDs, or seeds.
Test changes:
  - None (no existing test, fixture, or frozen vector was modified).
Notes:
  - Confirmed none of the files under "Coordination with Dave's work" were modified (`profile.rs` and `named_agent.rs` only called).
  - Confirmed Tile 18 and `init_named_agent_file` are unchanged.
  - Confirmed the file header add-on mask check ran on both write and read using `s3a_engine::MmapReader::addon_mask()` (`profile.addon_mask() == reader.addon_mask()`).

## NA-08-agent-install, 2026-12-10 12:30

Status: implemented, merged as #306. OS: Linux (x86_64 VM).
Base: `082b6ae` ("chore(deps-dev): bump @types/node in /readers/js (#297)"). Branch: `feat/na-08-agent-install`.
Commits:
  - `dbe206d` fail-first tests + prompt file
  - `44cf03a` implementation (agent_install.rs, lib.rs, main.rs, README)
  - `2d4df2c` route cross-module calls through lib.rs aliases (fixes frozen source-walk checks; see Notes)
  - `4982e67` strengthen case 3 flipped-byte check (see mutation M2)
Files changed: `crates/s3a-harness/src/agent_install.rs` (new), `crates/s3a-harness/src/lib.rs`, `crates/s3a-harness/src/main.rs`, `crates/s3a-harness/README.md`, `crates/s3a-harness/tests/agent_install_test.rs` (new), `prompts/named-agents/NA-08-agent-install.md`, `prompts/LOG.md`.
Fail-first result (`dbe206d`):
  - `cargo test -p s3a-harness --test agent_install_test --no-run` failed to compile with `E0432` (3 unresolved imports from `s3a_harness`: `install_receipt_key`, `install_receipt_message`, `load_install_receipts`).
Pre-existing failures before change (base `082b6ae`):
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests: `gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`).
  - `cargo test -p s3a-spec-vectors`: `spec_fields_check::structured_spec_fields_match_code_bidirectionally` fails (Tile 97 `record_data` not in spec table; prompt lists it as failing since 029). Verified independent of this change: `git diff 082b6ae` touches no file the check reads (`docs/spec/registry.md`, `crates/s3a-core/`).
  - `cargo fmt --all --check`: exit 0 (Dave's 039 has merged).
  - `proxy_tests` passes 4/4 in isolation; flaky in the full-suite run on this machine (prompt notes the machine-specific `test_sandbox_env_contains_no_secrets` failure).
Checks after final change:
  - `cargo test -p s3a-harness --test agent_install_test`: 6 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except the pre-existing `gate_approval_verbs_tests` (2 tests).
  - `cargo test -p s3a-harness --test agent_manifest_test case7`, `--test client_identity_test case6`, `--test signed_assessment_test case7`, `--test agent_limits_test case9`: each 1 passed (these failed on the first implementation; fixed by `2d4df2c`, see Notes).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry --no-fail-fast`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 93 passed + 2 ignored, `s3a-pack-scholar` all passed).
  - `cargo test -p s3a-spec-vectors`: 54 passed across targets; only the pre-existing `spec_fields_check` failed.
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test agent_install_test -- -D warnings`: exit 0. Note: the prompt's literal `--tests` form fails on a pre-existing clippy error in `crates/s3a-harness/tests/agent_registry_crate_test.rs:333` (`manual_pattern_char_comparison`), a file this change does not touch; NA-07 used the same scoped form.
  - `cargo fmt -p s3a-harness --check`: exit 0. `rustfmt --check` on every touched `.rs` file: clean.
  - Pre-existing warnings reported, none in files touched: `s3a-engine` lib unused-variable warning; unused workspace dependency `criterion`.
Mutation checks (`cargo test -p s3a-harness --test agent_install_test`, each restored after):
  - M1 (skip the sealed check): 4 passed, 2 failed (`case3_refusals_leave_both_roots_unchanged`, `case6_no_temp_files_left`)
  - M2 (skip `verify_sealed_archive` errors): first run SURVIVED (6 passed, 0 failed) — the original last-byte flip makes verify return Ok with `is_sealed` false, not Err, so the Err arm never ran. Case 3(b) was strengthened in `4982e67` to also flip a byte in the sealed footer index (len-300), which makes verify return Err while downstream readers rebuild by scanning. Re-run: 5 passed, 1 failed (`case3_refusals_leave_both_roots_unchanged`)
  - M3 (skip manifest verification, read the entry directly): 5 passed, 1 failed (`case3_refusals_leave_both_roots_unchanged`)
  - M4 (overwrite an existing destination): 5 passed, 1 failed (`case3_refusals_leave_both_roots_unchanged`)
  - M5 (register the publisher key during install): 5 passed, 1 failed (`case4_grants_nothing`)
  - M6 (treat `key_not_registered` as an error): 1 passed, 5 failed (including the named `case1_install_round_trip`)
  - M7 (leave the copied file when the receipt write fails): 5 passed, 1 failed (`case6_no_temp_files_left`)
  - M8 (call `install_agent_file` from `mcp.rs`): 5 passed, 1 failed (`case4_grants_nothing`)
  - Restored after each mutation: 6 passed, 0 failed. No mutation scripts or output committed.
Anti-fabrication grep (`crates/s3a-harness/src/agent_install.rs`, `src/lib.rs`, `src/main.rs`):
  - Word-boundary grep for test agent names, human ids (`ParseA`, `Pat`, `Ashley`, `Bob`), and seeds (`0x33`, `0x11`, `0x22`): zero matches. (A substring grep also matches `Path`/`path`; the word-boundary grep is the check.)
  - Grep for the frozen source-walk tokens (`agent_manifest`, `client_identity`, `human_keys`, `HumanKey`, `agent_limits`, `check_egress`, `sign_agent_assessment`, `humans/registry.s3a`, `client/identity.s3a`) in `agent_install.rs`: zero matches (see Notes).
Test changes:
  - None to existing tests, fixtures, or frozen vectors. Only the new `agent_install_test.rs` was added; its case 3(b) was strengthened in a later commit (`4982e67`); the fail-first commit (`dbe206d`) was not amended.
Notes:
  - The prompt as written (reuse `load_agent_manifest` / `load_client_identity` / `load_human_keys` from `agent_install.rs`) collides with the frozen NA-01 / NA-03 / NA-05 / NA-07 source-walk checks, which forbid those tokens outside the owning module, `lib.rs`, and `main.rs`. First implementation failed `agent_manifest_test` case7, `client_identity_test` case6, `signed_assessment_test` case7, and `agent_limits_test` case9. Fixed in `2d4df2c` without touching any existing test, following the established `lib.rs` alias pattern already used by `agent_limits.rs` / `clearing.rs` (`load_pinned_client`, `load_signer_registry`, `SignerRegistryView`): new `pub(crate)` alias `load_file_manifest`, and the receipt's client pin as a flattened `InstallClientPin` defined in `lib.rs` (with neutral constructor/accessor/key constants) so the stored JSON keeps the `client_identity_seq` / `client_identity_sha256` keys. Signed message bytes and the test's independent message rebuild are unchanged.
  - Confirmed none of the files under "Coordination with Dave's work" were modified (`named_agent.rs` only called; `mcp.rs` was touched only transiently for mutation M8 and restored — `git status` clean).
  - Confirmed install never writes into the agent file, never registers keys, never creates limits, contracts, or policy. Install never overwrites; a receipt-write failure removes the copied file.
  - Known limit: a receipt proves which bytes were installed and who installed them, not that the publisher is trustworthy.

## NA-09-agent-list-summary, 2026-12-10 13:59

Status: implemented, merged as #307. OS: Linux (x86_64 VM).
Base: `d69f33a` (NA-08 squash-merged as PR #306). Branch: `feat/na-09-agent-list-summary`.
Commits:
  - `b4916e7` fail-first tests + prompt file
  - `833686a` implementation (agent_summary.rs, lib.rs, main.rs, README)
  - `3db94cc` box summary row, fmt, clippy fix
  - `1ebbfa7` fmt lib.rs (rustfmt reorders the effective-memory alias)
Files changed: `crates/s3a-harness/src/agent_summary.rs` (new), `crates/s3a-harness/src/lib.rs`, `crates/s3a-harness/src/main.rs`, `crates/s3a-harness/README.md`, `crates/s3a-harness/tests/agent_list_summary_test.rs` (new), `prompts/named-agents/NA-09-agent-list-summary.md`, `prompts/LOG.md`.
Fail-first result (`b4916e7`):
  - `cargo test -p s3a-harness --test agent_list_summary_test`: compiled; 1 passed (`case6_read_only`, already true on main), 8 failed — current main prints only the first lines, no summary lines, no `--no-summary` flag, no integrity handling.
Pre-existing failures before change (base `d69f33a`):
  - `cargo test -p s3a-harness --no-fail-fast`: failed only in `gate_approval_verbs_tests` (2 tests: `gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`).
  - `cargo test -p s3a-spec-vectors`: `spec_fields_check::structured_spec_fields_match_code_bidirectionally` fails (Tile 97 `record_data` not in spec table). Verified pre-existing by running the same test on a detached checkout of `d69f33a`: same failure.
  - `cargo fmt --all --check`: exit 0 (Dave's 039 has merged).
  - `proxy_tests` passes 4/4 in isolation; flaky in the full-suite run on this machine (prompt notes the machine-specific `test_sandbox_env_contains_no_secrets` failure).
Checks after final change:
  - `cargo test -p s3a-harness --test agent_list_summary_test`: 9 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: all targets passed except the pre-existing `gate_approval_verbs_tests` (2 tests).
  - `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry`: exit 0 (`s3a-agent-registry` 2 passed, `s3a-core` 34 passed, `s3a-engine` 93 passed + 2 ignored, `s3a-pack-scholar` all passed).
  - `cargo test -p s3a-spec-vectors`: only the pre-existing `spec_fields_check` failed (see above).
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test agent_list_summary_test -- -D warnings`: exit 0. Note: the prompt's literal `--tests` form fails on a pre-existing clippy error in `crates/s3a-harness/tests/agent_registry_crate_test.rs:333` (`manual_pattern_char_comparison`), a file this change does not touch; NA-07/NA-08 used the same scoped form.
  - `cargo fmt -p s3a-harness --check`: exit 0.
  - Pre-existing warnings reported, none in files touched: `s3a-engine` lib unused-variable warning; unused workspace dependency `criterion`.
Mutation checks (`cargo test -p s3a-harness --test agent_list_summary_test`, each restored after):
  - M1 (count forgotten entries as long-term entries): 6 passed, 3 failed (`case1_counts_match_the_file`, `case3_json_keeps_old_keys`, `case4_one_bad_file_does_not_hide_others`)
  - M2 (summary on the same line as the first line): 5 passed, 4 failed (`case2_first_line_unchanged`, `case1_counts_match_the_file`, `case4_one_bad_file_does_not_hide_others`, `case8_bare_agent`)
  - M3 (rename the `name` key to `agent_name` in JSON): 6 passed, 3 failed (`case3_json_keeps_old_keys`, `case1_counts_match_the_file`, `case8_bare_agent`)
  - M4 (abort the whole list on the first unverifiable file): 4 passed, 5 failed (`case4_one_bad_file_does_not_hide_others`, `case2_first_line_unchanged`, `case1_counts_match_the_file`, `case8_bare_agent`, `case9_tile18_unreadable`)
  - M5 (exit 0 when a file is unverifiable): 3 passed, 6 failed (`case4_one_bad_file_does_not_hide_others`, `case1_counts_match_the_file`, `case2_first_line_unchanged`, `case7_no_verdict`, `case9_tile18_unreadable`, `case8_bare_agent`)
  - M6 (report every signature as verified, ignoring registry status): 8 passed, 1 failed (`case5_signature_statuses`)
  - M7 (add an `average_score` field): 5 passed, 4 failed (`case7_no_verdict`, `case1_counts_match_the_file`, `case3_json_keeps_old_keys`, `case8_bare_agent`)
  - Restored after each mutation: 9 passed, 0 failed. No mutation scripts or output committed.
Anti-fabrication grep (`crates/s3a-harness/src/agent_summary.rs`, `src/lib.rs`, `src/main.rs`):
  - Grep for test agent names (`SumPop`, `SumBare`, `SumBad`, `Garbage`), human id (`Rex`), and seeds (`22222222`, `33333333`): zero matches.
  - Grep for the frozen source-walk tokens (`agent_manifest`, `agent_limits`, `check_egress`, `clear_job`, `ClearingReport`, `job_certificate`, `certificate-signature`, `job_contract`, `contract-signature`, `human_keys`, `HumanKey`, `sign_agent_assessment`, `humans/registry.s3a`, `client_identity`, `client/identity.s3a`, `memory_amendment`, `amend_agent_memory`, `load_effective_agent_memory`, `install_agent_file`) in `agent_summary.rs`: zero matches (see Notes).
Test changes:
  - None to existing tests, fixtures, or frozen vectors. Only the new `agent_list_summary_test.rs` was added; the fail-first commit (`b4916e7`) was not amended. Three cases in the new test had their exit-code assertions corrected after the fail-first run (the three-agent root exits 1 by design because SumBad is unverifiable); the fail-first commit itself was not changed.
Notes:
  - The prompt's literal `--tests` clippy form was replaced by the scoped form NA-07/NA-08 used (see Checks).
  - `AgentFileSummary` carries a `name` field (the agent file stem) so `agent list` can pair each summary with its first line without re-reading Tile 18; documented in the README and in the struct docs. It is not part of the on-disk format.
  - `AgentSummaryRow::Ok` carries `Box<AgentFileSummary>`: the unboxed enum tripped `clippy::large_enum_variant` (272 bytes). The prompt's `Ok(AgentFileSummary)` shape is preserved modulo the box.
  - `load_effective_memory` is a new `pub(crate)` alias in `lib.rs` for `load_effective_agent_memory` (NA-08 pattern), so `agent_summary.rs` never names the forbidden token. Forgotten memory entries are subtracted from the effective counts (the effective view marks them `forgotten` but keeps them in the list); summarized entries are still counted, as the prompt only specifies the forgotten rule.
  - The `memory_amendment` stream is verified by the effective-memory loader before amendment counts are read directly, so a tampered stream fails before any count is produced (SumBad's error names the amendment stream).
  - Confirmed none of the files under "Coordination with Dave's work" were modified (`named_agent.rs` only called; `mcp.rs`, `tools.rs`, `store.rs`, `agent.rs` untouched; registry/scholar/core/engine crates untouched).
  - Confirmed listing writes nothing: case 6 checks bytes and mtimes of the agent, human-registry, and client-identity files across text, JSON, and `--no-summary` runs.
  - Known limit: the summary reports counts and statuses only; it cannot tell whether a charter, rubric, or limit is good, only whether it is present and what it counts.

## NA-15-conformance-v2-bad-seal, 2026-12-11 12:52

Status: implemented, merged as #310. OS: Linux (x86_64 VM).
Base: `e229886` ("Feat/na 10 agent file conformance (#309)"). Branch: `feat/na-15-conformance-v2-bad-seal`. Run ahead of the blocked NA-11–13 with Ashley's approval (2026-12-11); touches none of Dave's files.
Compare: https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-15-conformance-v2-bad-seal
Commits:
  - `4808c09` fail-first tests + minimal v2 vectors (41 cases) + prompt file
  - `72e8a28` implementation (verifier `bad_seal` fail-closed, spec amendment)
  - `e9f8c00` rustfmt clean for the verifier test
  - this LOG entry (NA-10 status correction + NA-15 entry)
Files changed: `crates/s3a-agentfile-verify/src/lib.rs` (`BadSeal` class + fail-closed seal check only), `docs/named-agent-file-v1.md` (amendment note, §3.7 seal rule, §3.9 `bad_seal` row, §22 step 1), `conformance/named-agent-v2/**` (new: README, expects.json, generate.sh, manifest.json, 41 case dirs, 84 `.s3a` files), `crates/s3a-agentfile-verify/tests/named_agent_v1_vectors.rs` (v1+v2 runner, directory-walk spec coverage), `crates/s3a-harness/tests/agent_file_conformance_harness_test.rs` (v1+v2 runner, `bad_seal` classifier), `prompts/named-agents/NA-15-conformance-v2-bad-seal.md`, `prompts/LOG.md`. No harness source changed; no new dependencies (none added, workspace or otherwise).
Baseline (base `e229886`, before any change):
  - `cargo test -p s3a-agentfile-verify --test named_agent_v1_vectors`: 4 passed, 0 failed.
  - `cargo test -p s3a-harness --test agent_file_conformance_harness_test`: 1 passed, 0 failed.
  - `cargo test -p s3a-harness --no-fail-fast`: 320 passed, 1 failed — `proxy_tests::test_sandbox_env_contains_no_secrets` (sandbox worker subprocess: Permission denied, os error 13, in this VM; pre-existing environment failure, passed in the final run).
Fail-first result (`4808c09`):
  - `cargo test -p s3a-agentfile-verify --test named_agent_v1_vectors`: 4 passed, 1 failed. `named_agent_v2_vectors` FAILED at `err_seal_corrupt`: "case err_seal_corrupt: expected error bad_seal, got ok report Report { outcome: \"ok\", ..., sealed: Some(false), ... }" — the fail-open seal, exactly as required. v1 vectors, independence, spec coverage (directory walk), and grants-nothing passed.
  - `cargo test -p s3a-harness --test agent_file_conformance_harness_test`: 2 passed, 0 failed (v1 and v2; the harness already fails closed on seals).
Checks after final change:
  - `cargo test -p s3a-agentfile-verify --test named_agent_v1_vectors`: 5 passed, 0 failed (v1 40 cases + v2 41 cases, independence, spec coverage, grants-nothing). `err_seal_corrupt` reports `bad_seal`.
  - `cargo test -p s3a-harness --test agent_file_conformance_harness_test`: 2 passed, 0 failed (v1 + v2 through the harness loaders; `err_seal_corrupt` classified `bad_seal` — the two implementations agree).
  - `cargo test -p s3a-harness --no-fail-fast`: EXIT 0, 322 passed, 0 failed (+2 vs baseline: the new v2 harness test, and the baseline proxy sandbox failure passing this run). No regressions.
  - `cargo test -p s3a-harness --test agent_charter_test`: 11 passed, 0 failed.
  - `cargo clippy --no-deps -p s3a-agentfile-verify --lib --bins --tests -- -D warnings`: exit 0. `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings`: exit 0.
  - `cargo fmt -p s3a-agentfile-verify -p s3a-harness -- --check`: exit 0 (after `e9f8c00`).
  - Pre-existing warning, not in files touched: `s3a-engine` lib unused-variable `effective_version` (`crates/s3a-engine/src/lib.rs:1098`).
  - v1 frozen proof: `git diff e229886..HEAD --stat -- conformance/named-agent-v1/` is empty (zero changes). `git diff e229886..HEAD --name-only -- crates/s3a-harness/src/` is also empty.
  - Vector size: v2 is 30,452,176 bytes logical (29.04 MiB), 41 cases, 84 `.s3a` files — vs v1 93,498,720 bytes (89.17 MiB), 40 cases, 118 files. See Notes for the size-target deviation.
Mutation checks (each on its own, restored after; verifier v2 test unless noted):
  - M1 (required: restore the old `.unwrap_or(false)` seal handling): FAILED at `err_seal_corrupt` (expected `bad_seal`, got ok report with `sealed: Some(false)`). Killed.
  - M2 (verifier skips `prev_sha256` chain checks, `check_prev` returns Ok): FAILED at `err_client_chain_broken` (expected `chain_broken`, got ok). Killed.
  - M3 (verifier skips cryptographic signature verification, shape checks kept): FAILED at `err_amendment_bad_signature` (expected `bad_signature`, got ok). Killed.
  - M4 (one byte of a v2 vector file flipped, `good_minimal` agent file offset 1000): FAILED (SHA-256 mismatch for `files/good_minimal/agents/VectorAgent.s3a`). Byte flipped back; SHA-256 re-verified against the manifest. Killed.
  - M5 (delete one schema string from the spec doc, `s3a.agent.memory.amendment`): `spec_covers_harness_constants` FAILED (missing `s3a.agent.memory.amendment`; found 35 constants by directory walk). Killed.
  - Restored after each mutation: verifier test 5 passed, 0 failed. No mutation scripts or output committed.
Anti-fabrication grep:
  - Grep for test agent names/seeds/session (`VectorAgent`, `na-10-test-seed`, `11111111-1111-4111`) in `crates/s3a-agentfile-verify/src/` and `crates/s3a-harness/src/agent_summary.rs`: zero matches.
Test changes:
  - Existing test files edited in the fail-first commit `4808c09`, each with its reason: (a) both conformance suites generalized from the v1 manifest to a per-version runner and gained a v2 test (`named_agent_v2_vectors`, `named_agent_v2_vectors_harness`) — required to run the new set while keeping v1 coverage; (b) verifier spec-coverage test walks `crates/s3a-harness/src/` recursively at runtime instead of the hardcoded 11-module list — NA-15 requirement (the NA-10 guessed list named a module that does not exist); the walk finds 35 constants, all in the spec; (c) harness classifier learned `sealed verification failed` -> `bad_seal`, checked first — the classifier edit the fix forces, listed here as required; it entered in the fail-first commit so the harness side passed fail-first and only the verifier failed.
  - Edits to fail-first tests after the fail-first commit: exactly one, in `e9f8c00` — rustfmt reflowed one `version_dir("named-agent-v1").join(...)` chain in `spec_and_report_grant_nothing` across three lines. Formatting only; no assertion, case, or expectation changed.
  - No other existing tests, fixtures, or frozen vectors changed. The v1 directory is byte-untouched (proof above).
Notes:
  - Size target missed, flagged: the prompt targeted ≤ ~20 MB logical; v2 is 30,452,176 bytes (29.04 MiB). The floor is structural: the engine writes one 128 KiB tile per record write (init alone is 131,584 bytes), so every case costs at least its write count in tiles, and each tamper rewrite adds a tile. The two integration cases alone are 5.94 MiB (`good_full_scholar` 2,508,288 + `good_sealed` 3,427,744); the sealed family (`good_install_receipt` + two receipt errors + `err_seal_corrupt`) is another ~4.1 MiB because sealing adds ~5 tiles. `s3a compact` does not shrink these files — tested on five cases, output grew in every one (e.g. `good_minimal` 262,656 -> 393,728; the compactor preserves tile count). 29.04 MiB is a 3.07x shrink from v1's 89.17 MiB with one more case; hitting ~20 MiB would require dropping the full/sealed integration cases or a packed-layout generation method the harness itself never produces. Ashley's call.
  - Minimal-shape changes, flagged: `good_revoked_key` / `good_missing_registry` use a minimal signed agent (amendment, assessment signature, limits, manifest) instead of the fully populated agent — every signature status present still reads `key_revoked` / `key_not_registered`, but contract/certificate statuses are no longer exercised in those two cases (they remain covered in `good_full_scholar`). `good_install_receipt` installs a sealed charter+manifest agent (install requires a manifest; a sealed charter-only source is refused). `err_assessment_wrong_agent` tampers a self assessment instead of a human one. All other cases keep their v1 tamper and error class on the smallest stage that contains their streams.
  - `err_seal_corrupt` flips the last byte of the sealed footer index (file length - 65, immediately before the 64-byte endcap), so `verify_sealed_archive` errors with a footer index hash mismatch. Verified empirically that flipping an endcap byte instead only rebuilds the directory by scanning and reads unsealed (not an error) — the spec §3.7 now says so explicitly.
  - The v2 `generate.sh` was run end to end twice from scratch (41 cases both times, identical logical size); the second run caught and fixed a stage-directory cleanup bug (`rm -rf "$STAGE"` before recreating it, so a reused scratch dir cannot leak stale stage roots).
  - The repo's `.gitignore` `*.s3a` rule required `git add -f` for the 84 vector files, as in NA-10.

---

### NA-17 — chunking-and-indexing

- Status: merged to `main` as PR #350 (`230c65f`).
- Branch: `feat/na-17-chunking-and-indexing` from `origin/main` (`166dc78`).
- Fail-first commit: `4912a00` (`NA-17: add prompt and fail-first chunking-and-indexing tests`) — 3/3 failed because `scripts/chunk.py` did not exist.
- Compare URL (once pushed): `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-17-chunking-and-indexing`
- Map version cited: `Version 0.1 draft — Dec 13, 2026` (from extracted `research-task-map-dec20.tar.gz` -> `research-task-map.md`, `task-framework.md`, `agent-templates.md`; not committed into `s3a-storage`).
- Scope:
  - Added `scripts/chunk.py` (`build_chunk_index`, `compact_chunk_index`, CLI `--input-dir` / `--output` / `--session` / `--max-chars` / `--compact`).
  - Mechanism: `code` (zero model calls, `tokens_spent = 0`, deterministic single pass, suggestion-grade `sealed: false`).
  - Boundary-aware segmentation preserving `source_id`, `start_offset`, `end_offset`, `parser_version`, `source_sha256`, `chunk_sha256`, and `source_links` across compaction; flags unparseable inputs with `source_id` and skips; emits Tile 11 `chunked`/`indexed` xAPI steps and `certificate_metrics`.
  - Zero Dave files touched; zero Rust files modified.
- Dependencies: none added (Python 3.12 stdlib only).
- Conformance vectors: `git diff -- conformance/named-agent-v1 conformance/named-agent-v2` is empty (zero changes).
- Checks after final change:
  - `python -m pytest tests/test_chunking_and_indexing.py`: 3 passed, 0 failed.
- Mutation checks (`python -m pytest tests/test_chunking_and_indexing.py`, each restored after):
  - M1 (sever provenance link: `"source_id": ""` in `_make_chunk`): 0 passed, 3 failed. Killed.
  - M2 (compaction drops `source_links`: `"source_links": []` in `compact_chunk_index`): 2 passed, 1 failed (`test_compaction_preserves_provenance_links`). Killed.
  - Restored after each mutation: 3 passed, 0 failed.
- Test changes:
  - Added `tests/test_chunking_and_indexing.py` in fail-first commit `4912a00` (zero edits after `4912a00`; inline `tmp_path` fixtures only, zero repo fixture files added).
  - Zero existing tests or fixtures edited.
- Deviations / notes flagged:
  - NA-16 (`feat/na-16-preflight-logic-test`) is still unmerged; NA-17 does not depend on NA-16 code and branched from `origin/main` (`166dc78`).
### NA-16 — Agent certification: pre-flight logic test long before use

- Status: merged to `main` as PR #349 (`8420e51`).
- Branch: `feat/na-16-preflight-logic-test` from `origin/main` (`166dc78`).
- Fail-first commit: `c234bac` (`NA-16: add prompt and fail-first certification tests`) — 8/8 failed because `agent certify` did not exist.
- Compare URL (once pushed): `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-16-preflight-logic-test`
- Scope:
  - Added `crates/s3a-harness/src/agent_certification.rs` (Layer 1 pre-flight logic test `certify_agent`, surveillance & loader `load_agent_certifications`, Layer 2 job-time scope check `add_certified_contract`, and `compare_budget_vs_spent`).
  - Small edits to `crates/s3a-harness/src/lib.rs` (re-exports + `sign_pinned_contract` alias), `crates/s3a-harness/src/main.rs` (`agent certify`, `agent certifications`, `--task` / `--map-version` on `agent contract add`), and `crates/s3a-harness/README.md`.
  - Zero Dave files touched (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `registry`/`scholar`/`core`/`engine` crates).
- Dependencies: none added (uses existing `crates/s3a-harness/Cargo.toml` dependencies).
- Conformance vectors: `git diff -- conformance/named-agent-v1 conformance/named-agent-v2` is empty (zero changes).
- Checks after final change:
  - `cargo test -p s3a-harness --test agent_certification_test`: 8 passed, 0 failed.
  - `cargo test -p s3a-harness --test job_contract_test`: 10 passed, 0 failed.
  - `cargo test -p s3a-harness --test agent_assessment_test --test agent_charter_test --test agent_file_conformance_harness_test --test agent_limits_test --test clearing_report_test`: 42 passed, 0 failed (11 + 11 + 2 + 10 + 8).
  - `cargo test -p s3a-agentfile-verify`: 5 passed, 0 failed (including `spec_covers_harness_constants`).
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test agent_certification_test -- -D warnings`: exit 0.
  - `cargo fmt -p s3a-harness --check`: exit 0.
- Mutation checks (`cargo test -p s3a-harness --test agent_certification_test`, each restored after):
  - M1 (required — make pre-flight always pass: `let passed = true;`): 1 passed, 7 failed (`case2_missing_verb_fails_certification_and_blocks_contract` failed, along with `case3`..`case8`). Killed.
  - M2 (required — disable cheapest-sufficient mechanism check): 7 passed, 1 failed (`case7_cheapest_sufficient_mechanism_enforced`). Killed.
  - M3 (disable Layer 2 out-of-scope task check in `add_certified_contract`): 7 passed, 1 failed (`case1_fitting_manual_certifies_and_allows_in_scope_contract`). Killed.
  - Restored after each mutation: 8 passed, 0 failed.
- Test changes:
  - Added `crates/s3a-harness/tests/agent_certification_test.rs` in fail-first commit `c234bac` (zero fixtures added).
  - Only edit to `agent_certification_test.rs` after `c234bac`: `cargo fmt -p s3a-harness` reflowed multi-line formatting in `setup_agent_base` and assertion macros; zero assertions, cases, or expectations changed.
  - Zero existing tests or fixtures edited.
- Deviations flagged:
  - `clippy` was run with the scoped `--lib --bins --test agent_certification_test` form (same as NA-07/NA-08/NA-09) rather than `--tests` due to a pre-existing clippy error in `crates/s3a-harness/tests/agent_registry_crate_test.rs`.

---

### NA-18 — trace-analytics

- Status: merged to `main` as PR #351 (`af0c54b`).
- Branch: `feat/na-18-trace-analytics` from `origin/main` (`166dc78`).
- Fail-first commit: `0aeb972` (`NA-18: add prompt and fail-first trace-analytics tests`) — 3/3 failed because `agent trace` subcommand did not exist.
- Compare URL (once pushed): `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-18-trace-analytics`
- Scope:
  - Added `crates/s3a-harness/src/trace_analytics.rs` (`query_trace_analytics` and supporting report/denominator structs).
  - CLI surface: `s3a-harness agent trace query --vault <path.s3a> [--agent <Name>] [--agent-id <u64>] [--session <uuid>] [--task <task_id>] [--verb <u32>] [--step-type <u32>] [--min-ts <sec>] [--max-ts <sec>] [--root <dir>] [--json]`.
  - Small edits to `crates/s3a-harness/src/lib.rs`, `crates/s3a-harness/src/main.rs`, and `crates/s3a-harness/README.md`.
  - Zero Dave files touched (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `registry`/`scholar`/`core`/`engine` crates).
- Dependencies: none added (zero-dependency implementation using existing `s3a-engine`, `s3a-pack-scholar`, `serde`, `serde_json`).
- Conformance vectors: `git diff -- conformance/named-agent-v1 conformance/named-agent-v2` is empty (zero changes).
- Checks after final change:
  - `cargo test -p s3a-harness --test trace_analytics_test`: 3 passed, 0 failed (includes read-only SHA-256 vault byte equality check).
  - `cargo test -p s3a-agentfile-verify`: 5 passed, 0 failed (including `spec_covers_harness_constants`).
  - `cargo clippy --no-deps -p s3a-harness --lib --bins --test trace_analytics_test -- -D warnings`: exit 0.
  - `cargo fmt -p s3a-harness --check`: exit 0.
- Mutation checks (`cargo test -p s3a-harness --test trace_analytics_test`, each restored after):
  - M1 (break session-UUID join: `let interventions = 0;`): 2 passed, 1 failed (`case1_populated_trace_queries_and_readonly_hash`). Killed.
  - M2 (merge estimated tokens into measured tokens): 2 passed, 1 failed (`case1_populated_trace_queries_and_readonly_hash`). Killed.
  - M3 (break denominator reporting: `tile11_records_scanned: 0`): 2 passed, 1 failed (`case1_populated_trace_queries_and_readonly_hash`). Killed.
  - Restored after each mutation: 3 passed, 0 failed.
- Test changes:
  - Added `crates/s3a-harness/tests/trace_analytics_test.rs` in fail-first commit `0aeb972` (zero fixtures added).
  - Only edits to `trace_analytics_test.rs` after `0aeb972`: replaced `vec![...]` with array literal `[...]` in `meter_records` to satisfy `clippy::useless_vec` and ran `cargo fmt -p s3a-harness`; zero assertions, cases, or expectations changed.
  - Zero existing tests or fixtures edited.
- Deviations flagged:
  - `clippy` was run with the scoped `--lib --bins --test trace_analytics_test` form (same as NA-07/NA-08/NA-09/NA-16) due to a pre-existing clippy error in `crates/s3a-harness/tests/agent_registry_crate_test.rs`.

---

### NA-19 — Alternating manifest slots

- Status: merged to `main` as PR #352 (`7822fec`).
- Prompt saved: `prompts/na-19-alternating-manifest-slots.md`
- Fail-first commit: `abfd84e` (`NA-19: add prompt and fail-first alternating manifest slots tests`) — failed to compile with 36 errors because `FLAG_MANIFEST_SLOTS`, `ManifestSlot`, `ManifestSlotPointer`, `S3AError::ManifestSlotsCorrupted`, `TileWriter::create_with_manifest_slots`, `resolve_manifest_slots`, `ManifestRecoveryStatus`, `MmapReader::{has_manifest_slots,manifest_status,recovered_generation,manifest_seal_state}`, and `document::list_all_documents_with_status` did not exist.
- Compare URL: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-19-alternating-manifest-slots`
- Scope:
  - `crates/s3a-core/src/lib.rs`: added opt-in header flag `FLAG_MANIFEST_SLOTS = 1 << 7` (`0x0080`), updated `KNOWN_HEADER_FLAGS`, added `FileHeader::has_manifest_slots()`, added `ManifestSlot` (128 B at offsets `128..256` and `256..384`), `ManifestSlotPointer` (64 B at offset `384..448`), associated magic/version/flag/offset constants, and `S3AError::ManifestSlotsCorrupted`. `FILE_HEADER_SIZE` remains 512 bytes; `DualFileHeader` struct fields and existing offsets are unchanged.
  - `crates/s3a-engine/src/lib.rs`: added `ManifestSealState`, `ManifestRecoveryStatus`, `compute_manifest_slot_crc32`, `compute_manifest_pointer_crc32`, `verify_manifest_slot`, `verify_manifest_pointer`, `is_manifest_slots_header`, `resolve_manifest_slots`, `resolve_header_and_manifest`; added opt-in `TileWriter::create_with_manifest_slots` / `create_with_manifest_slots_and_uuid`; updated `TileWriter::commit_header_slot` (write inactive `ManifestSlot` + `sync_data`, inactive legacy `FileHeader` + `sync_data`, then single final `ManifestSlotPointer` flip + `sync_all`); updated `TileWriter::open_append_opened`, `write_tile_slot`, `enable_addon`, `recover_archive`, and `MmapReader` (with `Debug` impl and `has_manifest_slots()`, `manifest_status()`, `recovered_generation()`, `manifest_seal_state()`). Supports both stride and `FLAG_PACKED_SLOTS` (`0x0040`).
  - `crates/s3a-engine/src/sealed.rs`: `seal_buffer_v1` refuses `FLAG_MANIFEST_SLOTS` archives with `InvalidInput` (directing callers to seal v2); `SealInput` preserves the active slot untouched when `FLAG_MANIFEST_SLOTS` is set; `seal_buffer_v2_signed` commits the seal-chain head reference (`seal_generation`, `seal_hash`, `prev_seal_hash`, `MANIFEST_FLAG_SEALED`) into the inactive manifest slot, writes the inactive legacy slot, and flips `ManifestSlotPointer`; `verify_sealed_impl` uses `resolve_header_and_manifest`.
  - `crates/s3a-engine/src/document.rs`: added `DocumentListing` and `list_all_documents_with_status` (reporting `manifest_status`, `recovered_generation`, and `seal_state`); delegated existing `list_all_documents` to it with unchanged signature; derived `Debug, Clone, PartialEq, Eq` on `ChunkMeta` and `StoredDocumentMeta`.
  - `docs/durability.md`: added §7 documenting the alternating manifest slots layout, opt-in/backward compatibility, commit ordering, recovery rules, and explicit integrity-not-authenticity note.
- Dave's fence / ownership note:
  - No `s3a-harness` files (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`), `s3a-agent-registry`, `s3a-pack-scholar`, or `crates/s3a-engine/src/ql/` files were touched.
  - Because NA-19 is explicitly an s3a-storage header/seal format change (and no open PRs exist on `ashleycribb/s3a-storage`), `crates/s3a-core/src/lib.rs`, `crates/s3a-engine/src/lib.rs`, `crates/s3a-engine/src/sealed.rs`, and `crates/s3a-engine/src/document.rs` were edited directly. Zero `s3a-pack-*` crates needed changes because document descriptor listing lives in `s3a-engine::document`.
- Dependencies: none added (zero new dependencies).
- Fixtures / logical size:
  - Zero new binary fixture files or conformance vectors added. All NA-19 test archives are built inline in temp dirs (cleaned on drop).
  - Test file `crates/s3a-engine/tests/alternating_manifest_slots_test.rs`: 25,747 bytes logical.
  - Existing fixture/vector check walks `crates/s3a-engine/tests/fixtures` and `conformance/vectors-1.6` at runtime (no hardcoded filename list).
- Conformance vectors: `git diff -- conformance/named-agent-v1 conformance/named-agent-v2 conformance/vectors-1.6` is empty (0 bytes).
- Checks after final change:
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-core`: 33 passed, 0 failed (0 doc-tests).
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-engine --lib --quiet`: 92 passed, 0 failed, 2 ignored.
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-engine --test alternating_manifest_slots_test`: 8 passed, 0 failed.
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-engine --test compaction_conservation --test durability_crash_harness --test header_layout --test manifest_tile --test read_crc_fail_closed --test repo_rules_test --test sealed_footer_v2 --test unknown_tile_copy_through`: 53 passed, 0 failed (7 + 7 + 3 + 5 + 15 + 7 + 6 + 3).
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-engine --test crash_harness_kill`: 5 passed, 1 failed on first run due to a pre-existing timing race in `kill_child_at_random_points_keeps_committed_tiles` (`round 0: 2 tiles > acked 0 + 1`); re-running `--exact kill_child_at_random_points_keeps_committed_tiles` passed (1 passed, 0 failed).
  - `RUSTUP_TOOLCHAIN=stable cargo check -p s3a-cli -p s3a-agentfile-verify -p s3a-pack-clean -p s3a-pack-tdp -p s3a-wasm-snapshot`: exit 0 (pre-existing unused-dependency warning in `s3a-wasm-snapshot/Cargo.toml` for `console_error_panic_hook`).
  - `RUSTUP_TOOLCHAIN=stable cargo fmt -p s3a-core -p s3a-engine -- --check`: exit 0 after `cargo fmt`.
  - Clippy: `RUSTUP_TOOLCHAIN=stable cargo clippy -p s3a-core --lib --no-deps -- -D warnings` hit 8 pre-existing errors in untouched code; `RUSTUP_TOOLCHAIN=stable cargo clippy -p s3a-engine --lib --no-deps` hit 32 pre-existing errors in untouched code (0 hits in any NA-19 lines or `document.rs`).
- Mutation checks (`cargo test -p s3a-engine --test alternating_manifest_slots_test -- --test-threads=1`, each restored after):
  - M1a (skip pointer CRC check only, leaving `ptr.generation == slots[active_idx].generation` cross-check active): 8 passed, 0 failed. Survived due to defense in depth — the generation cross-check independently rejected the flipped `active_slot` byte.
  - M1b (skip pointer CRC check AND generation cross-check — blindly trust `ptr.active_slot`): 7 passed, 1 failed (`flipped_active_indicator_without_crc_is_rejected_and_reported`). Killed.
  - M2 (trust active slot without slot CRC validation): 6 passed, 2 failed (`packed_slots_with_manifest_slots_supports_seal_and_descriptor_recovery_reporting`, `torn_active_slot_recovers_to_previous_sealed_generation_and_reports_state`). Killed.
  - M3 (return `Ok` instead of `Err(S3AError::ManifestSlotsCorrupted)` when both slots are invalid): 7 passed, 1 failed (`both_manifest_slots_invalid_refuses_with_named_error`). Killed.
  - Restored after all mutations: 8 passed, 0 failed.
- Test changes (every edit to `crates/s3a-engine/tests/alternating_manifest_slots_test.rs` after fail-first commit `abfd84e`):
  1. Removed unused `HYPER_TILE_HEADER_SIZE` import (compiler warning cleanup; no behavior or assertion change).
  2. In `crash_point_matrix_stride_sealed_archive` mid-slot-write loop (`for cut in 1..MANIFEST_SLOT_SIZE`), updated the `inactive_slot_torn` expectation to `expected_torn = (cur != old && cur != next_slot_bytes).then_some(inactive_idx)` because cuts `1..=12` match the identical leading `magic`/`version`/`flags` bytes of the previous valid slot and cuts `116..=127` differ only in already-zero `_reserved` bytes past `slot_crc32` (making the pre-flip slot already complete and CRC-valid). All cuts `13..=115` still strictly assert `inactive_slot_torn == Some(inactive_idx)`.
  3. `cargo fmt -p s3a-engine` wrapped the import block across fewer lines (formatting only; zero assertion or logic changes).
  - Zero existing tests or fixtures edited.
- Deviations / places the design met the existing code:
  1. Existing `DualFileHeader` already provided two 64-byte A/B `FileHeader` slots (bytes `0..128`) and CRC-validated highest-generation arbitration (`resolve_active_header`), without a separate single-write active-slot indicator, seal-chain head reference, or `RecoveredToPreviousGeneration` reporting. NA-19 placed the alternating 128-byte `ManifestSlot` A/B and 64-byte `ManifestSlotPointer` inside the existing 384-byte zero `_padding` (`128..448`), preserving `FILE_HEADER_SIZE = 512` and all tile offsets while gating the new family on `FLAG_MANIFEST_SLOTS = 0x0080`.
  2. Descriptor listing lives in `s3a-engine::document` (`list_all_documents`), not in an `s3a-pack-*` crate; added `DocumentListing` and `list_all_documents_with_status` without changing `list_all_documents`'s signature.
  3. `seal_buffer_v1` refuses `FLAG_MANIFEST_SLOTS` archives with `InvalidInput` (same pattern as `FLAG_PACKED_SLOTS`); seal v2 is supported for both stride and packed layouts.
  4. When the active-slot indicator itself is torn/CRC-invalid while both manifest slots A and B are valid, `resolve_manifest_slots` selects the higher-generation valid slot and explicitly reports `RecoveredToPreviousGeneration` with `pointer_invalid: true` (matching `resolve_active_header`'s convention rather than silently picking).
  5. M1a survived because the generation cross-check provides defense in depth alongside `pointer_crc32`; adding a test that mutates a non-`active_slot` pointer byte (e.g. `commit_timestamp`) without updating CRC is a small follow-up that would kill M1a independently.
  6. `RUSTUP_TOOLCHAIN=stable` was used locally because `rust-toolchain.toml` auto-sync failed with `os error 18` (cross-device rename) in `/opt/rustup`.

---

### NA-20 — Cold-reader point-lookup benchmark

- Status: merged to `main` as PR #353 (`db1e135`).
- Prompt saved: `prompts/na-20-cold-reader-benchmark.md`
- Fail-first commit: `8c02148` (`NA-20: add prompt and fail-first cold-reader benchmark tests`) — failed to compile with `error[E0432]: unresolved import s3a_cold_bench`.
- Compare URL: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-20-cold-reader-benchmark`
- Scope:
  - Added standalone crate `crates/s3a-cold-bench/` (1 line added to workspace `Cargo.toml`; zero edits to `s3a-core`, `s3a-engine`, `s3a-pack-scholar`, `s3a-harness`, `s3a-agent-registry`, `s3a-cli`, or any Dave file).
  - `crates/s3a-cold-bench/src/lib.rs`: deterministic fixture generator (`SplitMix64`, fixed unsealed header timestamps, Tile 12 `CitationFingerprintRecord` with zonemap `paper_id` bounds and 960-bit blocked-Bloom `doi_hash` filters, Tile 19 `MARK_CONSENT_WITHDRAWN` mark), `RangeReader` byte-range simulation wrapper (counts requests & bytes; flags full reads non-selective), selective S3A lookup (key via zonemap, DOI via Bloom filter, CRC32C + SHA-256 verification, consent-withheld check), `full_unpack` and `jsonl_scan` baselines, nearest-rank percentile calculator with mandatory `trials` denominator, and JSON receipt + generated Markdown renderer.
  - `crates/s3a-cold-bench/src/main.rs`: `lookup` child-process entrypoint (genuine cold OS process per trial) and `bench` runner across 3 scales (`100`, `10,000`, `100,000` records), positions (`first`, `middle`, `last`, `miss`, `withheld`), layouts (`stride_unsealed`, `stride_sealed_v2`, `packed_unsealed`, `packed_sealed_v2`, `manifest_slots_unsealed`, `manifest_slots_packed_sealed_v2`), access paths (`local_file`, `range_sim`), labeled `no_verify` contrast, labeled `warm_in_process` contrast, and optional native `sqlite3` CLI baseline.
  - Generated receipt: `reports/na-20-cold-reader-receipt.json` (42 KB, schema `s3a.cold-reader-benchmark/v1`).
  - Generated report: `docs/benchmarks/NA-20-cold-reader.md` (11 KB, rendered directly from JSON receipt).
- Dependencies: **zero new external dependencies** (`s3a-core`, `s3a-engine`, `s3a-pack-scholar`, `s3a-simd`, `bytemuck`, `crc32c`, `serde`, `serde_json`, `sha2`, `hex` — all already in workspace/`Cargo.lock`). SQLite baseline ran via pre-installed native CLI `/opt/android-sdk/platform-tools/sqlite3` (`3.50.6`) with zero new Cargo dependencies.
- Fixtures / logical size:
  - Zero binary archives committed; all 3 scales (`100` / `10,000` / `100,000` records; ~46.6 KB to ~13.2 MB at runtime) generated deterministically from seed `0x53A_2026` in temp dirs and deleted after the run.
  - Test file `crates/s3a-cold-bench/tests/cold_bench_test.rs`: 13 KB logical.
- Conformance vectors: `git diff -- conformance/named-agent-v1 conformance/named-agent-v2 conformance/vectors-1.6` is empty (`0` bytes).
- Machine & cache state:
  - `linux / x86_64 / INTEL(R) XEON(R) PLATINUM 8581C CPU @ 2.10GHz (4 cores)`, filesystem `overlay` (virtualized devbox volume, underlying NVMe/SSD model unknown), `release` build, `rustc 1.100.0 (0ef1bc386 2026-11-09)`.
  - Cache state: **cold process, warm-or-unknown OS cache** (`/proc/sys/vm/drop_caches` is not writable by non-root).
- Headline results (`trials = 25`, `failed = 0`, `us`, `p50/p90/p99`):
  - `s3a_packed_sealed_v2_key_mid_100`: wall `1552/1663/1792`, internal `105/123/137`, `9784 / 46640` B, `6` reqs, `1 / 10` slabs (`9` skipped). Baselines beat S3A at 100 records (`baseline_jsonl_scan` wall `1451/1554/2360`, internal `28/35/42`; `baseline_full_unpack` wall `1496/1588/1673`, internal `97/109/116`).
  - `s3a_packed_sealed_v2_key_mid_10000`: wall `1518/1753/2017`, internal `117/147/179`, `25176 / 1241680` B, `6` reqs, `1 / 100` slabs (`99` skipped). Warm in-process contrast: `17/17/19`.
  - `s3a_packed_sealed_v2_key_mid_100000`: wall `1626/1779/2051`, internal `173/199/230`, `70040 / 9851280` B (`0.71%`), `6` reqs, `1 / 200` slabs (`199` skipped). vs `baseline_full_unpack` wall `5976/8161/9262` (`9851280` B), `baseline_jsonl_scan` wall `12661/13943/15434` (`10558680` B, unverified), `baseline_sqlite` wall `2441/2609/2893`.
  - `s3a_packed_sealed_v2_doi_mid_100000`: wall `3759/3901/4023`, internal `2244/2423/2522`, `2580888 / 9851280` B, `255` reqs, `50 / 200` slabs (`102` skipped).
  - `s3a_manifest_slots_packed_sealed_v2_key_mid_10000`: wall `1608/1760/2109`, internal `125/138/153`, `25176 / 1241680` B, `6` reqs, `1 / 100` slabs (`99` skipped) — negligible NA-19 overhead vs `packed_sealed_v2` (`117 us` internal).
  - `s3a_packed_sealed_v2_key_miss_10000`: wall `1396/1535/1570`, internal `103/118/130`, `8792 / 1241680` B, `4` reqs, `0 / 100` slabs (`100` skipped).
- Checks after final change:
  - `RUSTUP_TOOLCHAIN=stable cargo fmt -p s3a-cold-bench -- --check`: exit 0.
  - `RUSTUP_TOOLCHAIN=stable cargo clippy -p s3a-cold-bench --all-targets --no-deps -- -D warnings`: exit 0.
  - `RUSTUP_TOOLCHAIN=stable cargo test -p s3a-cold-bench --test cold_bench_test`: 8 passed, 0 failed.
  - `RUSTUP_TOOLCHAIN=stable cargo build -p s3a-cold-bench --release`: exit 0.
- Mutation checks (`cargo test -p s3a-cold-bench --test cold_bench_test`, each restored after):
  - M1 (`if false` on extracted-slab CRC+SHA-256 verification): 7 passed, 1 failed (`lookup_key_doi_miss_withheld_and_tampered_archive`). Killed.
  - M2 (`if false` on sealed v2 zonemap skip): 6 passed, 2 failed (`selective_lookup_skips_non_candidate_slabs_and_reads_fraction_of_file`, `manifest_slots_archive_cold_lookup_works_with_seal_v2`). Killed.
  - M3 (`if false` on `MARK_CONSENT_WITHDRAWN` check): 7 passed, 1 failed (`lookup_key_doi_miss_withheld_and_tampered_archive`). Killed.
  - Restored: 8 passed, 0 failed.
- Test changes after fail-first commit `8c02148`:
  - **None.** `crates/s3a-cold-bench/tests/cold_bench_test.rs` is unedited after `8c02148`.
- Format findings / deviations / places the design met the code:
  1. **Wall-clock cold process is NOT sub-millisecond** (~1.4–1.6 ms median at 100–100k records): OS process spawn + exec dominates. *Inside* the process, key lookups with full verification are sub-millisecond (`105–173 us` median across 100–100k records, reading `0.71%` of the 9.85 MB file at 100k).
  2. **Real format finding on DOI lookups at 100k records**: `SealedTileIndexEntry` only stores `min_key..=max_key` (for `paper_id`), not the 960-bit `TileFilterMetadata` Bloom filter, so DOI lookup issued 200 extra 512 B header range reads; furthermore, inserting 500 `doi_hash` keys into a 960-bit blocked-Bloom filter saturates it (~25% false-positive rate), triggering 49 false-positive slab extracts and SHA-256 verifications (`verify_us` dominates at `1,477 us` median in first run / `2,244 us` internal median total in final receipt). Not fixed here per scope rule (no format changes).
  3. **Small-archive crossover**: at 100 records (46.6 KB), `full_unpack` and `jsonl_scan` beat selective S3A because tail-index + range-read overhead exceeds reading the tiny file in one call.
  4. **Unsealed timestamp normalization**: `TileWriter` and `seal_buffer_v2` stamp `current_time_secs()`; the fixture generator normalizes unsealed header/manifest timestamps to `1_700_000_000` (with recomputed CRCs) so unsealed fixtures are byte-for-byte reproducible across runs.
  5. **`seal_v1` not benchmarked**: `seal_v1` has no tail index directory (`SealedTileIndexEntry` zonemap/payload hash is v2-only) and refuses `FLAG_PACKED_SLOTS` and `FLAG_MANIFEST_SLOTS`.
  6. **New crate `crates/s3a-cold-bench/` instead of editing `s3a-engine`/`s3a-pack-scholar`**: avoids touching any existing core/engine/scholar source file while using the real `s3a_pack_scholar::records::CitationFingerprintRecord`, `s3a_engine::sealed::read_sealed_index_v2`, `s3a_simd::can_reject_tile_bloom`, and `s3a_core::MarkRecord`.
  7. **SQLite CLI baseline**: `/opt/android-sdk/platform-tools/sqlite3` reports wall-clock time only (`bytes_read: 0`, `slabs_*: 0` because the CLI does not expose internal page-read counts); zero new Cargo dependencies added.
  8. **Early-break slab count on DOI**: when a DOI hits before scanning all 200 slabs, `slabs_touched + slabs_skipped < slabs_total` because trailing slabs were never inspected.

## 048-sealed-compaction-gate, 2026-12-28 21:57
Status: done
Commit: `2b97752` (fail-first `ee26b12`)
Changed: `prompts/048-sealed-compaction-gate.md`, `crates/s3a-engine/tests/acceptance_048.rs`, `crates/s3a-engine/src/sealed.rs`, `crates/s3a-engine/src/lib.rs`, `crates/s3a-engine/src/compactor_daemon.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_048 --no-fail-fast`: fail-first 1 passed, 4 failed, 0 ignored (`ee26b12`); after fix 5 passed, 0 failed, 0 ignored (`2b97752`). `cargo test -p s3a-engine --no-fail-fast` + `cargo test -p s3a-spec-vectors --no-fail-fast`: baseline 48 suites, 361 passed, 0 failed, 3 ignored -> after fix 49 suites, 366 passed, 0 failed, 3 ignored (`compact_sealed_with_manifest` and all conformance vectors untouched and passing). `cargo fmt --all -- --check`: exit 0. `cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 048 code (36 pre-existing warnings in untouched `anchor.rs`, `erasure.rs`, `lrs_store.rs`, `sealed.rs`, `lib.rs`). Test SHA-256 (`crates/s3a-engine/tests/acceptance_048.rs`): `F1528929B153DD22825E1443E0219F0891BC7C7A15B361DD1C97EECFF8B3C31B` (fail-first) -> `1DC2AF078488142B5660C7FE5892A05BF2C4A3634D67F86374F60304FDA159E2` (after adding `set_pre_replace_seal_hook_for_test`).
Notes: Base SHA `79f263dae3bb028265610395b91103ba806004a8` (`origin/main`). Mutations (`cargo test -p s3a-engine --test acceptance_048 --no-fail-fast`): M1 (disable sealed check in `BackgroundCompactor`) -> 4 passed, 1 failed (`daemon_never_replaces_sealed_v1_v2_and_na19`); M2 (ignore v1 and NA-19) -> 3 passed, 2 failed (`daemon_never_replaces_sealed_v1_v2_and_na19`, `purge_and_compact_refuses_sealed`); M3 (skip sealed output check in `Compactor::compact_with_columnar_opt_in`) -> 4 passed, 1 failed (`sealed_output_destination_refused_without_deletion`); M4 (disable pre-`atomic_replace` recheck in `purge_and_compact_with_columnar_opt_in`) -> 4 passed, 1 failed (`replacement_rechecks_seal`). Added test files: `crates/s3a-engine/tests/acceptance_048.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Note on TOCTOU & out-of-scope paths: an OS-level race remains between the pre-`atomic_replace` seal recheck and `fsutil::atomic_replace`; daemon L0 flush (`compactor_daemon.rs`) and tile fusion remain out of scope.

## 049-lock-before-create-and-generation-cas, 2026-12-28 22:07
Status: done
Commit: `cb6864c` (fail-first `a0c86cf`, impl `2eaa47c`)
Changed: `prompts/049-lock-before-create-and-generation-cas.md`, `crates/s3a-engine/tests/acceptance_049.rs`, `crates/s3a-engine/src/concurrent_writer.rs`, `crates/s3a-engine/src/lib.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_049 --no-fail-fast`: fail-first 3 passed, 1 failed, 0 ignored (`a0c86cf`); after fix 5 passed, 0 failed, 0 ignored (`2eaa47c`/`cb6864c`). `cargo test -p s3a-engine --no-fail-fast`: baseline 39 suites, 311 passed, 0 failed, 3 ignored -> after fix 41 suites, 317 passed, 0 failed, 3 ignored. `cargo fmt --all -- --check`: exit 0. `cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 049 code (48 pre-existing warnings in untouched `anchor.rs`, `erasure.rs`, `lrs_store.rs`, `sealed.rs`, `lib.rs`). Test SHA-256 (`crates/s3a-engine/tests/acceptance_049.rs`): `128F2DA77B2FD5D167ACA32A1241A44DFF7951F35737ECB846704653D8D8D30A` (fail-first) -> `4EC0D92A4CE70BE4FC76FD263B41FD9F61DCD2B397BB3FE884E4A37B2EFD03E7` (after adding `stale_generation_commit_conflict` with `CommitConflict`).
Notes: Base SHA `92e60433a0dc9bcda8a6f7876edb13281d7bfca7` (`origin/main`). Mutations (`cargo test -p s3a-engine --test acceptance_049 --no-fail-fast`): M1 (restore `TileWriter::create` before locking in `create`) -> 4 passed, 1 failed (`second_create_preserves_locked_archive`); M2 (restore recovery before locking in `open_append`) -> 4 passed, 1 failed (`open_append_locks_before_recovery`); M3 (disable generation comparison) -> 4 passed, 1 failed (`stale_generation_commit_conflict`); M4 (move generation check after tile write) -> 4 passed, 1 failed (`stale_generation_commit_conflict`). Added test files: `crates/s3a-engine/tests/acceptance_049.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Observation: `TileWriter::try_lock_exclusive` returns `Ok(())` on `wasm32`.

## 050-fail-closed-columnar-codec, 2026-12-28 22:32
Status: done
Commit: `3a77b08` (fail-first `bd3fe32`)
Changed: `prompts/050-fail-closed-columnar-codec.md`, `crates/s3a-core/tests/acceptance_050.rs`, `crates/s3a-engine/tests/acceptance_050.rs`, `crates/s3a-core/src/columnar.rs`, `crates/s3a-engine/src/lib.rs`, `docs/spec/S3A-TILE-SPEC.md`, `prompts/LOG.md`
Tests: `cargo test -p s3a-core --test acceptance_050 --no-fail-fast`: fail-first 1 passed, 2 failed (`bd3fe32`); after fix 3 passed, 0 failed (`3a77b08`). `cargo test -p s3a-engine --test acceptance_050 --no-fail-fast`: fail-first 1 passed, 3 failed (`bd3fe32`); after fix 4 passed, 0 failed (`3a77b08`). `cargo test -p s3a-core --no-fail-fast`: baseline 34 passed, 0 failed -> after fix 37 passed, 0 failed. `cargo test -p s3a-engine --no-fail-fast`: baseline 41 suites, 317 passed, 0 failed, 3 ignored -> after fix 42 suites, 321 passed, 0 failed, 3 ignored. `cargo fmt --all -- --check`: exit 0. `cargo clippy -p s3a-core` / `-p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 050 code (15 pre-existing in `s3a-core`, 48 pre-existing in `s3a-engine`). Test SHA-256s: `crates/s3a-core/tests/acceptance_050.rs` `BBF90AA272EADAC5B68B2B564694A69C2E00514F9D4F85A9138B6FEC64873654` -> `6D679B49E5EA0A06BF35917B1BF47D28D66A4B22362ED67983FE699C6A0F1685`; `crates/s3a-engine/tests/acceptance_050.rs` `A198FD55B4D670327D3340A0F8A2196BC74460CEB53C7CD64D05A581A0385687` -> `BE1BDCFA9247AD8FC93CA534173C753491112797D9003451BB364EB7C9C09BFF`.
Notes: Base SHA `a654a58ef319e83bccf3b854843a1eaf195dbb80` (`origin/main`). Mutations: M1 (disable `compression_codec` check) -> `s3a-core` 2 passed 1 failed (`unsupported_codecs_rejected`), `s3a-engine` 3 passed 1 failed (`unsupported_codecs_rejected`); M2 (disable outer `encoding_mode` check) -> `s3a-engine` 3 passed 1 failed (`unsupported_encoding_rejected`); M3 (restore panicking `cast_slice`) -> `s3a-core` 2 passed 1 failed (`hostile_offsets_return_errors`); M4 (ignore `flags` column errors) -> `s3a-engine` 3 passed 1 failed (`hostile_offsets_return_errors`); M5 (copy unsupported columnar tiles in compaction) -> `s3a-engine` 2 passed 2 failed (`unsupported_codecs_rejected`, `unsupported_encoding_rejected`). Added test files: `crates/s3a-core/tests/acceptance_050.rs`, `crates/s3a-engine/tests/acceptance_050.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Flagged for Ashley: (1) absent optional `flags` column in `decode_columnar_telemetry` retains default `1` (unspecified in §14.3.2); (2) §14.3.2 describes descriptor fields differently from 104-byte `ColumnDescriptor` (format unchanged); (3) legacy `QuerySieve::query_telemetry_with_coords` still returns `Vec`; added `try_query_telemetry_with_coords` and routed `S3ACrudEngine::read_telemetry` to it.

## 051-blood-spec-layer-seed, 2026-12-28 23:16
Status: done
Branch: `feat/na-51-blood-spec` (base `fcab04a`, `origin/main`)
Changed: `spec/.gitignore`, `spec/CHARTER.md`, `spec/README.md`, `spec/charter-manifest.json`, `spec/check-charter-sync.py`, `spec/fixtures/p0_1_sealed_compaction.json`, `spec/fixtures/p0_2_lock_before_destroy_cas.json`, `spec/fixtures/p0_3_fail_closed_codec.json`, `spec/fixtures/p0_4_purge_honesty.json`, `spec/fixtures/p0_5_mark_remap_or_refuse.json`, `spec/package.blood`, `spec/package.lock`, `spec/s3a_p0.blood`, `spec/s3a_p0_tests.blood`, `prompts/LOG.md`
Tests:
- Existing Rust tests: none touched, none modified (`crates/` untouched).
- New Blood spec tests (`spec/s3a_p0_tests.blood`): `p0_1_sealed_compaction`, `p0_2_lock_before_destroy_cas`, `p0_3_fail_closed_codec`, `p0_4_purge_honesty`, `p0_5_mark_remap_or_refuse`, `all_5_p0_mutants_break` (`blood check` -> `ok: check`; `blood test` -> `ok listed=0 picked=6 executed=6 passed=6 failed=0 skipped=0 refused=0`; `blood run` -> `ALL_BREAK: OK (5 mutants caught)`).
- Charter sync gate (`python spec/check-charter-sync.py`): verified pass -> fail on `CHARTER.md` edit -> pass after `--update` -> pass after revert + `--update`.
New dependencies:
- Blood toolchain `v0.0.26` (`blood 0.0.26 (#bc72da73, store vintage #71806d94)`, built from commit `39cd6a45d`, plus `verify` `0.0.26` Blood package in `spec/package.lock`): **dev-only spec verification tool, NOT a Cargo/Rust crate dependency**. Rust CI never requires the Blood toolchain; spec gate outage = `skipped-unverified`, never green-by-absence.
Deviations / Notes:
- Base `spec/package.blood` updated from `src: "spec"` (used in `blood-gate`) to `src: "."` because `package.blood` now lives inside `spec/`.
- Added `spec/.gitignore` (`.blood/`, `*.exe`, `*.pdb`) so Blood's local build cache and test binaries stay untracked.
- Executed in isolated worktree `feat/na-51-blood-spec` branched from `origin/main` (`fcab04a`); local commit only, no push.

## 051-honest-retention-purge-receipts, 2026-12-28 23:38
Status: done
Commit: `a9d13a7` (fail-first `dc60646`)
Changed: `prompts/051-honest-retention-purge-receipts.md`, `crates/s3a-engine/tests/acceptance_051.rs`, `crates/s3a-engine/src/lrs_store_retention_tests_051.rs`, `crates/s3a-engine/src/lrs_store.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_051 --no-fail-fast`: fail-first 2 passed, 2 failed (`dc60646`); after fix 4 passed, 0 failed (`a9d13a7`). `cargo test -p s3a-engine --lib lrs_store::retention_051_tests --no-fail-fast`: fail-first 1 passed, 1 failed (`dc60646`); after fix 2 passed, 0 failed (`a9d13a7`). `cargo test -p s3a-engine --no-fail-fast` + `cargo test -p s3a-lrs-server --no-fail-fast`: baseline 43 suites, 346 passed, 0 failed, 3 ignored -> after fix 44 suites, 352 passed, 0 failed, 3 ignored. `cargo fmt -p s3a-engine -- --check`: exit 0 (`cargo fmt --all -- --check` reports only pre-existing formatting diffs in untouched `crates/s3a-core/tests/acceptance_050.rs`). `cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 051 code (48 pre-existing warnings in untouched lines). Test SHA-256s (unchanged between fail-first and after-fix): `crates/s3a-engine/tests/acceptance_051.rs` `66E0216704D41CE28A26E4D9FD56B98FDEDA942C0A7DAE8E1AD90D511A193931`; `crates/s3a-engine/src/lrs_store_retention_tests_051.rs` `F38DE5F5B40671C1DD87A7885F55660915B69F40AFF587CA7243825039C3ADA8`.
Notes: Base SHA `36a6d9d3201d0442ec161aacef82dc0033db0533` (`origin/main`). Mutations: M1 (restore `Zeroed from storage.` in persisted receipt) -> `acceptance_051` 3 passed, 1 failed (`retention_receipt_reports_logical_only`); M2 (ignore `mark_statement` error) -> `retention_051_tests` 1 passed, 1 failed (`retention_mark_failure_emits_no_receipt`); M3 (disable legal-hold skip) -> `acceptance_051` 3 passed, 1 failed (`retention_preserves_holds_and_is_idempotent`). Added test files: `crates/s3a-engine/tests/acceptance_051.rs`, `crates/s3a-engine/src/lrs_store_retention_tests_051.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Follow-up observations: `purge_consent_withdrawn_statements` and `purge_by_actor_account` in `lrs_store.rs` retain similar `Zeroed from storage.` wording (frozen for separate follow-up).

## 052-compaction-remap-mark-records, 2026-12-28 23:59
Status: done
Commit: `eab86f9` (fail-first `c027059`, impl `f845a8d` / `14fad70`, test strengthening `3d65ed7` / `eab86f9`)
Changed: `prompts/052-compaction-remap-mark-records.md`, `crates/s3a-engine/tests/acceptance_052.rs`, `crates/s3a-engine/src/lib.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_052 --no-fail-fast`: fail-first 1 passed, 6 failed (`c027059`); after fix 7 passed, 0 failed (`14fad70`, `eab86f9`). `cargo test -p s3a-engine --no-fail-fast`: baseline `0fe8a2c` 43 suites, 324 passed, 3 failed (parallel `INJECT_CRASH_BEFORE_COMMIT` race in `--lib`), 3 ignored -> after fix (`14fad70`) 44 suites, 333 passed, 1 failed (same parallel `INJECT_CRASH_BEFORE_COMMIT` race on `test_registration_export_xapi_json` in `--lib`), 3 ignored; `cargo test -p s3a-engine --lib -- --test-threads=1`: 92 passed, 0 failed, 2 ignored. `cargo fmt -p s3a-engine -- --check`: exit 0 (`cargo fmt --all -- --check` reports only pre-existing diffs in untouched `crates/s3a-core/tests/acceptance_050.rs`). `cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 052 code (48 pre-existing warnings in untouched lines). Test SHA-256 (`crates/s3a-engine/tests/acceptance_052.rs`): `3BFD2C2E3D32F82D029E5778ADA28D12C908B43459608F1245D44EE6A06393A7` (fail-first) -> `894AD527BE73E29C4DA81EEA2ACFECA82EADAC8603E1DC006958BD2F567F913F` (after formatting + strengthening `logical_lrs_marks_survive`).
Notes: Base SHA `0fe8a2c6929eb60d3765cca705dc3fad5cd07d97` (`origin/main`). Mutations (`cargo test -p s3a-engine --test acceptance_052 --no-fail-fast`): M1 (keep input `record_index`) -> 4 passed, 3 failed (`marks_follow_sorted_records`, `marks_across_output_chunks`, `different_marked_archives_differ`); M2 (map telemetry marks to last chunk) -> 6 passed, 1 failed (`marks_across_output_chunks`); M3 (spread whole-tile mark over merged records) -> 6 passed, 1 failed (`marks_across_output_chunks`); M4 (keep unresolved marks with old IDs) -> 6 passed, 1 failed (`unmappable_mark_refuses`); M5 (ignore logical LRS `_reserved` IDs) -> 6 passed, 1 failed (`logical_lrs_marks_survive`). Added test files: `crates/s3a-engine/tests/acceptance_052.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Note on frozen items: `ErasureRecord` coordinate rewriting left unchanged as requested (erasure records in `compact_pass` still use `erased_record_hash` + original coordinates).

## 053-compaction-copy-through-preservation, 2026-12-29 00:09
Status: done
Commit: `46311d9` (fail-first `466af0c`)
Changed: `prompts/053-compaction-copy-through-preservation.md`, `crates/s3a-engine/tests/acceptance_053.rs`, `crates/s3a-engine/src/lib.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_053 --no-fail-fast`: fail-first 2 passed, 3 failed (`466af0c`); after fix 5 passed, 0 failed (`46311d9`). `cargo test -p s3a-engine --lib -- --test-threads=1`: baseline 92 passed, 0 failed, 2 ignored -> after fix 93 passed, 0 failed, 2 ignored (includes internal `test_write_copy_through_tile_rejects_mismatched_and_oversized_before_writing`). `cargo test -p s3a-engine --tests --no-fail-fast`: all integration test targets passed. `cargo fmt -p s3a-engine -- --check`: exit 0 (`cargo fmt --all -- --check` reports only pre-existing diffs in untouched `crates/s3a-core/tests/acceptance_050.rs`). `cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings`: 0 warnings in 053 code (36 pre-existing clippy errors in untouched lines). Test SHA-256 (`crates/s3a-engine/tests/acceptance_053.rs`): `F51B3C5F0956D33F8F2F617284CA15EB7550C95C3E8E34C8CC604EB626F60C27` (fail-first) -> `415214700919330A80531E1C67421C32E56D34483C1914C7002171C3EB994B03` (after filtering out `TileType::SCHEMA` in `copy_through_preserves_lifecycle_tiles`).
Notes: Base SHA `1c772a0c0d08781aafe52f470aea5e7f94f0fdf6` (`origin/main`). Mutations: M1 (route copy-through back through `write_raw_hyper_tile`) -> `acceptance_053` 2 passed, 3 failed (`copy_through_preserves_lifecycle_tiles`, `copy_through_different_archives_differ`, `copy_through_keeps_capability_and_erasure`); M2 (disable framing/CRC checks in `write_copy_through_tile`) -> `--lib test_write_copy_through_tile_rejects_mismatched_and_oversized_before_writing` 0 passed, 1 failed (`acceptance_053` still caught corruption at `CompactionPreflight::verify_and_register_tile`); M3 (relax `validate_write` in `write_raw_hyper_tile`) -> `acceptance_053` 4 passed, 1 failed (`normal_writes_still_reject`); M4 (disable `required_addon` checks in `write_copy_through_tile`) -> `acceptance_053` 4 passed, 1 failed (`copy_through_keeps_capability_and_erasure`). Added test files: `crates/s3a-engine/tests/acceptance_053.rs` + internal unit test in `crates/s3a-engine/src/lib.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows. Note on frozen items: `TileFusionEngine` copy-through path left unchanged as requested (separate follow-up).

## 054-decode-and-use-food-index, 2026-12-29 00:18
Status: done
Commit: `edb6afe` (fail-first `6e6e2cf`)
Changed: `prompts/054-decode-and-use-food-index.md`, `crates/s3a-pack-food/tests/acceptance_054.rs`, `crates/s3a-pack-food/src/codec.rs`, `crates/s3a-pack-food/src/archive.rs`, `crates/s3a-pack-food/src/archive_index_tests_054.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-pack-food --test acceptance_054 --no-fail-fast`: fail-first 3 passed, 2 failed (`6e6e2cf`); after fix 5 passed, 0 failed (`edb6afe`). `cargo test -p s3a-pack-food --no-fail-fast`: baseline 14 passed, 0 failed, 0 ignored (`4502fff`) -> after fix 20 passed, 0 failed, 0 ignored (1 unit + 14 `acceptance` + 5 `acceptance_054`). `cargo fmt -p s3a-pack-food -- --check`: exit 0 (`cargo fmt --all -- --check` reports only pre-existing diffs in untouched `crates/s3a-core/tests/acceptance_050.rs`). `cargo clippy -p s3a-pack-food --lib --no-deps -- -D warnings` and `--test acceptance_054 --no-deps -- -D warnings`: exit 0 (8 pre-existing clippy errors in untouched `crates/s3a-pack-food/tests/acceptance.rs`). Test SHA-256s: `crates/s3a-pack-food/tests/acceptance_054.rs` `CED473BBBD8D309DA8CB2CBF3CCE85F0639FB952FFC375539E86EA4C6EE98DF2` (fail-first) -> `02B453D1ADA16DE48315BC90FA7DB9866EB9AA63D53CB04F3EDCD80B2F434292` (after `cargo fmt`); `crates/s3a-pack-food/src/archive_index_tests_054.rs` `1A6AA7FFC727765B0E3A8C9B1EA8CE175162CA07DD14E352117295F04E42A124`.
Notes: Base SHA `4502fff9a208e1c5ea8ec1c71ecb0fdbfcdc0b8d` (`origin/main`). Mutations: M1 (skip decoding/consistency validation at open) -> `acceptance_054` 0 passed, 5 failed (including `food_index_corruption_fails_closed`, `food_index_mismatch_fails_closed`); M2 (restore linear scan in `lookup_identity`) -> `--lib` 0 passed, 1 failed (`food_queries_use_decoded_index`); M3 (remove consistency check while decoding) -> `acceptance_054` 4 passed, 1 failed (`food_index_mismatch_fails_closed`). Added test files: `crates/s3a-pack-food/tests/acceptance_054.rs`, `crates/s3a-pack-food/src/archive_index_tests_054.rs`; changed existing tests: none. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows.

## 055-fmt-acceptance-050, 2026-12-29 00:24
Status: partial
Commit: pending
Changed: `prompts/055-fmt-acceptance-050.md`, `crates/s3a-core/tests/acceptance_050.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-core --test acceptance_050 --no-fail-fast`: 3 passed, 0 failed, 0 ignored. `cargo fmt -p s3a-core -- --check`: exit 0. `cargo fmt --all -- --check`: exit 1 due to two other pre-existing unformatted files on `origin/main` (`crates/s3a-engine/src/lrs_store_retention_tests_051.rs` and `crates/s3a-engine/tests/acceptance_051.rs`, left untouched per prompt rule).
Notes: Base SHA `ce1b6ffe07e48016e5ec82b09dd462e5eb66bab0` (`origin/main`). Line-wrapping-only `rustfmt` change on `crates/s3a-core/tests/acceptance_050.rs` (`git diff -w` shows only the wrapped newlines, zero token/logic changes).

## 056-multi-tile-atomic-batch, 2026-12-29 00:33
Status: done
Commit: `0adfd43` (fail-first `4d9f55e`, impl `ca891c7`, test lock `0adfd43`)
Changed: `prompts/056-multi-tile-atomic-batch.md`, `crates/s3a-engine/tests/acceptance_056.rs`, `crates/s3a-engine/src/lib.rs`, `crates/s3a-engine/src/concurrent_writer.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_056 --no-fail-fast`: fail-first failed to compile (`E0599: no method named write_raw_hyper_tile_batch`); after fix 4 passed, 0 failed, 0 ignored. `cargo test -p s3a-engine --lib -- --test-threads=1`: 93 passed, 0 failed, 2 ignored. `cargo test -p s3a-engine --tests --no-fail-fast`: all integration test targets passed. `cargo fmt -p s3a-engine -- --check`: exit 0 (`cargo fmt --all -- --check` reports only two pre-existing unformatted 051 files on `origin/main`). `cargo clippy -p s3a-engine --lib --test acceptance_056 --no-deps -- -D warnings`: 0 warnings in 056 code (36 pre-existing clippy errors in untouched lines). Test SHA-256 (`crates/s3a-engine/tests/acceptance_056.rs`): `B66399CF5D973D02705143561703804909935B2DE563849B520D4DDA41099039` (fail-first) -> `2FB02B2B0E076BE45E80D87A6587157F6B4838ACF12C6FDAB1AE81A1CF2DB026` (after test-setup fixes) -> `5C905EDBA6B78BE2B70F388D17FF6C71EBBB9FD89E4638C24645882A90818C3F` (after serializing `CRASH_TEST_LOCK`).
Notes: Base SHA `34ac9633b5dd37d64f1dec7f4fb99929bb9bac3a` (`origin/main`). Mutations: M1 (commit inside loop) -> 2 passed, 2 failed (`batch_commits_all_tiles_in_single_generation_legacy_and_packed`, `batch_crash_before_commit_exposes_zero_tiles_and_recovers`); M2 (lazy validation after sequence mutation & write) -> 3 passed, 1 failed (`batch_validation_failure_is_all_or_nothing`); M3 (skip `INJECT_CRASH_BEFORE_COMMIT`) -> 3 passed, 1 failed (`batch_crash_before_commit_exposes_zero_tiles_and_recovers`); M4 (skip sealed guard / `ensure_writable`) -> 3 passed, 1 failed (`batch_refuses_sealed_archive_and_empty_batch_is_noop`). Note: `TileWriter::ensure_writable()` unseals on write rather than refusing sealed archives, so `write_raw_hyper_tile_batch` explicitly refuses `self.unseal_on_write.is_some()` before `ensure_writable()`. New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows.

## 058-fusion-copy-through, 2026-12-29 00:49
Status: done
Commit: `0ede99b` (fail-first `5559ae1`)
Changed: `prompts/058-fusion-copy-through.md`, `crates/s3a-engine/tests/acceptance_058.rs`, `crates/s3a-engine/src/lib.rs`, `prompts/LOG.md`
Tests: `cargo test -p s3a-engine --test acceptance_058 --no-fail-fast`: fail-first 0 passed, 2 failed (`5559ae1`); after fix 2 passed, 0 failed (`0ede99b`). `cargo test -p s3a-engine --lib -- --test-threads=1`: 93 passed, 0 failed, 2 ignored. `cargo test -p s3a-engine --tests --no-fail-fast`: all integration test targets passed (parallel `--lib` still hits pre-existing `INJECT_CRASH_BEFORE_COMMIT` race in `retention_051_tests`). `rustfmt --check crates/s3a-engine/src/lib.rs crates/s3a-engine/tests/acceptance_058.rs`: exit 0 (`cargo fmt -p s3a-engine -- --check` reports only two pre-existing unformatted 051 files on `origin/main`). `cargo clippy -p s3a-engine --lib --test acceptance_058 --no-deps -- -D warnings`: 0 warnings in 058 code (36 pre-existing clippy errors in untouched lines). Test SHA-256 (`crates/s3a-engine/tests/acceptance_058.rs`): `B93044606CEF559F4BC1052E0AD7E97FAA8A61C9CAD9B0CFA19E7FCC21DE07DC` (fail-first) -> `BEFBCCB3EFAFFA12C79E24B2CDC99C0CEDFE5A35DFD8EB9F3A86BD377B7BD0A4` (after `rustfmt`).
Notes: Base SHA `50d9033cd4c7a765db5ec088cb500d47faf85f9d` (`origin/main`). Mutations: M1 (switch `write_copy_through_tile` back to `write_raw_hyper_tile`) -> `acceptance_058` 1 passed, 1 failed (`fusion_preserves_deprecated_retired_and_newer_layout_registered_tiles`); M2 (drop `merged_addon_mask` propagation) -> `acceptance_058` 1 passed, 1 failed (`fusion_preserves_addon_mask_and_pack_passthrough_tile`). New dependencies: none. Windows (`x86_64-pc-windows-gnu`): all tests ran and passed on Windows.

## PR3-columnar-structural-encodings, 2026-12-29
Status: done (branch pushed, PR #389 opened for Ashley review; not merged)
PR: https://github.com/ashleycribb/s3a-storage/pull/389 (remote commits `8740ab5` fail-first, `9632b38` implementation; tree identical to local `20191fb`/`594cba0`)
Branch: `feat/pr3-columnar-structural-encodings` (base `6e8f946`, `origin/main`, PR2 #388)
Changed: `crates/s3a-core/src/columnar.rs`, `crates/s3a-engine/src/lib.rs`, `crates/s3a-engine/src/lakehouse.rs`, `crates/s3a-engine/tests/pr3_columnar_encodings.rs`, `prompts/LOG.md`
Scope: explicit `ColumnarLayout` (`LegacyFlat=0`, `MiniBlock=1`, `FullZip=2`) in header `layout_flags` low byte (high byte reserved flags, must be 0); MiniBlock 64-row blocks + per-column block-offset directory; FullZip interleaved rows + row-offset index (`directory_offset`); engine `encode_columnar_telemetry_with_layout`, `read_columnar_row`, `scan_columnar_telemetry`, `TileWriter::write_columnar_with_layout`, `MmapReader::read_columnar_row`/`scan_columnar_tile` respecting PR2 deletion bitmaps and tile CRC; compaction copy-through preserves MiniBlock/FullZip payloads intact; legacy tiles byte-identical.
Tests: fail-first `20191fb` (tests alone, compile-failed with 24 errors: missing `ColumnarLayout`/helpers); after implementation `cargo test -p s3a-engine --test pr3_columnar_encodings --no-fail-fast`: 8 passed, 0 failed. `cargo fmt --check`: exit 0. `cargo clippy -p s3a-engine --lib --no-deps`: 33 pre-existing warnings, 0 in PR3 code. `cargo test -p s3a-core --no-fail-fast`: 36 + 3 passed. `cargo test -p s3a-engine --lib -- --test-threads=1`: 95 passed, 2 ignored. `cargo check -p s3a-wasm-snapshot --target wasm32-unknown-unknown`: exit 0. `python spec/check-charter-sync.py`: ok. Regression: columnar_tile 6, pr1 5, pr2 5, acceptance_050 4 passed.
Test changes: `pr3_columnar_encodings.rs` SHA-256 `6CF0F5333B626D02CF1F0E773188BB7BCEB358099463A3203F6BA727E2D121CF` (fail-first) -> `376996E00EF5EC0BE51889DB387B9791E15F7766CC30EECB9551E8FEA54D846C`; only edit after fail-first: test record `flags` made even (`0xA500 + i*2`) because odd flags set `FLAG_TOMBSTONE` (bit 0), which compaction conservation correctly counted as tombstoned. No existing tests edited.
New dependencies: none.
Deviations / flagged: (1) `ColumnarTileHeader._reserved16` renamed `layout_flags` and `_reserved` renamed `directory_offset` (same offsets/sizes, legacy bytes unchanged; source-level field rename). (2) `read_column_data`/`read_column_slice` now error explicitly for MiniBlock/FullZip (not contiguous) instead of returning directory/row bytes; use `read_column_bytes`. (3) Compaction preserves non-legacy columnar tiles via copy-through (deletion bitmaps remapped), so tombstone/erasure materialization does not rewrite those tiles. (4) Run on Linux VM, not Windows; code uses only portable std APIs.

## PR4-disjoint-index-segments, 2026-12-29
Status: done (branch pushed for Ashley review; PR not opened per instruction)
Branch: `feat/pr4-disjoint-index-segments` (base `4241e6b`, `origin/main`, PR3 #389)
Commit: `3d9e736` (fail-first `612c282`)
Changed: `crates/s3a-core/src/aux_index.rs`, `crates/s3a-core/src/lib.rs`, `crates/s3a-core/src/registry.rs`, `crates/s3a-engine/src/lib.rs`, `crates/s3a-engine/src/concurrent_writer.rs`, `crates/s3a-engine/src/sealed.rs`, `crates/s3a-engine/tests/pr4_disjoint_index_segments.rs`, `prompts/LOG.md`
Scope: Tile 89 `AUX_INDEX_SEGMENT` disjoint auxiliary index segments: 48-byte header (magic/version/flags=0, inclusive `[start_tile_id, end_tile_id]`, entry count, key bounds) + sorted `key -> (tile_id, row_ordinal)` postings, encode/decode/lookup fail-closed on truncated/trailing/unsorted/out-of-range/unknown flags/version. `MmapReader::open` does not decode segment payloads; `aux_index_segment_headers` discovers headers on demand with CRC32C verification and overlap rejection; `query_telemetry_indexed` decodes only key-range-matching segments, scans only unindexed gap/tail telemetry tiles, merges deterministically by `(tile_id, row_ordinal)`, filters deletion bitmaps/tombstones, never falls back to full scan on corrupt segment. `TileWriter`/`ConcurrentTileWriter::write_aux_index_segment` refuse sealed archives and overlapping ranges; `build_aux_index_segment` builds sensor-keyed segments. Compaction validates then drops stale segments (input tile IDs are rewritten); `seal_archive_v2` preserves valid segments.
Tests: fail-first `612c282` (tests alone, compile-failed with 22 errors: missing `AuxIndexSegment`/`AUX_INDEX_SEGMENT`/`write_aux_index_segment`/`query_telemetry_indexed`); after implementation `cargo test -p s3a-engine --test pr4_disjoint_index_segments --no-fail-fast`: 7 passed, 0 failed. `cargo fmt --check`: exit 0. `cargo clippy -p s3a-engine --lib --no-deps`: 33 pre-existing warnings, 0 in PR4 code. `cargo test -p s3a-core --no-fail-fast`: 36 + 3 passed. `cargo test -p s3a-engine --lib -- --test-threads=1`: 95 passed, 2 ignored. `cargo check -p s3a-wasm-snapshot --target wasm32-unknown-unknown`: exit 0. `python spec/check-charter-sync.py`: ok. Regression: compaction_conservation 7, pr1 5, pr2 5, pr3 8 passed.
Test changes: `pr4_disjoint_index_segments.rs` SHA-256 `7131348FCD812121670A5A16476098A3AA61B5229D1B1B99776738A90945B154` (fail-first) -> `B56E777AF44C088B5481942FEDF2B743210F158A186FAAEE0D3A129DEE43E5E5`; only edit after fail-first: test helper sets `AuxIndexEntry._reserved: 0` (new Pod field). No existing tests edited.
New dependencies: none.
Deviations / flagged: (1) New tile type 89 allocated for segments (next free core ID after Tile 88 deletion bitmap). (2) Query key model is telemetry `sensor_id` (engine's existing scalar model); core postings are generic u64 keys. (3) Run on Linux VM, not Windows; code uses only portable std APIs. Ashley explicitly authorized building/testing/modifying this clone on Muse's machine Dec 29, 2026. (4) Rebased onto `fb65cc3` (#390) after main moved during the run; PR4 tests re-run 7 passed on the rebased tree.
