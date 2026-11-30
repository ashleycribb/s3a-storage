#![cfg_attr(not(feature = "std"), no_std)]

//! Domain-neutral Tile 18 `AgentRegistryRecord` (64-byte POD).
//!
//! This type used to live in `s3a-pack-scholar`, then briefly in `s3a-core`
//! (prompt 027). It lives in this crate so `s3a-core` can stay database-only
//! and both `s3a-harness` and `s3a-pack-scholar` can depend on it without a
//! cycle. The wire layout, field offsets, and `TOOL_*` bit values are
//! unchanged (`current_layout_version` stays 1). `s3a-pack-scholar` re-exports
//! these items for compatibility.
//!
//! The tile 18 descriptor is registered by [`register_types`] / [`ensure_registered`],
//! not by `s3a-core::register_standard_pack_types`.

use bytemuck::{Pod, Zeroable};
use s3a_core::registry::{
    RegistryError, TileLifecycle, TileTypeDescriptor, TileTypeFlags, TileTypeRegistry,
};

/// Hyper-Tile 18: Task Agent Registry (`AgentRegistryRecord`, 64 bytes).
/// Formerly owned by the Scholar pack, then by s3a-core; now this crate.
pub const TILE_TYPE_AGENT_REGISTRY: u32 = 18;

// Tool bitmask flags for AgentRegistryRecord.allowed_tool_mask and denied_tool_mask
pub const TOOL_READ_FILE: u32 = 1 << 0;
pub const TOOL_OPENALEX_QUERY: u32 = 1 << 1;
pub const TOOL_EXTRACT_CLAIMS: u32 = 1 << 2;
pub const TOOL_SYNTHESIZE_EVIDENCE: u32 = 1 << 3;
pub const TOOL_CROSSREF_QUERY: u32 = 1 << 4;
pub const TOOL_EXPORT_SNAPSHOT: u32 = 1 << 5;
pub const TOOL_TA_SUPERVISOR_CALL: u32 = 1 << 6;
pub const TOOL_MUTATE_GRAPH: u32 = 1 << 7;
pub const TOOL_PUBLISH: u32 = 1 << 16;
pub const TOOL_CREDENTIAL_EXPORT: u32 = 1 << 17;

// Agent kinds
pub const AGENT_KIND_ORCHESTRATOR: u16 = 1;
pub const AGENT_KIND_VERIFIER: u16 = 2;
pub const AGENT_KIND_CUSTODIAN: u16 = 3;
pub const AGENT_KIND_REVIEW_COORDINATOR: u16 = 4;
pub const AGENT_KIND_CITATION_GENERATOR: u16 = 5;

// Agent flags
pub const AGENT_FLAG_ACTIVE: u16 = 1 << 0;
pub const AGENT_FLAG_REQUIRES_HUMAN_GATE: u16 = 1 << 1;
pub const AGENT_FLAG_DISABLED: u16 = 1 << 2;

/// Hard denial error returned when an agent violates its allowlists or operational bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentDenied {
    AgentDisabled,
    ToolExplicitlyDenied { tool_bit: u32 },
    ToolNotAllowlisted { tool_bit: u32 },
    VerbNotAllowlisted { verb_bit: u32 },
    RequiresHumanGate,
    CorruptionDetected,
}

impl core::fmt::Display for AgentDenied {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AgentDenied::AgentDisabled => write!(f, "Agent is disabled in registry"),
            AgentDenied::ToolExplicitlyDenied { tool_bit } => {
                write!(f, "Tool bit 0x{:08X} is explicitly denied", tool_bit)
            }
            AgentDenied::ToolNotAllowlisted { tool_bit } => {
                write!(f, "Tool bit 0x{:08X} is not in allowed_tool_mask", tool_bit)
            }
            AgentDenied::VerbNotAllowlisted { verb_bit } => {
                write!(f, "Verb bit 0x{:08X} is not in allowed_verb_mask", verb_bit)
            }
            AgentDenied::RequiresHumanGate => {
                write!(f, "Agent action requires human/TA gate approval")
            }
            AgentDenied::CorruptionDetected => write!(
                f,
                "Corruption detected: redundant safety fields mismatch (possible bit flip)"
            ),
        }
    }
}

/// AGENT REGISTRY RECORD (64 bytes, 8-byte aligned).
/// Wire-stable specification bounding task agents by xAPI profile IRI, OWL ontology IRI, and tool/verb allowlists.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq, Default)]
pub struct AgentRegistryRecord {
    pub agent_id: u64, // 64-bit stable hash of agent slug (e.g. FNV-1a of "claim-checker") (offset 0..8)
    pub xapi_profile_iri_hash: u64, // 64-bit hash of bound xAPI Profile IRI (offset 8..16)
    pub owl_ontology_iri_hash: u64, // 64-bit hash of bound OWL Ontology IRI (offset 16..24)
    pub allowed_verb_mask: u32, // Bitmask of permitted verbs (offset 24..28)
    pub allowed_tool_mask: u32, // Bitmask of permitted tools (offset 28..32)
    pub denied_tool_mask: u32, // Hard denials (e.g. publish, credential_export) (offset 32..36)
    pub agent_kind: u16, // 1=orchestrator, 2=verifier, 3=custodian, 4=review_coord, 5=citation (offset 36..38)
    pub flags: u16, // Bit 0: ACTIVE, Bit 1: REQUIRES_HUMAN_GATE, Bit 2: DISABLED (offset 38..40)
    pub version: u64, // Packed semver (major.minor.patch) or build id (offset 40..48)
    pub _reserved: [u8; 16], // Must be zero (offset 48..64)
}

impl AgentRegistryRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        agent_id: u64,
        xapi_profile_iri_hash: u64,
        owl_ontology_iri_hash: u64,
        allowed_verb_mask: u32,
        allowed_tool_mask: u32,
        denied_tool_mask: u32,
        agent_kind: u16,
        flags: u16,
        version: u64,
    ) -> Self {
        let mut rec = Self {
            agent_id,
            xapi_profile_iri_hash,
            owl_ontology_iri_hash,
            allowed_verb_mask,
            allowed_tool_mask,
            denied_tool_mask,
            agent_kind,
            flags,
            version,
            _reserved: [0u8; 16],
        };
        rec.sync_inverted_fields();
        rec
    }

    /// Creates an unstamped legacy v1 record with all-zero reserved bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn new_legacy_unstamped(
        agent_id: u64,
        xapi_profile_iri_hash: u64,
        owl_ontology_iri_hash: u64,
        allowed_verb_mask: u32,
        allowed_tool_mask: u32,
        denied_tool_mask: u32,
        agent_kind: u16,
        flags: u16,
        version: u64,
    ) -> Self {
        Self {
            agent_id,
            xapi_profile_iri_hash,
            owl_ontology_iri_hash,
            allowed_verb_mask,
            allowed_tool_mask,
            denied_tool_mask,
            agent_kind,
            flags,
            version,
            _reserved: [0u8; 16],
        }
    }

    /// Detects if this record is an unstamped legacy v1 record (all 16 reserved bytes are zero).
    pub fn is_legacy_unstamped(&self) -> bool {
        self._reserved == [0u8; 16]
    }

    /// Stores redundant bitwise-inverted copies of safety-critical fields (denied_tool_mask and flags)
    /// in reserved bytes to guarantee single-bit flip detection.
    pub fn sync_inverted_fields(&mut self) {
        self._reserved[0..4].copy_from_slice(&(!self.denied_tool_mask).to_le_bytes());
        self._reserved[4..6].copy_from_slice(&(!self.flags).to_le_bytes());
    }

    pub fn denied_tool_mask_inv(&self) -> u32 {
        u32::from_le_bytes(self._reserved[0..4].try_into().unwrap())
    }

    pub fn flags_inv(&self) -> u16 {
        u16::from_le_bytes(self._reserved[4..6].try_into().unwrap())
    }

    /// Static capability verification bounding agent actions (tools and verbs).
    /// Never warns; returns Err(AgentDenied) on any violation.
    ///
    /// Note: To simultaneously enforce both static allowlists and dynamic human-in-the-loop
    /// supervisory gating for agents with AGENT_FLAG_REQUIRES_HUMAN_GATE, call `assert_allows_gated`.
    pub fn assert_allows(
        &self,
        verb_bit: Option<u32>,
        tool_bit: Option<u32>,
    ) -> Result<(), AgentDenied> {
        self.assert_allows_gated(verb_bit, tool_bit, true)
    }

    /// Complete bounding verification enforcing both static allowlists/denials
    /// AND mandatory human supervisory clearance (AGENT_FLAG_REQUIRES_HUMAN_GATE).
    ///
    /// If the agent has `AGENT_FLAG_REQUIRES_HUMAN_GATE` and `is_human_cleared` is false,
    /// returns `Err(AgentDenied::RequiresHumanGate)`.
    pub fn assert_allows_gated(
        &self,
        verb_bit: Option<u32>,
        tool_bit: Option<u32>,
        is_human_cleared: bool,
    ) -> Result<(), AgentDenied> {
        // Redundant bit-flip safety check on denied_tool_mask and flags:
        // If _reserved is all zeroes, treat as an unstamped legacy v1 record and skip inverted checks.
        // Otherwise, verify that inverted copies match; on mismatch return AgentDenied::CorruptionDetected.
        if !self.is_legacy_unstamped() {
            let inv_denied = self.denied_tool_mask_inv();
            if inv_denied != !self.denied_tool_mask {
                return Err(AgentDenied::CorruptionDetected);
            }

            let inv_flags = self.flags_inv();
            if inv_flags != !self.flags {
                return Err(AgentDenied::CorruptionDetected);
            }
        }

        if (self.flags & AGENT_FLAG_DISABLED) != 0 {
            return Err(AgentDenied::AgentDisabled);
        }

        if self.requires_human_gate() && !is_human_cleared {
            return Err(AgentDenied::RequiresHumanGate);
        }

        if let Some(t) = tool_bit {
            if (self.denied_tool_mask & t) != 0 {
                return Err(AgentDenied::ToolExplicitlyDenied { tool_bit: t });
            }
            if (self.allowed_tool_mask & t) != t {
                return Err(AgentDenied::ToolNotAllowlisted { tool_bit: t });
            }
        }

        if let Some(v) = verb_bit {
            if (self.allowed_verb_mask & v) != v {
                return Err(AgentDenied::VerbNotAllowlisted { verb_bit: v });
            }
        }

        Ok(())
    }

    pub fn is_active(&self) -> bool {
        if !self.is_legacy_unstamped() {
            let inv_flags = self.flags_inv();
            if inv_flags != !self.flags {
                return false;
            }
        }
        (self.flags & AGENT_FLAG_ACTIVE) != 0 && (self.flags & AGENT_FLAG_DISABLED) == 0
    }

    pub fn requires_human_gate(&self) -> bool {
        if !self.is_legacy_unstamped() {
            let inv_flags = self.flags_inv();
            if inv_flags != !self.flags {
                return true; // Fail closed if corrupted
            }
        }
        (self.flags & AGENT_FLAG_REQUIRES_HUMAN_GATE) != 0
    }
}

/// Tile 18 descriptor: 64-byte POD, layout version 1, no required addon.
/// `owner_pack` is this crate, not `"core"` and not `"Scholar Pack"`.
pub const AGENT_REGISTRY_DESCRIPTOR: TileTypeDescriptor = TileTypeDescriptor {
    tile_type: TILE_TYPE_AGENT_REGISTRY,
    name: "agent_registry",
    owner_pack: "s3a-agent-registry",
    lifecycle: TileLifecycle::Active,
    required_addon: None,
    record_size: 64,
    current_layout_version: 1,
    min_supported_layout_version: 1,
    flags: TileTypeFlags::from_bits_truncate(
        TileTypeFlags::FIXED_POD.bits() | TileTypeFlags::COPY_THROUGH_COMPACT.bits(),
    ),
};

/// Registers the Tile 18 descriptor into `reg`. Identical re-registration is a no-op.
pub fn register_types(reg: &mut TileTypeRegistry) -> Result<(), RegistryError> {
    reg.register(AGENT_REGISTRY_DESCRIPTOR.clone())
}

/// Installs the Tile 18 descriptor into the process-wide global registry.
/// Safe to call repeatedly. No-op on `no_std` (there is no global registry).
#[cfg(feature = "std")]
pub fn ensure_registered() {
    s3a_core::registry::with_global_registry_mut(|reg| {
        let _ = register_types(reg);
    });
}

#[cfg(not(feature = "std"))]
pub fn ensure_registered() {}

/// Auto-register tile 18 into the process-wide registry when this crate is
/// linked. Existing tests and readers open Tile 18 files against
/// `global_registry()`, which is initialized with `with_standard_types()` and
/// (after this extraction) no longer includes tile 18. Without this hook,
/// every such test would need a one-line `ensure_registered()` call.
/// Explicit calls in harness and `s3a-pack-scholar::register_pack_types` are
/// belt and suspenders in case the init-array entry is stripped from a
/// given linkage.
///
/// Implemented without the `ctor` crate so the workspace stays offline-buildable.
#[cfg(feature = "std")]
#[used]
#[cfg_attr(target_os = "linux", link_section = ".init_array")]
#[cfg_attr(target_os = "windows", link_section = ".CRT$XCU")]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
static AUTO_REGISTER_TILE_18: extern "C" fn() = {
    extern "C" fn init() {
        ensure_registered();
    }
    init
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_tool_bits_are_frozen() {
        assert_eq!(core::mem::size_of::<AgentRegistryRecord>(), 64);
        assert_eq!(core::mem::align_of::<AgentRegistryRecord>(), 8);
        assert_eq!(core::mem::offset_of!(AgentRegistryRecord, agent_id), 0);
        assert_eq!(
            core::mem::offset_of!(AgentRegistryRecord, xapi_profile_iri_hash),
            8
        );
        assert_eq!(
            core::mem::offset_of!(AgentRegistryRecord, owl_ontology_iri_hash),
            16
        );
        assert_eq!(
            core::mem::offset_of!(AgentRegistryRecord, allowed_verb_mask),
            24
        );
        assert_eq!(
            core::mem::offset_of!(AgentRegistryRecord, allowed_tool_mask),
            28
        );
        assert_eq!(
            core::mem::offset_of!(AgentRegistryRecord, denied_tool_mask),
            32
        );
        assert_eq!(core::mem::offset_of!(AgentRegistryRecord, agent_kind), 36);
        assert_eq!(core::mem::offset_of!(AgentRegistryRecord, flags), 38);
        assert_eq!(core::mem::offset_of!(AgentRegistryRecord, version), 40);
        assert_eq!(core::mem::offset_of!(AgentRegistryRecord, _reserved), 48);

        assert_eq!(TOOL_READ_FILE, 1 << 0);
        assert_eq!(TOOL_OPENALEX_QUERY, 1 << 1);
        assert_eq!(TOOL_EXTRACT_CLAIMS, 1 << 2);
        assert_eq!(TOOL_SYNTHESIZE_EVIDENCE, 1 << 3);
        assert_eq!(TOOL_CROSSREF_QUERY, 1 << 4);
        assert_eq!(TOOL_EXPORT_SNAPSHOT, 1 << 5);
        assert_eq!(TOOL_TA_SUPERVISOR_CALL, 1 << 6);
        assert_eq!(TOOL_MUTATE_GRAPH, 1 << 7);
        assert_eq!(TOOL_PUBLISH, 1 << 16);
        assert_eq!(TOOL_CREDENTIAL_EXPORT, 1 << 17);
        assert_eq!(TILE_TYPE_AGENT_REGISTRY, 18);
        assert_eq!(AGENT_REGISTRY_DESCRIPTOR.record_size, 64);
        assert_eq!(AGENT_REGISTRY_DESCRIPTOR.current_layout_version, 1);
        assert_eq!(AGENT_REGISTRY_DESCRIPTOR.required_addon, None);
        assert_eq!(AGENT_REGISTRY_DESCRIPTOR.owner_pack, "s3a-agent-registry");
    }

    #[test]
    fn register_types_installs_tile_18_without_addon() {
        let mut reg = TileTypeRegistry::with_standard_types();
        assert!(reg.get(18).is_none());
        register_types(&mut reg).expect("register tile 18");
        let desc = reg.get(18).expect("tile 18 registered");
        assert_eq!(desc.tile_type, 18);
        assert_eq!(desc.name, "agent_registry");
        assert_eq!(desc.owner_pack, "s3a-agent-registry");
        assert_eq!(desc.required_addon, None);
        assert_eq!(desc.record_size, 64);
        assert_eq!(desc.current_layout_version, 1);
        assert_eq!(desc.min_supported_layout_version, 1);
        // Idempotent.
        register_types(&mut reg).expect("identical re-register is a no-op");
    }
}
