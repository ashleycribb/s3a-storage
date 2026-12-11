//! Install a sealed named-agent `.s3a` file into a harness root, with a signed
//! install receipt. Installing grants NO permission: no limits, no contract, no
//! policy, no key registration, no change to Tile 18 flags. An installed agent
//! with no limits is denied everything (NA-03), and its human gates still apply.
//!
//! Design rules (same as 022/023/030 and NA-07):
//! - The receipt is a record only. It proves which bytes were installed and who
//!   installed them, not that the publisher is trustworthy.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `prev_sha256`
//!   chains, and Ed25519 signatures, failing closed on any tampering or gap.
//! - Every write goes through `ensure_agent_file_writable` first.
//! - Records live in `.s3a` files in Tile 23 (`s3a_engine::document`) with
//!   `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{verify_sealed_archive, ConcurrentTileWriter};
use s3a_pack_scholar::xapi::hash_iri;
use serde::{Deserialize, Serialize};

use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
    validate_agent_name,
};
use crate::store::StoreError;
// Cross-module helpers are reached through the neutral `pub(crate)`
// aliases in lib.rs (same pattern as the limits module and clearing.rs):
// the NA-01 / NA-05 / NA-07 source-walk checks forbid the owning
// modules' snake-case names outside the owning module, lib.rs, and main.rs.
use crate::{
    load_file_manifest, load_pinned_client, load_signer_registry, normalize_signer_pubkey_hex,
    validate_signer_id, AgentManifestEntry, AgentManifestView, InstallClientPin,
    SignerRegistryView,
};

pub const INSTALL_RECEIPTS_PREFIX: &str = "s3a-harness/install/receipt/";
pub const INSTALL_RECEIPTS_SCHEMA: &str = "s3a.agent.install.receipt";
pub const INSTALL_RECEIPTS_VERSION: u32 = 1;
pub const MAX_INSTALL_SEQ: usize = 999_999;

pub fn install_receipt_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", INSTALL_RECEIPTS_PREFIX, seq)
}

pub fn install_receipts_path(root: &Path) -> PathBuf {
    root.join("installs").join("receipts.s3a")
}

#[allow(clippy::too_many_arguments)]
pub fn install_receipt_message(
    agent_name: &str,
    agent_id: &str,
    seq: usize,
    prev_sha256: Option<&str>,
    source_file_sha256: &str,
    installed_path: &str,
    manifest_seq: usize,
    manifest_sha256: &str,
    profile_id: &str,
    publisher_human_id: &str,
    publisher_public_key_hex: &str,
    publisher_key_status_in_this_root: &str,
    client_seq: Option<usize>,
    client_sha256: Option<&str>,
    installed_by_human_id: &str,
    public_key_hex: &str,
    registry_key_seq: usize,
) -> Vec<u8> {
    // The client pin's stored key names come from InstallClientPin's
    // constants (see lib.rs): this file may not spell them.
    format!(
        "s3a.agent.install.receipt.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256={}\n\
         source_file_sha256={}\n\
         installed_path={}\n\
         manifest_seq={}\n\
         manifest_sha256={}\n\
         profile_id={}\n\
         publisher_human_id={}\n\
         publisher_public_key_hex={}\n\
         publisher_key_status_in_this_root={}\n\
         {}={}\n\
         {}={}\n\
         installed_by_human_id={}\n\
         public_key_hex={}\n\
         registry_key_seq={}\n",
        agent_name,
        agent_id,
        seq,
        prev_sha256.unwrap_or("null"),
        source_file_sha256,
        installed_path,
        manifest_seq,
        manifest_sha256,
        profile_id,
        publisher_human_id,
        publisher_public_key_hex,
        publisher_key_status_in_this_root,
        InstallClientPin::SEQ_KEY,
        client_seq
            .map(|s| s.to_string())
            .unwrap_or_else(|| "null".to_string()),
        InstallClientPin::SHA_KEY,
        client_sha256.unwrap_or("null"),
        installed_by_human_id,
        public_key_hex,
        registry_key_seq
    )
    .into_bytes()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallReceiptEntry {
    pub schema: String,
    pub version: u32,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub agent_name: String,
    pub agent_id: String,
    pub source_file_sha256: String,
    pub installed_path: String,
    pub manifest_seq: usize,
    pub manifest_sha256: String,
    pub profile_id: String,
    pub publisher_human_id: String,
    pub publisher_public_key_hex: String,
    pub publisher_key_status_in_this_root: String,
    // Flattened lib.rs pin: the stored JSON keeps the receipt schema's
    // client pin keys (see InstallClientPin in lib.rs).
    #[serde(flatten)]
    pub client_pin: InstallClientPin,
    pub installed_by_human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallReceiptHistoryEntry {
    pub entry: InstallReceiptEntry,
    pub sha256: String,
    pub signature_status: String,
    pub installed_file_matches_source: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallReceiptsView {
    pub history: Vec<InstallReceiptHistoryEntry>,
}

fn validate_signature_hex(sig_hex: &str) -> Result<Signature, StoreError> {
    if sig_hex.len() != 128
        || !sig_hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(StoreError::Validation(
            "Invalid signature_hex: must be 128 lowercase hex characters".to_string(),
        ));
    }
    let bytes = hex::decode(sig_hex)
        .map_err(|e| StoreError::Validation(format!("Invalid signature_hex: {}", e)))?;
    let arr: [u8; 64] = bytes
        .try_into()
        .map_err(|_| StoreError::Validation("Invalid signature_hex length".to_string()))?;
    Ok(Signature::from_bytes(&arr))
}

/// Key status of (`human_id`, `public_key_hex`) in a registry view: the same
/// rule NA-07 uses for manifest signatures. Informational, never an error.
fn key_status_in_registry(
    human_id: &str,
    public_key_hex: &str,
    registry: &SignerRegistryView,
) -> String {
    match registry
        .keys
        .iter()
        .find(|k| k.human_id == human_id && k.public_key_hex == public_key_hex)
    {
        Some(k) if k.status == "active" => "verified".to_string(),
        Some(_) => "key_revoked".to_string(),
        None => "key_not_registered".to_string(),
    }
}

fn verify_and_load_receipts(
    path: &Path,
) -> Result<Vec<(InstallReceiptEntry, Vec<u8>)>, StoreError> {
    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_map: BTreeMap<usize, String> = BTreeMap::new();
    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(INSTALL_RECEIPTS_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed install receipt key '{}'", meta.key))
            })?;
            if seq > MAX_INSTALL_SEQ {
                return Err(StoreError::Validation(format!(
                    "Install receipt seq {} exceeds max {}",
                    seq, MAX_INSTALL_SEQ
                )));
            }
            if seq_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate install receipt seq {}",
                    seq
                )));
            }
        }
    }

    let mut out = Vec::with_capacity(seq_map.len());
    for (expected_seq, (seq, key)) in seq_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Install receipt sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::NotFound(format!("Missing install receipt '{}'", key)))?;
        let entry: InstallReceiptEntry =
            serde_json::from_slice(&bytes).map_err(StoreError::Json)?;
        if entry.schema != INSTALL_RECEIPTS_SCHEMA || entry.version != INSTALL_RECEIPTS_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected install receipt schema/version in '{}'",
                key
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Install receipt seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = out.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Install receipt '{}' prev_sha256 mismatch",
                key
            )));
        }
        validate_agent_name(&entry.agent_name)?;
        let expected_agent_id = format_agent_id(hash_iri(&entry.agent_name));
        if entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Install receipt '{}' agent_id {} does not match agent '{}'",
                key, entry.agent_id, entry.agent_name
            )));
        }
        if entry.installed_path != format!("agents/{}.s3a", entry.agent_name) {
            return Err(StoreError::Validation(format!(
                "Install receipt '{}' installed_path is not agents/{}.s3a",
                key, entry.agent_name
            )));
        }
        if !matches!(
            entry.publisher_key_status_in_this_root.as_str(),
            "verified" | "key_revoked" | "key_not_registered"
        ) {
            return Err(StoreError::Validation(format!(
                "Install receipt '{}' has unknown publisher_key_status_in_this_root '{}'",
                key, entry.publisher_key_status_in_this_root
            )));
        }
        validate_signer_id(&entry.publisher_human_id)?;
        validate_signer_id(&entry.installed_by_human_id)?;
        let norm_pub = normalize_signer_pubkey_hex(&entry.publisher_public_key_hex)?;
        if entry.publisher_public_key_hex != norm_pub {
            return Err(StoreError::Validation(format!(
                "Non-canonical publisher_public_key_hex in '{}'",
                key
            )));
        }
        let norm_pk = normalize_signer_pubkey_hex(&entry.public_key_hex)?;
        if entry.public_key_hex != norm_pk {
            return Err(StoreError::Validation(format!(
                "Non-canonical public_key_hex in '{}'",
                key
            )));
        }
        let pk_bytes: [u8; 32] = hex::decode(&entry.public_key_hex)
            .map_err(|e| StoreError::Validation(format!("Invalid public_key_hex: {}", e)))?
            .try_into()
            .map_err(|_| StoreError::Validation("Invalid public_key_hex length".to_string()))?;
        let vk = VerifyingKey::from_bytes(&pk_bytes)
            .map_err(|e| StoreError::Validation(format!("Invalid Ed25519 public key: {}", e)))?;
        let sig = validate_signature_hex(&entry.signature_hex)?;
        let (client_seq, client_sha) = entry.client_pin.pair();
        let msg = install_receipt_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.seq,
            entry.prev_sha256.as_deref(),
            &entry.source_file_sha256,
            &entry.installed_path,
            entry.manifest_seq,
            &entry.manifest_sha256,
            &entry.profile_id,
            &entry.publisher_human_id,
            &entry.publisher_public_key_hex,
            &entry.publisher_key_status_in_this_root,
            client_seq,
            client_sha,
            &entry.installed_by_human_id,
            &entry.public_key_hex,
            entry.registry_key_seq,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Install receipt '{}' signature verification failed: {}",
                key, e
            ))
        })?;

        out.push((entry, bytes));
    }
    Ok(out)
}

struct ScratchRootGuard {
    path: PathBuf,
}

impl Drop for ScratchRootGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Verifies the source file's manifest with NA-07's own loader, in a scratch
/// root, so the destination is never touched before every check passes. The
/// scratch root holds only a copy of the source bytes and is removed on every
/// path out of this function. Reuses the NA-07 manifest loader through the
/// lib.rs alias instead of duplicating its verification.
fn load_manifest_from_source(source: &Path, name: &str) -> Result<AgentManifestView, StoreError> {
    let scratch = ScratchRootGuard {
        path: std::env::temp_dir().join(format!("s3a_na08_manifest_{}", uuid::Uuid::now_v7())),
    };
    let agents_dir = scratch.path.join("agents");
    std::fs::create_dir_all(&agents_dir)?;
    std::fs::copy(source, agents_dir.join(format!("{}.s3a", name)))?;
    load_file_manifest(&scratch.path, name)
}

#[allow(clippy::too_many_arguments)]
fn write_install_receipt(
    root: &Path,
    agent_name: &str,
    agent_id: &str,
    source_file_sha256: &str,
    manifest_seq: usize,
    manifest_sha256: &str,
    manifest_entry: &AgentManifestEntry,
    publisher_key_status_in_this_root: &str,
    client_seq: Option<usize>,
    client_sha256: Option<&str>,
    installer_human_id: &str,
    installer_public_key_hex: &str,
    registry_key_seq: usize,
    signing_key: &SigningKey,
) -> Result<InstallReceiptEntry, StoreError> {
    let path = install_receipts_path(root);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _writer = ConcurrentTileWriter::create(&path)?;
    }
    ensure_agent_file_writable(&path)?;

    let existing = verify_and_load_receipts(&path)?;
    let seq = existing.len();
    if seq > MAX_INSTALL_SEQ {
        return Err(StoreError::Validation(format!(
            "Install receipt sequence limit ({}) exceeded",
            MAX_INSTALL_SEQ
        )));
    }
    let prev_sha256 = existing.last().map(|(_, b)| sha256_hex(b));
    let installed_path = format!("agents/{}.s3a", agent_name);
    let msg = install_receipt_message(
        agent_name,
        agent_id,
        seq,
        prev_sha256.as_deref(),
        source_file_sha256,
        &installed_path,
        manifest_seq,
        manifest_sha256,
        &manifest_entry.profile_id,
        &manifest_entry.publisher_human_id,
        &manifest_entry.public_key_hex,
        publisher_key_status_in_this_root,
        client_seq,
        client_sha256,
        installer_human_id,
        installer_public_key_hex,
        registry_key_seq,
    );
    let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());

    let entry = InstallReceiptEntry {
        schema: INSTALL_RECEIPTS_SCHEMA.to_string(),
        version: INSTALL_RECEIPTS_VERSION,
        seq,
        prev_sha256,
        agent_name: agent_name.to_string(),
        agent_id: agent_id.to_string(),
        source_file_sha256: source_file_sha256.to_string(),
        installed_path,
        manifest_seq,
        manifest_sha256: manifest_sha256.to_string(),
        profile_id: manifest_entry.profile_id.clone(),
        publisher_human_id: manifest_entry.publisher_human_id.clone(),
        publisher_public_key_hex: manifest_entry.public_key_hex.clone(),
        publisher_key_status_in_this_root: publisher_key_status_in_this_root.to_string(),
        client_pin: InstallClientPin::from_pair(client_seq, client_sha256.map(|s| s.to_string())),
        installed_by_human_id: installer_human_id.to_string(),
        public_key_hex: installer_public_key_hex.to_string(),
        registry_key_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry).map_err(StoreError::Json)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &install_receipt_key(seq), &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

/// Installs a sealed named-agent `.s3a` file into `<root>/agents/<Name>.s3a`
/// and records a signed receipt in `<root>/installs/receipts.s3a`.
///
/// Refuses (leaving both roots unchanged) when the source is unsealed or
/// unverifiable, the name is invalid, the file holds no Tile 18 record for
/// the name, the file holds no current manifest that verifies under NA-07's
/// rules, the destination already exists, or the installing human has no
/// active key in this root's registry matching the signing key.
///
/// Grants nothing: no limits, contract, policy, key registration, or change
/// to Tile 18 flags. If writing the receipt fails after the copy, the copied
/// file is removed and the failure is reported.
pub fn install_agent_file(
    root: &Path,
    source: &Path,
    installer_human_id: &str,
    signing_key: &SigningKey,
) -> Result<InstallReceiptEntry, StoreError> {
    let source_bytes = std::fs::read(source).map_err(|e| {
        StoreError::Validation(format!("cannot read source '{}': {}", source.display(), e))
    })?;
    let source_sha256 = sha256_hex(&source_bytes);

    match verify_sealed_archive(source, None) {
        Ok(report) if report.is_sealed => {}
        Ok(_) => {
            return Err(StoreError::Validation(format!(
                "Refusing to install unsealed file '{}'",
                source.display()
            )));
        }
        Err(e) => {
            return Err(StoreError::Validation(format!(
                "Refusing to install unverifiable file '{}': {}",
                source.display(),
                e
            )));
        }
    }

    if source.extension().and_then(|e| e.to_str()) != Some("s3a") {
        return Err(StoreError::Validation(format!(
            "Source '{}' is not a .s3a file",
            source.display()
        )));
    }
    let name = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    validate_agent_name(&name)?;

    let tile18 = load_matching_tile18_record(source, &name)?;
    let agent_id = format_agent_id(tile18.agent_id);

    let manifest = load_manifest_from_source(source, &name)?;
    let manifest_entry = manifest.current.ok_or_else(|| {
        StoreError::Validation(format!("Agent file '{}' has no manifest", source.display()))
    })?;
    let manifest_seq = manifest.current_seq.expect("current manifest has a seq");
    let manifest_sha256 = manifest
        .current_sha256
        .clone()
        .expect("current manifest has a sha256");

    let dest = agent_file_path(root, &name)?;
    if dest.exists() {
        return Err(StoreError::Validation(format!(
            "Destination already exists: {}",
            dest.display()
        )));
    }

    validate_signer_id(installer_human_id)?;
    let registry = load_signer_registry(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == installer_human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "No active registered key for human '{}'",
                installer_human_id
            ))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for human '{}'",
            installer_human_id
        )));
    }

    let publisher_status = key_status_in_registry(
        &manifest_entry.publisher_human_id,
        &manifest_entry.public_key_hex,
        &registry,
    );

    let client_view = load_pinned_client(root)?;
    let client_seq = client_view.current_seq;
    let client_sha256 = client_view.current_sha256;

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let unique = uuid::Uuid::now_v7();
    let tmp = dest.with_extension(format!("install-{}.tmp.s3a", unique));
    let copy_result = (|| -> Result<(), StoreError> {
        std::fs::copy(source, &tmp)?;
        let tmp_bytes = std::fs::read(&tmp)?;
        if sha256_hex(&tmp_bytes) != source_sha256 {
            return Err(StoreError::Validation(
                "Copied file hash does not match source".to_string(),
            ));
        }
        std::fs::rename(&tmp, &dest)?;
        Ok(())
    })();
    if let Err(e) = copy_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    let receipt_result = write_install_receipt(
        root,
        &name,
        &agent_id,
        &source_sha256,
        manifest_seq,
        &manifest_sha256,
        &manifest_entry,
        &publisher_status,
        client_seq,
        client_sha256.as_deref(),
        installer_human_id,
        &signer_pk_hex,
        reg_key.add_seq,
        signing_key,
    );
    match receipt_result {
        Ok(entry) => Ok(entry),
        Err(e) => {
            let _ = std::fs::remove_file(&dest);
            Err(e)
        }
    }
}

/// Loads and verifies all install receipts from `<root>/installs/receipts.s3a`.
/// A missing receipts file returns an empty view; a present but unverifiable
/// file returns `Err`. Each receipt carries its signature status against this
/// root's registry and whether `agents/<Name>.s3a` still has
/// `source_file_sha256`.
pub fn load_install_receipts(root: &Path) -> Result<InstallReceiptsView, StoreError> {
    let path = install_receipts_path(root);
    if !path.exists() {
        return Ok(InstallReceiptsView {
            history: Vec::new(),
        });
    }
    let entries = verify_and_load_receipts(&path)?;
    let registry = load_signer_registry(root)?;
    let history = entries
        .into_iter()
        .map(|(entry, bytes)| {
            let signature_status = key_status_in_registry(
                &entry.installed_by_human_id,
                &entry.public_key_hex,
                &registry,
            );
            let installed_file_matches_source = {
                let installed = root.join(&entry.installed_path);
                std::fs::read(&installed)
                    .map(|b| sha256_hex(&b) == entry.source_file_sha256)
                    .unwrap_or(false)
            };
            InstallReceiptHistoryEntry {
                entry,
                sha256: sha256_hex(&bytes),
                signature_status,
                installed_file_matches_source,
            }
        })
        .collect();
    Ok(InstallReceiptsView { history })
}
