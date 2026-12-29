//! Durable named agent `.s3a` file management (Tile 18 `AgentRegistryRecord`).

use std::path::{Path, PathBuf};

use s3a_engine::concurrent_writer::ConcurrentTileWriter;
use s3a_engine::{
    append_schema_tile_if_missing, seal_archive_v2, verify_sealed_archive, MmapReader, QuerySieve,
    SealOptionsV2, DEFAULT_SEAL_K, DEFAULT_SEAL_M,
};
use s3a_pack_scholar::records::{
    AgentRegistryRecord, AGENT_FLAG_ACTIVE, AGENT_FLAG_DISABLED, AGENT_FLAG_REQUIRES_HUMAN_GATE,
    AGENT_KIND_ORCHESTRATOR, TOOL_CREDENTIAL_EXPORT, TOOL_CROSSREF_QUERY, TOOL_EXPORT_SNAPSHOT,
    TOOL_EXTRACT_CLAIMS, TOOL_MUTATE_GRAPH, TOOL_OPENALEX_QUERY, TOOL_PUBLISH, TOOL_READ_FILE,
    TOOL_SYNTHESIZE_EVIDENCE, TOOL_TA_SUPERVISOR_CALL,
};
use s3a_pack_scholar::xapi::hash_iri;
use s3a_pack_scholar::{ScholarQueryExt, ScholarTileType};
use serde::Serialize;

use crate::store::StoreError;

/// Summary of a named agent `.s3a` file read from `<root>/agents/<Name>.s3a`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct NamedAgentSummary {
    pub name: String,
    pub path: PathBuf,
    pub agent_id: u64,
    pub agent_kind: u16,
    pub flags: u16,
    pub active: bool,
    pub disabled: bool,
    pub requires_human_gate: bool,
    pub version: u64,
}

/// Validates that `name` is a single safe path segment: ASCII letters, digits, `-`, `_`.
pub fn validate_agent_name(name: &str) -> Result<(), StoreError> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(StoreError::Validation(format!(
            "Invalid agent name '{}': must be a non-empty single segment",
            name
        )));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(StoreError::Validation(format!(
            "Invalid agent name '{}': only ASCII letters, digits, '-', and '_' are allowed",
            name
        )));
    }
    Ok(())
}

/// Returns `<root>/agents/<Name>.s3a` after validating `<Name>`.
pub fn agent_file_path(root: &Path, name: &str) -> Result<PathBuf, StoreError> {
    validate_agent_name(name)?;
    Ok(root.join("agents").join(format!("{}.s3a", name)))
}

/// Creates `<root>/agents/<Name>.s3a` with a Tile 18 `AgentRegistryRecord`.
/// Fails if the file already exists (never overwrites).
///
/// IRIs and the addon mask come from `profile`, unless an explicit IRI override
/// is passed. A profile with no IRI records a zero hash (never a silent scholar
/// IRI). Stub profiles (empty `tool_name_map`) get a zero tool allowlist.
pub fn init_named_agent_file(
    root: &Path,
    name: &str,
    profile: &dyn crate::Profile,
    xapi_profile_iri: Option<&str>,
    owl_ontology_iri: Option<&str>,
) -> Result<(PathBuf, AgentRegistryRecord), StoreError> {
    s3a_agent_registry::ensure_registered();
    let path = agent_file_path(root, name)?;
    if path.exists() {
        return Err(StoreError::Validation(format!(
            "Agent file already exists: {}",
            path.display()
        )));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let agent_id = hash_iri(name);
    let xapi = xapi_profile_iri.or_else(|| profile.default_xapi_profile_iri());
    let owl = owl_ontology_iri.or_else(|| profile.default_owl_ontology_iri());
    let profile_hash = xapi.map(hash_iri).unwrap_or(0);
    let owl_hash = owl.map(hash_iri).unwrap_or(0);

    let (allowed_tools, denied_tools) = if profile.tool_name_map().is_empty() {
        (0, 0)
    } else {
        (
            TOOL_READ_FILE
                | TOOL_OPENALEX_QUERY
                | TOOL_EXTRACT_CLAIMS
                | TOOL_SYNTHESIZE_EVIDENCE
                | TOOL_CROSSREF_QUERY
                | TOOL_EXPORT_SNAPSHOT
                | TOOL_TA_SUPERVISOR_CALL
                | TOOL_MUTATE_GRAPH,
            TOOL_PUBLISH | TOOL_CREDENTIAL_EXPORT,
        )
    };

    let record = AgentRegistryRecord::new(
        agent_id,
        profile_hash,
        owl_hash,
        u32::MAX,
        allowed_tools,
        denied_tools,
        AGENT_KIND_ORCHESTRATOR,
        AGENT_FLAG_ACTIVE | AGENT_FLAG_REQUIRES_HUMAN_GATE,
        1,
    );

    let writer = ConcurrentTileWriter::create(&path)?;
    let addon = profile.addon_mask();
    if addon != 0 {
        writer.enable_addon(addon)?;
    }
    writer.write_hyper_tile(ScholarTileType::AGENT_REGISTRY, &[record], None, None)?;

    Ok((path, record))
}

/// Reads Tile 18 `AgentRegistryRecord` entries directly from a named agent `.s3a` file.
pub fn load_agent_registry_from_file(path: &Path) -> Result<Vec<AgentRegistryRecord>, StoreError> {
    s3a_agent_registry::ensure_registered();
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let reader = MmapReader::open(path)?;
    let sieve = QuerySieve::new(&reader);
    let records: Vec<AgentRegistryRecord> = sieve
        .query_agent_registry(None)
        .into_iter()
        .map(|(rec, _)| rec)
        .collect();
    if records.is_empty() {
        return Err(StoreError::Validation(format!(
            "No Tile 18 AgentRegistryRecord found in {}",
            path.display()
        )));
    }
    Ok(records)
}

/// Canonical `0x%016X` formatting for Tile 18 `agent_id`.
pub fn format_agent_id(agent_id: u64) -> String {
    format!("0x{:016X}", agent_id)
}

/// Loads the Tile 18 `AgentRegistryRecord` matching `hash_iri(name)` from `path`.
pub fn load_matching_tile18_record(
    path: &Path,
    name: &str,
) -> Result<AgentRegistryRecord, StoreError> {
    let expected_agent_id = hash_iri(name);
    let records = load_agent_registry_from_file(path)?;
    records
        .into_iter()
        .find(|r| r.agent_id == expected_agent_id)
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "Agent file '{}' has no Tile 18 record matching agent_id {}",
                path.display(),
                format_agent_id(expected_agent_id)
            ))
        })
}

/// Shared sealed-write guard for all harness writes to any `.s3a` file.
/// A missing file is writable (it will be created); an existing file is writable only if
/// `verify_sealed_archive` succeeds with `is_sealed == false`.
pub fn ensure_s3a_writable(path: &Path) -> Result<(), StoreError> {
    if !path.exists() {
        return Ok(());
    }
    match verify_sealed_archive(path, None) {
        Ok(report) if report.is_sealed => Err(StoreError::Validation(format!(
            "Refusing to write: {} is sealed",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) => Err(StoreError::Validation(format!(
            "Refusing to write: cannot verify seal state of '{}' ({})",
            path.display(),
            e
        ))),
    }
}

/// Shared sealed-write guard for all harness writes to a named agent `.s3a` file.
/// Fails closed if the file is sealed OR if `verify_sealed_archive` cannot parse/verify it.
pub fn ensure_agent_file_writable(path: &Path) -> Result<(), StoreError> {
    s3a_agent_registry::ensure_registered();
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    match verify_sealed_archive(path, None) {
        Ok(report) if report.is_sealed => Err(StoreError::Validation(format!(
            "Refusing to write: agent file is sealed ({})",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) => Err(StoreError::Validation(format!(
            "Refusing to write: cannot verify seal state of '{}' ({})",
            path.display(),
            e
        ))),
    }
}

/// Lists all named agent `.s3a` files under `<root>/agents/` by reading Tile 18 from each file.
/// Never falls back to `seed_default_agents()`.
pub fn list_named_agent_files(root: &Path) -> Result<Vec<NamedAgentSummary>, StoreError> {
    let agents_dir = root.join("agents");
    if !agents_dir.exists() {
        return Ok(Vec::new());
    }

    let mut summaries = Vec::new();
    for entry in std::fs::read_dir(&agents_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("s3a") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if validate_agent_name(&stem).is_err() {
            continue;
        }
        let records = load_agent_registry_from_file(&path)?;
        for rec in records {
            summaries.push(NamedAgentSummary {
                name: stem.clone(),
                path: path.clone(),
                agent_id: rec.agent_id,
                agent_kind: rec.agent_kind,
                flags: rec.flags,
                active: (rec.flags & AGENT_FLAG_ACTIVE) != 0,
                disabled: (rec.flags & AGENT_FLAG_DISABLED) != 0,
                requires_human_gate: (rec.flags & AGENT_FLAG_REQUIRES_HUMAN_GATE) != 0,
                version: rec.version,
            });
        }
    }

    summaries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(summaries)
}

/// Seals `<root>/agents/<Name>.s3a` in place using `seal_archive_v2` (schema 77, manifest 78, record-root 83).
pub fn seal_named_agent_file(root: &Path, name: &str) -> Result<PathBuf, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    match verify_sealed_archive(&path, None) {
        Ok(report) if report.is_sealed => {
            return Err(StoreError::Validation(format!(
                "Refusing to seal: {} is already sealed",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(e) => {
            return Err(StoreError::Validation(format!(
                "Refusing to seal: cannot verify seal state of '{}' ({})",
                path.display(),
                e
            )));
        }
    }

    let unique = uuid::Uuid::now_v7();
    let scratch = path.with_extension(format!("seal-input-{}.tmp.s3a", unique));
    let tmp_sealed = path.with_extension(format!("sealed-{}.tmp.s3a", unique));

    std::fs::copy(&path, &scratch)?;
    let _ = append_schema_tile_if_missing(&scratch);

    let options = SealOptionsV2 {
        enable_parity: true,
        k: DEFAULT_SEAL_K,
        m: DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: false,
        title: Some(format!("S3A Named Agent: {}", name)),
        creator: Some("s3a-harness".to_string()),
        record_roots: true,
        about: true,
    };

    let seal_res = seal_archive_v2(&scratch, &tmp_sealed, &options);
    let _ = std::fs::remove_file(&scratch);
    if let Err(e) = seal_res {
        let _ = std::fs::remove_file(&tmp_sealed);
        return Err(StoreError::Io(e));
    }

    std::fs::rename(&tmp_sealed, &path)?;
    Ok(path)
}
