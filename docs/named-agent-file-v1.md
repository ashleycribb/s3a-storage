# Named agent file format v1 (`named-agent-file-v1`)

Derived from the code on `main` at `f503374b4` (NA-10). Where the code and an
NA prompt disagree, the code wins; the disagreements found while writing this
spec are listed in §24. Every rule below is a load-time or write-time rule
enforced by `crates/s3a-harness/src/` (modules `named_agent`,
`agent_charter`, `agent_memory`, `memory_amendment`, `agent_assessment`,
`human_keys`, `client_identity`, `agent_limits`, `job_contract`,
`job_certificate`, `agent_manifest`, `agent_install`, `profile`,
`agent_summary`, `signoff_nonces`), except where a rule is explicitly
marked write-time only.
`human_keys`, `signoff_nonces`, `client_identity`, `agent_limits`,
`job_contract`, `job_certificate`, `agent_manifest`, `agent_install`,
`profile`, `agent_summary`), except where a rule is explicitly marked
write-time only.

Amended 2026-12-11 (NA-15): the error taxonomy gains a ninth class,
`bad_seal` (§3.9), and the seal rule is stated fail-closed (§3.7,
§22 step 1). The on-disk format does not change. Conformance vectors
for the amended taxonomy live in `conformance/named-agent-v2/`; the
v1 vector directory is frozen and untouched.

Amended 2026-12-30 (NA-12): adds documentation for the sign-off nonce
log (`humans/signoff-nonces.s3a`, §25) introduced by NA-12 (`PR #397`).
This documentation change does not alter the on-disk format or the
conformance vectors.

**Every record in a named agent file grants no permission.** A record is a
record only: it describes a job, a memory, a limit, a contract, or a
certificate. It never installs anything, never activates anything, never
widens an allowlist, and never replaces a human gate. An agent with no
limits recorded is denied every read, write, and egress. A contract, a
certificate, a manifest, and an install receipt add up to no verdict.

## 1. Layout

A harness root is a directory with four subdirectories (each created on
first use; absence means "nothing recorded", never an error, except for the
agent file itself):

| Directory | Holds | File |
| --- | --- | --- |
| `agents/` | one named agent file per agent | `agents/<Name>.s3a` |
| `humans/` | the human key registry and used sign-off nonces | `humans/registry.s3a`, `humans/signoff-nonces.s3a` |
| `client/` | the client identity history | `client/identity.s3a` |
| `installs/` | install receipts | `installs/receipts.s3a` |

`humans/` also holds the optional sign-off nonce log
`humans/signoff-nonces.s3a` and its transient lock file
`humans/.signoff-nonces.lock`, described in §25.

Every `.s3a` file above is an S3A archive. All named-agent records live in
Tile 23 (`s3a_engine::document`) as JSON documents (`DOC_KIND_JSON`), except
the job manual, which is a generic key-value document
(`DOC_KIND_GENERIC_KV`) holding UTF-8 Markdown text. There is no sidecar
JSON: the `.s3a` file is the store of record. No private key or seed is ever
stored in any `.s3a` file, log, or output.

A record key has the form `<prefix><seq6>.v1.json` where `<seq6>` is exactly
six ASCII digits (`000000`–`999999`). `parse_seq_filename` accepts only a
six-digit stem plus the `.v1.json` suffix; anything else is a malformed key
and the load fails closed. The charter and the job manual are singletons
with fixed keys (no `seq`).

## 2. Names and agent identity

An agent name is a single safe path segment: non-empty, not `.` or `..`,
ASCII letters, digits, `-`, and `_` only. The agent file is
`<root>/agents/<Name>.s3a`.

`agent_id` is the 64-bit FNV-1a hash of the agent name's UTF-8 bytes
(`hash_iri` in `crates/s3a-pack-scholar/src/xapi.rs`):

```
hash = 0xcbf29ce484222325
for byte in name.as_bytes():
    hash ^= byte
    hash = hash * 0x100000001b3   (wrapping 64-bit multiply)
```

`agent_id` is written in records as `0x%016X` (uppercase hex, zero-padded
to 16 digits), e.g. `0x0123456789ABCDEF`. The same FNV-1a function hashes
xAPI profile IRIs and OWL ontology IRIs for Tile 18 (see §4).

## 3. Rules common to every stream

### 3.1 Schema and version

Every JSON record carries `schema` (a string) and `version` (an integer).
The load rejects any record whose `schema` or `version` differs from the
stream's table in §5–§18. The schema strings are:

`s3a.agent.charter`, `s3a.agent.memory`, `s3a.agent.memory.amendment`,
`s3a.agent.rubric`, `s3a.agent.assessment`, `s3a.agent.assessment.signature`,
`s3a.human.key`, `s3a.human.signoff-nonce`, `s3a.harness.client`,
`s3a.agent.limits`, `s3a.agent.contract`, `s3a.agent.contract.signature`,
`s3a.agent.certificate`, `s3a.agent.certificate.signature`,
`s3a.agent.manifest`, `s3a.agent.install.receipt`

All are version `1`. The sign-off nonce log (§25) uses
`s3a.human.signoff-nonce`, version `1`.

### 3.2 Sequence and hash chain

Every sequenced stream is append-only with contiguous `seq` starting at
`0`: the keys present must be exactly `0..n` with no gap and no duplicate.
`prev_sha256` is the SHA-256 hex (lowercase) of the previous record's raw
stored bytes; it is `null` at `seq` 0 and a 64-hex string otherwise. Any
gap, any `seq` field that disagrees with its key, or any `prev_sha256`
that is not the SHA-256 of the previous record's raw stored bytes fails
the load closed. `seq` never exceeds `999999` in any stream.

`written_at_ms` is milliseconds since the Unix epoch at write time. It is
recorded, never verified, and never part of any signed message.

### 3.3 Agent binding

Every record stored in an agent file carries `agent_name` and `agent_id`.
The load rejects a record whose `agent_name` is not the file's agent name
or whose `agent_id` is not `0x%016X` of the Tile 18 `agent_id` for that
name. (The charter is the one stream whose stored record is also checked
this way; see §5 and §24.)

### 3.4 Keys and signatures

A public key is 64 lowercase hex characters (32-byte Ed25519 verifying
key). `normalize_and_validate_pubkey_hex` trims surrounding whitespace,
requires 64 hex characters, requires a valid Ed25519 point, and returns
the lowercase form; a stored `public_key_hex` that is not already its own
lowercase normalization is rejected as non-canonical. A signature is 128
lowercase hex characters (64-byte Ed25519 signature); anything else is
rejected before verification is attempted.

A human id is 1–128 characters, must not start with `.`, and may contain
only `[A-Za-z0-9._@-]`.

### 3.5 Signature status

For every signed record, the cryptographic signature is verified against
the record's own `public_key_hex`, independent of the registry. The
registry is a separate lookup by (`human_id`, `public_key_hex`) using the
key's `add_seq` (`registry_key_seq` in the signed record):

- the key is present with status `active` → signature status `verified`;
- the key is present but not `active` (revoked) → `key_revoked`;
- the key is absent → `key_not_registered`.

The status is informational: it never changes whether the signature
verifies, and a `key_revoked` or `key_not_registered` signature does not
fail the load. A missing registry file (`humans/registry.s3a` absent)
returns an empty view, so every signature in that root reads
`key_not_registered`. A present but unverifiable registry file fails the
load.

### 3.6 Signed messages

Every signed message is UTF-8 text, one `key=value` line per field, each
line terminated by `\n`, including a trailing newline after the last line.
There is no other whitespace, no JSON, and no length prefix. `prev_sha256`
is the hex string, or the literal `null` when absent. Optional hashes and
IRIs are the value, or the literal `null` when absent. List hashes are
SHA-256 over the items in stored order, each item followed by `\n`
(`list_sha256`); the SHA-256 of an empty list is the SHA-256 of the empty
byte string. The exact message for each stream is given in its section.

### 3.7 Sealed files

`ensure_agent_file_writable` gates every write to an agent file (and to
the registry, client identity, and receipts files): it fails closed if
the file is sealed, or if `verify_sealed_archive` cannot parse or verify
the file at all. Reads succeed on sealed files. Sealing uses
`seal_archive_v2` (schema tile 77, manifest tile 78, record-root tile 83)
with parity on, seal generation 1, a manifest, record roots, title
`S3A Named Agent: <Name>`, and creator `s3a-harness`. A sealed file can
still be installed (install requires the source to be sealed and
verifiable); a sealed file can never be appended to.

A verifier fails closed on seals: if `verify_sealed_archive` errors
on the agent file (for example a sealed footer index whose hash does
not match), the load fails with `bad_seal` (§3.9). It never reports
such a file as merely unsealed. `sealed=false` means only that the
file verifiably carries no seal; a seal that cannot be verified is a
different fact, and it is the tamper signal. (A flipped endcap byte
is not this case: the directory is rebuilt by scanning and the file
verifiably reads unsealed.)

### 3.8 Load fails closed

A load that cannot verify every record it reads returns an error, never a
partial view. The single exception is a missing optional file: no charter
means "no charter", no registry means "empty registry", no client identity
means "no current client", no receipts file means "no receipts". A present
file that fails verification is always an error. Unknown JSON fields in a
stored record are ignored (only the write-time input types
`AgentCharterInput` and `AgentMemoryInput` deny unknown fields).

### 3.9 Error classes

A verifier reports one of these classes for a failed load:

| Class | Meaning |
| --- | --- |
| `chain_broken` | a `prev_sha256` is not the SHA-256 of the previous record's raw stored bytes |
| `seq_gap` | keys are not contiguous `0..n`, a key is malformed, a `seq` field disagrees with its key, or a stream has a duplicate `seq` |
| `bad_schema` | a `schema`/`version` mismatch, a malformed record (unparsable JSON or a field value outside its schema, e.g. an invalid `human_id`, an unknown enum value, a bad criterion id), or a state-machine violation (e.g. a revoked key re-added, a second active key for one human) |
| `wrong_agent` | a record's `agent_name`/`agent_id` (or a memory entry's `session_id`) does not match the file/key it was read from |
| `bad_signature` | a well-formed signature that does not verify against the record's own `public_key_hex` |
| `pin_mismatch` | a pinned hash or id does not match the record it pins (a signature's `contract_sha256`/`assessment_sha256`/`certificate_sha256`/`job_id`/`contract_seq`, a certificate's `contract_sha256`, an assessment's `rubric_sha256`, an amendment target's `sha256`) |
| `tile18_mismatch` | a value does not match the file's Tile 18 record (missing Tile 18 record for the name, an IRI hash mismatch, an addon-mask mismatch, a charter tool outside the Tile 18 masks) |
| `bad_key_shape` | a `public_key_hex` or `signature_hex` that is not the required lowercase hex shape, is non-canonical, or is not a valid Ed25519 key/signature encoding |
| `bad_seal` | the agent file's seal cannot be verified (`verify_sealed_archive` errors, e.g. a sealed footer index hash mismatch); archive-level, not a record signature. Never reported as `sealed=false` |

## 4. Tile 18: the agent registry record

The agent file's Tile 18 holds `AgentRegistryRecord` values (64 bytes,
8-byte aligned, `#[repr(C, align(8))]`):

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 0..8 | `agent_id` | u64 | FNV-1a of the agent name (§2) |
| 8..16 | `xapi_profile_iri_hash` | u64 | FNV-1a of the bound xAPI profile IRI, or 0 when no IRI is bound |
| 16..24 | `owl_ontology_iri_hash` | u64 | FNV-1a of the bound OWL ontology IRI, or 0 when no IRI is bound |
| 24..28 | `allowed_verb_mask` | u32 | permitted verbs (named agents are created with `u32::MAX`) |
| 28..32 | `allowed_tool_mask` | u32 | permitted tools (see below) |
| 32..36 | `denied_tool_mask` | u32 | hard-denied tools (see below) |
| 36..38 | `agent_kind` | u16 | 1=orchestrator, 2=verifier, 3=custodian, 4=review_coord, 5=citation |
| 38..40 | `flags` | u16 | bit 0 `ACTIVE`, bit 1 `REQUIRES_HUMAN_GATE`, bit 2 `DISABLED` |
| 40..48 | `version` | u64 | named agents are created with version 1 |
| 48..64 | `_reserved` | [u8; 16] | redundant inverted copies: bytes 0..4 hold `!denied_tool_mask` (little-endian), bytes 4..6 hold `!flags` (little-endian); bytes 6..16 are zero. A record whose inverted copies disagree with the live fields is corrupt (`AgentDenied::CorruptionDetected`). Legacy unstamped records have all-zero reserved bytes. |

Tool bits (`s3a-agent-registry`): `read_file` 1<<0, `openalex_query`
1<<1, `extract_claims` 1<<2, `synthesize_evidence` 1<<3, `crossref_query`
1<<4, `export_snapshot` 1<<5, `ta_supervisor_call` 1<<6, `mutate_graph`
1<<7, `publish` 1<<16, `credential_export` 1<<17.

`init_named_agent_file` (`agent init`) fails if the file already exists
(never overwrites). It writes one Tile 18 record: kind orchestrator,
flags `ACTIVE | REQUIRES_HUMAN_GATE`, version 1, `allowed_verb_mask`
`u32::MAX`, `allowed_tool_mask` = `read_file | openalex_query |
extract_claims | synthesize_evidence | crossref_query | export_snapshot |
ta_supervisor_call | mutate_graph`, `denied_tool_mask` = `publish |
credential_export`. The IRI hashes come from the profile's defaults unless
an explicit IRI override is passed; a profile with no IRI records a zero
hash (never a silent scholar IRI). Stub profiles (empty `tool_name_map`)
get a zero tool allowlist (and a zero denied mask). The file's addon mask
is the profile's addon mask (scholar: `ADDON_EDU` = `1<<0`; stubs: 0).

`load_matching_tile18_record` finds the Tile 18 record whose `agent_id`
equals FNV-1a of the name; a file with no such record fails every load
(`tile18_mismatch`). Every stream loader below starts from that record.

## 5. Charter and job manual

- File: the agent file. Keys: `s3a-harness/agent/charter.v1.json`
  (charter, `DOC_KIND_JSON`) and `s3a-harness/agent/job_manual.v1.md`
  (manual, `DOC_KIND_GENERIC_KV`, UTF-8 Markdown text).
- Schema: `s3a.agent.charter`, version 1. At most one charter per file;
  writing a second charter without `--replace` is rejected.
- The charter describes the job. It never grants permission.

`AgentCharter` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.charter` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `principal` | string | non-empty after trimming |
| `job_description` | string | non-empty after trimming |
| `prime_directive` | string | non-empty after trimming |
| `goals` | string[] | at least 1 item; each non-empty after trimming |
| `skills` | string[] | each non-empty after trimming; unique |
| `tools` | string[] | unique; each a known tool name (§4); each tool's bit must be inside the Tile 18 `allowed_tool_mask` and outside the Tile 18 `denied_tool_mask` |
| `job_manual` | object or null | `{key, bytes, sha256}`; see below |
| `written_at_ms` | u64 | write time; never verified |

The ten known tool names are `read_file`, `openalex_query`,
`extract_claims`, `synthesize_evidence`, `crossref_query`,
`export_snapshot`, `ta_supervisor_call`, `mutate_graph`, `publish`,
`credential_export`, with the bit mapping in §4. A charter may list
`publish` or `credential_export` only if the Tile 18 masks permit them;
a named agent created by `agent init` denies both, so its charter cannot
list them.

Job manual: when a manual is supplied at write time it is written first
under `s3a-harness/agent/job_manual.v1.md` and the charter records
`job_manual = {key: "s3a-harness/agent/job_manual.v1.md", bytes: <byte
length>, sha256: <SHA-256 hex of the manual bytes>}`. When no manual is
supplied, `job_manual` is `null` and no manual key exists. The load
verifies the manual when referenced: the key must exist, its byte length
must equal `bytes`, its SHA-256 must equal `sha256`, and it must be valid
UTF-8. Any failure fails the load closed.

Load rules: the stored charter's `schema` and `version` must match, its
`agent_name` and `agent_id` must match the file's agent (§3.3), every
listed tool must be known and permitted by the Tile 18 masks, and the
manual (if referenced) must verify as above. A missing charter is not an
error: the load returns "no charter". (The charter loader as merged did
not check `schema`/`version`/`agent_name`/`agent_id`/tools on load; that
fail-open was found by the NA-10 vectors and fixed — see §24.)

## 6. Long-term and short-term memory

- File: the agent file. Keys: long-term
  `s3a-harness/agent/memory/long/{:06}.v1.json`, short-term
  `s3a-harness/agent/memory/short/<session-uuid>/{:06}.v1.json`, where
  `<session-uuid>` is a canonical hyphenated lowercase UUID (see below)
  and `{:06}` is a six-digit `seq`.
- Schema: `s3a.agent.memory`, version 1. Max `seq` 999999.
- Memory is an append-only record of agent notes; it grants no
  permission and is never an approval.

`AgentMemoryEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.memory` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `scope` | string | `long_term` or `short_term` (snake_case); must match the key's stream |
| `session_id` | string or null | required for short-term; must equal the session segment of the key; long-term entries normally carry `null` |
| `seq` | usize | must equal the `seq` in the key and its position in the contiguous `0..n` stream |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous entry in the same stream (per session for short-term); `null` at `seq` 0 |
| `text` | string | non-empty after trimming |
| `tags` | string[] | each non-empty after trimming; unique |
| `written_at_ms` | u64 | write time; never verified |

Session UUIDs are normalized by parsing with `Uuid::parse_str` (after
trimming) and re-rendering hyphenated lowercase
(`normalize_session_uuid`). A short-term key whose session segment is not
already its own normalization is malformed and the load fails. The
long-term and short-term chains are independent: each stream (the one
long-term stream, and each short-term session) has its own contiguous
`seq` and its own `prev_sha256` chain.

Load rules: key shape (§1, §6), contiguous `seq` per stream, `schema` /
`version`, agent binding, `scope` matching the key's stream, `session_id`
matching the key's session for short-term entries, and the `prev_sha256`
chain — any failure fails the load closed (`seq_gap`, `bad_schema`,
`wrong_agent`, or `chain_broken` per §3.9).

## 7. Memory amendments

- File: the agent file. Key: `s3a-harness/agent/memory-amendment/{:06}.v1.json`.
- Schema: `s3a.agent.memory.amendment`, version 1. Max `seq` 999999.
- An amendment records a human-directed change to memory entries. It
  grants no permission.

`MemoryAmendmentEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.memory.amendment` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous amendment |
| `action` | string | `forget`, `correct`, or `summarize` |
| `targets` | object[] | non-empty; see below |
| `text` | string or null | `forget` requires `null`; `correct` and `summarize` require a non-empty value; at most 65536 bytes |
| `reason` | string | 1–2000 characters; no leading or trailing whitespace |
| `human_id` | string | §3.4 |
| `public_key_hex` | string | §3.4; the signer's key |
| `registry_key_seq` | usize | `add_seq` of the signer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

Each target is `{scope, session_id, seq, sha256}` where `scope` is
`long_term` or `short_term`, `session_id` is the session UUID for
short-term targets (`null` for long-term), `seq` is the target entry's
`seq`, and `sha256` is the SHA-256 hex of the target entry's raw stored
bytes. Target rules: non-empty, no duplicate targets, every target must
exist in the verified memory streams with `sha256` equal to the SHA-256
of that entry's raw stored bytes (otherwise `pin_mismatch`), and a target
already closed (forgotten or summarized) cannot be targeted again.
Action rules: `forget` closes its targets and carries no text;
`correct` targets exactly 1 entry and carries replacement text;
`summarize` targets at least 2 entries, all in the same scope and
session, carries summary text, and closes its targets.

`targets_sha256` is the SHA-256 hex of the canonical target lines in
stored order, one line per target:
`<scope_wire>|<session_id or "">|<seq>|<sha256>\n` where `<scope_wire>`
is `long_term` or `short_term`. The signed message is:

```
s3a.agent.memory.amendment.v1
agent_name=<name>
agent_id=<0x%016X>
seq=<decimal>
prev_sha256=<hex or "null">
action=<forget|correct|summarize>
targets_sha256=<hex>
text_sha256=<hex of the text bytes, or "null">
reason_sha256=<hex of the reason bytes>
human_id=<human id>
public_key_hex=<hex>
```

(trailing newline after the last line; §3.6). The signature is verified
against the entry's own `public_key_hex`; the status (`verified` /
`key_revoked` / `key_not_registered`) comes from the registry lookup in
§3.5. The signature is always verified even when the registry has no
such key.

Load rules: §3.2 chain, `schema`/`version`, agent binding, action/text/
reason/target rules above, `targets_sha256` recomputed and compared, and
the signature verified. The effective memory view (used by `agent list`
and by later amendments) applies amendments in `seq` order: forgotten
entries are removed, corrected entries carry the correction text,
summarized entries are replaced by the summary entry; a forgotten entry
never counts in a summary.

## 8. Rubrics

- File: the agent file. Key: `s3a-harness/agent/rubric/{:06}.v1.json`.
- Schema: `s3a.agent.rubric`, version 1. Max `seq` 999999.
- A rubric states how an agent is assessed. It grants no permission and
  its scores are never a verdict.

`AgentRubricEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.rubric` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous rubric |
| `title` | string | non-empty |
| `criteria` | object[] | at least 1; each `{id, description, min, max}` |
| `written_at_ms` | u64 | write time; never verified |

Criterion rules: `id` is 1–64 characters of `[a-z0-9_-]`, unique within
the rubric; `description` is non-empty; `0 <= min < max <= 100`.
Rubrics are versioned: a new rubric version is a new `seq`, and an
assessment pins the rubric version it was scored against (§9).

## 9. Assessments

- File: the agent file. Key: `s3a-harness/agent/assessment/{:06}.v1.json`.
- Schema: `s3a.agent.assessment`, version 1. Max `seq` 999999.
- An assessment records scores against one rubric version. It grants no
  permission and is never a verdict.

`AgentAssessmentEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.assessment` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous assessment |
| `session_id` | string | canonical hyphenated lowercase UUID (§6) |
| `rubric_seq` | usize | the `seq` of the rubric version scored against |
| `rubric_sha256` | string | SHA-256 hex of that rubric record's raw stored bytes |
| `assessor_kind` | string | `self` or `human` |
| `assessor_id` | string | `self` requires the agent name; `human` requires 1–128 characters, not equal to the agent name or the `agent_id` (case-insensitively) |
| `scores` | object[] | exactly one per rubric criterion, in rubric order; each `{criterion_id, score, note?}` with `min <= score <= max` for that criterion and a non-empty `note` when present |
| `summary` | string or null | non-empty when present |
| `written_at_ms` | u64 | write time; never verified |

Load rules: §3.2 chain, `schema`/`version`, agent binding, `session_id`
normalization, the pinned rubric must exist and `rubric_sha256` must equal
the SHA-256 of that rubric record's raw stored bytes (otherwise
`pin_mismatch`), assessor rules above, and one score per criterion in
order within range. A human assessor's attribution is recorded as given;
it is not cryptographically verified — only a signature (§10) proves who
signed.

## 10. Assessment signatures

- File: the agent file. Key:
  `s3a-harness/agent/assessment-signature/{:06}.v1.json`.
- Schema: `s3a.agent.assessment.signature`, version 1. Max `seq`
  999999. The signature stream has its own `seq`/`prev_sha256` chain,
  independent of the assessment stream.

`AssessmentSignatureEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.assessment.signature` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 (own chain) |
| `prev_sha256` | string or null | §3.2 (own chain) |
| `assessment_seq` | usize | the `seq` of the assessment signed |
| `assessment_sha256` | string | SHA-256 hex of that assessment record's raw stored bytes |
| `human_id` | string | §3.4; must be the human assessor of that assessment |
| `public_key_hex` | string | §3.4; the signer's key |
| `registry_key_seq` | usize | `add_seq` of the signer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

The signed message is:

```
s3a.agent.assessment.signature.v1
agent_name=<name>
agent_id=<0x%016X>
assessment_seq=<decimal>
assessment_sha256=<hex>
human_id=<human id>
public_key_hex=<hex>
```

(trailing newline; §3.6). Rules: only human assessments can be signed;
only by the assessor named on the assessment; one signature per
(`assessment_seq`, `human_id`); the signer must have had an active
registry key at signing time (write-time rule). The load verifies the
signature against the entry's own `public_key_hex`, checks
`assessment_sha256` against the assessment record's raw bytes
(`pin_mismatch` on a mismatch), and reports the status per §3.5. A human
assessment with no signature is `unsigned` (informational, not an error).

## 11. Human key registry

- File: `<root>/humans/registry.s3a`. Key:
  `s3a-harness/human/key/{:06}.v1.json`.
- Schema: `s3a.human.key`, version 1. Max `seq` 999999.
- The registry records human Ed25519 public keys and revocations. It
  grants no permission and is not wired into any enforcement gate.

`HumanKeyEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.human.key` |
| `version` | u32 | 1 |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous registry entry |
| `action` | string | `add` or `revoke` |
| `human_id` | string | §3.4 |
| `public_key_hex` | string | §3.4; canonical lowercase |
| `written_at_ms` | u64 | write time; never verified |

State machine (enforced on load, in `seq` order): `add` fails the load
if the key was revoked before, if the public key is already owned by
another human, or if the human already has an active key; `revoke`
fails the load unless exactly that (`human_id`, `public_key_hex`) is
currently active. A revoked key can never be re-added. Any other
`action` value fails the load (`bad_schema`). The view reports each key
as `active` or `revoked` with its `add_seq` (`HumanKeyStatus`:
`{human_id, public_key_hex, add_seq, status}`).

A missing registry file returns an empty view (no entries, no keys).
Signing-key files (`.key`) hold 64 hex characters (the 32-byte private
key); on Unix the loader refuses a key file with any group/other
permission bits (mode `& 0o077 != 0`; must be `0600` or stricter).
Public-key files (`.pub`) hold 64 hex characters and are normalized and
validated the same way as `public_key_hex` (§3.4). Private keys and seeds
are never stored in any `.s3a` file.

### Sign-off nonce log

- File: `<root>/humans/signoff-nonces.s3a`. Key:
  `s3a-harness/human/signoff-nonce/{:06}.v1.json`.
- Schema: `s3a.human.signoff-nonce`, version 1. Max `seq` 999999.
- The log records used human sign-off nonces so a nonce is single-use
  across restarts, gates, and processes. It grants no permission.

`SignOffNonceEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.human.signoff-nonce` |
| `version` | u32 | 1 |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous nonce entry |
| `human_id` | string | §3.4 |
| `nonce` | string | non-empty |
| `agent_id` | string | the agent the sign-off was issued for; recorded, not re-checked on nonce load |
| `action` | string | the human-only action the sign-off authorized; recorded, not re-checked on nonce load |
| `args_sha256` | string | 64 lowercase hex characters |
| `expires_at` | u64 | sign-off expiry; recorded, not re-checked on nonce load |
| `used_at` | u64 | time the nonce was consumed; recorded, never verified |

Load rules: key shape (§1), contiguous `seq`, `schema`/`version`, valid
`human_id`, non-empty `nonce`, canonical `args_sha256`, unique
(`human_id`, `nonce`), and the `prev_sha256` chain — any failure fails
the load closed. A missing nonce file returns an empty list. A present
but unverifiable nonce file is an error. Writes call
`ensure_s3a_writable` on an existing file and fail closed on seal,
corruption, or lock contention. Private keys and seeds are never stored
here.

## 12. Client identity

- File: `<root>/client/identity.s3a`. Key:
  `s3a-harness/client/identity/{:06}.v1.json`.
- Schema: `s3a.harness.client`, version 1. Max `seq` 999999.
- The client identity names the client root an agent works for. It grants
  no permission.

`ClientIdentityEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.harness.client` |
| `version` | u32 | 1 |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous identity entry |
| `client_name` | string | 1–200 characters; no control characters; no leading or trailing whitespace |
| `project_number` | string or null | 1–64 characters of `[A-Za-z0-9._/-]`; must not start with `.` or `/` |
| `project_name` | string or null | same text rules as `client_name` |
| `written_at_ms` | u64 | write time; never verified |

At least one of `project_number` or `project_name` is required. Setting
values identical to the current identity is rejected at write time
(no-change). A missing identity file returns an empty view (current
`None`). The current entry's `seq` and SHA-256 (of its raw stored bytes)
are what contracts pin (§14).

## 13. Limits

- File: the agent file. Key: `s3a-harness/agent/limits/{:06}.v1.json`.
- Schema: `s3a.agent.limits`, version 1. Max `seq` 999999; at most 256
  entries per list.
- Limits state what an agent may read, write, and contact. They are a
  signed record; until runtime enforcement lands they bind nothing by
  themselves, and no limits recorded means every read/write/egress check
  is denied.

`AgentLimitsEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.limits` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous limits entry |
| `read_paths` | string[] | root-relative paths; see below; unique; at most 256 |
| `write_paths` | string[] | root-relative paths; see below; unique; at most 256 |
| `egress_hosts` | string[] | hosts; see below; unique; at most 256 |
| `human_id` | string | §3.4; the human who set the limits |
| `public_key_hex` | string | §3.4; the signer's key |
| `registry_key_seq` | usize | `add_seq` of the signer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

Path rules: 1–512 characters, root-relative (no leading `/`), no `\`,
`:`, NUL, or control characters; every `/`-separated component must be
non-empty and not `.` or `..`. Host rules: lowercase; no scheme, port,
path, `@`, `?`, `#`, whitespace, control character, or bare `*`; either
an exact host or a `*.` wildcard whose body is a valid hostname;
IP-literal wildcards are refused. Checks are prefix-based within the
root: a read of `a/b/c` is allowed only under a listed `read_paths`
prefix, and likewise for writes and egress hosts.

The signed message is:

```
s3a.agent.limits.v1
agent_name=<name>
agent_id=<0x%016X>
seq=<decimal>
prev_sha256=<hex or "null">
read_paths_sha256=<hex>
write_paths_sha256=<hex>
egress_hosts_sha256=<hex>
human_id=<human id>
public_key_hex=<hex>
```

(trailing newline; §3.6). Each `*_sha256` is `list_sha256` of that list
in stored order (§3.6). The load verifies the signature against the
entry's own `public_key_hex` and reports the status per §3.5. The view
reports the current (highest-`seq`) entry and its SHA-256.

## 14. Job contracts

- File: the agent file. Keys: `s3a-harness/agent/contract/{:06}.v1.json`
  and `s3a-harness/agent/contract-signature/{:06}.v1.json`.
- Schemas: `s3a.agent.contract` and `s3a.agent.contract.signature`,
  both version 1. Max `seq` 999999; scope at most 4000 characters.
- A contract states the job an agent is hired to do, the data bounds,
  and the pins it was signed against. It grants no permission.

`JobContractEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.contract` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous contract |
| `job_id` | string | 1–64 characters of `[A-Za-z0-9._-]`; must not start with `.`; unique across the agent's contracts |
| `client` | object | the client pin: `{client_name, project_number, project_name, identity_seq, identity_sha256}` — the current client identity at signing time (§12) |
| `principal_human_id` | string | §3.4 |
| `scope` | string | 1–4000 characters; no leading or trailing whitespace; no NUL |
| `tools` | string[] | unique; each must be one of the charter's tools |
| `data_bounds` | object | `{read_paths, write_paths, egress_hosts}`; each list validated as in §13 and covered by the current limits at signing time (every contract path under a limits prefix; every contract host covered by a limits host) |
| `involves_live_changes` | bool | |
| `involves_customer_contact` | bool | |
| `involves_personal_data` | bool | |
| `starts_at_ms` | u64 | > 0 |
| `ends_at_ms` | u64 | > 0 and > `starts_at_ms` |
| `charter_sha256` | string | SHA-256 hex of the charter document's raw bytes at signing time |
| `limits_seq` | usize | `seq` of the limits entry in force at signing time |
| `limits_sha256` | string | SHA-256 hex of that limits entry's raw stored bytes |
| `written_at_ms` | u64 | write time; never verified |

Write-time rules (all enforced by `add_job_contract`): a current client
identity must exist, a charter must exist, current limits must exist,
the tools must be a subset of the charter tools, the data bounds must be
covered by the current limits, the principal must have an active
registered key matching the signing key, the `job_id` must be new, and no
earlier contract may be unsigned (a new contract cannot be added while
one is unsigned). Adding a contract writes its signature in the same
operation (§15), so a contract created through the CLI is always signed.

Load rules: §3.2 chain on both streams, `schema`/`version`, agent
binding, `job_id`/`scope`/time validation, unique `job_id`, and at most
one signature per contract (more signatures than contracts fails the
load). Pin currency is reported, not enforced, at load: the view adds
`client_identity_current` (pinned `identity_sha256` equals the current
client identity's SHA-256), `charter_current` (pinned `charter_sha256`
equals the current charter document's SHA-256), and `limits_current`
(pinned `limits_sha256` equals the current limits entry's SHA-256). A
stale pin is a flag, not a load error.

## 15. Contract signatures

`ContractSignatureEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.contract.signature` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 (own chain); must equal `contract_seq` |
| `prev_sha256` | string or null | §3.2 (own chain) |
| `contract_seq` | usize | the `seq` of the contract signed; must equal this entry's `seq` |
| `contract_sha256` | string | SHA-256 hex of that contract record's raw stored bytes |
| `job_id` | string | must equal the contract's `job_id` |
| `human_id` | string | §3.4; the principal who signed |
| `public_key_hex` | string | §3.4; the signer's key |
| `registry_key_seq` | usize | `add_seq` of the signer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

The signed message is:

```
s3a.agent.contract.signature.v1
agent_name=<name>
agent_id=<0x%016X>
contract_seq=<decimal>
contract_sha256=<hex>
job_id=<job id>
human_id=<human id>
public_key_hex=<hex>
```

(trailing newline; §3.6). The load verifies the signature against the
entry's own `public_key_hex`, checks `contract_sha256` and `job_id`
against the contract at the same index (`pin_mismatch` on a mismatch),
and reports the status per §3.5. The load does not check that the signer
is the contract's principal; at write time the signer is the principal
because `add_job_contract` signs with the principal's key. A contract
with no signature record has status `unsigned` (informational, not an
error); it arises only by deleting a signature record, since adding a
contract always writes one.

## 16. Job certificates

- File: the agent file. Keys:
  `s3a-harness/agent/certificate/{:06}.v1.json` and
  `s3a-harness/agent/certificate-signature/{:06}.v1.json`.
- Schemas: `s3a.agent.certificate` and
  `s3a.agent.certificate.signature`, both version 1. Max `seq` 999999;
  text fields at most 4000 characters, trimmed, no NUL.
- A certificate states what work was done under a contract. It grants no
  permission and is never a verdict.

`JobCertificateEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.certificate` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous certificate |
| `contract_seq` | usize | the `seq` of the contract certified against |
| `contract_sha256` | string | SHA-256 hex of that contract record's raw stored bytes |
| `job_id` | string | copied from the contract |
| `author_kind` | string | `self` or `human` |
| `author_id` | string | the agent name for `self`; a `human_id` (§3.4) for `human` |
| `work_items` | object[] | at least 1; each `{description, tools_used, evidence}` |
| `open_items` | string[] | each at most 4000 characters, trimmed, no NUL |
| `audit` | object or null | `CertificateAuditSummary`, see below |
| `written_at_ms` | u64 | write time; never verified |

Work item rules: `description` at most 4000 characters, trimmed, no
NUL; `tools_used` is a subset of the contract's tools; `evidence` is a
list of `{path, sha256, size_bytes}` where `path` is a root-relative
path that must not lie under `agents/`, `humans/`, or `client/`;
evidence is hashed at write time from files read read-only through the
sandbox; duplicate evidence paths within one work item are rejected.
`CertificateAuditSummary` is `{path, file_sha256, entries, first_seq,
last_seq, last_hash}`: the audit file must be UTF-8, each non-empty line
an `AuditEntry` JSON object, and its chain verified; the summary records
the file's path, its SHA-256, the entry count, and the first/last `seq`
and last hash.

Rules: the contract must exist and its signature status must be
`verified` to certify against (otherwise adding fails); one certificate
per (`contract_seq`, `author_kind`, `author_id`); a human-authored
certificate must have a signature (the load fails if it is missing);
a self-authored certificate has no signature and status
`self_reported`; at most one signature per certificate. Load rules:
§3.2 chain on both streams, `schema`/`version`, agent binding,
`contract_sha256` must equal the contract's current SHA-256
(`pin_mismatch` otherwise), author rules, work-item/evidence/audit
rules above.

## 17. Certificate signatures

`CertificateSignatureEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.certificate.signature` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 (own chain) |
| `prev_sha256` | string or null | §3.2 (own chain) |
| `certificate_seq` | usize | the `seq` of the certificate signed |
| `certificate_sha256` | string | SHA-256 hex of that certificate record's raw stored bytes |
| `contract_seq` | usize | must equal the certificate's `contract_seq` |
| `human_id` | string | §3.4; must equal the certificate's `author_id` |
| `public_key_hex` | string | §3.4; the signer's key |
| `registry_key_seq` | usize | `add_seq` of the signer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

The signed message is:

```
s3a.agent.certificate.signature.v1
agent_name=<name>
agent_id=<0x%016X>
certificate_seq=<decimal>
certificate_sha256=<hex>
contract_seq=<decimal>
human_id=<human id>
public_key_hex=<hex>
```

(trailing newline; §3.6). The load verifies the signature against the
entry's own `public_key_hex`, checks `certificate_sha256`,
`contract_seq`, and the author match against the certificate
(`pin_mismatch` on any mismatch), and reports the status per §3.5.

## 18. Agent manifests

- File: the agent file. Key: `s3a-harness/agent/manifest/{:06}.v1.json`.
- Schema: `s3a.agent.manifest`, version 1. Max `seq` 999999.
- A manifest states the profile id, declared capabilities, and full
  OWL/xAPI IRIs, checked against Tile 18 hashes and the file header's
  addon mask. It grants no permission; publishing or listing it never
  installs or activates anything.

`AgentManifestEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.manifest` |
| `version` | u32 | 1 |
| `agent_name` | string | must equal the file's agent name |
| `agent_id` | string | `0x%016X` of the Tile 18 `agent_id` |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous manifest |
| `profile_id` | string | a known profile id (§23); no default, no fallback |
| `xapi_profile_iri` | string or null | an absolute IRI (see below), or `null` exactly when the Tile 18 xAPI hash is 0 |
| `owl_ontology_iri` | string or null | an absolute IRI, or `null` exactly when the Tile 18 OWL hash is 0 |
| `declared_capabilities` | string[] | taken from the profile at write time, in profile order |
| `records_financial_data` | bool | must be `false`; a profile that records financial data cannot be manifested |
| `charter_sha256` | string or null | SHA-256 hex of the charter document's raw bytes, or `null` when no charter is recorded |
| `publisher_human_id` | string | §3.4 |
| `public_key_hex` | string | §3.4; the publisher's key |
| `registry_key_seq` | usize | `add_seq` of the publisher's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

IRI rules: 1–2048 characters, no whitespace or control characters, and
an absolute IRI with a `scheme:` prefix whose scheme is ASCII
alphanumeric or `+`, `-`, `.`. Each IRI is checked against Tile 18:
FNV-1a of the IRI must equal the Tile 18 hash for that IRI, and a `null`
IRI is accepted only when the Tile 18 hash is 0 (`tile18_mismatch`
otherwise). The profile's addon mask must equal the file's addon mask,
and the profile must not record financial data. Setting a manifest
identical to the current one is rejected at write time (no-change).
The manifest's `declared_capabilities` are the profile's capabilities,
not free-form input; their hash in the signed message is `list_sha256`
of the capabilities in stored order (§3.6).

The signed message is:

```
s3a.agent.manifest.v1
agent_name=<name>
agent_id=<0x%016X>
seq=<decimal>
prev_sha256=<hex or "null">
profile_id=<profile id>
xapi_profile_iri=<iri or "null">
owl_ontology_iri=<iri or "null">
declared_capabilities_sha256=<hex>
records_financial_data=<true|false>
charter_sha256=<hex or "null">
publisher_human_id=<human id>
public_key_hex=<hex>
```

(trailing newline; §3.6). The load verifies the signature against the
entry's own `public_key_hex` and reports the status per §3.5. The view
reports the current manifest, its `seq` and SHA-256, its signature
status, `matches_tile18` (true when a manifest exists), and
`charter_current` (the pinned `charter_sha256` equals the current
charter document's SHA-256, or true when no manifest exists).

## 19. Install receipts

- File: `<root>/installs/receipts.s3a`. Key:
  `s3a-harness/install/receipt/{:06}.v1.json`.
- Schema: `s3a.agent.install.receipt`, version 1. Max `seq` 999999.
- A receipt proves which bytes were installed and who installed them.
  It grants no permission: no limits, no contract, no policy, no key
  registration, no change to Tile 18 flags.

`InstallReceiptEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.agent.install.receipt` |
| `version` | u32 | 1 |
| `seq` | usize | §3.2 |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous receipt |
| `agent_name` | string | a valid agent name (§2) |
| `agent_id` | string | must equal `0x%016X` of FNV-1a of `agent_name` |
| `source_file_sha256` | string | SHA-256 hex of the source file's bytes at install time |
| `installed_path` | string | exactly `agents/<Name>.s3a` |
| `manifest_seq` | usize | `seq` of the source file's current manifest |
| `manifest_sha256` | string | SHA-256 hex of that manifest record's raw stored bytes |
| `profile_id` | string | the manifest's profile id |
| `publisher_human_id` | string | §3.4; the manifest's publisher |
| `publisher_public_key_hex` | string | §3.4; the manifest publisher's key |
| `publisher_key_status_in_this_root` | string | `verified`, `key_revoked`, or `key_not_registered` (§3.5, in this root's registry); informational, never an error |
| `client_identity_seq` | usize or null | the client identity `seq` in this root at install time, or `null` |
| `client_identity_sha256` | string or null | that identity's SHA-256, or `null` |
| `installed_by_human_id` | string | §3.4; the installer |
| `public_key_hex` | string | §3.4; the installer's key |
| `registry_key_seq` | usize | `add_seq` of the installer's active registry key at signing time |
| `signature_hex` | string | §3.4; Ed25519 over the message below |
| `written_at_ms` | u64 | write time; never verified |

The client pin is stored flattened under the keys
`client_identity_seq` and `client_identity_sha256` (constants
`InstallClientPin::SEQ_KEY` / `SHA_KEY` in `lib.rs`). The signed message
is:

```
s3a.agent.install.receipt.v1
agent_name=<name>
agent_id=<0x%016X>
seq=<decimal>
prev_sha256=<hex or "null">
source_file_sha256=<hex>
installed_path=<path>
manifest_seq=<decimal>
manifest_sha256=<hex>
profile_id=<profile id>
publisher_human_id=<human id>
publisher_public_key_hex=<hex>
publisher_key_status_in_this_root=<verified|key_revoked|key_not_registered>
client_identity_seq=<decimal or "null">
client_identity_sha256=<hex or "null">
installed_by_human_id=<human id>
public_key_hex=<hex>
registry_key_seq=<decimal>
```

(trailing newline; §3.6). Install rules (write time): the source must
be a sealed, verifiable `.s3a` file; its name must validate; it must
hold a Tile 18 record for the name and a current manifest that verifies
under the manifest rules (checked in a scratch root, so the destination
is never touched before every check passes); the destination must not
already exist; the installer must have an active registered key matching
the signing key. The copy goes through a sibling temporary file whose
SHA-256 is checked against the source before rename; if writing the
receipt then fails, the copied file is removed. A missing receipts file
returns an empty view. The view reports each receipt's SHA-256, its
signature status (§3.5, installer key in this root's registry), and
`installed_file_matches_source` (whether `agents/<Name>.s3a` still
hashes to `source_file_sha256`).

## 20. Cross-stream rules

- **Pins are checked at write time, reported at load time.** A contract
  pins the client identity, the charter, and the limits (§14); a
  manifest pins the charter (§18); a certificate pins its contract
  (§16); signatures pin the record they sign (§10, §15, §17). Pin
  currency (client/charter/limits) is a boolean flag on the view, never
  a load error. Pin identity (a signature's hash of the record it
  signs, an assessment's rubric hash, a certificate's contract hash, an
  amendment target's hash) is verified on load and a mismatch is
  `pin_mismatch`.
- **Unsigned contracts.** A contract with no signature record loads with
  status `unsigned`. No new contract can be added while one is unsigned.
  No certificate can be added against a contract whose signature status
  is not `verified`.
- **Self-reported certificates.** A self-authored certificate has no
  signature and status `self_reported`. A human-authored certificate
  without a signature fails the load.
- **One signature per signed thing.** One assessment signature per
  (`assessment_seq`, `human_id`); one contract signature per contract
  (more signatures than contracts fails the load); one certificate
  signature per certificate.
- **Registry status never gates a load.** A signature whose key is
  revoked or unregistered still verifies cryptographically; its status
  only records the registry lookup result (§3.5).

## 21. Effective memory

Amendments change what memory means without rewriting memory entries.
The effective view applies amendments in `seq` order: a `forget`
removes its targets; a `correct` replaces the target's text; a
`summarize` replaces its targets with the summary text as one entry.
Forgotten entries never count in summaries and cannot be targeted again.
The raw streams are unchanged: the verifier and the harness both verify
the raw streams first (§6), then the amendments (§7), then derive the
effective view.

## 22. Verifier check order

An independent verifier checks a root in this order and reports the
first failure (one error class, §3.9):

1. the agent file exists and holds a Tile 18 record for the name;
   `agent_id` is FNV-1a of the name (§2, §4); the seal verifies or is
   verifiably absent — a seal that cannot be verified is `bad_seal`
   (§3.7);
2. charter and job manual (§5);
3. long-term memory, then each short-term session in sorted session
   order, then amendments (§6, §7, §21);
4. rubrics, assessments, assessment signatures (§8–§10);
5. limits (§13);
6. contracts and contract signatures (§14, §15);
7. certificates and certificate signatures (§16, §17);
8. manifest (§18);
9. human key registry (§11);
10. client identity (§12);
11. install receipts (§19).

A root with no agent file and no other files is empty, not an error; a
root whose agent file is present but whose other files are absent
verifies the agent file alone, with registry/client/receipts empty.

## 23. Profiles

Known profile ids (no default, no fallback; an unknown id is an error):
`scholar`, `admin_office`, `bookkeeping`, `maintenance`, `reseller`.

- `scholar`: addon mask `ADDON_EDU` (`1<<0`); default xAPI profile IRI
  `https://ashecribb.dev/xapi/profiles/scholar-explorer/v1`; default OWL
  ontology IRI `https://ashecribb.dev/ontologies/scholar/v1`; tool names
  the ten in §4; declared capabilities `literature_corpus`,
  `scholar_xapi_profile`, `srs_snapshot`, `citation_fingerprint`;
  `records_financial_data` is false.
- `admin_office`, `bookkeeping`, `maintenance`, `reseller` (stub
  profiles): addon mask 0; no default IRIs (a manifest for one of these
  records `null` IRIs and the Tile 18 hashes are 0); no tool names (an
  `agent init` with a stub profile writes a zero tool allowlist); no
  declared capabilities; `records_financial_data` is false.

A non-scholar agent is an agent created with a stub profile. Its file
has addon mask 0, zero IRI hashes, a zero tool allowlist, and a manifest
with `null` IRIs and empty capabilities. Nothing else about the file
format changes: charter, memory, signatures, contracts, and certificates
follow the same rules.

## 24. Differences between the code and the NA prompts

- **Charter load did not verify the stored charter (fail-open, fixed
  by NA-10).** As merged, `load_agent_charter_with_manual` parsed the
  charter JSON and verified only the job manual; it did not check
  `schema`/`version`, `agent_name`/`agent_id`, or the tools against the
  Tile 18 masks. A tampered charter (wrong schema, another agent's id,
  a denied tool) loaded successfully. Every other stream loader verifies
  its records. The NA-10 vectors exposed the gap (a `bad_schema` /
  `wrong_agent` / `tile18_mismatch` charter case that the independent
  verifier rejected and the harness accepted); the harness loader was
  fixed to enforce §5, and the fix is flagged in the PR. The spec above
  describes the fixed behavior.
- **Contract signer vs principal (load).** The contract signature load
  verifies the signature and its pins to the contract
  (`contract_sha256`, `job_id`); it does not check that the signer is
  the contract's principal. At write time the signer is the principal,
  because `add_job_contract` signs with the principal's key. The spec
  states the load behavior as it is.
- **Pin currency is a flag, not an error.** NA-04/NA-05 describe pins as
  something the checker compares; the code reports pin currency
  (`client_identity_current`, `charter_current`, `limits_current`) on
  the view and never fails a load for a stale pin. The spec states the
  code behavior.
- **Unsigned contracts can only be produced by deleting a signature.**
  `add_job_contract` always writes the contract and its signature
  together. The `unsigned` status is a load-time observation of a
  contract record with no matching signature record, not a state the
  CLI creates.

## 25. Sign-off nonce log

- File: `<root>/humans/signoff-nonces.s3a`, a Tile 23
  (`s3a_engine::document`) stream of JSON documents (`DOC_KIND_JSON`).
- Key: `s3a-harness/human/signoff-nonce/{:06}.v1.json`.
- Schema: `s3a.human.signoff-nonce`, version `1`. Maximum `seq`:
  `999999`.
- A nonce record grants no permission by itself. No private key or seed
  is stored in this file.

`SignOffNonceEntry` fields:

| Field | Type | Rule |
| --- | --- | --- |
| `schema` | string | `s3a.human.signoff-nonce` |
| `version` | u32 | `1` |
| `seq` | usize | §3.2; contiguous from `0`, at most `999999`, matching the key |
| `prev_sha256` | string or null | §3.2 chain over the raw stored bytes of the previous nonce entry; `null` at `seq` `0` |
| `human_id` | string | passes `validate_signer_id` (§3.4) |
| `nonce` | string | non-empty |
| `agent_id` | string | agent id from the sign-off token (stored as given; not checked separately on load) |
| `action` | string | action/tool name from the sign-off token (stored as given; not checked separately on load) |
| `args_sha256` | string | 64 lowercase hex characters (SHA-256 of canonical call arguments) |
| `expires_at` | u64 | expiration timestamp from the sign-off token (stored as given; not checked separately on load) |
| `used_at` | u64 | timestamp (`now`) passed when the gate records the nonce (stored as given; not checked separately on load) |

Enforcement and concurrency: the enforcement gate (`EnforcementGate`)
records the nonce via `check_and_record_nonce` before accepting a
registry-backed v2 sign-off. Each (`human_id`, `nonce`) pair can be
used once, across restarts and processes; a repeated pair is refused
with `sign-off already used`. The gate also checks its in-memory
`used_nonces` set before calling `check_and_record_nonce`, and inserts
the pair into that in-memory set only after the durable append returns
`Ok`.

The durable read, replay check, and append run under an in-process
mutex keyed by the canonical `<root>/humans` directory and the
transient lock file `<root>/humans/.signoff-nonces.lock`, created with
`OpenOptions::create_new(true)` (polling every 5 ms up to a 2 s timeout
and failing closed on timeout or I/O error; removed on drop). Before
opening or writing an existing nonce file, `ensure_s3a_writable` must
succeed; a missing file may be created with
`ConcurrentTileWriter::create`. Records are appended with
`write_document_record_kind`.

Load rules (`load_signoff_nonces`): a missing nonce file returns an
empty list; a present file that cannot be verified returns an error.
Malformed keys, gaps in `seq`, mismatched `seq` fields, broken
`prev_sha256` chains, wrong `schema` or `version`, invalid fields
(`human_id`, empty `nonce`, non-64-lowercase-hex `args_sha256`), and
duplicate (`human_id`, `nonce`) pairs are errors.

The independent verifier `s3a-agentfile-verify` does not read this
nonce log, and §22 is unchanged.

## Appendix: constants

Schema strings: `s3a.agent.charter`, `s3a.agent.memory`,
`s3a.agent.memory.amendment`, `s3a.agent.rubric`,
`s3a.agent.assessment`, `s3a.agent.assessment.signature`,
`s3a.human.key`, `s3a.human.signoff-nonce`, `s3a.harness.client`,
`s3a.agent.limits`, `s3a.agent.contract`,
`s3a.agent.contract.signature`, `s3a.agent.certificate`,
`s3a.agent.certificate.signature`, `s3a.agent.manifest`,
`s3a.agent.install.receipt`.
`s3a.agent.limits`, `s3a.agent.contract`, `s3a.agent.contract.signature`,
`s3a.agent.certificate`, `s3a.agent.certificate.signature`,
`s3a.agent.manifest`, `s3a.agent.install.receipt`.

Key prefixes: `s3a-harness/agent/rubric/`,
`s3a-harness/agent/assessment/`,
`s3a-harness/agent/assessment-signature/`,
`s3a-harness/install/receipt/`, `s3a-harness/agent/limits/`,
`s3a-harness/agent/manifest/`, `s3a-harness/agent/memory/`,
`s3a-harness/agent/memory/long/`, `s3a-harness/agent/memory/short/`,
`s3a-harness/client/identity/`, `s3a-harness/human/key/`,
`s3a-harness/human/signoff-nonce/`,
`s3a-harness/agent/certificate/`,
`s3a-harness/agent/certificate-signature/`,
`s3a-harness/agent/contract/`,
`s3a-harness/agent/contract-signature/`,
`s3a-harness/agent/memory-amendment/`.

Fixed keys: `s3a-harness/agent/charter.v1.json`,
`s3a-harness/agent/job_manual.v1.md`. Install receipt client-pin keys:
`client_identity_seq`, `client_identity_sha256`.
