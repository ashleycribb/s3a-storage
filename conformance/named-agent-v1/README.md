# Named agent file conformance vectors v1 (`named-agent-v1`)

40 cases for the named agent file format in
`docs/named-agent-file-v1.md`. Each case is one harness root (a directory
with `agents/`, `humans/`, `client/`, and/or `installs/`), stored under
`files/<case-id>/`. The manifest (`manifest.json`) lists every `.s3a`
file in each case with its SHA-256 and size, plus the expected outcome.

## Case format

A manifest entry:

```json
{
  "id": "good_full_scholar",
  "description": "...",
  "agent_name": "VectorAgent",
  "files": [
    {"path": "files/good_full_scholar/agents/VectorAgent.s3a", "sha256": "...", "size": 12345}
  ],
  "expect": {"outcome": "ok", "agent_id": "0x9F26A3454F086FF7", "...": "..."}
}
```

`files[].path` is relative to this version directory. `agent_name` is
the primary agent in the case (every agent-file case uses `VectorAgent`,
agent_id `0x9F26A3454F086FF7`, the FNV-1a hash of the name).

`expect` follows the conformance convention: a case passes when every
key in `expect` equals the same key in the verifier's report; extra
report keys are ignored. For `ok` cases `expect` carries the derived
facts: `agent_id`, `sealed`, per-stream entry counts
(`charter.present/tools/has_job_manual`, `memory_long`,
`memory_short` per session, `amendments` by action, `rubrics`,
`assessments` self/human, `limits`, `contracts`, `certificates`,
`manifest`, `registry.entries`, `client_identity`, `install_receipts`),
and each signature's status (`verified`, `key_revoked`,
`key_not_registered`, plus `unsigned` for contracts and `self_reported`
for self-authored certificates). For `error` cases `expect` carries
only `outcome` and `error_class`, one of `chain_broken`, `seq_gap`,
`bad_schema`, `wrong_agent`, `bad_signature`, `pin_mismatch`,
`tile18_mismatch`, `bad_key_shape` (defined in the spec, §3.9).

## Coverage

Good cases (10): `good_full_scholar` (every stream populated),
`good_self_certificate`, `good_unsigned_contract`, `good_sealed`,
`good_minimal` (charter only), `good_no_client_identity`,
`good_non_scholar` (bookkeeping profile: zero IRI hashes, zero tool
allowlist, no capabilities), `good_revoked_key` (all statuses
`key_revoked`, load still succeeds), `good_missing_registry` (all
statuses `key_not_registered`, load still succeeds),
`good_install_receipt` (sealed agent installed into a fresh root).

Error cases (30), one tamper each, covering every error class in
several stream families:

| Class | Cases |
| --- | --- |
| `chain_broken` | memory, contract signature, registry, client identity, install receipt |
| `seq_gap` | memory, rubric, limits, registry |
| `bad_schema` | charter, memory, registry, client identity |
| `wrong_agent` | charter, memory, assessment |
| `bad_signature` | amendment, contract signature, manifest, install receipt |
| `pin_mismatch` | assessment signature, contract signature, certificate, amendment target |
| `tile18_mismatch` | manifest xAPI IRI, manifest OWL IRI, charter tools |
| `bad_key_shape` | amendment public key, limits signature, registry public key |

Every stream family has at least one error case: charter, memory,
amendment, rubric, assessment, limits, contract, certificate, manifest,
registry, client identity, install receipt.

Pin-mismatch cases tamper the PINNED record, not the pin: the signature
still verifies, but the pinned hash no longer matches the record. (For
example, the assessment-signature pin case changes the assessment's
summary text; the contract-signature pin case changes the contract's
scope; the amendment-target pin case changes the target memory entry's
text.) A tamper that changed the pin itself would break the signature
instead, and would test `bad_signature`, not the pin.

Evidence files are hashed at certificate write time and are not
re-checked on load, so case directories contain only `.s3a` files; the
evidence paths in the certificates (`evidence/report.md`,
`evidence/data.csv`) need not exist at verify time. Audit summaries are
not exercised: every certificate in this version has `audit: null`.

## Generation

Run `./generate.sh` from this directory (or anywhere; it finds the repo
root from its own path). It:

1. Builds the harness CLI (`cargo build -p s3a-harness --bin
   s3a-harness`) if the binary is missing, and builds a small helper
   binary in a scratch dir (subcommands `pubkey`, `read`, `write`;
   `read`/`write` go through the real engine's
   `read_document_record` / `write_document_record_kind`).
2. Creates fixed test signing keys: the seeds are
   SHA-256(`na-10-test-seed-alice`) and SHA-256(`na-10-test-seed-bob`),
   written as 64-hex `.key` files (mode 0600); `.pub` files are derived
   with the helper. These are test keys, never real keys. The session
   UUID is `11111111-1111-4111-8111-111111111111`.
3. Builds good roots with the real harness CLI (`agent init`,
   `charter set`, `memory add`, `memory correct`, `rubric add`,
   `assess add`, `assess sign`, `limits set`, `client set`,
   `manifest set`, `contract add`, `certificate add`, `agent seal`,
   `agent install`), snapshotting at stage boundaries (through the
   manifest, plus the signed contract) so the unsigned-contract case
   can copy the contract record without its signature record.
4. Derives each error case from a good root by rewriting exactly one
   record with the helper (`write_document_record_kind`); the rewrite
   is a JSON field edit of the record read back with the helper.
5. Writes `manifest.json` from `expects.json` (the human-edited
   expectations) plus the computed SHA-256 and size of each `.s3a`
   file. `expects.json` is the source; `manifest.json` is generated.
   Re-running the script regenerates everything from scratch.

`written_at_ms` values come from the wall clock at generation time, so
vector bytes are not reproducible bit-for-bit across runs; the manifest
hashes are computed from the generated files, and the expectations
never mention timestamps. Once merged, this version directory is
frozen: cases may be added only in a new version directory, and an
existing case's files or `expect` never change inside a version.
