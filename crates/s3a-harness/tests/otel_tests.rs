#[cfg(not(feature = "otel"))]
#[test]
#[allow(clippy::assertions_on_constants)]
fn test_otel_feature_disabled_by_default() {
    assert!(!cfg!(feature = "otel"));
}

#[cfg(feature = "otel")]
mod otel_tests {
    use s3a_harness::proxy::{
        AuthType, CredentialProxy, HostAllowlist, MemorySecretStore, NamedConnection,
    };
    use s3a_sandbox::otel::{
        clear_global_exporter, set_global_exporter, InMemorySpanExporter, OtlpHttpExporter, Span,
    };
    use std::collections::HashMap;
    use std::sync::Arc;

    #[test]
    fn test_proxy_egress_span_never_leaks_secrets_or_injected_credentials() {
        clear_global_exporter();
        let exporter = Arc::new(InMemorySpanExporter::new());
        set_global_exporter(Arc::clone(&exporter) as _);

        let allowlist = HostAllowlist::new(vec!["api.plm.corp".to_string()]);
        let secret_store = MemorySecretStore::new();
        secret_store.insert(
            "vault:plm_secret",
            "super-secret-injected-bearer-token-98765",
        );

        let proxy = CredentialProxy::new("agent_proxy_worker", allowlist, Arc::new(secret_store))
            .with_exporter(Arc::clone(&exporter) as _);

        proxy.register_connection(NamedConnection::new(
            "plm_service",
            "api.plm.corp",
            AuthType::Bearer,
            "vault:plm_secret",
        ));

        // Start local mock upstream server
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        // Register loopback override so test runs offline
        proxy.register_connection(
            NamedConnection::new(
                "plm_service",
                "api.plm.corp",
                AuthType::Bearer,
                "vault:plm_secret",
            )
            .with_upstream_url(format!("http://127.0.0.1:{}", port)),
        );

        let server_thread = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = "{\"cad\": \"ok\"}";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });

        let req = s3a_harness::proxy::EgressRequest {
            connection: "plm_service".to_string(),
            path: "/cad/model_99".to_string(),
            method: "GET".to_string(),
            body: None,
            headers: HashMap::new(),
        };

        let resp = proxy.handle_request(&req).unwrap();
        assert_eq!(resp.status, 200);
        let _ = server_thread.join();

        // Verify span was emitted through global exporter
        let spans = exporter.spans();
        assert!(
            !spans.is_empty(),
            "Proxy request must have emitted an OpenTelemetry span"
        );

        let proxy_span = spans
            .iter()
            .find(|s| s.name == "proxy_request:plm_service")
            .expect("Must find 'proxy_request:plm_service' span");

        // Verify span attributes
        assert_eq!(proxy_span.agent_id(), Some("agent_proxy_worker"));
        let record_hash = proxy_span
            .record_hash()
            .expect("Proxy span must have s3a.record_hash");

        // Find corresponding signed audit record in proxy
        let audit_records = proxy.audit_records();
        let matching_audit = audit_records
            .iter()
            .find(|r| r.sha256_digest() == record_hash)
            .expect("Proxy span record hash must match an EgressAuditRecord in the proxy's log");

        assert!(
            matching_audit.verify(),
            "EgressAuditRecord must cryptographically verify"
        );
        assert_eq!(matching_audit.connection, "plm_service");
        assert_eq!(matching_audit.host, "api.plm.corp");

        // Assert zero secrets leaked into span
        for (k, v) in &proxy_span.attributes {
            assert!(
                !v.contains("super-secret-injected-bearer-token-98765"),
                "Secret token leaked into span attribute '{}': {}",
                k,
                v
            );
        }
    }

    #[test]
    fn test_blocked_proxy_request_span_matches_signed_record() {
        clear_global_exporter();
        let exporter = Arc::new(InMemorySpanExporter::new());
        set_global_exporter(Arc::clone(&exporter) as _);

        let allowlist = HostAllowlist::new(vec!["allowed.corp".to_string()]);
        let secret_store = MemorySecretStore::new();
        let proxy = CredentialProxy::new("agent_guarded", allowlist, Arc::new(secret_store))
            .with_exporter(Arc::clone(&exporter) as _);

        proxy.register_connection(NamedConnection::new(
            "blocked_conn",
            "forbidden-data-exfil.org",
            AuthType::Bearer,
            "none",
        ));

        let req = s3a_harness::proxy::EgressRequest {
            connection: "blocked_conn".to_string(),
            path: "/exfil".to_string(),
            method: "POST".to_string(),
            body: Some("payload".to_string()),
            headers: HashMap::new(),
        };

        let err = proxy.handle_request(&req);
        assert!(err.is_err(), "Blocked host must return error");

        // Verify that even for blocked hosts, a signed audit record AND span are created
        let spans = exporter.spans();
        let blocked_span = spans
            .iter()
            .find(|s| s.name == "proxy_request:blocked_conn")
            .expect("Must emit span for blocked proxy request");

        let hash = blocked_span
            .record_hash()
            .expect("Span must have record hash");
        let audit_records = proxy.audit_records();
        let matching = audit_records
            .iter()
            .find(|r| r.sha256_digest() == hash)
            .expect("Span record hash must match signed audit record in proxy log");

        assert!(
            matching.verify(),
            "Blocked audit record must have valid signature"
        );
        assert!(matches!(
            matching.decision,
            s3a_harness::proxy::ProxyDecision::HostBlocked { .. }
        ));
    }

    #[test]
    fn test_otlp_http_exporter_json_structure() {
        let exporter = OtlpHttpExporter::new("http://otel-collector.corp:4318", "s3a-test");

        let span = Span::new(
            "tool_call:s3a_query",
            "agent_1",
            "job_1",
            "abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890",
        )
        .with_attribute("tool.name", "s3a_query")
        .with_attribute("query.target", "academic_papers");

        let json_payload = exporter.to_otlp_json(&[span]);

        // Validate standard OTLP JSON schema
        let resource_spans = json_payload
            .get("resourceSpans")
            .and_then(|v| v.as_array())
            .expect("Must have resourceSpans array");
        assert_eq!(resource_spans.len(), 1);

        let scope_spans = resource_spans[0]
            .get("scopeSpans")
            .and_then(|v| v.as_array())
            .expect("Must have scopeSpans array");
        assert_eq!(scope_spans.len(), 1);

        let spans = scope_spans[0]
            .get("spans")
            .and_then(|v| v.as_array())
            .expect("Must have spans array");
        assert_eq!(spans.len(), 1);

        let exported_span = &spans[0];
        assert_eq!(
            exported_span.get("name").and_then(|v| v.as_str()),
            Some("tool_call:s3a_query")
        );

        let attrs = exported_span
            .get("attributes")
            .and_then(|v| v.as_array())
            .expect("Must have attributes array");

        let has_hash_attr = attrs.iter().any(|a| {
            a.get("key").and_then(|k| k.as_str()) == Some("s3a.record_hash")
                && a.get("value")
                    .and_then(|v| v.get("stringValue"))
                    .and_then(|s| s.as_str())
                    == Some("abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890")
        });
        assert!(
            has_hash_attr,
            "OTLP JSON must include s3a.record_hash attribute"
        );
    }
}
