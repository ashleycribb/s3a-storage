# Profile-based agent harness for S3A (`s3a-harness`)

An open-source, publishable research-agent harness and high-performance **Model Context Protocol (MCP)** server for autonomous AI agents, literature synthesis, and cognitive dual-actor provenance.

Built on the **S3A Hyper-Tile** storage architecture and **IEEE 9274.1.1 (xAPI 1.0.3)** profile standards, `s3a-harness` connects AI agent workflows directly to structured scientific memory, empirical claim graphs, and supervisory human-in-the-loop gates.

---

## Features

- **Strict MCP 2024-11-05 & JSON-RPC 2.0**: Protocol version negotiation, zero notification replies, standard error codes (`-32700`, `-32600`, `-32601`, `-32602`), and schema generation derived from Rust structs.
- **Strict Path Sandbox**: All snapshot writes are confined to `<root>/exports/`. Rejects directory traversal (`..`), absolute path escapes, and includes an explicit `--read-only` enforcement mode.
- **Supervisory Human-In-The-Loop Gates**: Built-in `preflight_check`, `request_human_gate`, `record_human_decision`, and `record_ai_step`. Unvetted or low-confidence actions without matching human approval are automatically rejected and logged.
- **LearnMCP xAPI Suite**: Full support for `record_xapi_statement`, `get_session_context`, `list_verbs`, and `get_actor_timeline`.
- **Pluggable Storage Backends (`Store`)**:
  - **Local**: Zero-copy S3A Hyper-Tiles via `s3a-engine`.
  - **LRS**: Remote HTTP client communicating with `s3a-lrs-server` over xAPI 1.0.3 with Basic authentication.
- **Real Measured Metrics**: Zero hardcoded constants or simulated latencies; all metrics and CRC32C checksums are verified and measured in wall-clock time.

---

## 5-Minute Quickstart

### 1. Build and Install

```bash
# Clone the repository
git clone https://github.com/your-org/s3a-storage.git
cd s3a-storage

# Build the release binary
cargo build --release -p s3a-harness
```

The compiled binary will be located at `target/release/s3a-harness` (or `target/release/s3a-harness.exe` on Windows).

---

### 2. Configure with Claude Desktop

Add `s3a-harness` to your Claude Desktop configuration file:

- **macOS**: `~/Library/Application Support/Claude/claude_desktop_config.json`
- **Windows**: `%APPDATA%\Claude\claude_desktop_config.json`
- **Linux**: `~/.config/Claude/claude_desktop_config.json`

```json
{
  "mcpServers": {
    "s3a-harness": {
      "command": "/absolute/path/to/s3a-storage/target/release/s3a-harness",
      "args": [
        "mcp",
        "--profile", "scholar",
        "--root", "/path/to/my/research/workspace",
        "--db", "harness.s3a"
      ]
    }
  }
}
```

Restart Claude Desktop. You will see the S3A research tools available in your chat sessions.

---

### 3. Configure with Cursor

Create or edit `.cursor/mcp.json` in your project root:

```json
{
  "mcpServers": {
    "s3a-harness": {
      "command": "/absolute/path/to/s3a-storage/target/release/s3a-harness",
      "args": [
        "mcp",
        "--profile", "scholar",
        "--root", "./research_data",
        "--read-only"
      ]
    }
  }
}
```

---

## Command Line Interface

```
Usage:
  s3a-harness mcp [OPTIONS]             Start Model Context Protocol (MCP) server over stdin/stdout
    --profile <id>                      Required domain profile (scholar, admin_office, bookkeeping, maintenance, reseller). No default
    --root <dir>                        Sandbox root directory (default: current directory)
    --read-only                         Enforce read-only mode (rejects writes)
    --db <filename>                     Default S3A database filename inside root (default: harness.s3a)
    --lrs-endpoint <url>                Optional remote LRS HTTP endpoint (e.g. http://127.0.0.1:8080)
    --lrs-user <username>               LRS Basic auth username
    --lrs-pass <password>               LRS Basic auth password
    --session-uuid <hex_uuid>           Current session UUID (32-char hex)
    --project-uuid <hex_uuid>           Current project UUID (32-char hex)
    --agent-id <u64>                    Task agent identifier (default: 42)

  s3a-harness package [OPTIONS] <live_db> <out_snapshot.s3a>
    Package live research database into portable SRS snapshot

  s3a-harness intake <snapshot.s3a>
    Mount and verify portable SRS snapshot

  s3a-harness loop-demo
    Run autonomous inquiry demo with confidence tiers

  s3a-harness agent human <add|revoke|list> [OPTIONS]
    Manage Ed25519 human public keys in <root>/humans/registry.s3a
    add <HumanId> --pub <path.pub> [--root <dir>]
    revoke <HumanId> --pub <path.pub> [--root <dir>]
    list [--json] [--root <dir>]

  s3a-harness agent assess sign <Name> --seq <n> --human <HumanId> --key <path.key> [--root <dir>]
    Sign a recorded human assessment with an Ed25519 private key file

  s3a-harness agent memory <forget|correct|summarize|show> [OPTIONS]
    Signed, append-only human amendments to agent memory (forget hides in effective view; original bytes stay in the .s3a file)
    forget <Name> --target <t>... --reason <text> --human <HumanId> --key <path.key> [--root <dir>]
    correct <Name> --target <t> (--text <text> | --from <file>) --reason <text> --human <HumanId> --key <path.key> [--root <dir>]
    summarize <Name> --target <t> --target <t>... (--text <text> | --from <file>) --reason <text> --human <HumanId> --key <path.key> [--root <dir>]
    show <Name> [--session <uuid>] [--raw] [--json] [--root <dir>]
  s3a-harness client <set|show> [OPTIONS]
    Manage client identity in <root>/client/identity.s3a (records client name and project number/name)
    set --name <client name> [--project-number <n>] [--project-name <name>] [--root <dir>]
    show [--json] [--root <dir>]
```

---

## Available MCP Tools

`--profile` is required to start the MCP server, and a scholar tool under any other profile is rejected like an unregistered tool name.

### Core MCP tools (every profile)

| Tool Name | Description |
|---|---|
| `request_human_gate` | Request supervisor clearance (returns pending; agent waits). |
| `s3a_viewer_open` | Open an S3A archive in the MCP Record Viewer and return structured state. |
| `s3a_viewer_get_tree` | Get hierarchical record navigation tree for an S3A archive. |
| `s3a_viewer_get_properties` | Get item metadata, domain properties, and diagnostics for a tree node. |
| `s3a_viewer_get_preview` | Get document preview (PDF text, SVG image, or text) for a tree node. |
| `s3a_viewer_get_history` | Get version control commit history and branch timeline from `s3a-vcs`. |
| `s3a_viewer_get_approval_status` | Get cryptographic signature, SHA-256 fingerprint, and human approval status. |

The viewer tools (and the `ui://viewer` / `ui://record-viewer` resources) only read files inside the sandbox root. A relative `file` (also accepted as `file_path` or `path`) is resolved relative to the root, not the process working directory. `..` components, paths outside the root, and symlinks or junctions that leave the root are refused with a `Sandbox violation:` result (a JSON-RPC `-32602` error for `resources/read`). When `file` is omitted the sandbox default db is used, as before.

### Scholar MCP tools (--profile scholar only)

| Tool Name | Description |
|---|---|
| `s3a_search_library` | Spatial 3D Hilbert topic/methodology search across literature corpus. |
| `s3a_get_synthesis_matrix` | Multi-dimensional evidence matrix with live CRC32C verification. |
| `s3a_get_vault_audit_trail` | Dual-actor provenance ledger matching human decisions to AI traces. |
| `s3a_export_srs` | Export Scholar Research Snapshot container to `<root>/exports/`. |
| `s3a_intake_srs` | Zero-copy mmap intake of an SRS snapshot container. |
| `record_xapi_statement` | Validate and write xAPI statement with agent allowlist checks. |
| `get_session_context` | Query session participants, statement counts, and active activities. |
| `list_verbs` | List registered academic and Teacher Assistant verbs. |
| `get_actor_timeline` | Chronologically ordered timeline of human and AI research actions. |
| `preflight_check` | Detect Type 1-4 hallucination risks before emitting text. |
| `record_human_decision` | Record human supervisor approval or rejection of a gate. |
| `record_ai_step` | Record AI step; unapproved gated actions are rejected and logged. |

---

### Agent Limits (Signed, Deny-by-Default)

```bash
s3a-harness agent limits set <Name> --from <limits.json> --human <HumanId> --key <path.key> [--root <dir>]
s3a-harness agent limits show <Name> [--json] [--root <dir>]
s3a-harness agent limits check <Name> (--read <path> | --write <path> | --egress <host-or-url>) [--json] [--root <dir>]
```

Limits are stored as signed, hash-chained entries in `<root>/agents/<Name>.s3a` (`s3a-harness/agent/limits/<seq>.v1.json`). No limits recorded means every read, write, and egress check is denied. Limits only narrow and never grant permissions; runtime enforcement is wired in a later slice (NA-13).

---

### Job Contract (Signed, Record-Only)

```bash
s3a-harness agent contract add <Name> --from <contract.json> --human <HumanId> --key <path.key> [--root <dir>]
s3a-harness agent contract show <Name> [--job <job_id>] [--json] [--root <dir>]
```

Job contracts and their human principal signatures are stored as append-only, hash-chained entries in `<root>/agents/<Name>.s3a` (`s3a-harness/agent/contract/<seq>.v1.json` and `s3a-harness/agent/contract-signature/<seq>.v1.json`). Each contract pins the current client identity, charter, and limits (narrowing tools and data bounds). A contract is only a record: it grants no permission and does not replace any human gate.

---

### Job Certificate (Record-Only, Evidence Hashed by Harness)

```bash
s3a-harness agent certificate add <Name> --contract <seq> (--self | --human <HumanId> --key <path.key>) --from <cert.json> [--audit <path>] [--root <dir>]
s3a-harness agent certificate show <Name> [--contract <seq>] [--json] [--root <dir>]
```

End-of-job certificates record work items, evidence file hashes/sizes, open items, and an optional verified `AuditLog` summary against a verified contract (`s3a-harness/agent/certificate/<seq>.v1.json` and `s3a-harness/agent/certificate-signature/<seq>.v1.json`). Evidence and audit files are opened read-only. A certificate is only a record, not a verdict; a human decides.

---

### Clearing Report (Read-Only Reconciliation)

```bash
s3a-harness agent clear <Name> --job <job_id> [--audit <path>] [--audit-agent-id <id>]... [--json] [--root <dir>]
```

Compares the job contract, certificate(s), and verified `AuditLog` strictly read-only, re-hashing evidence files and reporting every match and mismatch. Never writes any record, never moves money, and never makes a decision. Closing line: `This report compares records. It is not a decision; a human decides.`

---

### Agent Manifest (Signed, Checked Against Tile 18)

```bash
s3a-harness agent manifest set <Name> --profile <id> [--xapi-profile-iri <iri>] [--ontology <iri>] --human <HumanId> --key <path.key> [--root <dir>]
s3a-harness agent manifest show <Name> [--json] [--root <dir>]
```

Manifests record the agent's profile ID, declared capabilities, `records_financial_data`, and full OWL/xAPI IRIs in `<root>/agents/<Name>.s3a` (`s3a-harness/agent/manifest/<seq>.v1.json`), verified against Tile 18's IRI hashes and the file header's `addon_mask`. A manifest describes the agent; installing or listing it grants no permission.

---

### Agent Install (Signed Receipt, Grants Nothing)

```bash
s3a-harness agent install <path/to/Name.s3a> --human <HumanId> --key <path.key> [--root <dir>]
s3a-harness agent installs [--json] [--root <dir>]
```

Install copies a sealed `agents/<Name>.s3a` into the harness root (never
overwriting) after proving the file is sealed, its Tile 18 record matches
the name, and its manifest verifies under NA-07's rules — then records a
signed receipt in `<root>/installs/receipts.s3a`
(`s3a-harness/install/receipt/<seq>.v1.json`) with the source hash, the
manifest seq and hash, the publisher key and its status in this root's
registry (`verified`, `key_revoked`, `key_not_registered`), and the client
identity seq and hash. Installing grants no permission: the agent has no
limits, no contract, and no policy in this harness until a human adds
them. A receipt proves which bytes were installed and who installed them,
not that the publisher is trustworthy.

---

### Agent List Summary

Status: implemented; PR: pending (NA-09)

`agent list` prints each agent's first line, then an indented summary line
computed from the agent file alone. `--no-summary` prints exactly today's
first lines. `--json` keeps every `NamedAgentSummary` key and adds
`summary` (good file) or `integrity_error` (unverifiable file). A file
that cannot be verified still prints its first line (or
`<name>\tTile 18 unreadable` when Tile 18 itself will not load) and an
`integrity=unverifiable (<reason>)` line; the list exits 1 after all
agents are printed. Listing is read-only: it writes nothing and changes
no file's bytes or mtime. Counts only — no scores, no combined numbers,
no verdict.

```text
  sealed=yes|no charter=yes(<tools> tools)|no manual=yes|no memory=long:<L> short:<S>/<E> amend:<F>/<C>/<Z> rubrics=<R> assess=self:<S> human:<H>(<sub-counts>) limits=v<N>|none contracts=<C>(<sub-counts>) certs=<C>(<sub-counts>) manifest=<profile>|none
```

Field meanings: `sealed` is the sealed-archive check. `charter` is
present with its tool count; `manual` is whether a job manual is
attached. `memory` counts effective entries — forgotten entries are
removed, never counted — as long-term entries, short-term
sessions/entries, and amendments by action (forget/correct/summarize).
`rubrics` counts rubric versions. `assess` counts self and human
assessments; the human parenthetical lists only nonzero sub-counts
(`signed-verified`, `key-revoked`, `key-not-registered`, `unsigned`).
`limits` is the current limits seq or `none`. `contracts` counts pinned
contracts with principal signature status (`verified`,
`not-verified`, `unsigned`). `certs` counts recorded certificates
(`self-reported`, `human-verified`, `human-not-verified`). `manifest`
is the current manifest profile id or `none`. A parenthetical is
omitted entirely when its parent count is zero. `AgentFileSummary`
carries a `name` field (the agent file stem) so the CLI can pair each
summary with its first line; it is not part of the on-disk format.

---

### Agent Certification (Pre-Flight Logic Test & Job-Time Scope Check)

```bash
s3a-harness agent certify <Name> --map <task_map.json> --scope <scope.json> --human <HumanId> --key <path.key> [--root <dir>] [--json]
s3a-harness agent certifications <Name> [--root <dir>] [--map-version <ver>] [--json]
s3a-harness agent contract add <Name> --from <contract.json> --human <HumanId> --key <path.key> [--task <task_id>] [--map-version <ver>] [--root <dir>]
```

Layer 1 (`agent certify`) validates the agent's job manual, Tile 18 tool masks, signed limits, rubric traceability, rule/IO consistency, and cheapest sufficient mechanism (`code` < `judgment` < `generation`; `human` forbidden in agent scope) against a versioned task map supplied as data. Pass or fail, an append-only, Ed25519-signed certification record is written to `<root>/certifications/<Name>.s3a` (preserving failed attempts as an ISO corrective-action trail). `agent certifications` checks surveillance currency against manual, limits, rubric, and map-version drift. Layer 2 (`agent contract add ... --task <task_id>`) refuses out-of-scope or stale certifications at contract signing and routes back to Layer 1.

---

### Trace Analytics (Read-Only, In-Process)

```bash
s3a-harness agent trace query --vault <path.s3a> [--agent <Name>] [--agent-id <u64>] [--session <uuid>] [--task <task_id>] [--verb <u32>] [--step-type <u32>] [--min-ts <sec>] [--max-ts <sec>] [--root <dir>] [--json]
```

Executes strictly read-only in-process queries over Tile 10 (`HumanLrsRecord`), Tile 11 (`AiTraceRecord`), optional Tile 23 metering records, and recorded rubric assessments. Always reports denominators (records scanned, matched, time window, vault seal status), flags empty/unsealed traces, keeps measured vs estimated and input vs output tokens separate, and reports missing token/cost fields as absent rather than estimating.

---

### Sealed Archive Writes

All `.s3a` write paths in `s3a-harness` fail closed when targeting a sealed or unverifiable archive:

- `ensure_s3a_writable(path)` allows missing paths (which will be created) and unsealed verified archives (`is_sealed == false`), and refuses sealed (`Refusing to write: <path> is sealed`) or unverifiable (`Refusing to write: cannot verify seal state of '<path>' (<err>)`) files.
- `LocalStore::record_xapi_statement` enforces `ensure_s3a_writable` on all local store paths (named and unnamed alike) before any validation side effect, closing store, MCP (`record_xapi_statement`), tool-logging, and runtime (`AgentRuntime` / `DecisionEngine`) write doors.
- Direct-engine MCP tools (`record_human_decision`, `record_ai_step`, `s3a_export_srs`), `ResearchLoopEngine` (`agent.rs`, `agent_scholar.rs`), `SrsContainerManager::package_project`, and `agent_certification` also enforce `ensure_s3a_writable`.
- `S3aWriteTool` (`s3a_write`) refuses sealed `.s3a` archives (`Refusing to write: <path> is sealed`) while continuing to allow repeated appends to its plain-text export logs.
- `s3a-harness agent seal` (`seal_named_agent_file`) refuses to re-seal an already-sealed or unverifiable agent file (`Refusing to seal: <path> is already sealed`), leaving bytes unchanged and no temporary files behind.

---

### Agent Sign-off (v2, registry-backed)

Human sign-offs for human-only actions can now be issued with `s3a-harness agent signoff` and are verified against the active Ed25519 keys in `<root>/humans/registry.s3a`:

```bash
s3a-harness agent signoff \
  --agent-id <id> \
  --action <tool> \
  --target <target> \
  --args <args.json> \
  --expires-in <seconds> \
  --human <HumanId> \
  --key <path.key> \
  [--root <dir>]
```

- **Registry-backed trust**: `run_mcp_server`, `run`, `resume`, and `eval` load active keys from `<root>/humans/registry.s3a` via `EnforcementGate::load_humans_from_registry` at startup. Revoked keys are excluded; a missing registry logs `no human keys registered in <path>: human-only actions will be denied`; an unverifiable registry refuses startup.
- **Sign-off v2 (breaking in registry mode)**: Registry-mode gates accept only `version: 2` tokens signed over `s3a-harness-signoff-v2` with `args_sha256` (SHA-256 of canonical JSON with `human_signoff` removed and object keys sorted recursively). v1 tokens are refused with `sign-off version not supported in registry mode`. Rootless in-memory gates (`EnforcementGate::new()` + `register_human`) retain v1 behavior, and mixing modes on the same gate is refused.
- **Durable single use**: Used nonces are recorded in `<root>/humans/signoff-nonces.s3a` (Tile 23 `DOC_KIND_JSON` stream `s3a-harness/human/signoff-nonce/<seq>.v1.json`, hash-chained) under an in-process mutex and atomic cross-process lock file, guarded by `ensure_s3a_writable`. Sealed, corrupt, or unwritable nonce storage denies the sign-off and leaves existing bytes unchanged.
- **Key safety**: `--human` must have an active registry key matching `--key`. Nonces are generated with UUIDv7. Private keys and seeds are never stored or printed.

---

### Runtime Agent Binding (placeholder)

Status: not started; PR: pending

Reserved placeholder for the NA-13 runtime `--agent` / `--job` binding README section. The NA-13 run must fill in this heading and block in place. Do not append a new section and do not move the other placeholders.

---

## Security Model

1. **Path Sandbox**: Snapshot outputs are strictly quarantined to `<root>/exports/`. Path components containing `..`, `/`, `\`, or absolute drive roots are unconditionally rejected.
2. **Read-Only Mode**: Running with `--read-only` disables all mutating operations while allowing full search and synthesis querying.
3. **Agent Gate Enforcement**: AI agents configured with `AGENT_FLAG_REQUIRES_HUMAN_GATE` or producing outputs with confidence below `0.70` are blocked from committing steps until an explicit human decision is recorded.

---

## License

Dual-licensed under either:

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
