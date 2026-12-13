use s3a_core::ADDON_EDU;
use s3a_harness::agent_charter::TOOL_NAME_MAP;
use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, ProfileError, ProfileId,
    PROFILE_ID_ADMIN_OFFICE, PROFILE_ID_BOOKKEEPING, PROFILE_ID_MAINTENANCE, PROFILE_ID_RESELLER,
    PROFILE_ID_SCHOLAR, SCHOLAR_DECLARED_CAPABILITIES,
};
use s3a_pack_scholar::records::{
    TOOL_CREDENTIAL_EXPORT, TOOL_CROSSREF_QUERY, TOOL_EXPORT_SNAPSHOT, TOOL_EXTRACT_CLAIMS,
    TOOL_MUTATE_GRAPH, TOOL_OPENALEX_QUERY, TOOL_PUBLISH, TOOL_READ_FILE, TOOL_SYNTHESIZE_EVIDENCE,
    TOOL_TA_SUPERVISOR_CALL,
};
use s3a_pack_scholar::xapi::{SCHOLAR_OWL_ONTOLOGY_IRI, SCHOLAR_XAPI_PROFILE_IRI};

const EXPECTED_IDS: &[&str] = &[
    "scholar",
    "admin_office",
    "bookkeeping",
    "maintenance",
    "reseller",
];

fn assert_id_const(profile_const: &str, expected: &str) {
    assert_eq!(profile_const, expected);
}

#[test]
fn case1_catalog_has_exactly_the_five_declared_ids() {
    assert_id_const(PROFILE_ID_SCHOLAR, "scholar");
    assert_id_const(PROFILE_ID_ADMIN_OFFICE, "admin_office");
    assert_id_const(PROFILE_ID_BOOKKEEPING, "bookkeeping");
    assert_id_const(PROFILE_ID_MAINTENANCE, "maintenance");
    assert_id_const(PROFILE_ID_RESELLER, "reseller");

    let ids = known_profile_ids();
    assert_eq!(
        ids.len(),
        5,
        "catalog must contain exactly the five declared profiles"
    );
    let got: Vec<&str> = ids.iter().map(ProfileId::as_str).collect();
    assert_eq!(got, EXPECTED_IDS);

    for expected in EXPECTED_IDS {
        let id = parse_profile_id(Some(expected)).expect("declared id must parse");
        assert_eq!(id.as_str(), *expected);
        let profile = profile_for(id);
        assert_eq!(profile.id().as_str(), *expected);
        assert_eq!(profile.id(), id);
    }
}

#[test]
fn case2_scholar_impl_matches_today_s_pack_and_charter_constants() {
    let id = parse_profile_id(Some("scholar")).unwrap();
    let scholar = profile_for(id);

    assert_eq!(scholar.addon_mask(), ADDON_EDU);
    assert_eq!(
        scholar.default_xapi_profile_iri(),
        Some(SCHOLAR_XAPI_PROFILE_IRI)
    );
    assert_eq!(
        scholar.default_owl_ontology_iri(),
        Some(SCHOLAR_OWL_ONTOLOGY_IRI)
    );
    assert_eq!(
        scholar.default_xapi_profile_iri(),
        Some("https://ashecribb.dev/xapi/profiles/scholar-explorer/v1")
    );
    assert_eq!(
        scholar.default_owl_ontology_iri(),
        Some("https://ashecribb.dev/ontologies/scholar/v1")
    );

    let map = scholar.tool_name_map();
    assert_eq!(
        map, TOOL_NAME_MAP,
        "scholar tool map must be identical to agent_charter::TOOL_NAME_MAP"
    );
    let expected_tools: &[(&str, u32)] = &[
        ("read_file", TOOL_READ_FILE),
        ("openalex_query", TOOL_OPENALEX_QUERY),
        ("extract_claims", TOOL_EXTRACT_CLAIMS),
        ("synthesize_evidence", TOOL_SYNTHESIZE_EVIDENCE),
        ("crossref_query", TOOL_CROSSREF_QUERY),
        ("export_snapshot", TOOL_EXPORT_SNAPSHOT),
        ("ta_supervisor_call", TOOL_TA_SUPERVISOR_CALL),
        ("mutate_graph", TOOL_MUTATE_GRAPH),
        ("publish", TOOL_PUBLISH),
        ("credential_export", TOOL_CREDENTIAL_EXPORT),
    ];
    assert_eq!(map, expected_tools);

    assert_eq!(
        scholar.declared_capabilities(),
        SCHOLAR_DECLARED_CAPABILITIES
    );
    assert_eq!(
        scholar.declared_capabilities(),
        &[
            "literature_corpus",
            "scholar_xapi_profile",
            "srs_snapshot",
            "citation_fingerprint",
        ]
    );
    assert!(
        !scholar.declared_capabilities().is_empty(),
        "scholar must declare the existing-pack capabilities listed in the prompt"
    );
    assert!(!scholar.records_financial_data());
}

#[test]
fn case3_stubs_are_empty_and_record_nothing_financial() {
    for name in ["admin_office", "bookkeeping", "maintenance", "reseller"] {
        let profile = profile_for(parse_profile_id(Some(name)).unwrap());
        assert_eq!(profile.addon_mask(), 0, "{name} addon_mask must be 0");
        assert_eq!(
            profile.default_xapi_profile_iri(),
            None,
            "{name} must not carry a default xAPI IRI"
        );
        assert_eq!(
            profile.default_owl_ontology_iri(),
            None,
            "{name} must not carry a default OWL IRI"
        );
        assert!(
            profile.tool_name_map().is_empty(),
            "{name} tool map must be empty; stubs have no invented tools"
        );
        assert!(
            profile.declared_capabilities().is_empty(),
            "{name} declared capabilities must be empty"
        );
        assert!(
            !profile.records_financial_data(),
            "{name} must not record financial data"
        );

        let scholar_iri = SCHOLAR_XAPI_PROFILE_IRI;
        assert_ne!(
            profile.default_xapi_profile_iri(),
            Some(scholar_iri),
            "{name} must not fall back to the scholar xAPI IRI"
        );
        for (tool_name, _) in TOOL_NAME_MAP {
            assert!(
                !profile.tool_name_map().iter().any(|(n, _)| n == tool_name),
                "{name} must not include scholar tool {tool_name}"
            );
        }
    }

    let books = profile_for(parse_profile_id(Some("bookkeeping")).unwrap());
    assert!(
        !books.records_financial_data(),
        "bookkeeping stub records nothing financial beyond declared intent, and this prompt declares no financial capability"
    );
    assert!(books.declared_capabilities().is_empty());
}

#[test]
fn case4_missing_profile_is_an_error_with_no_fallback() {
    for raw in [None, Some(""), Some("   "), Some("\t"), Some("\n")] {
        let err = parse_profile_id(raw).expect_err(&format!("expected Missing for {raw:?}"));
        assert_eq!(
            err,
            ProfileError::Missing,
            "missing/blank input must be Missing, not a default profile; got {err:?} for {raw:?}"
        );
        assert!(
            !matches!(err, ProfileError::Unknown { .. }),
            "blank input is Missing, not Unknown"
        );
    }
}

#[test]
fn case5_unknown_or_aliased_names_are_rejected() {
    let rejected = [
        "Scholar",
        "SCHOLAR",
        "scholar ",
        " scholar",
        "default",
        "edu",
        "research",
        "scholor",
        "office",
        "admin",
        "admin-office",
        "finance",
        "book-keeping",
    ];
    for raw in rejected {
        let err = parse_profile_id(Some(raw)).expect_err(&format!("expected Unknown for {raw:?}"));
        match err {
            ProfileError::Unknown { got } => {
                assert_eq!(got, raw, "Unknown.got must be the original input");
            }
            other => panic!("expected ProfileError::Unknown for {raw:?}, got {other:?}"),
        }
    }
}

#[test]
fn case6_different_ids_are_distinct_no_scholar_leak_into_stubs() {
    let scholar = profile_for(parse_profile_id(Some("scholar")).unwrap());
    let office = profile_for(parse_profile_id(Some("admin_office")).unwrap());
    assert_ne!(scholar.id(), office.id());
    assert_ne!(scholar.id().as_str(), office.id().as_str());
    assert_ne!(scholar.addon_mask(), office.addon_mask());
    assert!(office.default_xapi_profile_iri().is_none());
    assert!(office.default_owl_ontology_iri().is_none());

    let scholar_iri = scholar
        .default_xapi_profile_iri()
        .expect("scholar must have an xAPI IRI");
    for name in ["admin_office", "bookkeeping", "maintenance", "reseller"] {
        let p = profile_for(parse_profile_id(Some(name)).unwrap());
        assert_ne!(p.default_xapi_profile_iri(), Some(scholar_iri));
        assert_ne!(
            p.default_owl_ontology_iri(),
            scholar.default_owl_ontology_iri()
        );
        assert!(p.declared_capabilities().is_empty());
    }
}
