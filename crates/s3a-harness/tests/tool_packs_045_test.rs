//! Prompt 045 acceptance tests: the external literature lookups (OpenAlex,
//! Crossref, Retraction Watch) are registered only for the scholar profile.
//! The core runtime tools are registered for every profile. The tool
//! registry and the agent runtime take the profile explicitly; there is no
//! default registry.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/tool_packs_045_test.rs`.

use std::collections::BTreeSet;
use std::sync::Arc;

use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, AgentRuntime, LocalStore, MockModel, Profile,
    Sandbox, Store, ToolRegistry, PROFILE_ID_SCHOLAR,
};
use tempfile::tempdir;

/// Runtime tools every profile gets.
const CORE_RUNTIME_TOOLS: [&str; 7] = [
    "s3a_query",
    "s3a_write",
    "preflight_check",
    "sandbox_build",
    "render_step_preview",
    "extract_pdf_text",
    "sandbox_job",
];

/// Runtime tools only the scholar profile gets.
const SCHOLAR_RUNTIME_TOOLS: [&str; 3] = [
    "openalex_lookup",
    "crossref_lookup",
    "retraction_watch_check",
];

fn scholar() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).expect("scholar"))
}

fn non_scholar_profiles() -> Vec<&'static dyn Profile> {
    let v: Vec<&'static dyn Profile> = known_profile_ids()
        .iter()
        .map(|id| profile_for(*id))
        .filter(|p| p.id().as_str() != PROFILE_ID_SCHOLAR)
        .collect();
    assert!(!v.is_empty());
    v
}

fn names(reg: &ToolRegistry) -> BTreeSet<String> {
    reg.list_tools(None).into_iter().map(|t| t.name).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn config() -> s3a_harness::AgentConfig {
    s3a_harness::AgentConfig {
        id: "agent_045".to_string(),
        name: "Agent 045".to_string(),
        system_prompt: "test".to_string(),
        model: "mock".to_string(),
        escalation_model: None,
        limits: s3a_harness::RunLimits::default(),
        thresholds: s3a_harness::DecisionThresholds::default(),
        safe_defaults: s3a_harness::SafeDefaults::default(),
        allowed_tools: Vec::new(),
        require_grant: false,
        network: Default::default(),
    }
}

#[test]
fn case1_scholar_registry_has_core_and_literature_tools() {
    let reg = ToolRegistry::for_profile(scholar());
    let mut want = set(&CORE_RUNTIME_TOOLS);
    want.extend(set(&SCHOLAR_RUNTIME_TOOLS));
    assert_eq!(names(&reg), want);
    for t in SCHOLAR_RUNTIME_TOOLS
        .iter()
        .chain(CORE_RUNTIME_TOOLS.iter())
    {
        assert!(reg.side_effects(t).is_some(), "scholar: {t} undeclared");
    }
}

#[test]
fn case2_non_scholar_registry_has_core_tools_only() {
    for p in non_scholar_profiles() {
        let reg = ToolRegistry::for_profile(p);
        assert_eq!(names(&reg), set(&CORE_RUNTIME_TOOLS), "{}", p.id().as_str());
        for t in SCHOLAR_RUNTIME_TOOLS {
            assert!(
                reg.side_effects(t).is_none(),
                "{}: {t} must not be registered",
                p.id().as_str()
            );
        }
    }
}

#[test]
fn case3_runtime_tools_follow_the_profile_it_is_given() {
    let dir = tempdir().unwrap();
    let build = |p: &'static dyn Profile, tag: &str| {
        let root = dir.path().join(tag);
        let sandbox = Sandbox::new(&root, false).unwrap();
        let store: Arc<dyn Store> = Arc::new(LocalStore::new(root.join("rt.s3a"), false, p));
        AgentRuntime::new(
            config(),
            Arc::new(MockModel::new("mock-model")),
            None,
            store,
            sandbox,
            p,
        )
    };
    let rs = build(scholar(), "scholar");
    let mut want = set(&CORE_RUNTIME_TOOLS);
    want.extend(set(&SCHOLAR_RUNTIME_TOOLS));
    assert_eq!(names(&rs.tools), want);
    for p in non_scholar_profiles() {
        let r = build(p, p.id().as_str());
        assert_eq!(
            names(&r.tools),
            set(&CORE_RUNTIME_TOOLS),
            "{}",
            p.id().as_str()
        );
    }
}
