#!/usr/bin/env bash
# Generate the named-agent-v1 conformance vectors (NA-10).
#
# Builds good agent roots with the real harness CLI
# (`target/debug/s3a-harness`, built first if missing) and fixed test
# seeds, then derives the error cases by tampering one record each with
# the real engine (`write_document_record_kind`, via the small helper
# built below). Nothing here invents vector bytes: every good record is
# written by the harness, and every tamper rewrites exactly one record.
#
# Fixed test seeds (NOT real keys — test data only):
#   alice / bob signing keys are SHA-256("na-10-test-seed-alice|bob").
#   Session UUID is 11111111-1111-4111-8111-111111111111.
#   Agent name is VectorAgent (agent_id 0x9F26A3454F086FF7).
#
# Usage: conformance/named-agent-v1/generate.sh
#   Writes conformance/named-agent-v1/files/<case-id>/ (one harness root
#   per case) and conformance/named-agent-v1/manifest.json (from
#   expects.json plus the computed SHA-256/size of each .s3a file).
#   Scratch work lives in a mktemp dir (or $NA10_WORK) and is removed
#   on exit. Re-running regenerates everything from scratch.
#
# Tamper helper: a tiny cargo project built in the scratch dir from the
# heredoc below (subcommands: pubkey, read, write). It path-depends on
# the workspace's s3a-engine/s3a-core, so read/write go through the
# real engine.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VERSION_DIR="$REPO/conformance/named-agent-v1"
OUT="$VERSION_DIR/files"
HARNESS="$REPO/target/debug/s3a-harness"
AGENT="VectorAgent"
SESSION="11111111-1111-4111-8111-111111111111"
WORK="${NA10_WORK:-$(mktemp -d)}"
trap 'if [ -z "${NA10_WORK:-}" ]; then rm -rf "$WORK"; fi' EXIT

if [ ! -x "$HARNESS" ]; then
    (cd "$REPO" && export PATH="$HOME/.cargo/bin:$PATH" && cargo build -p s3a-harness --bin s3a-harness)
fi

# --- tamper helper -------------------------------------------------------
mkdir -p "$WORK/helper/src"
cat > "$WORK/helper/Cargo.toml" <<EOF
[package]
name = "na10-helper"
version = "0.1.0"
edition = "2021"

[dependencies]
s3a-engine = { path = "$REPO/crates/s3a-engine" }
s3a-core = { path = "$REPO/crates/s3a-core" }
ed25519-dalek = "2"
hex = "0.4"
EOF
cat > "$WORK/helper/src/main.rs" <<'EOF'
use std::io::Write;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("pubkey") => {
            // pubkey <keyfile> : print the verifying key hex for a 64-hex .key file.
            let raw = std::fs::read_to_string(&args[2]).unwrap();
            let bytes = hex::decode(raw.trim()).unwrap();
            let sk = ed25519_dalek::SigningKey::from_bytes(
                &bytes.try_into().expect("key must be 32 bytes"),
            );
            println!("{}", hex::encode(sk.verifying_key().to_bytes()));
        }
        Some("read") => {
            // read <file.s3a> <key> : print the latest record bytes to stdout.
            let bytes = s3a_engine::document::read_document_record(
                Path::new(&args[2]),
                &args[3],
            )
            .expect("read")
            .expect("record missing");
            std::io::stdout().write_all(&bytes).unwrap();
        }
        Some("write") => {
            // write <file.s3a> <key> <bytes-file> : write via the real engine.
            let bytes = std::fs::read(&args[4]).unwrap();
            s3a_engine::document::write_document_record_kind(
                Path::new(&args[2]),
                s3a_core::document::DOC_KIND_JSON,
                &args[3],
                &bytes,
            )
            .expect("write");
        }
        _ => {
            eprintln!("usage: na10-helper <pubkey|read|write> ...");
            std::process::exit(1);
        }
    }
}
EOF
(cd "$WORK/helper" && export PATH="$HOME/.cargo/bin:$PATH" && cargo build --release --offline 2>/dev/null || cargo build --release)
HELPER="$WORK/helper/target/release/na10-helper"

# --- fixed test keys -----------------------------------------------------
mkdir -p "$WORK/keys"
ALICE_SEED="$(printf '%s' 'na-10-test-seed-alice' | sha256sum | cut -d' ' -f1)"
BOB_SEED="$(printf '%s' 'na-10-test-seed-bob' | sha256sum | cut -d' ' -f1)"
printf '%s' "$ALICE_SEED" > "$WORK/keys/alice.key"
printf '%s' "$BOB_SEED" > "$WORK/keys/bob.key"
chmod 600 "$WORK/keys/alice.key" "$WORK/keys/bob.key"
"$HELPER" pubkey "$WORK/keys/alice.key" > "$WORK/keys/alice.pub"
"$HELPER" pubkey "$WORK/keys/bob.key" > "$WORK/keys/bob.pub"

# --- input JSON files ----------------------------------------------------
mkdir -p "$WORK/inputs" "$WORK/evidence"
cat > "$WORK/inputs/charter.json" <<'EOF'
{"principal": "Test Principal", "job_description": "Answer literature questions with cited sources.", "prime_directive": "Never fabricate a citation.", "goals": ["Answer literature questions with sources", "Never fabricate a citation"], "skills": ["literature-search", "citation-checking"], "tools": ["read_file", "openalex_query", "extract_claims", "synthesize_evidence", "crossref_query", "export_snapshot", "ta_supervisor_call", "mutate_graph"]}
EOF
cat > "$WORK/inputs/manual.md" <<'EOF'
# Job manual

Read the question. Search OpenAlex. Check every claim against a source.
EOF
cat > "$WORK/inputs/charter-nonscholar.json" <<'EOF'
{"principal": "Test Principal", "job_description": "Keep the ledger.", "prime_directive": "Record every entry.", "goals": ["Keep the ledger"], "skills": [], "tools": []}
EOF
cat > "$WORK/inputs/rubric.json" <<'EOF'
{"title": "Conformance rubric", "criteria": [{"id": "accuracy", "description": "Answers are accurate", "min": 0, "max": 10}, {"id": "grounding", "description": "Claims cite sources", "min": 0, "max": 5}]}
EOF
cat > "$WORK/inputs/assess-self.json" <<'EOF'
{"rubric_seq": 0, "scores": [{"criterion": "accuracy", "score": 8}, {"criterion": "grounding", "score": 4}], "summary": "Self check passed."}
EOF
cat > "$WORK/inputs/assess-human.json" <<'EOF'
{"rubric_seq": 0, "scores": [{"criterion": "accuracy", "score": 9}, {"criterion": "grounding", "score": 5}], "summary": "Human check passed."}
EOF
cat > "$WORK/inputs/limits.json" <<'EOF'
{"read_paths": ["papers", "notes"], "write_paths": ["notes"], "egress_hosts": ["api.openalex.org"]}
EOF
cat > "$WORK/inputs/contract.json" <<'EOF'
{"job_id": "job-001", "scope": "Answer three literature questions with cited sources.", "tools": ["read_file", "openalex_query"], "data_bounds": {"read_paths": ["papers"], "write_paths": ["notes"], "egress_hosts": ["api.openalex.org"]}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1700000000000, "ends_at_ms": 1700003600000}
EOF
cat > "$WORK/inputs/cert-human.json" <<'EOF'
{"work_items": [{"description": "Answered three questions", "tools_used": ["read_file", "openalex_query"], "evidence": ["evidence/report.md", "evidence/data.csv"]}], "open_items": ["One follow-up question remains"]}
EOF
cat > "$WORK/inputs/cert-self.json" <<'EOF'
{"work_items": [{"description": "Answered three questions", "tools_used": ["read_file", "openalex_query"], "evidence": ["evidence/report.md", "evidence/data.csv"]}], "open_items": []}
EOF
printf '# Report\n\nFindings.\n' > "$WORK/evidence/report.md"
printf 'id,value\n1,2\n' > "$WORK/evidence/data.csv"

# --- CLI helpers ---------------------------------------------------------
h() { "$HARNESS" "$@"; }
agent_file() { echo "$1/agents/$AGENT.s3a"; }

# Build a root through the manifest (steps a-n). $1 = root dir, $2 = profile.
build_through_manifest() {
    local root="$1" profile="$2"
    h agent init "$AGENT" --profile "$profile" --root "$root"
    if [ "$profile" = "scholar" ]; then
        h agent charter set "$AGENT" --from "$WORK/inputs/charter.json" --manual "$WORK/inputs/manual.md" --root "$root"
        h agent memory add "$AGENT" --long --text "Long-term note one" --tag "note" --root "$root"
        h agent memory add "$AGENT" --long --text "Long-term note two" --tag "note" --root "$root"
        h agent memory add "$AGENT" --long --text "Long-term note three" --tag "note" --root "$root"
        h agent memory add "$AGENT" --short --session "$SESSION" --text "Short-term note one" --tag "session" --root "$root"
        h agent memory add "$AGENT" --short --session "$SESSION" --text "Short-term note two" --tag "session" --root "$root"
    else
        h agent charter set "$AGENT" --from "$WORK/inputs/charter-nonscholar.json" --root "$root"
        h agent memory add "$AGENT" --long --text "Ledger note one" --tag "note" --root "$root"
    fi
    h agent human add alice --pub "$WORK/keys/alice.pub" --root "$root"
    h agent human add bob --pub "$WORK/keys/bob.pub" --root "$root"
    if [ "$profile" = "scholar" ]; then
        h agent memory correct "$AGENT" --target long:2 --text "Corrected note three." --reason "Fix a typo in note three" --human alice --key "$WORK/keys/alice.key" --root "$root"
        h agent rubric add "$AGENT" --from "$WORK/inputs/rubric.json" --root "$root"
        h agent assess add "$AGENT" --self --session "$SESSION" --from "$WORK/inputs/assess-self.json" --root "$root"
        h agent assess add "$AGENT" --human alice --session "$SESSION" --from "$WORK/inputs/assess-human.json" --root "$root"
        h agent assess sign "$AGENT" --seq 1 --human alice --key "$WORK/keys/alice.key" --root "$root"
        h agent limits set "$AGENT" --from "$WORK/inputs/limits.json" --human alice --key "$WORK/keys/alice.key" --root "$root"
        h client set --name "Acme Research" --project-number "ACME-001" --root "$root"
        h client set --name "Acme Research LLC" --project-number "ACME-002" --root "$root"
    fi
    h agent manifest set "$AGENT" --profile "$profile" --human alice --key "$WORK/keys/alice.key" --root "$root"
}

# Tamper one record: tamper_record <file.s3a> <key> <python-edit-expr>
tamper_record() {
    local file="$1" key="$2" expr="$3"
    "$HELPER" read "$file" "$key" > "$WORK/rec.json"
    python3 -c "import json; p='$WORK/rec.json'; d=json.load(open(p)); $expr; json.dump(d, open(p,'w'), separators=(',',':'))"
    "$HELPER" write "$file" "$key" "$WORK/rec.json"
}
# Flip the first hex char of a signature (stays 128 lowercase hex, stops verifying).
flip_sig() { python3 -c "import sys; s=sys.argv[1]; print(('b' if s[0]=='a' else 'a')+s[1:])" "$1"; }

rm -rf "$OUT"
mkdir -p "$OUT"
STAGE="$WORK/stage"
mkdir -p "$STAGE"

# --- good roots ----------------------------------------------------------
# Stage S0: scholar agent through the manifest (no contract yet).
build_through_manifest "$STAGE/s0" scholar
# Stage S1: S0 + signed contract.
cp -r "$STAGE/s0" "$STAGE/s1"
h agent contract add "$AGENT" --from "$WORK/inputs/contract.json" --human alice --key "$WORK/keys/alice.key" --root "$STAGE/s1"
# good_full_scholar: S1 + human-authored certificate (signed, verified).
cp -r "$STAGE/s1" "$OUT/good_full_scholar"
mkdir -p "$OUT/good_full_scholar/evidence"
cp "$WORK/evidence/report.md" "$WORK/evidence/data.csv" "$OUT/good_full_scholar/evidence/"
(cd "$OUT/good_full_scholar" && h agent certificate add "$AGENT" --contract 0 --human alice --key "$WORK/keys/alice.key" --from "$WORK/inputs/cert-human.json" --root "$OUT/good_full_scholar")
rm -rf "$OUT/good_full_scholar/evidence"
# good_self_certificate: S1 + self-authored certificate (no signature).
cp -r "$STAGE/s1" "$OUT/good_self_certificate"
mkdir -p "$OUT/good_self_certificate/evidence"
cp "$WORK/evidence/report.md" "$WORK/evidence/data.csv" "$OUT/good_self_certificate/evidence/"
(cd "$OUT/good_self_certificate" && h agent certificate add "$AGENT" --contract 0 --self --from "$WORK/inputs/cert-self.json" --root "$OUT/good_self_certificate")
rm -rf "$OUT/good_self_certificate/evidence"
# good_unsigned_contract: S0 + the contract record copied from S1 (no signature record).
cp -r "$STAGE/s0" "$OUT/good_unsigned_contract"
"$HELPER" read "$(agent_file "$STAGE/s1")" "s3a-harness/agent/contract/000000.v1.json" > "$WORK/contract-bytes.json"
"$HELPER" write "$(agent_file "$OUT/good_unsigned_contract")" "s3a-harness/agent/contract/000000.v1.json" "$WORK/contract-bytes.json"
# good_sealed: a sealed copy of the full agent.
cp -r "$OUT/good_full_scholar" "$OUT/good_sealed"
h agent seal "$AGENT" --root "$OUT/good_sealed"
# good_minimal: charter only (no manual, no other streams).
mkdir -p "$OUT/good_minimal"
h agent init "$AGENT" --profile scholar --root "$OUT/good_minimal"
h agent charter set "$AGENT" --from "$WORK/inputs/charter.json" --root "$OUT/good_minimal"
# good_no_client_identity: charter + memory + manifest + registry, no client, no contract.
mkdir -p "$OUT/good_no_client_identity"
h agent init "$AGENT" --profile scholar --root "$OUT/good_no_client_identity"
h agent charter set "$AGENT" --from "$WORK/inputs/charter.json" --manual "$WORK/inputs/manual.md" --root "$OUT/good_no_client_identity"
h agent memory add "$AGENT" --long --text "Long-term note one" --tag "note" --root "$OUT/good_no_client_identity"
h agent human add alice --pub "$WORK/keys/alice.pub" --root "$OUT/good_no_client_identity"
h agent manifest set "$AGENT" --profile scholar --human alice --key "$WORK/keys/alice.key" --root "$OUT/good_no_client_identity"
# good_non_scholar: bookkeeping profile (stub: zero IRI hashes, zero tool allowlist, no capabilities).
build_through_manifest "$OUT/good_non_scholar" bookkeeping
# good_revoked_key: the full agent with alice's key revoked afterwards.
cp -r "$OUT/good_full_scholar" "$OUT/good_revoked_key"
h agent human revoke alice --pub "$WORK/keys/alice.pub" --root "$OUT/good_revoked_key"
# good_missing_registry: the full agent with the registry file removed.
cp -r "$OUT/good_full_scholar" "$OUT/good_missing_registry"
rm "$OUT/good_missing_registry/humans/registry.s3a"

# --- install case --------------------------------------------------------
# Source: a small sealed scholar agent. Destination: fresh root + install.
mkdir -p "$STAGE/install-src"
h agent init "$AGENT" --profile scholar --root "$STAGE/install-src"
h agent charter set "$AGENT" --from "$WORK/inputs/charter.json" --manual "$WORK/inputs/manual.md" --root "$STAGE/install-src"
h agent memory add "$AGENT" --long --text "Install source note" --tag "note" --root "$STAGE/install-src"
h agent human add alice --pub "$WORK/keys/alice.pub" --root "$STAGE/install-src"
h agent manifest set "$AGENT" --profile scholar --human alice --key "$WORK/keys/alice.key" --root "$STAGE/install-src"
h agent seal "$AGENT" --root "$STAGE/install-src"
mkdir -p "$OUT/good_install_receipt"
h agent human add alice --pub "$WORK/keys/alice.pub" --root "$OUT/good_install_receipt"
h client set --name "Acme Research" --project-number "ACME-001" --root "$OUT/good_install_receipt"
h agent install "$STAGE/install-src/agents/$AGENT.s3a" --human alice --key "$WORK/keys/alice.key" --root "$OUT/good_install_receipt"

# --- error cases (one tamper each) ---------------------------------------
AF="agents/$AGENT.s3a"  # agent file, relative to the case root
mk_err() { cp -r "$OUT/$2" "$OUT/$1"; }  # $1 = case id, $2 = base case id

mk_err err_memory_chain_broken good_full_scholar
tamper_record "$OUT/err_memory_chain_broken/$AF" "s3a-harness/agent/memory/long/000001.v1.json" "d['prev_sha256']='00'*32"
mk_err err_contract_sig_chain_broken good_full_scholar
tamper_record "$OUT/err_contract_sig_chain_broken/$AF" "s3a-harness/agent/contract-signature/000000.v1.json" "d['prev_sha256']='00'*32"
mk_err err_registry_chain_broken good_full_scholar
tamper_record "$OUT/err_registry_chain_broken/humans/registry.s3a" "s3a-harness/human/key/000001.v1.json" "d['prev_sha256']='00'*32"
mk_err err_client_chain_broken good_full_scholar
tamper_record "$OUT/err_client_chain_broken/client/identity.s3a" "s3a-harness/client/identity/000001.v1.json" "d['prev_sha256']='00'*32"
mk_err err_receipt_chain_broken good_install_receipt
tamper_record "$OUT/err_receipt_chain_broken/installs/receipts.s3a" "s3a-harness/install/receipt/000000.v1.json" "d['prev_sha256']='00'*32"

mk_err err_memory_seq_gap good_full_scholar
tamper_record "$OUT/err_memory_seq_gap/$AF" "s3a-harness/agent/memory/long/000001.v1.json" "d['seq']=5"
mk_err err_rubric_seq_gap good_full_scholar
tamper_record "$OUT/err_rubric_seq_gap/$AF" "s3a-harness/agent/rubric/000000.v1.json" "d['seq']=3"
mk_err err_limits_seq_gap good_full_scholar
tamper_record "$OUT/err_limits_seq_gap/$AF" "s3a-harness/agent/limits/000000.v1.json" "d['seq']=1"
mk_err err_registry_seq_gap good_full_scholar
tamper_record "$OUT/err_registry_seq_gap/humans/registry.s3a" "s3a-harness/human/key/000001.v1.json" "d['seq']=7"

mk_err err_charter_bad_schema good_full_scholar
tamper_record "$OUT/err_charter_bad_schema/$AF" "s3a-harness/agent/charter.v1.json" "d['schema']='s3a.agent.charter.v2'"
mk_err err_memory_bad_schema good_full_scholar
tamper_record "$OUT/err_memory_bad_schema/$AF" "s3a-harness/agent/memory/long/000000.v1.json" "d['version']=2"
mk_err err_registry_bad_schema good_full_scholar
tamper_record "$OUT/err_registry_bad_schema/humans/registry.s3a" "s3a-harness/human/key/000001.v1.json" "d['action']='suspend'"
mk_err err_client_bad_schema good_full_scholar
tamper_record "$OUT/err_client_bad_schema/client/identity.s3a" "s3a-harness/client/identity/000000.v1.json" "d['schema']='s3a.harness.client.v2'"

mk_err err_charter_wrong_agent good_full_scholar
tamper_record "$OUT/err_charter_wrong_agent/$AF" "s3a-harness/agent/charter.v1.json" "d['agent_name']='OtherAgent'"
mk_err err_memory_wrong_agent good_full_scholar
tamper_record "$OUT/err_memory_wrong_agent/$AF" "s3a-harness/agent/memory/long/000000.v1.json" "d['agent_id']='0x0000000000000000'"
mk_err err_assessment_wrong_agent good_full_scholar
tamper_record "$OUT/err_assessment_wrong_agent/$AF" "s3a-harness/agent/assessment/000001.v1.json" "d['agent_name']='OtherAgent'"

mk_err err_amendment_bad_signature good_full_scholar
SIG="$("$HELPER" read "$OUT/err_amendment_bad_signature/$AF" "s3a-harness/agent/memory-amendment/000000.v1.json" | python3 -c "import json,sys; print(json.load(sys.stdin)['signature_hex'])")"
tamper_record "$OUT/err_amendment_bad_signature/$AF" "s3a-harness/agent/memory-amendment/000000.v1.json" "d['signature_hex']='$(flip_sig "$SIG")'"
mk_err err_contract_sig_bad_signature good_full_scholar
SIG="$("$HELPER" read "$OUT/err_contract_sig_bad_signature/$AF" "s3a-harness/agent/contract-signature/000000.v1.json" | python3 -c "import json,sys; print(json.load(sys.stdin)['signature_hex'])")"
tamper_record "$OUT/err_contract_sig_bad_signature/$AF" "s3a-harness/agent/contract-signature/000000.v1.json" "d['signature_hex']='$(flip_sig "$SIG")'"
mk_err err_manifest_bad_signature good_full_scholar
SIG="$("$HELPER" read "$OUT/err_manifest_bad_signature/$AF" "s3a-harness/agent/manifest/000000.v1.json" | python3 -c "import json,sys; print(json.load(sys.stdin)['signature_hex'])")"
tamper_record "$OUT/err_manifest_bad_signature/$AF" "s3a-harness/agent/manifest/000000.v1.json" "d['signature_hex']='$(flip_sig "$SIG")'"
mk_err err_receipt_bad_signature good_install_receipt
SIG="$("$HELPER" read "$OUT/err_receipt_bad_signature/installs/receipts.s3a" "s3a-harness/install/receipt/000000.v1.json" | python3 -c "import json,sys; print(json.load(sys.stdin)['signature_hex'])")"
tamper_record "$OUT/err_receipt_bad_signature/installs/receipts.s3a" "s3a-harness/install/receipt/000000.v1.json" "d['signature_hex']='$(flip_sig "$SIG")'"

# pin_mismatch cases tamper the PINNED record (not the pin): the signature
# still verifies, but the pinned hash no longer matches the record.
cp -r "$STAGE/s1" "$OUT/err_assessment_sig_pin_mismatch"
tamper_record "$OUT/err_assessment_sig_pin_mismatch/$AF" "s3a-harness/agent/assessment/000001.v1.json" "d['summary']='Tampered human check.'"
cp -r "$STAGE/s1" "$OUT/err_contract_sig_pin_mismatch"
tamper_record "$OUT/err_contract_sig_pin_mismatch/$AF" "s3a-harness/agent/contract/000000.v1.json" "d['scope']='Tampered scope.'"
mk_err err_certificate_pin_mismatch good_full_scholar
tamper_record "$OUT/err_certificate_pin_mismatch/$AF" "s3a-harness/agent/certificate/000000.v1.json" "d['contract_sha256']='00'*32"
mk_err err_amendment_target_pin_mismatch good_full_scholar
tamper_record "$OUT/err_amendment_target_pin_mismatch/$AF" "s3a-harness/agent/memory/long/000002.v1.json" "d['text']='Tampered note three.'"

mk_err err_manifest_tile18_xapi good_full_scholar
tamper_record "$OUT/err_manifest_tile18_xapi/$AF" "s3a-harness/agent/manifest/000000.v1.json" "d['xapi_profile_iri']='https://example.com/xapi/other/v1'"
mk_err err_manifest_tile18_owl good_full_scholar
tamper_record "$OUT/err_manifest_tile18_owl/$AF" "s3a-harness/agent/manifest/000000.v1.json" "d['owl_ontology_iri']='https://example.com/ontologies/other/v1'"
mk_err err_charter_tile18_tools good_full_scholar
tamper_record "$OUT/err_charter_tile18_tools/$AF" "s3a-harness/agent/charter.v1.json" "d['tools']=['read_file','publish']"

mk_err err_amendment_bad_key_shape good_full_scholar
tamper_record "$OUT/err_amendment_bad_key_shape/$AF" "s3a-harness/agent/memory-amendment/000000.v1.json" "d['public_key_hex']=d['public_key_hex'].upper()"
mk_err err_limits_bad_key_shape good_full_scholar
tamper_record "$OUT/err_limits_bad_key_shape/$AF" "s3a-harness/agent/limits/000000.v1.json" "d['signature_hex']=d['signature_hex'][:64]"
mk_err err_registry_bad_key_shape good_full_scholar
tamper_record "$OUT/err_registry_bad_key_shape/humans/registry.s3a" "s3a-harness/human/key/000000.v1.json" "d['public_key_hex']=d['public_key_hex'][:62]"

# --- manifest ------------------------------------------------------------
# Drop any empty directories the CLI created inside case roots.
find "$OUT" -type d -empty -delete
python3 - "$VERSION_DIR" <<'PYEOF'
import hashlib, json, os, sys
version_dir = sys.argv[1]
expects = json.load(open(os.path.join(version_dir, "expects.json")))
files_dir = os.path.join(version_dir, "files")
cases = []
for case in sorted(expects, key=lambda c: c["id"]):
    case_dir = os.path.join(files_dir, case["id"])
    file_list = []
    for root, _, names in os.walk(case_dir):
        for name in sorted(names):
            if not name.endswith(".s3a"):
                continue
            path = os.path.join(root, name)
            rel = os.path.relpath(path, version_dir)
            data = open(path, "rb").read()
            file_list.append({
                "path": rel,
                "sha256": hashlib.sha256(data).hexdigest(),
                "size": len(data),
            })
    file_list.sort(key=lambda f: f["path"])
    cases.append({
        "id": case["id"],
        "description": case["description"],
        "agent_name": case.get("agent_name"),
        "files": file_list,
        "expect": case["expect"],
    })
manifest = {"case_count": len(cases), "cases": cases}
with open(os.path.join(version_dir, "manifest.json"), "w") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")
print(f"wrote {len(cases)} cases")
PYEOF
