Document the sign-off nonce constants in the named agent file spec
Start
Work in ashleycribb/s3a-storage (local clone C:\Users\Ashley\Downloads\s3a). Read AGENTS.md first and follow it.
One Antigravity job at a time. If any other prompt, yours or Dave's, is running, do not start this one.
Check git status and preserve any local changes. Fetch origin and branch from up-to-date origin/main as fix/spec-covers-harness-constants.
This prompt is based on 89673940c19acfb9da3e391c9dd473ddc1a5bee4. Re-read the current origin/main files before changing anything and adapt to later changes. If main already fixes this, stop and report the commit.
Root cause
In rust-ci run https://github.com/ashleycribb/s3a-storage/actions/runs/52663872938, both cargo test --workspace (Linux) and cargo test Windows-portable crates failed only on spec_covers_harness_constants, in crates/s3a-agentfile-verify/tests/named_agent_v1_vectors.rs (line 246):

spec doc is missing constants: ["s3a-harness/human/signoff-nonce/", "s3a.human.signoff-nonce"] (found 37 constants)


The test walks every .rs file under crates/s3a-harness/src/ and requires each public schema, prefix, and fixed-key string constant to appear in docs/named-agent-file-v1.md.

PR #397 (NA-12, merge commit ab11a3e) added crates/s3a-harness/src/signoff_nonces.rs, which defines these constants at lines 32–33:

pub const SIGNOFF_NONCE_PREFIX: &str = "s3a-harness/human/signoff-nonce/";
pub const SIGNOFF_NONCE_SCHEMA: &str = "s3a.human.signoff-nonce";


That PR did not update docs/named-agent-file-v1.md. Before PR #397, on 4ac5ee9, all 35 distinct constants appeared in the doc. The tiny_http upgrade, PR #398 (8967394), did not cause this failure.

Source of truth: For this drift, the merged code in crates/s3a-harness/src/signoff_nonces.rs and crates/s3a-harness/src/enforcement.rs is the source of truth. The opening of docs/named-agent-file-v1.md says the document was derived from the code, and where the code and an NA prompt disagree, the code wins. The nonce values are intentional, persisted identifiers used to enforce single-use human sign-offs. Renaming them would break compatibility with existing nonce files. The test itself is correct. Fix the documentation.

Fail-first check
Before any edit, run the following and record the exact failure:
cargo test --locked -p s3a-agentfile-verify --test named_agent_v1_vectors spec_covers_harness_constants --no-fail-fast
The existing test already catches this drift, so reuse it. Do not add a redundant test. Commit a copy of this prompt first as prompts/s3a-storage/fix-spec-covers-harness-constants.md, then make the documentation fix in a separate commit.
Record the SHA-256 of crates/s3a-agentfile-verify/tests/named_agent_v1_vectors.rs before and after.
Do not edit, ignore, or weaken any existing test or fixture. Do not rename or change the constants, and do not change how the test discovers constants.
Fix
Edit only docs/named-agent-file-v1.md, plus the prompt and results files named below.

Read all of crates/s3a-harness/src/signoff_nonces.rs and the call to check_and_record_nonce in crates/s3a-harness/src/enforcement.rs, and document only what that code actually does.

Add an amendment note near the top, after the existing 2026-12-11 (NA-15) note. Say that the document now describes the NA-12 sign-off nonce log, and that this documentation change does not alter the on-disk format or the conformance vectors. Add signoff_nonces to the list of modules in the opening paragraph.
In §1 (Layout), add a short note after the layout table that humans/ also holds the optional nonce log humans/signoff-nonces.s3a and its lock file humans/.signoff-nonces.lock, described in the new section.
In §3.1, append a separate sentence after the existing schema list stating that the sign-off nonce log (§25) uses s3a.human.signoff-nonce, version 1.
Add a new ## 25. Sign-off nonce log before ## Appendix: constants, so existing section numbers do not change. Include:
File: <root>/humans/signoff-nonces.s3a, a Tile 23 DOC_KIND_JSON stream.
Key: s3a-harness/human/signoff-nonce/{:06}.v1.json. Schema: s3a.human.signoff-nonce, version 1. Maximum seq: 999999.
A field table for SignOffNonceEntry: schema (string), version (u32), seq (usize), prev_sha256 (string or null), human_id (string), nonce (string), agent_id (string), action (string), args_sha256 (string), expires_at (u64), used_at (u64). Describe each field from the code: the chain follows §3.2; human_id passes validate_signer_id; nonce is non-empty; args_sha256 is 64 lowercase hex characters.
The enforcement gate records the nonce before accepting a registry-backed v2 sign-off. Each (human_id, nonce) pair can be used once, across restarts and processes. A repeated pair is refused with sign-off already used.
The durable read, replay check, and append run under an in-process mutex and the lock file, created with create_new. Before writing to an existing nonce file, ensure_s3a_writable must succeed; a missing file may be created.
load_signoff_nonces returns an empty list for a missing file and an error for a present file that cannot be verified. Malformed keys, gaps, mismatched sequence numbers, broken hash chains, wrong schema or version, invalid fields, and duplicate nonces are errors.
A nonce record grants no permission by itself. No private key or seed is stored in this file.
State explicitly that the independent verifier s3a-agentfile-verify does not read this nonce log, and that §22 is unchanged. Do not claim the verifier checks it.
In ## Appendix: constants, add s3a.human.signoff-nonce to the schema strings and s3a-harness/human/signoff-nonce/ to the key prefixes.
If current main has any additional undocumented constant, stop and report it rather than expanding this change. If the fix appears to need any other file, stop and report why.

Scope and invariants:

Do not edit Rust code, Cargo.toml, Cargo.lock, tests, fixtures, or conformance/. The v1 vector directory is frozen.
Do not edit Dave's territory: s3a-core, s3a-engine, s3a-pack-*, s3a-agent-registry, spec/, .github/, AGENTS.md, CLAUDE.md, or Dave's s3a-harness files (mcp.rs, mcp_scholar.rs, tools.rs, store.rs, agent.rs, profile.rs, enforcement.rs, permissions.rs, named_agent.rs, viewer.rs, sandbox.rs, proxy.rs, runtime.rs, config.rs, srs.rs, vcs.rs).
Preserve the sentence Every record in a named agent file grants no permission.
python spec/check-charter-sync.py covers spec/CHARTER.md, the Blood specs, and their fixtures. Run it only as a read-only check; do not run it with --update.
Do not edit shared prompts/LOG.md or the root LOG.md.
Mutation check
Commit the documentation fix first. Then run these checks separately, restoring the committed file after each one:

From docs/named-agent-file-v1.md, replace every occurrence of s3a.human.signoff-nonce with a different string. The test is a substring check, so leaving one occurrence in the appendix or elsewhere would hide the mutation. Run cargo test --locked -p s3a-agentfile-verify --test named_agent_v1_vectors spec_covers_harness_constants and confirm it fails naming only that value. Restore the doc.
Do the same for every occurrence of s3a-harness/human/signoff-nonce/, and confirm the test fails naming only that value. Restore the doc.
After restoring, confirm git status shows no leftover mutation (for example with git diff --exit-code on the doc), compare the doc's SHA-256 with the committed fix, and rerun the test to confirm it passes.
Always restore the file even if a command errors. Do not commit or push any mutation, and use only local restoration of these temporary mutation edits.

Verification and report
Run:

cargo test --locked -p s3a-agentfile-verify --test named_agent_v1_vectors --no-fail-fast
cargo test --locked -p s3a-agentfile-verify --no-fail-fast
cargo test --locked -p s3a-harness --test harness_identity_047_no_alias_test --test mcp_tool_rename_044_no_alias_test --test registry_signoffs_test --no-fail-fast
cargo build --locked -p s3a-lrs-server -p s3a-sandbox -p s3a-cli -p s3a-harness
cargo test --workspace --no-fail-fast
cargo test --workspace --exclude s3a-ledger --exclude s3a-trace --exclude s3a-runledger --exclude s3a-harness --exclude s3a-cli --no-fail-fast on Windows
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo clippy -p s3a-engine --lib --no-deps
cargo test -p s3a-spec-vectors
python spec/check-charter-sync.py (use python3 where that is the Python command)
git diff --check, and review git diff origin/main...HEAD to confirm only allowed files changed.
Record which operating system each command ran on. If you cannot run the Windows check, say so; the rust-ci Windows job must confirm it. Report only what each command actually verified. Report any pre-existing or unrelated failures separately and do not fix them in this change.

Save this prompt as prompts/s3a-storage/fix-spec-covers-harness-constants.md and test results in prompts/s3a-storage/fix-spec-covers-harness-constants-results.md.

Fetch origin and merge current origin/main into the branch before finishing, then rerun the checks. If a merge conflicts, keep both sides and report it. Push only the feature branch and report the base SHA, commits, changed files, test hashes, exact test results, and a GitHub compare URL for opening a pull request against main: https://github.com/ashleycribb/s3a-storage/compare/main...fix/spec-covers-harness-constants. Do not merge, do not push to main, and do not force-push.
