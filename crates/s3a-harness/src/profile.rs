//! Domain-neutral harness profile catalog.
//!
//! `parse_profile_id` fails closed: a missing or unknown profile id is an
//! error, with no default and no fallback to scholar. The `s3a-harness` CLI
//! requires `--profile` on `mcp`, `agent init`, `run`, `resume`, `doctor`,
//! and `eval`.

use crate::agent_charter::TOOL_NAME_MAP;
use s3a_core::ADDON_EDU;
use s3a_pack_scholar::records::{seed_default_agents, AgentRegistryRecord};
use s3a_pack_scholar::xapi::{
    validate_scholar_profile, SCHOLAR_OWL_ONTOLOGY_IRI, SCHOLAR_VERBS, SCHOLAR_XAPI_PROFILE_IRI,
};

/// Validates an xAPI statement. `Ok(())` accepts; `Err` is the refusal reason.
pub type StatementValidator = fn(&serde_json::Value) -> Result<(), String>;

pub const PROFILE_ID_SCHOLAR: &str = "scholar";
pub const PROFILE_ID_ADMIN_OFFICE: &str = "admin_office";
pub const PROFILE_ID_BOOKKEEPING: &str = "bookkeeping";
pub const PROFILE_ID_MAINTENANCE: &str = "maintenance";
pub const PROFILE_ID_RESELLER: &str = "reseller";

pub const SCHOLAR_DECLARED_CAPABILITIES: &[&str] = &[
    "literature_corpus",
    "scholar_xapi_profile",
    "srs_snapshot",
    "citation_fingerprint",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProfileId(&'static str);

impl ProfileId {
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    Missing,
    Unknown { got: String },
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known = known_profile_ids()
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        match self {
            Self::Missing => write!(
                f,
                "--profile is required (no default, no fallback). Expected one of: {known}"
            ),
            Self::Unknown { got } => write!(
                f,
                "unknown --profile '{got}' (no aliases, no fallback). Expected one of: {known}"
            ),
        }
    }
}

const KNOWN_PROFILE_IDS: &[ProfileId] = &[
    ProfileId(PROFILE_ID_SCHOLAR),
    ProfileId(PROFILE_ID_ADMIN_OFFICE),
    ProfileId(PROFILE_ID_BOOKKEEPING),
    ProfileId(PROFILE_ID_MAINTENANCE),
    ProfileId(PROFILE_ID_RESELLER),
];

pub fn parse_profile_id(raw: Option<&str>) -> Result<ProfileId, ProfileError> {
    let Some(value) = raw else {
        return Err(ProfileError::Missing);
    };
    if value.chars().all(char::is_whitespace) {
        return Err(ProfileError::Missing);
    }
    for id in KNOWN_PROFILE_IDS {
        if value == id.as_str() {
            return Ok(*id);
        }
    }
    Err(ProfileError::Unknown {
        got: value.to_string(),
    })
}

pub fn known_profile_ids() -> &'static [ProfileId] {
    KNOWN_PROFILE_IDS
}

pub fn profile_for(id: ProfileId) -> &'static dyn Profile {
    for profile in CATALOG {
        if profile.id() == id {
            return *profile;
        }
    }
    unreachable!("ProfileId is only constructed for known catalog ids")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpToolPack {
    Scholar,
}

pub trait Profile: Send + Sync {
    fn id(&self) -> ProfileId;
    fn addon_mask(&self) -> u32;
    fn default_xapi_profile_iri(&self) -> Option<&'static str>;
    fn default_owl_ontology_iri(&self) -> Option<&'static str>;
    fn tool_name_map(&self) -> &'static [(&'static str, u32)];
    fn declared_capabilities(&self) -> &'static [&'static str];
    fn records_financial_data(&self) -> bool;
    fn mcp_tool_packs(&self) -> &'static [McpToolPack];
    fn xapi_statement_validator(&self) -> Option<StatementValidator>;
    fn seed_agent_registry(&self) -> Vec<AgentRegistryRecord>;
    fn xapi_verbs(&self) -> Vec<serde_json::Value>;
}

struct ScholarProfile;

impl Profile for ScholarProfile {
    fn id(&self) -> ProfileId {
        ProfileId(PROFILE_ID_SCHOLAR)
    }

    fn addon_mask(&self) -> u32 {
        ADDON_EDU
    }

    fn default_xapi_profile_iri(&self) -> Option<&'static str> {
        Some(SCHOLAR_XAPI_PROFILE_IRI)
    }

    fn default_owl_ontology_iri(&self) -> Option<&'static str> {
        Some(SCHOLAR_OWL_ONTOLOGY_IRI)
    }

    fn tool_name_map(&self) -> &'static [(&'static str, u32)] {
        TOOL_NAME_MAP
    }

    fn declared_capabilities(&self) -> &'static [&'static str] {
        SCHOLAR_DECLARED_CAPABILITIES
    }

    fn records_financial_data(&self) -> bool {
        false
    }

    fn mcp_tool_packs(&self) -> &'static [McpToolPack] {
        &[McpToolPack::Scholar]
    }

    fn xapi_statement_validator(&self) -> Option<StatementValidator> {
        Some(validate_scholar_profile)
    }

    fn seed_agent_registry(&self) -> Vec<AgentRegistryRecord> {
        seed_default_agents()
    }

    fn xapi_verbs(&self) -> Vec<serde_json::Value> {
        SCHOLAR_VERBS
            .iter()
            .map(|v| {
                serde_json::json!({
                    "verb_id": v.verb_id,
                    "iri": v.iri,
                    "label": v.label,
                    "verb_bit": v.verb_bit
                })
            })
            .collect()
    }
}

struct StubProfile {
    id: ProfileId,
}

impl Profile for StubProfile {
    fn id(&self) -> ProfileId {
        self.id
    }

    fn addon_mask(&self) -> u32 {
        0
    }

    fn default_xapi_profile_iri(&self) -> Option<&'static str> {
        None
    }

    fn default_owl_ontology_iri(&self) -> Option<&'static str> {
        None
    }

    fn tool_name_map(&self) -> &'static [(&'static str, u32)] {
        &[]
    }

    fn declared_capabilities(&self) -> &'static [&'static str] {
        &[]
    }

    fn records_financial_data(&self) -> bool {
        false
    }

    fn mcp_tool_packs(&self) -> &'static [McpToolPack] {
        &[]
    }

    fn xapi_statement_validator(&self) -> Option<StatementValidator> {
        None
    }

    fn seed_agent_registry(&self) -> Vec<AgentRegistryRecord> {
        Vec::new()
    }

    fn xapi_verbs(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }
}

static SCHOLAR: ScholarProfile = ScholarProfile;
static ADMIN_OFFICE: StubProfile = StubProfile {
    id: ProfileId(PROFILE_ID_ADMIN_OFFICE),
};
static BOOKKEEPING: StubProfile = StubProfile {
    id: ProfileId(PROFILE_ID_BOOKKEEPING),
};
static MAINTENANCE: StubProfile = StubProfile {
    id: ProfileId(PROFILE_ID_MAINTENANCE),
};
static RESELLER: StubProfile = StubProfile {
    id: ProfileId(PROFILE_ID_RESELLER),
};

const CATALOG: &[&dyn Profile] = &[
    &SCHOLAR,
    &ADMIN_OFFICE,
    &BOOKKEEPING,
    &MAINTENANCE,
    &RESELLER,
];
