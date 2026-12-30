# Changelog

All notable changes to `s3a-harness` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Breaking Changes
- **Sign-off v2 required in registry mode (`NA-12`):** `EnforcementGate::load_humans_from_registry` switches a gate into registry mode, which accepts only `version: 2` sign-off tokens (`s3a-harness-signoff-v2`) bound to `canonical_args_sha256` (top-level `human_signoff` removed, object keys sorted recursively, no insignificant whitespace). v1 tokens are refused with `sign-off version not supported in registry mode`. Rootless in-memory gates (`EnforcementGate::new()` + `register_human`) keep v1 behavior, and mixing the two modes on one gate is refused.

### Added
- `s3a-harness agent signoff` CLI subcommand to issue v2 sign-off token JSON for an active human key in `<root>/humans/registry.s3a` without printing the seed.
- Durable, hash-chained sign-off nonce log in `<root>/humans/signoff-nonces.s3a` (`s3a_harness::signoff_nonces`, Tile 23 `s3a-harness/human/signoff-nonce/<seq>.v1.json`) enforcing single use across restarts, gates, and processes with `ensure_s3a_writable` fail-closed protection.
- Startup registry loading wired into `run_mcp_server` (before both HTTP and stdio transports), `run`, `resume`, and `eval`.

### Security
- Sealed `.s3a` archives and unverifiable `.s3a` files are now refused across all `s3a-harness` write paths (`LocalStore`, MCP tools `record_xapi_statement` / `record_human_decision` / `record_ai_step` / `s3a_export_srs`, `S3aWriteTool`, `AgentRuntime`, `DecisionEngine`, `ResearchLoopEngine`, `SrsContainerManager`, `agent_certification`, and `s3a-harness agent seal` re-sealing). Behaviour change: callers that previously appended to or re-sealed an already-sealed `.s3a` archive now receive an explicit refusal error.
- The `s3a_viewer_*` tools and `resources/read` for `ui://viewer` / `ui://record-viewer` now confine their `file` / `path` argument to the sandbox root and refuse anything else with a `Sandbox violation:` result. Behaviour change: a caller that passed a path outside the root, or a path relative to the process working directory, now gets a refusal or a root-relative read.

## [0.1.0] - 2026-10-06

### Added
- Native Model Context Protocol (MCP 2024-11-05) dispatcher using `serde_json` and JSON-RPC 2.0.
- Schema auto-generation (`ToolSchema`) deriving `inputSchema` directly from Rust parameter structs.
- Sandbox architecture (`Sandbox`) with configurable root directory (`--root`) and strict export containment inside `<root>/exports/`.
- Enforcement of `--read-only` flag across all MCP tool calls and store backends.
- Abstract `Store` trait backing LearnMCP tools with two production implementations:
  - `LocalStore`: Direct S3A Hyper-Tile access via `s3a-engine`.
  - `LrsStore`: HTTP xAPI 1.0.3 client supporting Basic authentication to `s3a-lrs-server`.
- LearnMCP tool implementations: `record_xapi_statement`, `get_session_context`, `list_academic_verbs`, and `get_researcher_timeline`.
- Preflight validation of statements against `research_traceability` profile and AI agent allowlist.
- Supervisory Human-in-the-Loop gate tools: `preflight_check`, `request_human_gate`, `record_human_decision`, and `record_ai_step`.
- Gated action tracking: actions requiring human clearance without an approved matching decision are rejected and logged to `GateRejectionLog`.
- Protocol test suite covering malformed JSON, notification silence, unknown methods, escaping, and parameter validation.
- End-to-end integration test spawning an ephemeral `s3a-lrs-server` and verifying statement submission and timeline recovery.
- Runnable example in `examples/research_agent_session.rs`.
- GitHub Actions CI workflow in `.github/workflows/harness.yml`.

### Changed
- Removed per-call `file` and `snapshot_file` arguments from MCP tool schemas in favor of `--root` sandbox confinement.
- Replaced hardcoded UUID constants with real session and project identifiers.
- Removed unverified marketing claims ("Hardware CRC32C Verified", "< 1ms") in favor of true measured execution latencies and live CRC32C computation.
