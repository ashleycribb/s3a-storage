//! Native Model Context Protocol (MCP) Dispatcher for S3A Autonomous Harness.
//! Conforms strictly to MCP 2024-11-05 specification and JSON-RPC 2.0.
//! Provides core record viewer and supervisory human-in-the-loop gate tools,
//! plus profile-gated domain tool packs.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use s3a_engine::MmapReader;

use crate::agent::ResearchLoopEngine;
use crate::profile::{McpToolPack, Profile};
use crate::sandbox::Sandbox;
use crate::store::{LocalStore, Store};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

// =============================================================================
// Tool Input Schemas (Generated directly from Rust structs)
// =============================================================================

pub trait ToolSchema {
    fn tool_name() -> &'static str;
    fn description() -> &'static str;
    fn input_schema() -> Value;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestHumanGateArgs {
    pub action_type: String,
    pub reason: String,
    #[serde(default)]
    pub details: Option<Value>,
}

impl ToolSchema for RequestHumanGateArgs {
    fn tool_name() -> &'static str {
        "request_human_gate"
    }
    fn description() -> &'static str {
        "Request human supervisor gate approval for a critical action (returns pending; agent must wait)"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "action_type": { "type": "string", "description": "Type of action requiring approval" },
                "reason": { "type": "string", "description": "Reason human gate is needed" },
                "details": { "type": "object", "description": "Optional action payload details" }
            },
            "required": ["action_type", "reason"]
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerOpenArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
}

impl ToolSchema for ViewerOpenArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_open"
    }
    fn description() -> &'static str {
        "Open an S3A archive in the MCP Record Viewer, auto-detect domain view pack, and return full structured state"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" }
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerGetTreeArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
}

impl ToolSchema for ViewerGetTreeArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_get_tree"
    }
    fn description() -> &'static str {
        "Get hierarchical record navigation tree for an S3A archive"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" }
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerGetPropertiesArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
    pub node_id: String,
}

impl ToolSchema for ViewerGetPropertiesArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_get_properties"
    }
    fn description() -> &'static str {
        "Get item metadata, domain properties, and advanced developer diagnostics for a tree node"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" },
                "node_id": { "type": "string", "description": "Tree node identifier" }
            },
            "required": ["node_id"]
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerGetPreviewArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
    pub node_id: String,
}

impl ToolSchema for ViewerGetPreviewArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_get_preview"
    }
    fn description() -> &'static str {
        "Get document preview (PDF text, SVG image, or formatted text) for a tree node"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" },
                "node_id": { "type": "string", "description": "Tree node identifier" }
            },
            "required": ["node_id"]
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerGetHistoryArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
}

impl ToolSchema for ViewerGetHistoryArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_get_history"
    }
    fn description() -> &'static str {
        "Get version control commit history and branch timeline from s3a-vcs"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" }
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerGetApprovalStatusArgs {
    #[serde(default, alias = "file_path", alias = "path")]
    pub file: Option<String>,
}

impl ToolSchema for ViewerGetApprovalStatusArgs {
    fn tool_name() -> &'static str {
        "s3a_viewer_get_approval_status"
    }
    fn description() -> &'static str {
        "Get cryptographic signature, SHA-256 fingerprint, and human approval status"
    }
    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Optional path to .s3a archive" }
            }
        })
    }
}

// =============================================================================
// MCP Dispatcher Implementation
// =============================================================================

pub struct S3AMcpDispatcher {
    pub(crate) sandbox: Sandbox,
    pub(crate) store: Arc<dyn Store>,
    pub(crate) loop_engine: Arc<ResearchLoopEngine>,
    pub(crate) project_uuid: [u64; 2],
    pub(crate) session_uuid: [u64; 2],
    negotiated_version: RwLock<String>,
    agent_id: u64,
    gate: Arc<crate::enforcement::EnforcementGate>,
    profile: &'static dyn Profile,
}

impl S3AMcpDispatcher {
    pub fn new(
        sandbox: Sandbox,
        store: Arc<dyn Store>,
        project_uuid: [u64; 2],
        session_uuid: [u64; 2],
        agent_id: u64,
        profile: &'static dyn Profile,
    ) -> Self {
        let loop_engine = Arc::new(ResearchLoopEngine::new(session_uuid, agent_id));
        Self {
            sandbox,
            store,
            loop_engine,
            project_uuid,
            session_uuid,
            negotiated_version: RwLock::new(MCP_PROTOCOL_VERSION.to_string()),
            agent_id,
            gate: Arc::new(crate::enforcement::EnforcementGate::new()),
            profile,
        }
    }

    /// Share an enforcement gate (e.g. the tool registry's) with this dispatcher.
    pub fn with_enforcement_gate(mut self, gate: Arc<crate::enforcement::EnforcementGate>) -> Self {
        self.gate = gate;
        self
    }

    /// The enforcement gate checked on every `tools/call`.
    pub fn enforcement_gate(&self) -> Arc<crate::enforcement::EnforcementGate> {
        self.gate.clone()
    }

    /// Constructor for quick dispatch or testing with an explicit profile.
    pub fn handle_request(
        json_str: &str,
        default_db: &str,
        profile: &'static dyn Profile,
    ) -> Option<String> {
        let db_path = PathBuf::from(default_db);
        let root = db_path.parent().unwrap_or(&db_path).to_path_buf();
        let root = if root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            root
        };

        let sandbox = Sandbox::new(&root, false)
            .unwrap_or_else(|_| Sandbox::new(std::env::temp_dir(), false).unwrap());

        let store: Arc<dyn Store> = Arc::new(LocalStore::new(default_db, false));
        let p_uuid = crate::generate_uuid_v7_pair();
        let s_uuid = crate::generate_uuid_v7_pair();

        let dispatcher = S3AMcpDispatcher::new(sandbox, store, p_uuid, s_uuid, 42, profile);
        dispatcher.dispatch(json_str)
    }

    /// Primary dispatch function for JSON-RPC 2.0 requests over stdio or sockets.
    pub fn dispatch(&self, raw_json: &str) -> Option<String> {
        let parsed: Value = match serde_json::from_str(raw_json) {
            Ok(v) => v,
            Err(e) => {
                // -32700 Parse error
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {}", e)
                    }
                });
                return Some(serde_json::to_string(&resp).unwrap());
            }
        };

        let req_obj = match parsed.as_object() {
            Some(obj) => obj,
            None => {
                // -32600 Invalid request
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32600,
                        "message": "Invalid Request: expected JSON object"
                    }
                });
                return Some(serde_json::to_string(&resp).unwrap());
            }
        };

        // Check jsonrpc version
        if req_obj.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
            let id = req_obj.get("id").cloned().unwrap_or(Value::Null);
            let resp = json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32600,
                    "message": "Invalid Request: 'jsonrpc' must be '2.0'"
                }
            });
            return Some(serde_json::to_string(&resp).unwrap());
        }

        // Check if message is a notification (lacks "id" or id is null)
        let id_val = match req_obj.get("id") {
            Some(id) if !id.is_null() => id.clone(),
            _ => {
                // Notifications: MUST NEVER REPLY TO NOTIFICATIONS
                return None;
            }
        };

        let method = match req_obj.get("method").and_then(|v| v.as_str()) {
            Some(m) => m,
            None => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "error": {
                        "code": -32600,
                        "message": "Invalid Request: missing or invalid 'method'"
                    }
                });
                return Some(serde_json::to_string(&resp).unwrap());
            }
        };

        let params = req_obj.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => {
                let client_version = params.get("protocolVersion").and_then(|v| v.as_str());

                // Support current spec (2024-11-05), 2024-10-07, and client-requested if compatible
                let negotiated = match client_version {
                    Some("2024-10-07") => "2024-10-07",
                    Some("2024-11-05") | Some("latest") | Some("current") => MCP_PROTOCOL_VERSION,
                    Some(other) if other.starts_with("2024-") => MCP_PROTOCOL_VERSION,
                    _ => MCP_PROTOCOL_VERSION,
                };
                *self.negotiated_version.write().unwrap() = negotiated.to_string();

                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "protocolVersion": negotiated,
                        "capabilities": {
                            "tools": {},
                            "resources": {}
                        },
                        "serverInfo": {
                            "name": "s3a-academic-harness",
                            "version": "0.1.0"
                        }
                    }
                });
                Some(serde_json::to_string(&resp).unwrap())
            }
            "ping" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {}
                });
                Some(serde_json::to_string(&resp).unwrap())
            }
            "resources/list" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "resources": [
                            {
                                "uri": "ui://viewer",
                                "name": "S3A Record Viewer",
                                "description": "Interactive Multi-View S3A Record Viewer (Scholar Research, Technical Data / TDP, Aura Backups & Devices, Manifest)",
                                "mimeType": "text/html;profile=mcp-app"
                            },
                            {
                                "uri": "ui://record-viewer",
                                "name": "S3A Record Viewer (Alias)",
                                "description": "Interactive Multi-View S3A Record Viewer (Scholar Research, Technical Data / TDP, Aura Backups & Devices, Manifest)",
                                "mimeType": "text/html;profile=mcp-app"
                            }
                        ]
                    }
                });
                Some(serde_json::to_string(&resp).unwrap())
            }
            "resources/read" => {
                let uri = match params.get("uri").and_then(|v| v.as_str()) {
                    Some(u) => u,
                    None => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "error": {
                                "code": -32602,
                                "message": "Invalid params: 'uri' is required"
                            }
                        });
                        return Some(serde_json::to_string(&resp).unwrap());
                    }
                };

                if uri.starts_with("ui://viewer") || uri.starts_with("ui://record-viewer") {
                    let mut target_path = self.sandbox.default_db().to_path_buf();
                    if let Some(idx) = uri.find("file=") {
                        let path_str = &uri[idx + 5..];
                        let clean = path_str.split('&').next().unwrap_or(path_str);
                        target_path = match self.resource_path(clean) {
                            Ok(p) => p,
                            Err(resp) => return Some(self.rpc_sandbox_error(&id_val, resp)),
                        };
                    } else if let Some(idx) = uri.find("path=") {
                        let path_str = &uri[idx + 5..];
                        let clean = path_str.split('&').next().unwrap_or(path_str);
                        target_path = match self.resource_path(clean) {
                            Ok(p) => p,
                            Err(resp) => return Some(self.rpc_sandbox_error(&id_val, resp)),
                        };
                    }
                    let db_path = target_path.as_path();
                    let reg = crate::viewer::ViewerRegistry::new();
                    let state = if db_path.exists() {
                        reg.load_archive(db_path).unwrap_or_else(|_| {
                            let fallback_summary = crate::viewer::ViewerSummary {
                                title: "S3A Record Viewer".to_string(),
                                subtitle: "Interactive Record Explorer".to_string(),
                                description: "Ready to inspect S3A record files.".to_string(),
                                status_badge: "Ready".to_string(),
                                human_approval: "Ready".to_string(),
                                view_pack_name: "Generic Shell".to_string(),
                                key_stats: vec![("Status".to_string(), "Active".to_string())],
                                advanced: crate::viewer::ViewerAdvancedDetails {
                                    tile_count: 0,
                                    active_generation: 0,
                                    tile_types: vec![],
                                    crc_status: "No file loaded".to_string(),
                                    merkle_root: "None".to_string(),
                                    record_hash: "None".to_string(),
                                    s3a_ql: "SIFT".to_string(),
                                    coordinates: vec![],
                                },
                            };
                            crate::viewer::ViewerFullState {
                                file_path: db_path.to_string_lossy().to_string(),
                                view_pack_id: "shell".to_string(),
                                summary: fallback_summary,
                                tree: vec![],
                                selected_node_id: "root".to_string(),
                                properties: crate::viewer::ViewerProperties {
                                    node_id: "root".to_string(),
                                    label: "Overview".to_string(),
                                    properties: vec![],
                                    advanced_properties: vec![],
                                },
                                preview: crate::viewer::ViewerPreview {
                                    node_id: "root".to_string(),
                                    mime_type: "text/plain".to_string(),
                                    content: "No active record selected.".to_string(),
                                },
                                history: crate::viewer::ViewerHistory {
                                    branch: "main".to_string(),
                                    commits: vec![],
                                },
                                approval: crate::viewer::ViewerApprovalStatus {
                                    is_approved: true,
                                    approved_by: None,
                                    approval_timestamp: None,
                                    signature: None,
                                    fingerprint: "0000000000000000000000000000000000000000000000000000000000000000".to_string(),
                                    requires_human_decision: false,
                                },
                            }
                        })
                    } else {
                        let fallback_summary = crate::viewer::ViewerSummary {
                            title: "S3A Record Viewer".to_string(),
                            subtitle: "Interactive Record Explorer".to_string(),
                            description: "Ready to inspect S3A record files.".to_string(),
                            status_badge: "Ready".to_string(),
                            human_approval: "Ready".to_string(),
                            view_pack_name: "Generic Shell".to_string(),
                            key_stats: vec![("Status".to_string(), "Active".to_string())],
                            advanced: crate::viewer::ViewerAdvancedDetails {
                                tile_count: 0,
                                active_generation: 0,
                                tile_types: vec![],
                                crc_status: "No file loaded".to_string(),
                                merkle_root: "None".to_string(),
                                record_hash: "None".to_string(),
                                s3a_ql: "SIFT".to_string(),
                                coordinates: vec![],
                            },
                        };
                        crate::viewer::ViewerFullState {
                            file_path: db_path.to_string_lossy().to_string(),
                            view_pack_id: "shell".to_string(),
                            summary: fallback_summary,
                            tree: vec![],
                            selected_node_id: "root".to_string(),
                            properties: crate::viewer::ViewerProperties {
                                node_id: "root".to_string(),
                                label: "Overview".to_string(),
                                properties: vec![],
                                advanced_properties: vec![],
                            },
                            preview: crate::viewer::ViewerPreview {
                                node_id: "root".to_string(),
                                mime_type: "text/plain".to_string(),
                                content: "No active record selected.".to_string(),
                            },
                            history: crate::viewer::ViewerHistory {
                                branch: "main".to_string(),
                                commits: vec![],
                            },
                            approval: crate::viewer::ViewerApprovalStatus {
                                is_approved: true,
                                approved_by: None,
                                approval_timestamp: None,
                                signature: None,
                                fingerprint: "0000000000000000000000000000000000000000000000000000000000000000".to_string(),
                                requires_human_decision: false,
                            },
                        }
                    };

                    let html = crate::viewer::generate_viewer_html(&state);
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": id_val,
                        "result": {
                            "contents": [
                                {
                                    "uri": uri,
                                    "mimeType": "text/html;profile=mcp-app",
                                    "text": html
                                }
                            ]
                        }
                    });
                    Some(serde_json::to_string(&resp).unwrap())
                } else {
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": id_val,
                        "error": {
                            "code": -32602,
                            "message": format!("Resource not found: {}", uri)
                        }
                    });
                    Some(serde_json::to_string(&resp).unwrap())
                }
            }
            "tools/list" => {
                let tools = self.list_tools();
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "tools": tools
                    }
                });
                Some(serde_json::to_string(&resp).unwrap())
            }
            "tools/call" => {
                let tool_name = match params.get("name").and_then(|v| v.as_str()) {
                    Some(n) => n,
                    None => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "error": {
                                "code": -32602,
                                "message": "Invalid params: 'name' is required"
                            }
                        });
                        return Some(serde_json::to_string(&resp).unwrap());
                    }
                };

                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let agent = format!("mcp-agent-{}", self.agent_id);
                let side_effects = mcp_tool_side_effects_for_profile(tool_name, self.profile);
                let call_result =
                    match self
                        .gate
                        .check_with(&agent, tool_name, side_effects, &args, now)
                    {
                        Ok(_) => self.call_tool(tool_name, &args),
                        Err(reason) => Ok((reason, true)),
                    };

                match call_result {
                    Ok((text, is_err)) => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "result": {
                                "content": [{
                                    "type": "text",
                                    "text": text
                                }],
                                "isError": is_err
                            }
                        });
                        Some(serde_json::to_string(&resp).unwrap())
                    }
                    Err(json_err) => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "error": json_err
                        });
                        Some(serde_json::to_string(&resp).unwrap())
                    }
                }
            }
            _ => {
                // -32601 Method not found
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "error": {
                        "code": -32601,
                        "message": format!("Method not found: {}", method)
                    }
                });
                Some(serde_json::to_string(&resp).unwrap())
            }
        }
    }

    fn list_tools(&self) -> Vec<Value> {
        let mut tools = vec![
            json!({
                "name": RequestHumanGateArgs::tool_name(),
                "description": RequestHumanGateArgs::description(),
                "inputSchema": RequestHumanGateArgs::input_schema()
            }),
            json!({
                "name": ViewerOpenArgs::tool_name(),
                "description": ViewerOpenArgs::description(),
                "inputSchema": ViewerOpenArgs::input_schema()
            }),
            json!({
                "name": ViewerGetTreeArgs::tool_name(),
                "description": ViewerGetTreeArgs::description(),
                "inputSchema": ViewerGetTreeArgs::input_schema()
            }),
            json!({
                "name": ViewerGetPropertiesArgs::tool_name(),
                "description": ViewerGetPropertiesArgs::description(),
                "inputSchema": ViewerGetPropertiesArgs::input_schema()
            }),
            json!({
                "name": ViewerGetPreviewArgs::tool_name(),
                "description": ViewerGetPreviewArgs::description(),
                "inputSchema": ViewerGetPreviewArgs::input_schema()
            }),
            json!({
                "name": ViewerGetHistoryArgs::tool_name(),
                "description": ViewerGetHistoryArgs::description(),
                "inputSchema": ViewerGetHistoryArgs::input_schema()
            }),
            json!({
                "name": ViewerGetApprovalStatusArgs::tool_name(),
                "description": ViewerGetApprovalStatusArgs::description(),
                "inputSchema": ViewerGetApprovalStatusArgs::input_schema()
            }),
        ];
        if self
            .profile
            .mcp_tool_packs()
            .contains(&McpToolPack::Scholar)
        {
            tools.extend(crate::mcp_scholar::scholar_tool_definitions());
        }
        tools
    }

    /// Resolves a `file=` / `path=` value from a `ui://viewer` URI. A missing file
    /// inside the root keeps the existing "Ready to inspect S3A record files."
    /// page (the caller checks `exists()`); anything outside the root is refused.
    fn resource_path(&self, clean: &str) -> Result<PathBuf, String> {
        match self.sandbox.resolve_read_path(clean) {
            Ok(p) => Ok(p),
            Err(crate::sandbox::SandboxError::Io(_)) => Ok(self.sandbox.root().join(clean)),
            Err(e) => Err(e.to_string()),
        }
    }

    fn rpc_sandbox_error(&self, id: &Value, msg: String) -> String {
        serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": msg }
        }))
        .unwrap()
    }

    /// Resolves a viewer tool's `file` argument inside the sandbox (omitted means
    /// the sandbox default db). The error side is the finished `call_tool` result:
    /// `Err(Ok((text, true)))` is a tool-level `isError` result (a sandbox refusal,
    /// or a missing in-root file for the tools that report it that way), and
    /// `Err(Err(rpc_error))` is the existing JSON-RPC `-32603` error for a missing
    /// in-root file. `io_as_tool_error` is the existing text prefix for that
    /// missing-file case, or `None` for the JSON-RPC form.
    fn viewer_path(
        &self,
        file: &Option<String>,
        io_as_tool_error: Option<&str>,
    ) -> Result<PathBuf, Result<(String, bool), Value>> {
        let Some(f) = file else {
            return Ok(self.sandbox.default_db().to_path_buf());
        };
        match self.sandbox.resolve_read_path(f) {
            Ok(p) => Ok(p),
            Err(crate::sandbox::SandboxError::Io(e)) => match io_as_tool_error {
                Some(prefix) => Err(Ok((format!("{prefix}: Failed to open archive: {e}"), true))),
                None => Err(Err(json!({ "code": -32603, "message": e.to_string() }))),
            },
            Err(e) => Err(Ok((e.to_string(), true))),
        }
    }

    fn call_tool(&self, name: &str, args: &Value) -> Result<(String, bool), Value> {
        match name {
            "request_human_gate" => {
                let parsed: RequestHumanGateArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;

                let gate = self
                    .loop_engine
                    .request_human_gate(&parsed.action_type, &parsed.reason);
                let res = json!({
                    "gate_id": gate.gate_id,
                    "status": "pending",
                    "action_type": gate.action_type,
                    "reason": gate.reason,
                    "message": "Human supervisor gate requested. Agent must wait for decision."
                });
                Ok((
                    serde_json::to_string_pretty(&res).unwrap_or_default(),
                    false,
                ))
            }
            "s3a_viewer_open" => {
                let parsed: ViewerOpenArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, Some("Error opening archive"))
                {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reg = crate::viewer::ViewerRegistry::new();
                match reg.load_archive(&file_path) {
                    Ok(state) => Ok((serde_json::to_string_pretty(&state).unwrap(), false)),
                    Err(e) => Ok((format!("Error opening archive: {}", e), true)),
                }
            }
            "s3a_viewer_get_tree" => {
                let parsed: ViewerGetTreeArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, Some("Error loading tree")) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reg = crate::viewer::ViewerRegistry::new();
                match reg.load_archive(&file_path) {
                    Ok(state) => Ok((serde_json::to_string_pretty(&state.tree).unwrap(), false)),
                    Err(e) => Ok((format!("Error loading tree: {}", e), true)),
                }
            }
            "s3a_viewer_get_properties" => {
                let parsed: ViewerGetPropertiesArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, None) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reader = MmapReader::open(&file_path)
                    .map_err(|e| json!({ "code": -32603, "message": e.to_string() }))?;
                let reg = crate::viewer::ViewerRegistry::new();
                let pack = reg.resolve_pack(&reader);
                match pack.extract_properties(&reader, &file_path, &parsed.node_id) {
                    Ok(props) => Ok((serde_json::to_string_pretty(&props).unwrap(), false)),
                    Err(e) => Ok((format!("Error getting properties: {}", e), true)),
                }
            }
            "s3a_viewer_get_preview" => {
                let parsed: ViewerGetPreviewArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, None) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reader = MmapReader::open(&file_path)
                    .map_err(|e| json!({ "code": -32603, "message": e.to_string() }))?;
                let reg = crate::viewer::ViewerRegistry::new();
                let pack = reg.resolve_pack(&reader);
                match pack.extract_preview(&reader, &file_path, &parsed.node_id) {
                    Ok(prev) => Ok((serde_json::to_string_pretty(&prev).unwrap(), false)),
                    Err(e) => Ok((format!("Error getting preview: {}", e), true)),
                }
            }
            "s3a_viewer_get_history" => {
                let parsed: ViewerGetHistoryArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, None) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reader = MmapReader::open(&file_path)
                    .map_err(|e| json!({ "code": -32603, "message": e.to_string() }))?;
                let reg = crate::viewer::ViewerRegistry::new();
                let pack = reg.resolve_pack(&reader);
                match pack.extract_history(&reader, &file_path) {
                    Ok(hist) => Ok((serde_json::to_string_pretty(&hist).unwrap(), false)),
                    Err(e) => Ok((format!("Error getting history: {}", e), true)),
                }
            }
            "s3a_viewer_get_approval_status" => {
                let parsed: ViewerGetApprovalStatusArgs = serde_json::from_value(args.clone()).map_err(
                    |e| json!({ "code": -32602, "message": format!("Invalid arguments: {}", e) }),
                )?;
                let file_path = match self.viewer_path(&parsed.file, None) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                let reader = MmapReader::open(&file_path)
                    .map_err(|e| json!({ "code": -32603, "message": e.to_string() }))?;
                let reg = crate::viewer::ViewerRegistry::new();
                let pack = reg.resolve_pack(&reader);
                match pack.extract_approval(&reader, &file_path) {
                    Ok(appr) => Ok((serde_json::to_string_pretty(&appr).unwrap(), false)),
                    Err(e) => Ok((format!("Error getting approval status: {}", e), true)),
                }
            }
            _ => {
                if self
                    .profile
                    .mcp_tool_packs()
                    .contains(&McpToolPack::Scholar)
                {
                    return self.call_scholar_tool(name, args);
                }
                Err(json!({
                    "code": -32601,
                    "message": format!("Unknown tool: {}", name)
                }))
            }
        }
    }
}

/// Explicit side-effect declarations for the 7 core MCP tools. A name not in
/// this table (or an enabled profile pack) is undeclared and treated as mutating (fail closed).
pub const MCP_TOOL_SIDE_EFFECTS: &[(&str, crate::permissions::SideEffects)] = {
    use crate::permissions::SideEffects::ReadOnly;
    &[
        // Only creates a pending request a human must answer.
        ("request_human_gate", ReadOnly),
        ("s3a_viewer_open", ReadOnly),
        ("s3a_viewer_get_tree", ReadOnly),
        ("s3a_viewer_get_properties", ReadOnly),
        ("s3a_viewer_get_preview", ReadOnly),
        ("s3a_viewer_get_history", ReadOnly),
        ("s3a_viewer_get_approval_status", ReadOnly),
    ]
};

/// Declared side effects of an MCP server tool for `profile`, or `None` if undeclared.
pub fn mcp_tool_side_effects_for_profile(
    name: &str,
    profile: &dyn Profile,
) -> Option<crate::permissions::SideEffects> {
    if let Some((_, d)) = MCP_TOOL_SIDE_EFFECTS.iter().find(|(n, _)| *n == name) {
        return Some(*d);
    }
    if profile.mcp_tool_packs().contains(&McpToolPack::Scholar) {
        return crate::mcp_scholar::scholar_tool_side_effects(name);
    }
    None
}

#[cfg(test)]
mod side_effect_decl_tests {
    use super::*;

    #[test]
    fn every_listed_mcp_tool_is_declared() {
        let names = [
            RequestHumanGateArgs::tool_name(),
            ViewerOpenArgs::tool_name(),
            ViewerGetTreeArgs::tool_name(),
            ViewerGetPropertiesArgs::tool_name(),
            ViewerGetPreviewArgs::tool_name(),
            ViewerGetHistoryArgs::tool_name(),
            ViewerGetApprovalStatusArgs::tool_name(),
        ];
        assert_eq!(names.len(), MCP_TOOL_SIDE_EFFECTS.len());
        let stub = crate::profile::profile_for(
            crate::profile::parse_profile_id(Some(crate::profile::PROFILE_ID_ADMIN_OFFICE))
                .unwrap(),
        );
        for n in names {
            assert!(
                mcp_tool_side_effects_for_profile(n, stub).is_some(),
                "undeclared core MCP tool {n}"
            );
        }
        assert_eq!(
            mcp_tool_side_effects_for_profile("unknown_get_tool", stub),
            None
        );
    }
}
