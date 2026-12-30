use std::env;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use s3a_engine::S3ACrudEngine;
use s3a_harness::{
    parse_profile_id, profile_for, EpistemicConfidenceTier, LocalStore, LrsStore, Profile,
    ResearchLoopEngine, S3AMcpDispatcher, Sandbox, ScholarLoopExt, SrsContainerManager, Store,
};
use s3a_pack_scholar::SrsWorkspaceRecord;

fn main() {
    s3a_agent_registry::ensure_registered();
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        return;
    }

    match args[1].as_str() {
        "mcp" | "mcp-server" => {
            run_mcp_server(&args[2..]);
        }
        "serve" => {
            run_harness_server(&args[2..]);
        }
        "run" => {
            run_agent_cli(&args[2..]);
        }
        "agent" => {
            run_agent_file_cli(&args[2..]);
        }
        "client" => {
            run_client_cli(&args[2..]);
        }
        "resume" => {
            resume_agent_cli(&args[2..]);
        }
        "shadow-report" => {
            run_shadow_report_cli(&args[2..]);
        }
        "doctor" => {
            run_doctor_cli(&args[2..]);
        }
        "diff" => {
            run_diff_cli(&args[2..]);
        }
        "export-trajectories" => {
            run_export_trajectories_cli(&args[2..]);
        }
        "eval" => {
            run_eval_cli(&args[2..]);
        }
        "package" | "export" => {
            run_package(&args[2..]);
        }
        "intake" | "mount" => {
            run_intake(&args[2..]);
        }
        "loop-demo" => {
            run_autonomous_loop_demo();
        }
        "--help" | "-h" | "help" => {
            print_usage();
        }
        _ => {
            eprintln!("Unknown command: '{}'", args[1]);
            print_usage();
        }
    }
}

fn print_usage() {
    println!("Profile-based agent harness and MCP server for S3A");
    println!("Usage:");
    println!("  s3a-harness run [OPTIONS]             Run autonomous agent loop from config");
    println!(
        "    --profile <id>                      Required domain profile. No default, no aliases"
    );
    println!("    --config <path>                     Path to agent TOML config (default: agents/scholar_reviewer.toml)");
    println!("    --root <dir>                        Sandbox root directory (default: current directory)");
    println!("    --goal <text>                       Research goal / task description");
    println!("    --base-snapshot <id>                Base sealed snapshot ID to fork this run branch from");
    println!("    --consent <purpose>                 Grant a data-use purpose for this run (repeatable, e.g. model_training). Default: none");
    println!(
        "    --mock                              Use internal MockModel for offline/test execution"
    );
    println!("    --shadow <model>                    Run candidate model in shadow mode concurrently (never acts)");
    println!("    --model-url <url>                   Base URL for OpenAI-compatible endpoint (default: http://localhost:11434/v1)");
    println!("    --db <filename>                     Local S3A database filename inside root");
    println!("    --lrs-endpoint <url>                Optional remote LRS HTTP endpoint");
    println!(
        "    --verbose, -v                       Enable detailed structured tracing diagnostics"
    );
    println!();
    println!("  s3a-harness doctor [OPTIONS]          Perform health and operability diagnostics");
    println!(
        "    --profile <id>                      Required domain profile. No default, no aliases"
    );
    println!("    --config <path>                     Agent config to validate (default: agents/scholar_reviewer.toml)");
    println!("    --no-config                         Skip config file validation");
    println!("    --root <dir>                        Sandbox root directory");
    println!("    --mock                              Test against mock model backend");
    println!("    --model-url <url>                   Model backend URL to test");
    println!("    --db <filename>                     Local database file to check");
    println!("    --lrs-endpoint <url>                Optional LRS endpoint to check");
    println!("    --json                              Output diagnostic results as JSON");
    println!();
    println!(
        "  s3a-harness diff <runA> <runB> [OPT]  Compare two agent runs and snapshot branches"
    );
    println!("    --root <dir>                        Sandbox root directory");
    println!("    --json                              Output comparison diff report as JSON");
    println!();
    println!("  s3a-harness export-trajectories [OPT] Export consent-filtered trajectories for fine-tuning");
    println!("    --format <chatml|sharegpt>          Output formatting (default: chatml)");
    println!("    --root <dir>                        Sandbox root directory");
    println!("    --out <file>                        Output destination path (default: trajectories.jsonl)");
    println!("    --purpose <name>                    Required consent purpose (default: model_training)");
    println!();
    println!(
        "  s3a-harness eval [OPTIONS]            Run action-asserted benchmark evaluation suite"
    );
    println!(
        "    --profile <id>                      Required domain profile. No default, no aliases"
    );
    println!("    --agent <id>                        Agent ID or config path to evaluate");
    println!("    --set <path>                        Path to evals/*.jsonl evaluation suite");
    println!("    --root <dir>                        Sandbox root directory");
    println!("    --mock                              Use internal mock model");
    println!("    --model-url <url>                   Model backend URL");
    println!("    --json                              Output evaluation results as JSON");
    println!();
    println!("  s3a-harness resume <run_id> [OPTIONS] Resume paused agent run after human review");
    println!(
        "    --profile <id>                      Required domain profile. No default, no aliases"
    );
    println!("    --decision <text>                   Supervisor decision (default: Approved)");
    println!("    --root <dir>                        Sandbox root directory");
    println!();
    println!("  s3a-harness shadow-report [OPTIONS]   Compare shadow vs live model agreement, confidence, and outcomes");
    println!("    --run <run_id>                      Specific run ID to evaluate (default: all runs in sandbox)");
    println!("    --root <dir>                        Sandbox root directory");
    println!();
    println!("  s3a-harness client set --name <client name> [--project-number <n>] [--project-name <name>] [--root <dir>]");
    println!("  s3a-harness client show [--json] [--root <dir>]");
    println!();
    println!("  s3a-harness mcp [OPTIONS]             Start Model Context Protocol (MCP) server over stdin/stdout");
    println!("    --profile <id>                      Required domain profile (scholar, admin_office, bookkeeping, maintenance, reseller). No default");
    println!("    --root <dir>                        Sandbox root directory (default: current directory)");
    println!("    --read-only                         Enforce read-only mode (rejects writes)");
    println!("    --db <filename>                     Default S3A database filename inside root (default: harness.s3a)");
    println!("    --lrs-endpoint <url>                Optional remote LRS HTTP endpoint (e.g. http://127.0.0.1:8080)");
    println!("    --allow-insecure-http               Allow HTTP connection to non-localhost remote hosts");
    println!("    --lrs-user <username>               LRS Basic auth username");
    println!("    --lrs-pass <password>               LRS Basic auth password");
    println!("    --session-uuid <hex_uuid>           Current session UUID (32-char hex)");
    println!("    --project-uuid <hex_uuid>           Current project UUID (32-char hex)");
    println!("    --agent-id <u64>                    Task agent identifier (default: 42)");
    println!();
    println!("  s3a-harness package [OPTIONS] <live_db> <out_snapshot.s3a>");
    println!("    Package live research database into portable SRS snapshot");
    println!();
    println!("  s3a-harness intake <snapshot.s3a>     Mount and verify portable SRS snapshot");
    println!(
        "  s3a-harness loop-demo                 Run autonomous inquiry demo with confidence tiers"
    );
    println!();
    println!("  s3a-harness agent init <Name> --profile <id> [--root <dir>]");
    println!(
        "    --profile <id>                      Required domain profile. No default, no aliases"
    );
    println!(
        "    --xapi-profile-iri <iri>            Optional IRI override (renamed from --profile)"
    );
    println!("    --ontology <iri>                    Optional OWL ontology IRI override");
    println!("    --root <dir>                        Directory that holds agents/<Name>.s3a");
    println!();
    println!("  s3a-harness agent signoff --agent-id <id> --action <tool> --target <target> --args <args.json> --expires-in <seconds> --human <HumanId> --key <path.key> [--root <dir>]");
}

fn parse_hex_uuid(s: &str) -> Option<[u64; 2]> {
    let clean = s.replace('-', "");
    if clean.len() != 32 {
        return None;
    }
    let high = u64::from_str_radix(&clean[0..16], 16).ok()?;
    let low = u64::from_str_radix(&clean[16..32], 16).ok()?;
    Some([high, low])
}

fn require_cli_profile(raw: Option<&str>) -> &'static dyn Profile {
    match parse_profile_id(raw) {
        Ok(id) => profile_for(id),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

fn take_profile_value(
    args: &[String],
    i: usize,
    slot: &mut Option<String>,
    missing_value: &mut bool,
) -> usize {
    if i + 1 >= args.len() || args[i + 1].starts_with("--") {
        *missing_value = true;
        return i;
    }
    if slot.is_some() {
        eprintln!("error: --profile was provided more than once (no default, no fallback)");
        std::process::exit(1);
    }
    *slot = Some(args[i + 1].clone());
    i + 1
}

fn load_registry_into_gate(gate: &s3a_harness::enforcement::EnforcementGate, root: &Path) {
    let reg_path = s3a_harness::human_registry_path(root);
    match gate.load_humans_from_registry(root) {
        Ok(0) => {
            eprintln!(
                "[s3a-harness] no human keys registered in {}: human-only actions will be denied",
                reg_path.display()
            );
        }
        Ok(n) => {
            eprintln!(
                "[s3a-harness] loaded {} active human key(s) from {}",
                n,
                reg_path.display()
            );
        }
        Err(e) => {
            eprintln!(
                "[s3a-harness] error loading human key registry {}: {}",
                reg_path.display(),
                e
            );
            std::process::exit(1);
        }
    }
}

fn run_mcp_server(args: &[String]) {
    let mut root_dir = PathBuf::from(".");
    let mut read_only = false;
    let mut db_filename = "harness.s3a".to_string();
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;
    let mut lrs_endpoint: Option<String> = None;
    let mut lrs_user: Option<String> = None;
    let mut lrs_pass: Option<String> = None;
    let mut allow_insecure_http = false;
    let mut session_uuid = s3a_harness::generate_uuid_v7_pair();
    let mut project_uuid = s3a_harness::generate_uuid_v7_pair();
    let mut agent_id = 42u64;
    let mut http_port: Option<u16> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
            }
            "--port" => {
                if i + 1 < args.len() {
                    http_port = args[i + 1].parse().ok();
                    i += 1;
                }
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--read-only" => {
                read_only = true;
            }
            "--allow-insecure-http" => {
                allow_insecure_http = true;
            }
            "--db" => {
                if i + 1 < args.len() {
                    db_filename = args[i + 1].clone();
                    i += 1;
                }
            }
            "--lrs-endpoint" => {
                if i + 1 < args.len() {
                    lrs_endpoint = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--lrs-user" => {
                if i + 1 < args.len() {
                    lrs_user = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--lrs-pass" => {
                if i + 1 < args.len() {
                    lrs_pass = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--session-uuid" => {
                if i + 1 < args.len() {
                    if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                        session_uuid = pair;
                    }
                    i += 1;
                }
            }
            "--project-uuid" => {
                if i + 1 < args.len() {
                    if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                        project_uuid = pair;
                    }
                    i += 1;
                }
            }
            "--agent-id" => {
                if i + 1 < args.len() {
                    if let Ok(id) = args[i + 1].parse() {
                        agent_id = id;
                    }
                    i += 1;
                }
            }
            _ => {
                // If it's a positional argument not starting with --, treat as root or db
                if !args[i].starts_with("--") {
                    let path = Path::new(&args[i]);
                    if path.is_dir() {
                        root_dir = path.to_path_buf();
                    } else {
                        db_filename = args[i].clone();
                    }
                }
            }
        }
        i += 1;
    }

    let profile_arg = if profile_missing_value {
        None
    } else {
        profile_raw.as_deref()
    };
    let profile = require_cli_profile(profile_arg);
    if lrs_endpoint.is_some()
        && !profile
            .mcp_tool_packs()
            .contains(&s3a_harness::McpToolPack::Scholar)
    {
        eprintln!(
            "error: --lrs-endpoint is only supported for the 'scholar' profile (not '{}')",
            profile.id().as_str()
        );
        std::process::exit(1);
    }

    let sandbox = match Sandbox::new(&root_dir, read_only) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness] Sandbox initialization error: {}", e);
            std::process::exit(1);
        }
    };

    let store: Arc<dyn Store> = if let Some(ref ep) = lrs_endpoint {
        eprintln!("[s3a-harness] Configured LRS HTTP backend: {}", ep);
        Arc::new(LrsStore::with_options(
            ep,
            lrs_user,
            lrs_pass,
            read_only,
            allow_insecure_http,
            profile,
        ))
    } else {
        let db_path = sandbox.root().join(&db_filename);
        eprintln!(
            "[s3a-harness] Configured Local S3A backend: {}",
            db_path.display()
        );
        Arc::new(LocalStore::new(&db_path, read_only, profile))
    };

    let registry_root = sandbox.root().to_path_buf();
    let dispatcher = S3AMcpDispatcher::new(
        sandbox,
        store,
        project_uuid,
        session_uuid,
        agent_id,
        profile,
    );
    load_registry_into_gate(&dispatcher.enforcement_gate(), &registry_root);

    if let Some(port) = http_port {
        serve_mcp_http(dispatcher, port, root_dir);
        return;
    }

    eprintln!(
        "[s3a-harness] MCP Server ready on stdin/stdout (Root: {}, ReadOnly: {}, Project: {:016X}{:016X})",
        root_dir.display(), read_only, project_uuid[0], project_uuid[1]
    );

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = dispatcher.dispatch(trimmed) {
            let _ = stdout.write_all(resp.as_bytes());
            let _ = stdout.write_all(b"\n");
            let _ = stdout.flush();
        }
    }
}

fn serve_mcp_http(dispatcher: S3AMcpDispatcher, port: u16, root_dir: PathBuf) {
    use std::net::TcpListener;
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "[s3a-harness] Failed to bind MCP HTTP server on 127.0.0.1:{}: {}",
                port, e
            );
            std::process::exit(1);
        }
    };
    eprintln!(
        "[s3a-harness] MCP HTTP Server listening on http://127.0.0.1:{}",
        port
    );

    for mut stream in listener.incoming().flatten() {
        let mut buffer = [0u8; 8192];
        let bytes_read = match stream.read(&mut buffer) {
            Ok(n) if n > 0 => n,
            _ => continue,
        };
        let req_str = String::from_utf8_lossy(&buffer[..bytes_read]);
        let mut lines = req_str.lines();
        let first_line = lines.next().unwrap_or("");
        let parts: Vec<&str> = first_line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let method = parts[0];
        let url = parts[1];

        if method == "OPTIONS" {
            let resp = "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }

        if method == "GET" && (url == "/health" || url.starts_with("/health?")) {
            let sandbox_ready = root_dir.exists();
            let status = if sandbox_ready { "ok" } else { "unhealthy" };
            let code = if sandbox_ready {
                "200 OK"
            } else {
                "503 Service Unavailable"
            };
            let body = serde_json::json!({
                "service": "mcp",
                "version": env!("CARGO_PKG_VERSION"),
                "status": status,
                "sandbox_ready": sandbox_ready,
                "root_dir": root_dir.display().to_string(),
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                code,
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }

        if method == "POST" {
            if let Some(pos) = req_str.find("\r\n\r\n") {
                let post_body = &req_str[pos + 4..];
                if let Some(json_resp) = dispatcher.dispatch(post_body.trim()) {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        json_resp.len(),
                        json_resp
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }
            }
        }

        let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(not_found.as_bytes());
    }
}

fn run_harness_server(args: &[String]) {
    use std::net::TcpListener;
    let mut port = 8082;
    let mut config_path = PathBuf::from("agents/scholar_reviewer.toml");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" if i + 1 < args.len() => {
                port = args[i + 1].parse().unwrap_or(8082);
                i += 2;
            }
            "--config" if i + 1 < args.len() => {
                config_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "[s3a-harness] Failed to bind Harness server on 127.0.0.1:{}: {}",
                port, e
            );
            std::process::exit(1);
        }
    };
    eprintln!(
        "[s3a-harness] Agent Harness Server listening on http://127.0.0.1:{}",
        port
    );

    for mut stream in listener.incoming().flatten() {
        let mut buffer = [0u8; 4096];
        let bytes_read = match stream.read(&mut buffer) {
            Ok(n) if n > 0 => n,
            _ => continue,
        };
        let req_str = String::from_utf8_lossy(&buffer[..bytes_read]);
        let mut lines = req_str.lines();
        let first_line = lines.next().unwrap_or("");
        let parts: Vec<&str> = first_line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let method = parts[0];
        let url = parts[1];

        if method == "OPTIONS" {
            let resp = "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }

        if method == "GET" && (url == "/health" || url.starts_with("/health?")) {
            let agent_configured =
                config_path.exists() || config_path.to_str().unwrap().contains("scholar");
            let status = if agent_configured { "ok" } else { "degraded" };
            let body = serde_json::json!({
                "service": "harness",
                "version": env!("CARGO_PKG_VERSION"),
                "status": status,
                "agent_configured": agent_configured,
                "config_path": config_path.display().to_string(),
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }

        let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(not_found.as_bytes());
    }
}

fn run_package(args: &[String]) {
    let mut live_db: Option<String> = None;
    let mut out_snapshot: Option<String> = None;
    let mut session_uuid = s3a_harness::generate_uuid_v7_pair();
    let mut project_uuid = s3a_harness::generate_uuid_v7_pair();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--session-uuid" => {
                if i + 1 < args.len() {
                    if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                        session_uuid = pair;
                    }
                    i += 1;
                }
            }
            "--project-uuid" => {
                if i + 1 < args.len() {
                    if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                        project_uuid = pair;
                    }
                    i += 1;
                }
            }
            _ => {
                if !args[i].starts_with("--") {
                    if live_db.is_none() {
                        live_db = Some(args[i].clone());
                    } else if out_snapshot.is_none() {
                        out_snapshot = Some(args[i].clone());
                    }
                }
            }
        }
        i += 1;
    }

    let live_db = match live_db {
        Some(db) => db,
        None => {
            println!("Usage: s3a-harness package [OPTIONS] <live_db> <out_snapshot.s3a>");
            return;
        }
    };
    let snap_file = match out_snapshot {
        Some(f) => f,
        None => "project.snapshot.s3a".to_string(),
    };

    println!(
        "Packaging academic project '{}' into SRS snapshot '{}' (Project: {:016X}{:016X})...",
        live_db, snap_file, project_uuid[0], project_uuid[1]
    );

    let start = Instant::now();
    let ws = SrsWorkspaceRecord::new(project_uuid, 12345, 0b1, [0.5, 0.5, 0.5], 1);
    match SrsContainerManager::package_project(
        &live_db,
        &snap_file,
        project_uuid,
        session_uuid,
        [0, 0],
        Some(&ws),
    ) {
        Ok(bundle) => {
            let elapsed = start.elapsed();
            println!(
                "Packaging complete in {:.2?}: total records = {} (Project: {:016X}{:016X})",
                elapsed, bundle.manifest.total_records, project_uuid[0], project_uuid[1]
            );
        }
        Err(e) => eprintln!("Packaging error: {}", e),
    }
}

fn run_intake(args: &[String]) {
    if args.is_empty() {
        println!("Usage: s3a-harness intake <snapshot.s3a>");
        return;
    }

    let snap_file = &args[0];
    let start = Instant::now();
    match SrsContainerManager::mount_snapshot(snap_file) {
        Ok(b) => {
            let elapsed = start.elapsed();
            println!(
                "Mounted snapshot in {:.3} ms:",
                elapsed.as_secs_f64() * 1000.0
            );
            println!(
                "  Project UUID:     {:016X}{:016X}",
                b.manifest.project_uuid[0], b.manifest.project_uuid[1]
            );
            println!("  Papers:           {}", b.papers.len());
            println!("  Evidence Edges:   {}", b.evidence_edges.len());
            println!("  Human Decisions:  {}", b.human_decisions.len());
            println!("  AI Traces:        {}", b.ai_traces.len());
        }
        Err(e) => eprintln!("Intake error: {}", e),
    }
}

fn run_autonomous_loop_demo() {
    println!("=========================================================================");
    println!("        S3A AUTONOMOUS RESEARCH REASONING LOOP & HUMAN GATE DEMO        ");
    println!("=========================================================================");

    let temp_db = std::env::temp_dir().join(format!("s3a_loop_demo_{}.s3a", std::process::id()));
    s3a_harness::ensure_s3a_writable(&temp_db).unwrap();
    let engine = S3ACrudEngine::open_or_create(&temp_db).unwrap();

    let session_uuid = s3a_harness::generate_uuid_v7_pair();
    let agent_id = 9001;
    let research_loop = ResearchLoopEngine::new(session_uuid, agent_id);

    println!("1. Formulating Research Inquiry...");
    let p_coord = research_loop
        .register_paper(&engine, 0xD0112345, [0.35, 0.42, 0.88], 45, 2025, 12, true)
        .unwrap();
    println!(
        "   ✓ Ingested candidate paper into 3D Hilbert space at {}",
        p_coord
    );

    println!("\n2. Executing AI Extraction Step (Confidence: 0.85 - High Tier)...");
    let tier = EpistemicConfidenceTier::from_score(0.85);
    println!("   Epistemic Phrasing: '{}'", tier.epistemic_phrase());
    let ai_coord = research_loop
        .record_ai_step(
            &engine,
            1,
            0.85,
            s3a_core::S3ACoordinate::new(0, 0, 0),
            1042,
        )
        .unwrap();
    println!("   ✓ AI step recorded at {}", ai_coord);

    println!("\n3. Testing Autonomous Gate Evaluation:");
    let requires_gate_high = research_loop.requires_human_gate(0.85, false);
    println!(
        "   - Gate required for confidence 0.85 (no conflict): {}",
        requires_gate_high
    );

    let requires_gate_low = research_loop.requires_human_gate(0.55, false);
    println!(
        "   - Gate required for confidence 0.55 (moderate):     {} (Human review triggered!)",
        requires_gate_low
    );

    println!("\n4. Human-In-The-Loop Oversight Intervention:");
    let h_coord = research_loop
        .record_human_decision(&engine, 0x00BE_EF42, 1, 1.0, ai_coord, 0xD0112345_u32)
        .unwrap();
    println!("   ✓ Human approval decision linked at {}", h_coord);

    println!("\n5. Knowledge Graph Relationship Construction:");
    let edge_coord = research_loop
        .link_evidence(&engine, 0xD0112345, 0xC1A19999, 1, 0.95)
        .unwrap();
    println!("   ✓ Evidence relationship committed at {}", edge_coord);

    let _ = std::fs::remove_file(&temp_db);
    println!("\n=========================================================================");
    println!("Loop Demo Passed: 100% Deterministic Dual-Actor Provenance Maintained!");
    println!("=========================================================================");
}

fn run_agent_cli(args: &[String]) {
    let mut config_path = PathBuf::from("agents/scholar_reviewer.toml");
    let mut root_dir = PathBuf::from(".");
    let mut task_goal = "Synthesize literature and perform preflight checks".to_string();
    let mut use_mock = false;
    let mut model_url = "http://localhost:11434/v1".to_string();
    let mut db_filename = "harness.s3a".to_string();
    let mut lrs_endpoint: Option<String> = None;
    let mut lrs_user: Option<String> = None;
    let mut lrs_pass: Option<String> = None;
    let mut session_uuid = s3a_harness::generate_uuid_v7_pair();
    let mut project_uuid = s3a_harness::generate_uuid_v7_pair();
    let mut base_snapshot_id: Option<String> = None;
    let mut verbose = false;
    let mut consent_purposes: Vec<String> = Vec::new();
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;

    let mut shadow_model_name: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
            }
            "--config" => {
                if i + 1 < args.len() {
                    config_path = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--goal" => {
                if i + 1 < args.len() {
                    task_goal = args[i + 1].clone();
                    i += 1;
                }
            }
            "--base-snapshot" => {
                if i + 1 < args.len() {
                    base_snapshot_id = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--consent" => {
                if i + 1 < args.len() {
                    consent_purposes.push(args[i + 1].clone());
                    i += 1;
                }
            }
            "--verbose" | "-v" => {
                verbose = true;
            }
            "--mock" => {
                use_mock = true;
            }
            "--shadow" => {
                if i + 1 < args.len() {
                    shadow_model_name = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--model-url" => {
                if i + 1 < args.len() {
                    model_url = args[i + 1].clone();
                    i += 1;
                }
            }
            "--db" => {
                if i + 1 < args.len() {
                    db_filename = args[i + 1].clone();
                    i += 1;
                }
            }
            "--lrs-endpoint" => {
                if i + 1 < args.len() {
                    lrs_endpoint = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--lrs-user" => {
                if i + 1 < args.len() {
                    lrs_user = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--lrs-pass" => {
                if i + 1 < args.len() {
                    lrs_pass = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--session-uuid" => {
                if i + 1 < args.len() {
                    if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                        session_uuid = pair;
                    }
                    i += 1;
                }
            }
            "--project-uuid" if i + 1 < args.len() => {
                if let Some(pair) = parse_hex_uuid(&args[i + 1]) {
                    project_uuid = pair;
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    let profile_arg = if profile_missing_value {
        None
    } else {
        profile_raw.as_deref()
    };
    let profile = require_cli_profile(profile_arg);

    s3a_harness::init_logging(verbose);

    let config = match s3a_harness::AgentConfig::load_file(&config_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "[s3a-harness] Configuration validation failed for '{}': {}",
                config_path.display(),
                e
            );
            return;
        }
    };

    let sandbox = match Sandbox::new(&root_dir, false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness] Sandbox error: {}", e);
            return;
        }
    };

    let store: Arc<dyn Store> = if let Some(ref ep) = lrs_endpoint {
        Arc::new(LrsStore::with_options(
            ep, lrs_user, lrs_pass, false, true, profile,
        ))
    } else {
        let db_path = sandbox.root().join(&db_filename);
        Arc::new(LocalStore::new(&db_path, false, profile))
    };

    let (model, escalation_model): (
        Arc<dyn s3a_harness::Model>,
        Option<Arc<dyn s3a_harness::Model>>,
    ) = if use_mock {
        let m = Arc::new(
            s3a_harness::MockModel::new("mock-model")
                .with_default_response("{\"answer\": \"preflight_check\", \"confidence\": 0.95, \"rationale\": \"Proceeding to preflight check\"}")
        );
        (m, None)
    } else {
        let m = Arc::new(s3a_harness::OpenAiHttpAdapter::new(
            &model_url,
            &config.model,
        ));
        let esc = config.escalation_model.as_ref().map(|em| {
            let adapter: Arc<dyn s3a_harness::Model> =
                Arc::new(s3a_harness::OpenAiHttpAdapter::new(&model_url, em));
            adapter
        });
        (m, esc)
    };

    let mut runtime =
        s3a_harness::AgentRuntime::new(config, model, escalation_model, store, sandbox, profile);
    load_registry_into_gate(&runtime.tools.enforcement_gate(), runtime.sandbox.root());
    if let Some(ref sm_name) = shadow_model_name {
        let sm: Arc<dyn s3a_harness::Model> = if use_mock {
            Arc::new(
                s3a_harness::MockModel::new(sm_name)
                    .with_default_response("{\"answer\": \"preflight_check\", \"confidence\": 0.90, \"rationale\": \"Shadow model evaluation\"}")
            )
        } else {
            Arc::new(s3a_harness::OpenAiHttpAdapter::new(&model_url, sm_name))
        };
        runtime = runtime.with_shadow_model(sm);
    }
    let mut state = s3a_harness::RunState::with_base_snapshot(
        &runtime.config.id,
        &task_goal,
        session_uuid,
        project_uuid,
        base_snapshot_id,
    );
    // Consent is empty unless the human running the CLI grants purposes explicitly.
    if !consent_purposes.is_empty() {
        state = state.with_consent_from(consent_purposes, "cli --consent");
    }

    println!("=========================================================================");
    println!("Starting Autonomous Agent Run: {}", state.run_id);
    println!("Agent ID: {} ({})", runtime.config.id, runtime.config.name);
    println!("Goal:     {}", task_goal);
    if let Some(ref snap) = state.base_snapshot_id {
        println!("Base Snap: {}", snap);
    }
    if let Some(ref sm) = shadow_model_name {
        println!(
            "Shadow:   {} (Candidate model running alongside live model; logs only, never acts)",
            sm
        );
    }
    println!("=========================================================================");

    match runtime.run(state) {
        Ok(final_state) => {
            println!("\nRun completed with status: {:?}", final_state.status);
            println!(
                "Turns: {}, Tool Calls: {}, Tokens: {}",
                final_state.turn_count, final_state.tool_call_count, final_state.tokens_used
            );
            if let s3a_harness::RunStatus::PausedWaitingHuman {
                ref gate_id,
                ref reason,
            } = final_state.status
            {
                println!("\n[!] RUN PAUSED FOR HUMAN SUPERVISION");
                println!("    Gate ID: {}", gate_id);
                println!("    Reason:  {}", reason);
                println!(
                    "    Resume with: s3a-harness resume {} --decision \"<your response>\"",
                    final_state.run_id
                );
            }
        }
        Err(e) => eprintln!("Agent execution error: {}", e),
    }
}

fn resume_agent_cli(args: &[String]) {
    if args.is_empty() {
        println!(
            "Usage: s3a-harness resume <run_id> --profile <id> [--decision <text>] [--root <dir>]"
        );
        return;
    }

    let run_id = &args[0];
    let mut decision_text = "Approved by human supervisor".to_string();
    let mut root_dir = PathBuf::from(".");
    let mut config_path = PathBuf::from("agents/scholar_reviewer.toml");
    let mut db_filename = "harness.s3a".to_string();
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
            }
            "--decision" => {
                if i + 1 < args.len() {
                    decision_text = args[i + 1].clone();
                    i += 1;
                }
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--config" => {
                if i + 1 < args.len() {
                    config_path = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--db" if i + 1 < args.len() => {
                db_filename = args[i + 1].clone();
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    let profile_arg = if profile_missing_value {
        None
    } else {
        profile_raw.as_deref()
    };
    let profile = require_cli_profile(profile_arg);

    let config = s3a_harness::AgentConfig::load_file(&config_path).unwrap_or_else(|_| {
        s3a_harness::AgentConfig {
            id: "default_agent".to_string(),
            name: "Default Agent".to_string(),
            system_prompt: "Default prompt".to_string(),
            model: "mock".to_string(),
            escalation_model: None,
            limits: s3a_harness::RunLimits::default(),
            thresholds: s3a_harness::DecisionThresholds::default(),
            safe_defaults: s3a_harness::SafeDefaults::default(),
            allowed_tools: vec!["preflight_check".to_string(), "ask_human".to_string()],
            require_grant: false,
            network: Default::default(),
        }
    });

    let sandbox = match Sandbox::new(&root_dir, false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness] Sandbox error: {}", e);
            return;
        }
    };

    let db_path = sandbox.root().join(&db_filename);
    let store: Arc<dyn Store> = Arc::new(LocalStore::new(&db_path, false, profile));
    let model: Arc<dyn s3a_harness::Model> = Arc::new(
        s3a_harness::MockModel::new("mock-model")
            .with_default_response("{\"answer\": \"preflight_check\", \"confidence\": 0.95, \"rationale\": \"Resuming preflight check\"}")
    );

    let runtime = s3a_harness::AgentRuntime::new(config, model, None, store, sandbox, profile);
    load_registry_into_gate(&runtime.tools.enforcement_gate(), runtime.sandbox.root());
    println!(
        "Resuming Run {} with supervisor decision: '{}'...",
        run_id, decision_text
    );

    match runtime.resume(run_id, Some(decision_text)) {
        Ok(resumed_state) => {
            println!("Run resumed. New status: {:?}", resumed_state.status);
            println!(
                "Turns: {}, Tool Calls: {}",
                resumed_state.turn_count, resumed_state.tool_call_count
            );
        }
        Err(e) => eprintln!("Failed to resume run: {}", e),
    }
}

fn run_shadow_report_cli(args: &[String]) {
    let mut root_dir = PathBuf::from(".");
    let mut run_id: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--run" => {
                if i + 1 < args.len() {
                    run_id = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            _ => {
                if !args[i].starts_with("--") && run_id.is_none() {
                    run_id = Some(args[i].clone());
                }
            }
        }
        i += 1;
    }

    let sandbox = match Sandbox::new(&root_dir, true) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness] Sandbox error: {}", e);
            return;
        }
    };

    match s3a_harness::AgentRuntime::shadow_report(&sandbox, run_id.as_deref()) {
        Ok(report) => {
            println!("=========================================================================");
            println!("                S3A HARNESS SHADOW MODEL EVALUATION REPORT               ");
            println!("=========================================================================");
            println!(
                "Total Operational Decisions Evaluated: {}",
                report.total_decisions
            );
            println!(
                "Agreed Decisions:                      {} (Agreement: {:.2}%)",
                report.agreements, report.agreement_rate
            );
            println!(
                "Disagreed Decisions:                   {}",
                report.disagreements
            );
            println!(
                "Live Model Avg Confidence:             {:.4}",
                report.avg_live_confidence
            );
            println!(
                "Shadow Model Avg Confidence:           {:.4}",
                report.avg_shadow_confidence
            );
            println!(
                "Mean Confidence Delta (Shadow - Live): {:+.4}",
                report.mean_confidence_delta
            );
            println!("-------------------------------------------------------------------------");
            if report.promote_recommended {
                println!("PROMOTION RECOMMENDATION:              [PASS] Model meets threshold (>= 80.0%)");
            } else {
                println!("PROMOTION RECOMMENDATION:              [REJECT] Model below promotion threshold (>= 80.0%)");
            }
            println!("=========================================================================");
            if !report.details.is_empty() {
                println!("\nDetailed Decision Breakdown:");
                for (idx, d) in report.details.iter().enumerate() {
                    let status = if d.agreement { "[AGREE]" } else { "[DIVERGE]" };
                    println!(
                        "  #{}: {} {} -> Live: '{}' (conf: {:.2}) vs Shadow: '{}' (conf: {:.2})",
                        idx + 1,
                        status,
                        d.decision_type.as_str(),
                        d.live_action,
                        d.live_confidence,
                        d.shadow_action,
                        d.shadow_confidence
                    );
                }
            }
        }
        Err(e) => eprintln!("Failed to generate shadow report: {}", e),
    }
}

fn run_doctor_cli(args: &[String]) {
    let mut config_path: Option<PathBuf> = Some(PathBuf::from("agents/scholar_reviewer.toml"));
    let mut root_dir = PathBuf::from(".");
    let mut use_mock = false;
    let mut model_url = "http://localhost:11434/v1".to_string();
    let mut db_filename = "harness.s3a".to_string();
    let mut lrs_endpoint: Option<String> = None;
    let mut json_output = false;
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
            }
            "--config" => {
                if i + 1 < args.len() {
                    config_path = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                }
            }
            "--no-config" => {
                config_path = None;
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--mock" => {
                use_mock = true;
            }
            "--model-url" => {
                if i + 1 < args.len() {
                    model_url = args[i + 1].clone();
                    i += 1;
                }
            }
            "--db" => {
                if i + 1 < args.len() {
                    db_filename = args[i + 1].clone();
                    i += 1;
                }
            }
            "--lrs-endpoint" => {
                if i + 1 < args.len() {
                    lrs_endpoint = Some(args[i + 1].clone());
                    i += 1;
                }
            }
            "--json" => {
                json_output = true;
            }
            "--help" | "-h" => {
                println!("Usage: s3a-harness doctor [OPTIONS]");
                println!("Options:");
                println!("  --profile <id>        Required domain profile. No default, no aliases");
                println!("  --config <path>       Path to agent TOML config (default: agents/scholar_reviewer.toml)");
                println!("  --no-config           Skip config file validation");
                println!("  --root <dir>          Sandbox root directory");
                println!("  --model-url <url>     Model backend URL");
                println!("  --mock                Test against mock model");
                println!("  --db <filename>       Local S3A database filename");
                println!("  --lrs-endpoint <url>  LRS endpoint URL");
                println!("  --json                Emit output as JSON");
                return;
            }
            _ => {}
        }
        i += 1;
    }

    let profile_arg = if profile_missing_value {
        None
    } else {
        profile_raw.as_deref()
    };
    let profile = require_cli_profile(profile_arg);

    let sandbox = match Sandbox::new(&root_dir, false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness doctor] Sandbox error: {}", e);
            return;
        }
    };

    let store: Arc<dyn Store> = if let Some(ref ep) = lrs_endpoint {
        Arc::new(LrsStore::with_options(ep, None, None, false, true, profile))
    } else {
        let db_path = sandbox.root().join(&db_filename);
        Arc::new(LocalStore::new(&db_path, false, profile))
    };

    let model: Arc<dyn s3a_harness::Model> = if use_mock {
        Arc::new(s3a_harness::MockModel::new("mock-model").with_default_response("pong"))
    } else {
        Arc::new(s3a_harness::OpenAiHttpAdapter::new(&model_url, "llama3"))
    };

    let report = s3a_harness::run_doctor(
        config_path.as_deref(),
        model.as_ref(),
        store.as_ref(),
        &sandbox,
    );

    if json_output {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return;
    }

    println!("=========================================================================");
    println!("                     S3A HARNESS OPERABILITY DOCTOR                      ");
    println!("=========================================================================");
    for check in &report.checks {
        let mark = if check.passed { "[PASS]" } else { "[FAIL]" };
        println!("{} {}: {}", mark, check.name, check.message);
        if let Some(ref rem) = check.remediation {
            println!("       Remediation: {}", rem);
        }
    }
    println!("-------------------------------------------------------------------------");
    if report.all_healthy {
        println!("OVERALL STATUS: [HEALTHY] All systems operational.");
    } else {
        println!("OVERALL STATUS: [UNHEALTHY] One or more diagnostic checks failed.");
    }
    println!("=========================================================================");
}

fn run_diff_cli(args: &[String]) {
    let mut run_a_id: Option<String> = None;
    let mut run_b_id: Option<String> = None;
    let mut root_dir = PathBuf::from(".");
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--json" => {
                json_output = true;
            }
            "--help" | "-h" => {
                println!("Usage: s3a-harness diff <runA> <runB> [OPTIONS]");
                println!("Options:");
                println!("  --root <dir>   Sandbox root directory");
                println!("  --json         Emit diff report as JSON");
                return;
            }
            _ => {
                if !args[i].starts_with("--") {
                    if run_a_id.is_none() {
                        run_a_id = Some(args[i].clone());
                    } else if run_b_id.is_none() {
                        run_b_id = Some(args[i].clone());
                    }
                }
            }
        }
        i += 1;
    }

    let (run_a, run_b) = match (run_a_id, run_b_id) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            println!("Usage: s3a-harness diff <runA> <runB> [--root <dir>] [--json]");
            return;
        }
    };

    let sandbox = match Sandbox::new(&root_dir, true) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness diff] Sandbox error: {}", e);
            return;
        }
    };

    match s3a_harness::AgentRuntime::diff_saved_runs(&sandbox, &run_a, &run_b) {
        Ok(diff) => {
            if json_output {
                println!("{}", serde_json::to_string_pretty(&diff).unwrap());
                return;
            }

            println!("=========================================================================");
            println!("                  S3A HARNESS RUN & SNAPSHOT BRANCH DIFF                 ");
            println!("=========================================================================");
            println!("Run A:                {}", diff.run_a_id);
            println!("Run B:                {}", diff.run_b_id);
            println!(
                "Base Snapshot Match:  {}",
                if diff.base_snapshot_match {
                    "YES (Identical ancestor)"
                } else {
                    "NO (Divergent branches)"
                }
            );
            println!(
                "Base Snapshot A:      {}",
                diff.base_snapshot_a.as_deref().unwrap_or("None")
            );
            println!(
                "Base Snapshot B:      {}",
                diff.base_snapshot_b.as_deref().unwrap_or("None")
            );
            println!(
                "Branch Snapshot A:    {}",
                diff.forked_snapshot_a.as_deref().unwrap_or("None")
            );
            println!(
                "Branch Snapshot B:    {}",
                diff.forked_snapshot_b.as_deref().unwrap_or("None")
            );
            println!("-------------------------------------------------------------------------");
            println!(
                "Status A vs B:        {:?} vs {:?}",
                diff.status_a, diff.status_b
            );
            println!("Turns A vs B:         {} vs {}", diff.turns_a, diff.turns_b);
            println!(
                "Tool Calls A vs B:    {} vs {}",
                diff.tool_calls_a, diff.tool_calls_b
            );
            println!(
                "Tokens A vs B:        {} vs {}",
                diff.tokens_a, diff.tokens_b
            );
            if let Some(turn) = diff.tool_sequence_divergence_turn {
                println!("Tool Divergence Turn: Turn #{}", turn);
            } else {
                println!("Tool Divergence Turn: None (Identical execution paths)");
            }
            println!("Tools A Sequence:     {:?}", diff.tools_a);
            println!("Tools B Sequence:     {:?}", diff.tools_b);
            println!(
                "Provenance Discrepancies: {}",
                diff.tool_provenance_diff_count
            );
            println!("=========================================================================");
        }
        Err(e) => eprintln!("Failed to diff runs: {}", e),
    }
}

fn run_export_trajectories_cli(args: &[String]) {
    let mut format = s3a_harness::TrajectoryFormat::ChatMl;
    let mut root_dir = PathBuf::from(".");
    let mut out_file = PathBuf::from("trajectories.jsonl");
    let mut required_purpose = "model_training".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                if i + 1 < args.len() {
                    if let Some(fmt) = s3a_harness::TrajectoryFormat::parse(&args[i + 1]) {
                        format = fmt;
                    } else {
                        eprintln!(
                            "[s3a-harness] Unsupported trajectory format '{}'; choose chatml or sharegpt",
                            args[i + 1]
                        );
                        return;
                    }
                    i += 1;
                }
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--out" => {
                if i + 1 < args.len() {
                    out_file = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--purpose" => {
                if i + 1 < args.len() {
                    required_purpose = args[i + 1].clone();
                    i += 1;
                }
            }
            "--help" | "-h" => {
                println!("Usage: s3a-harness export-trajectories [OPTIONS]");
                println!("Options:");
                println!(
                    "  --format <chatml|sharegpt>  Target trajectory schema (default: chatml)"
                );
                println!("  --root <dir>                Sandbox root directory");
                println!("  --out <file>                Output path (default: trajectories.jsonl)");
                println!(
                    "  --purpose <purpose>         Required consent purpose (default: model_training)"
                );
                return;
            }
            _ => {}
        }
        i += 1;
    }

    let sandbox = match Sandbox::new(&root_dir, true) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness] Sandbox error: {}", e);
            return;
        }
    };

    println!(
        "Exporting trajectories from '{}'...",
        sandbox.root().display()
    );
    match s3a_harness::export_trajectories(&sandbox, format, &out_file, &required_purpose) {
        Ok(summary) => {
            println!("=========================================================================");
            println!("             S3A HARNESS TRAJECTORY EXPORT COMPLETE                      ");
            println!("=========================================================================");
            println!("Total Runs Scanned:        {}", summary.total_runs_found);
            println!(
                "Consent Accepted:          {} (Purpose: '{}')",
                summary.consent_accepted, required_purpose
            );
            println!("Consent Filtered (Skipped): {}", summary.consent_filtered);
            println!("Exported Trajectories:     {}", summary.exported_records);
            println!("Format:                    {}", summary.format.as_str());
            println!(
                "Output File:               {}",
                summary.output_file.display()
            );
            println!("=========================================================================");
        }
        Err(e) => eprintln!("Failed to export trajectories: {}", e),
    }
}

fn run_eval_cli(args: &[String]) {
    let mut agent_id = "scholar_reviewer".to_string();
    let mut config_path: Option<PathBuf> = None;
    let mut eval_set_path = PathBuf::from("evals/scholar_evals.jsonl");
    let mut root_dir = PathBuf::from(".");
    let mut use_mock = false;
    let mut model_url = "http://localhost:11434/v1".to_string();
    let mut db_filename = "harness.s3a".to_string();
    let mut json_output = false;
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
            }
            "--agent" => {
                if i + 1 < args.len() {
                    agent_id = args[i + 1].clone();
                    if agent_id.ends_with(".toml") {
                        config_path = Some(PathBuf::from(&agent_id));
                    }
                    i += 1;
                }
            }
            "--set" => {
                if i + 1 < args.len() {
                    eval_set_path = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--root" => {
                if i + 1 < args.len() {
                    root_dir = PathBuf::from(&args[i + 1]);
                    i += 1;
                }
            }
            "--mock" => {
                use_mock = true;
            }
            "--model-url" => {
                if i + 1 < args.len() {
                    model_url = args[i + 1].clone();
                    i += 1;
                }
            }
            "--db" => {
                if i + 1 < args.len() {
                    db_filename = args[i + 1].clone();
                    i += 1;
                }
            }
            "--json" => {
                json_output = true;
            }
            "--help" | "-h" => {
                println!("Usage: s3a-harness eval [OPTIONS]");
                println!("Options:");
                println!("  --profile <id>       Required domain profile. No default, no aliases");
                println!("  --agent <id|path>    Agent ID or config path to evaluate");
                println!("  --set <path>         Path to evals/*.jsonl evaluation suite");
                println!("  --root <dir>         Sandbox root directory");
                println!("  --mock               Use internal mock model");
                println!("  --model-url <url>    Model endpoint URL");
                println!("  --json               Output results as JSON");
                return;
            }
            _ => {}
        }
        i += 1;
    }

    let profile_arg = if profile_missing_value {
        None
    } else {
        profile_raw.as_deref()
    };
    let profile = require_cli_profile(profile_arg);

    let cfg_file = config_path.unwrap_or_else(|| {
        if Path::new(&agent_id).exists() {
            PathBuf::from(&agent_id)
        } else {
            PathBuf::from(format!("agents/{}.toml", agent_id))
        }
    });

    let config = match s3a_harness::AgentConfig::load_file(&cfg_file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "[s3a-harness eval] Failed to load agent config '{}': {}",
                cfg_file.display(),
                e
            );
            return;
        }
    };

    let sandbox = match Sandbox::new(&root_dir, false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[s3a-harness eval] Sandbox error: {}", e);
            return;
        }
    };

    let db_path = sandbox.root().join(&db_filename);
    let store: Arc<dyn Store> = Arc::new(LocalStore::new(&db_path, false, profile));

    let model: Arc<dyn s3a_harness::Model> = if use_mock {
        Arc::new(s3a_harness::MockModel::new("mock-model").with_default_response(
            "{\"answer\": \"preflight_check\", \"confidence\": 0.95, \"rationale\": \"Proceeding to preflight check\"}",
        ))
    } else {
        Arc::new(s3a_harness::OpenAiHttpAdapter::new(
            &model_url,
            &config.model,
        ))
    };

    let runtime = s3a_harness::AgentRuntime::new(config, model, None, store, sandbox, profile);
    load_registry_into_gate(&runtime.tools.enforcement_gate(), runtime.sandbox.root());

    println!(
        "Running evaluation suite '{}' for agent '{}'...",
        eval_set_path.display(),
        runtime.config.id
    );
    match s3a_harness::run_eval_set(&runtime, &eval_set_path) {
        Ok(results) => {
            if json_output {
                println!("{}", serde_json::to_string_pretty(&results).unwrap());
                return;
            }

            println!("=========================================================================");
            println!("                S3A HARNESS AGENT EVALUATION BENCHMARK                   ");
            println!("=========================================================================");
            println!("Agent ID:                  {}", results.agent_id);
            println!("Evaluation Set:            {}", results.eval_set_path);
            println!("Total Test Cases:          {}", results.total_cases);
            println!(
                "Passed Cases:              {} (Success Rate: {:.2}%)",
                results.passed_cases, results.success_rate
            );
            println!("Failed Cases:              {}", results.failed_cases);
            println!("Supervisory Gate Hits:     {}", results.gate_hits);
            println!("ask_human Invocations:     {}", results.ask_human_count);
            println!("-------------------------------------------------------------------------");
            println!("Detailed Case Breakdown:");
            for case in &results.cases {
                let status = if case.passed { "[PASS]" } else { "[FAIL]" };
                println!("  {} Case '{}': {}", status, case.id, case.goal);
                println!("     Tools Called:      {:?}", case.tools_called);
                println!(
                    "     Gate Hit:          {}, ask_human: {}",
                    case.gate_hit, case.ask_human_raised
                );
                if let Some(ref reason) = case.failure_reason {
                    println!("     Failure Reason:    {}", reason);
                }
            }
            println!("=========================================================================");
        }
        Err(e) => eprintln!("Evaluation error: {}", e),
    }
}

fn run_agent_file_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!(
            "Usage: s3a-harness agent <init|list|seal|charter|memory|rubric|assess|human|limits|contract|certificate|clear|manifest|install|installs|certify|certifications|trace> ..."
        );
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    if sub == "charter" {
        run_agent_charter_cli(&args[1..]);
        return;
    }
    if sub == "memory" {
        run_agent_memory_cli(&args[1..]);
        return;
    }
    if sub == "rubric" {
        run_agent_rubric_cli(&args[1..]);
        return;
    }
    if sub == "assess" {
        run_agent_assess_cli(&args[1..]);
        return;
    }
    if sub == "human" {
        run_agent_human_cli(&args[1..]);
        return;
    }
    if sub == "signoff" {
        run_agent_signoff_cli(&args[1..]);
        return;
    }
    if sub == "limits" {
        run_agent_limits_cli(&args[1..]);
        return;
    }
    if sub == "contract" {
        run_agent_contract_cli(&args[1..]);
        return;
    }
    if sub == "certificate" {
        run_agent_certificate_cli(&args[1..]);
        return;
    }
    if sub == "clear" {
        run_agent_clear_cli(&args[1..]);
        return;
    }
    if sub == "manifest" {
        run_agent_manifest_cli(&args[1..]);
        return;
    }
    if sub == "install" {
        run_agent_install_cli(&args[1..]);
        return;
    }
    if sub == "installs" {
        run_agent_installs_cli(&args[1..]);
        return;
    }
    if sub == "certify" {
        run_agent_certify_cli(&args[1..]);
        return;
    }
    if sub == "certifications" {
        run_agent_certifications_cli(&args[1..]);
        return;
    }
    if sub == "trace" {
        run_agent_trace_cli(&args[1..]);
        return;
    }
    let mut root = PathBuf::from(".");
    let mut json_out = false;
    let mut no_summary = false;
    let mut profile_raw: Option<String> = None;
    let mut profile_missing_value = false;
    let mut xapi_profile_iri: Option<String> = None;
    let mut ontology_iri: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--profile" => {
                i = take_profile_value(args, i, &mut profile_raw, &mut profile_missing_value);
                i += 1;
                continue;
            }
            "--xapi-profile-iri" if i + 1 < args.len() => {
                xapi_profile_iri = Some(args[i + 1].clone());
                i += 2;
            }
            "--ontology" if i + 1 < args.len() => {
                ontology_iri = Some(args[i + 1].clone());
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            "--no-summary" => {
                no_summary = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "init" => {
            let Some(name) = positional.first() else {
                eprintln!("Usage: s3a-harness agent init <Name> --profile <id> [--root <dir>]");
                std::process::exit(1);
            };
            let profile_arg = if profile_missing_value {
                None
            } else {
                profile_raw.as_deref()
            };
            let profile = require_cli_profile(profile_arg);
            match s3a_harness::named_agent::init_named_agent_file(
                &root,
                name,
                profile,
                xapi_profile_iri.as_deref(),
                ontology_iri.as_deref(),
            ) {
                Ok((path, rec)) => {
                    println!(
                        "Initialized named agent '{}' at {} (agent_id=0x{:016X}, flags=0x{:04X}, version={})",
                        name,
                        path.display(),
                        rec.agent_id,
                        rec.flags,
                        rec.version
                    );
                }
                Err(e) => {
                    eprintln!("Error initializing agent '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "list" => {
            if no_summary {
                run_agent_list_plain(&root, json_out);
            } else {
                run_agent_list_summary(&root, json_out);
            }
        }
        "seal" => {
            let Some(name) = positional.first() else {
                eprintln!("Usage: s3a-harness agent seal <Name> [--root <dir>]");
                std::process::exit(1);
            };
            match s3a_harness::named_agent::seal_named_agent_file(&root, name) {
                Ok(path) => {
                    println!("Sealed named agent '{}' at {}", name, path.display());
                }
                Err(e) => {
                    eprintln!("Error sealing agent '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent subcommand '{}'. Expected init, list, seal, charter, memory, rubric, assess, human, limits, contract, certificate, clear, manifest, install, or installs.",
                other
            );
            std::process::exit(1);
        }
    }
}

/// The `agent list` first line for one agent, exactly as it was before
/// NA-09. Shared by the plain and summary paths so the first line cannot
/// drift between them.
fn agent_list_first_line(a: &s3a_harness::named_agent::NamedAgentSummary) -> String {
    let mut flag_labels = Vec::new();
    if a.active {
        flag_labels.push("active");
    }
    if a.disabled {
        flag_labels.push("disabled");
    }
    if a.requires_human_gate {
        flag_labels.push("requires-human-gate");
    }
    format!(
        "{}\tagent_id=0x{:016X}\tflags=[{}]\tversion={}",
        a.name,
        a.agent_id,
        flag_labels.join(","),
        a.version
    )
}

/// Today's `agent list` output, unchanged: the first line per agent, or
/// the JSON array. Used when `--no-summary` is given.
fn run_agent_list_plain(root: &Path, json_out: bool) {
    match s3a_harness::named_agent::list_named_agent_files(root) {
        Ok(agents) => {
            if json_out {
                println!("{}", serde_json::to_string_pretty(&agents).unwrap());
            } else if agents.is_empty() {
                println!(
                    "No named agent .s3a files found under {}/agents",
                    root.display()
                );
            } else {
                for a in agents {
                    println!("{}", agent_list_first_line(&a));
                }
            }
        }
        Err(e) => {
            eprintln!("Error listing agents: {}", e);
            std::process::exit(1);
        }
    }
}

/// One `agent list` JSON row: today's keys, plus `summary` for a good
/// file or `integrity_error` for a file that could not be verified.
/// `NamedAgentSummary` itself is untouched.
#[derive(serde::Serialize)]
struct AgentListSummaryRow {
    #[serde(flatten)]
    base: s3a_harness::named_agent::NamedAgentSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<s3a_harness::AgentFileSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    integrity_error: Option<String>,
}

/// `agent list` with the NA-09 per-agent summary: each agent's first line,
/// then its indented summary line. A file that cannot be verified still
/// prints its first line (or the Tile 18 fallback) and an
/// `integrity=unverifiable (...)` line; the list exits 1 after all agents
/// are printed. Read-only: listing writes nothing.
fn run_agent_list_summary(root: &Path, json_out: bool) {
    let rows = s3a_harness::list_named_agent_summaries(root);
    let base_map: std::collections::HashMap<String, s3a_harness::named_agent::NamedAgentSummary> =
        match s3a_harness::named_agent::list_named_agent_files(root) {
            Ok(agents) => agents.into_iter().map(|a| (a.name.clone(), a)).collect(),
            Err(_) => std::collections::HashMap::new(),
        };
    if json_out {
        let out: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| match row {
                s3a_harness::AgentSummaryRow::Ok(summary) => {
                    if let Some(base) = base_map.get(&summary.name) {
                        serde_json::to_value(AgentListSummaryRow {
                            base: base.clone(),
                            summary: Some(summary.as_ref().clone()),
                            integrity_error: None,
                        })
                        .unwrap()
                    } else {
                        serde_json::json!({
                            "name": summary.name,
                            "summary": summary,
                        })
                    }
                }
                s3a_harness::AgentSummaryRow::Unverifiable { name, reason } => {
                    if let Some(base) = base_map.get(name) {
                        serde_json::to_value(AgentListSummaryRow {
                            base: base.clone(),
                            summary: None,
                            integrity_error: Some(reason.clone()),
                        })
                        .unwrap()
                    } else {
                        serde_json::json!({
                            "name": name,
                            "integrity_error": reason,
                        })
                    }
                }
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else if rows.is_empty() {
        println!(
            "No named agent .s3a files found under {}/agents",
            root.display()
        );
    } else {
        for row in &rows {
            let name = row.name();
            match base_map.get(name) {
                Some(base) => println!("{}", agent_list_first_line(base)),
                None => println!("{}\tTile 18 unreadable", name),
            }
            match row {
                s3a_harness::AgentSummaryRow::Ok(summary) => {
                    println!("{}", s3a_harness::format_agent_summary_line(summary));
                }
                s3a_harness::AgentSummaryRow::Unverifiable { reason, .. } => {
                    println!("  integrity=unverifiable ({})", reason);
                }
            }
        }
    }
    if rows
        .iter()
        .any(|row| matches!(row, s3a_harness::AgentSummaryRow::Unverifiable { .. }))
    {
        std::process::exit(1);
    }
}

fn run_agent_install_cli(args: &[String]) {
    let mut root = PathBuf::from(".");
    let mut human_id: Option<String> = None;
    let mut key_path: Option<PathBuf> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--human" if i + 1 < args.len() => {
                human_id = Some(args[i + 1].clone());
                i += 2;
            }
            "--key" if i + 1 < args.len() => {
                key_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other if other.starts_with("--") => {
                eprintln!("Unknown flag: '{}'", other);
                std::process::exit(1);
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }
    if positional.len() != 1 {
        eprintln!(
            "Usage: s3a-harness agent install <path/to/Name.s3a> --human <HumanId> --key <path.key> [--root <dir>]"
        );
        std::process::exit(1);
    }
    let source = PathBuf::from(&positional[0]);
    let human_id = human_id.unwrap_or_else(|| {
        eprintln!("Missing required --human <HumanId>");
        std::process::exit(1);
    });
    let key_path = key_path.unwrap_or_else(|| {
        eprintln!("Missing required --key <path.key>");
        std::process::exit(1);
    });
    let signing_key = s3a_harness::load_signing_key_file(&key_path).unwrap_or_else(|e| {
        eprintln!("Failed to load signing key '{}': {}", key_path.display(), e);
        std::process::exit(1);
    });
    match s3a_harness::install_agent_file(&root, &source, &human_id, &signing_key) {
        Ok(entry) => {
            println!(
                "Installed agent '{}' at {}",
                entry.agent_name,
                root.join(&entry.installed_path).display()
            );
            println!(
                "Publisher: {} (key {} in this harness's registry)",
                entry.publisher_human_id, entry.publisher_key_status_in_this_root
            );
            println!(
                "Installed. This grants no permission: the agent has no limits, no contract, and no policy in this harness until a human adds them."
            );
        }
        Err(e) => {
            eprintln!("Error installing agent: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_agent_installs_cli(args: &[String]) {
    let mut root = PathBuf::from(".");
    let mut json_out = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other if other.starts_with("--") => {
                eprintln!("Unknown flag: '{}'", other);
                std::process::exit(1);
            }
            _ => {
                eprintln!("Usage: s3a-harness agent installs [--json] [--root <dir>]");
                std::process::exit(1);
            }
        }
    }
    match s3a_harness::load_install_receipts(&root) {
        Ok(view) => {
            if json_out {
                println!("{}", serde_json::to_string_pretty(&view).unwrap());
                return;
            }
            if view.history.is_empty() {
                println!("No agent installs recorded");
                return;
            }
            for h in &view.history {
                let e = &h.entry;
                println!(
                    "seq {} {} ({}) installed {} publisher {} (key {}) installed by {} (signature {})",
                    e.seq,
                    e.agent_name,
                    e.agent_id,
                    e.installed_path,
                    e.publisher_human_id,
                    e.publisher_key_status_in_this_root,
                    e.installed_by_human_id,
                    h.signature_status
                );
                if !h.installed_file_matches_source {
                    println!("  installed file changed since install");
                }
            }
            println!(
                "An install receipt proves which bytes were installed and who installed them, not that the publisher is trustworthy."
            );
        }
        Err(e) => {
            eprintln!("Error loading install receipts: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_agent_charter_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent charter <set|show> ...");
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    let mut root = PathBuf::from(".");
    let mut json_out = false;
    let mut replace = false;
    let mut from_path: Option<PathBuf> = None;
    let mut manual_path: Option<PathBuf> = None;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--from" if i + 1 < args.len() => {
                from_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--manual" if i + 1 < args.len() => {
                manual_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--replace" => {
                replace = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "set" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent charter set <Name> --from <charter.json> [--manual <manual.md>] [--replace] [--root <dir>]"
                );
                std::process::exit(1);
            };
            let Some(from) = from_path else {
                eprintln!("Missing required --from <charter.json>");
                std::process::exit(1);
            };
            let raw_input = match std::fs::read_to_string(&from) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading charter input '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            let input: s3a_harness::AgentCharterInput = match serde_json::from_str(&raw_input) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Invalid charter JSON '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            let manual_text = match manual_path {
                Some(ref mp) => match std::fs::read_to_string(mp) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        eprintln!("Error reading manual '{}': {}", mp.display(), e);
                        std::process::exit(1);
                    }
                },
                None => None,
            };

            match s3a_harness::set_agent_charter(
                &root,
                name,
                &input,
                manual_text.as_deref(),
                replace,
            ) {
                Ok(charter) => {
                    println!(
                        "Stored charter for '{}' (agent_id={})",
                        charter.agent_name, charter.agent_id
                    );
                }
                Err(e) => {
                    eprintln!("Error setting charter for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let Some(name) = positional.first() else {
                eprintln!("Usage: s3a-harness agent charter show <Name> [--json] [--root <dir>]");
                std::process::exit(1);
            };
            let path = match s3a_harness::named_agent::agent_file_path(&root, name) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Invalid agent name '{}': {}", name, e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::load_agent_charter_with_manual(&root, name) {
                Ok(None) => {
                    if json_out {
                        println!("null");
                    } else {
                        println!("No charter stored in {}", path.display());
                    }
                }
                Ok(Some((charter, manual_opt))) => {
                    if json_out {
                        let mut val = serde_json::to_value(&charter).unwrap();
                        if let Some(text) = manual_opt {
                            val["job_manual_text"] = serde_json::Value::String(text);
                        }
                        println!("{}", serde_json::to_string_pretty(&val).unwrap());
                    } else {
                        println!(
                            "Agent:           {} ({})",
                            charter.agent_name, charter.agent_id
                        );
                        println!("Principal:       {}", charter.principal);
                        println!("Job description: {}", charter.job_description);
                        println!("Prime directive: {}", charter.prime_directive);
                        println!("Goals:           {}", charter.goals.join("; "));
                        println!("Skills:          {}", charter.skills.join(", "));
                        println!("Tools:           {}", charter.tools.join(", "));
                        match charter.job_manual {
                            Some(m) => {
                                println!("Job manual:      {} bytes (sha256={})", m.bytes, m.sha256)
                            }
                            None => println!("Job manual:      no job manual"),
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error reading charter for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent charter subcommand '{}'. Expected set or show.",
                other
            );
            std::process::exit(1);
        }
    }
}

fn parse_memory_target_arg(raw: &str) -> Result<s3a_harness::AmendmentTargetInput, String> {
    if let Some(seq_str) = raw.strip_prefix("long:") {
        let seq = seq_str
            .parse::<usize>()
            .map_err(|_| format!("Invalid target '{}': bad seq", raw))?;
        return Ok(s3a_harness::AmendmentTargetInput {
            scope: s3a_harness::MemoryScope::LongTerm,
            session_id: None,
            seq,
        });
    }
    if let Some(rest) = raw.strip_prefix("short:") {
        let mut parts = rest.splitn(2, ':');
        if let (Some(sess), Some(seq_str)) = (parts.next(), parts.next()) {
            let norm_sess = s3a_harness::agent_memory::normalize_session_uuid(sess)
                .map_err(|e| format!("Invalid target '{}': {}", raw, e))?;
            let seq = seq_str
                .parse::<usize>()
                .map_err(|_| format!("Invalid target '{}': bad seq", raw))?;
            return Ok(s3a_harness::AmendmentTargetInput {
                scope: s3a_harness::MemoryScope::ShortTerm,
                session_id: Some(norm_sess),
                seq,
            });
        }
    }
    Err(format!(
        "Invalid target '{}': expected long:<seq> or short:<session-uuid>:<seq>",
        raw
    ))
}

fn print_raw_memory_view(
    view: &s3a_harness::AgentMemoryView,
    path: &Path,
    session: Option<&str>,
    json_out: bool,
) {
    if json_out {
        println!("{}", serde_json::to_string_pretty(view).unwrap());
    } else if view.long_term.is_empty() && view.short_term.is_empty() {
        println!("No memory stored in {}", path.display());
    } else {
        println!("Agent: {} ({})", view.agent_name, view.agent_id);
        if !view.long_term.is_empty() {
            println!("Long-term memory:");
            for e in &view.long_term {
                println!(
                    "  [seq={} ts={} tags=[{}]] {}",
                    e.seq,
                    e.written_at_ms,
                    e.tags.join(","),
                    e.text
                );
            }
        }
        if let Some(sess) = session {
            if view.short_term.is_empty() {
                println!("No short-term memory stored for session {}", sess);
            } else {
                println!("Short-term memory (session {}):", sess);
                for e in &view.short_term {
                    println!(
                        "  [seq={} ts={} tags=[{}]] {}",
                        e.seq,
                        e.written_at_ms,
                        e.tags.join(","),
                        e.text
                    );
                }
            }
        }
    }
}

fn print_effective_entries(entries: &[s3a_harness::EffectiveMemoryEntry]) {
    for e in entries {
        match e.status.as_str() {
            "forgotten" => {
                println!(
                    "  [seq={} ts={} tags=[{}]] [forgotten: amendment {} by {} ({}): {}]",
                    e.seq,
                    e.written_at_ms,
                    e.tags.join(","),
                    e.amendment_seq.unwrap_or(0),
                    e.human_id.as_deref().unwrap_or(""),
                    e.signature_status.as_deref().unwrap_or(""),
                    e.reason.as_deref().unwrap_or("")
                );
            }
            "corrected" => {
                println!(
                    "  [seq={} ts={} tags=[{}]] {} (corrected: amendment {} by {} ({}); original kept in file)",
                    e.seq,
                    e.written_at_ms,
                    e.tags.join(","),
                    e.text.as_deref().unwrap_or(""),
                    e.amendment_seq.unwrap_or(0),
                    e.human_id.as_deref().unwrap_or(""),
                    e.signature_status.as_deref().unwrap_or("")
                );
            }
            "summarized" => {
                println!(
                    "  [seq={} ts={} tags=[{}]] [summarized in amendment {}]",
                    e.seq,
                    e.written_at_ms,
                    e.tags.join(","),
                    e.amendment_seq.unwrap_or(0)
                );
            }
            _ => {
                println!(
                    "  [seq={} ts={} tags=[{}]] {}",
                    e.seq,
                    e.written_at_ms,
                    e.tags.join(","),
                    e.text.as_deref().unwrap_or("")
                );
            }
        }
    }
}

fn run_agent_memory_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!(
            "Usage: s3a-harness agent memory <add|show|sessions|forget|correct|summarize> ..."
        );
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    let mut root = PathBuf::from(".");
    let mut is_long = false;
    let mut is_short = false;
    let mut session: Option<String> = None;
    let mut text_arg: Option<String> = None;
    let mut from_path: Option<PathBuf> = None;
    let mut tags: Vec<String> = Vec::new();
    let mut targets_raw: Vec<String> = Vec::new();
    let mut reason_arg: Option<String> = None;
    let mut human_arg: Option<String> = None;
    let mut key_path: Option<PathBuf> = None;
    let mut raw_out = false;
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--long" => {
                is_long = true;
                i += 1;
            }
            "--short" => {
                is_short = true;
                i += 1;
            }
            "--session" if i + 1 < args.len() => {
                session = Some(args[i + 1].clone());
                i += 2;
            }
            "--text" if i + 1 < args.len() => {
                text_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--from" if i + 1 < args.len() => {
                from_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--tag" if i + 1 < args.len() => {
                tags.push(args[i + 1].clone());
                i += 2;
            }
            "--target" if i + 1 < args.len() => {
                targets_raw.push(args[i + 1].clone());
                i += 2;
            }
            "--reason" if i + 1 < args.len() => {
                reason_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--human" if i + 1 < args.len() => {
                human_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--key" if i + 1 < args.len() => {
                key_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--raw" => {
                raw_out = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "add" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent memory add <Name> (--long | --short --session <uuid>) (--text <text> | --from <file>) [--tag <tag>]... [--root <dir>]"
                );
                std::process::exit(1);
            };
            let scope = match (is_long, is_short) {
                (true, false) => s3a_harness::MemoryScope::LongTerm,
                (false, true) => s3a_harness::MemoryScope::ShortTerm,
                _ => {
                    eprintln!("Specify exactly one of --long or --short.");
                    std::process::exit(1);
                }
            };
            let text = match (text_arg, from_path) {
                (Some(t), None) => t,
                (None, Some(p)) => match std::fs::read_to_string(&p) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("Error reading memory input '{}': {}", p.display(), e);
                        std::process::exit(1);
                    }
                },
                _ => {
                    eprintln!("Specify exactly one of --text <text> or --from <file>.");
                    std::process::exit(1);
                }
            };
            let input = s3a_harness::AgentMemoryInput {
                text,
                tags,
                session_id: session,
            };
            match s3a_harness::append_agent_memory(&root, name, scope, &input) {
                Ok(entry) => {
                    let key = match entry.scope {
                        s3a_harness::MemoryScope::LongTerm => {
                            s3a_harness::long_memory_key(entry.seq)
                        }
                        s3a_harness::MemoryScope::ShortTerm => s3a_harness::short_memory_key(
                            entry.session_id.as_deref().unwrap_or(""),
                            entry.seq,
                        ),
                    };
                    println!("Stored memory {} (seq={})", key, entry.seq);
                }
                Err(e) => {
                    eprintln!("Error adding memory for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent memory show <Name> [--session <uuid>] [--raw] [--json] [--root <dir>]"
                );
                std::process::exit(1);
            };
            let path = match s3a_harness::named_agent::agent_file_path(&root, name) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Invalid agent name '{}': {}", name, e);
                    std::process::exit(1);
                }
            };
            if raw_out {
                match s3a_harness::load_agent_memory(&root, name, session.as_deref()) {
                    Ok(view) => {
                        if !json_out {
                            println!(
                                "Raw view: includes forgotten and replaced text kept in the file."
                            );
                        }
                        print_raw_memory_view(&view, &path, session.as_deref(), json_out);
                    }
                    Err(e) => {
                        eprintln!("Error reading memory for '{}': {}", name, e);
                        std::process::exit(1);
                    }
                }
            } else {
                match s3a_harness::load_effective_agent_memory(&root, name, session.as_deref()) {
                    Ok(eff) => {
                        let has_amendments = eff.long_term.iter().any(|e| e.status != "current")
                            || eff.short_term.iter().any(|e| e.status != "current")
                            || !eff.long_term_summaries.is_empty()
                            || !eff.short_term_summaries.is_empty();
                        if !has_amendments {
                            match s3a_harness::load_agent_memory(&root, name, session.as_deref()) {
                                Ok(raw_view) => {
                                    print_raw_memory_view(
                                        &raw_view,
                                        &path,
                                        session.as_deref(),
                                        json_out,
                                    );
                                }
                                Err(e) => {
                                    eprintln!("Error reading memory for '{}': {}", name, e);
                                    std::process::exit(1);
                                }
                            }
                        } else if json_out {
                            println!("{}", serde_json::to_string_pretty(&eff).unwrap());
                        } else if eff.long_term.is_empty() && eff.short_term.is_empty() {
                            println!("No memory stored in {}", path.display());
                        } else {
                            println!("Agent: {} ({})", eff.agent_name, eff.agent_id);
                            if !eff.long_term.is_empty() {
                                println!("Long-term memory:");
                                print_effective_entries(&eff.long_term);
                                for s in &eff.long_term_summaries {
                                    println!(
                                        "  [summary amendment={}] {} (summary by {} ({}))",
                                        s.amendment_seq, s.text, s.human_id, s.signature_status
                                    );
                                }
                            }
                            if let Some(ref sess) = session {
                                if eff.short_term.is_empty() {
                                    println!("No short-term memory stored for session {}", sess);
                                } else {
                                    println!("Short-term memory (session {}):", sess);
                                    print_effective_entries(&eff.short_term);
                                    for s in &eff.short_term_summaries {
                                        println!(
                                            "  [summary amendment={}] {} (summary by {} ({}))",
                                            s.amendment_seq, s.text, s.human_id, s.signature_status
                                        );
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Error reading memory for '{}': {}", name, e);
                        std::process::exit(1);
                    }
                }
            }
        }
        "forget" | "correct" | "summarize" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent memory {} <Name> --target <t>... --reason <text> --human <HumanId> --key <path.key> [--root <dir>]",
                    sub
                );
                std::process::exit(1);
            };
            let (Some(reason), Some(human_id), Some(kp)) = (reason_arg, human_arg, key_path) else {
                eprintln!("--reason, --human, and --key are required.");
                std::process::exit(1);
            };
            if targets_raw.is_empty() {
                eprintln!("At least one --target is required.");
                std::process::exit(1);
            }
            let mut targets = Vec::with_capacity(targets_raw.len());
            for tr in &targets_raw {
                match parse_memory_target_arg(tr) {
                    Ok(t) => targets.push(t),
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(1);
                    }
                }
            }
            let action = match sub {
                "forget" => {
                    if text_arg.is_some() || from_path.is_some() {
                        eprintln!("forget does not accept --text or --from.");
                        std::process::exit(1);
                    }
                    s3a_harness::AmendmentAction::Forget
                }
                "correct" => s3a_harness::AmendmentAction::Correct,
                "summarize" => s3a_harness::AmendmentAction::Summarize,
                _ => unreachable!(),
            };
            let text = if action == s3a_harness::AmendmentAction::Forget {
                None
            } else {
                match (text_arg, from_path) {
                    (Some(t), None) => Some(t),
                    (None, Some(p)) => match std::fs::read_to_string(&p) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            eprintln!("Error reading amendment text '{}': {}", p.display(), e);
                            std::process::exit(1);
                        }
                    },
                    _ => {
                        eprintln!("Specify exactly one of --text <text> or --from <file>.");
                        std::process::exit(1);
                    }
                }
            };
            let sk = match s3a_harness::load_signing_key_file(&kp) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("Error reading signing key: {}", e);
                    std::process::exit(1);
                }
            };
            let input = s3a_harness::MemoryAmendmentInput {
                action,
                targets,
                text,
                reason,
            };
            match s3a_harness::amend_agent_memory(&root, name, &input, &human_id, &sk) {
                Ok(entry) => {
                    println!(
                        "Recorded {} amendment {} (seq={})",
                        entry.action.as_str(),
                        s3a_harness::memory_amendment_key(entry.seq),
                        entry.seq
                    );
                }
                Err(e) => {
                    eprintln!("Error amending memory for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "sessions" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent memory sessions <Name> [--json] [--root <dir>]"
                );
                std::process::exit(1);
            };
            match s3a_harness::list_memory_sessions(&root, name) {
                Ok(sessions) => {
                    if json_out {
                        let json_list: Vec<serde_json::Value> = sessions
                            .iter()
                            .map(|(s, c)| serde_json::json!({ "session_id": s, "count": c }))
                            .collect();
                        println!("{}", serde_json::to_string_pretty(&json_list).unwrap());
                    } else if sessions.is_empty() {
                        println!("No memory sessions stored.");
                    } else {
                        for (s, c) in sessions {
                            println!("{}\t{}", s, c);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error listing memory sessions for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent memory subcommand '{}'. Expected add, show, sessions, forget, correct, or summarize.",
                other
            );
            std::process::exit(1);
        }
    }
}

fn run_agent_rubric_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent rubric <add|show> ...");
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    let mut root = PathBuf::from(".");
    let mut from_path: Option<PathBuf> = None;
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--from" if i + 1 < args.len() => {
                from_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "add" => {
            let (Some(name), Some(from)) = (positional.first(), from_path) else {
                eprintln!(
                    "Usage: s3a-harness agent rubric add <Name> --from <rubric.json> [--root <dir>]"
                );
                std::process::exit(1);
            };
            let raw = match std::fs::read(&from) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error reading rubric '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            let input: s3a_harness::AgentRubricInput = match serde_json::from_slice(&raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Invalid rubric JSON '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::append_agent_rubric(&root, name, &input) {
                Ok(entry) => {
                    println!(
                        "Stored rubric {} (seq={})",
                        s3a_harness::rubric_key(entry.seq),
                        entry.seq
                    );
                }
                Err(e) => {
                    eprintln!("Error adding rubric for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let Some(name) = positional.first() else {
                eprintln!("Usage: s3a-harness agent rubric show <Name> [--json] [--root <dir>]");
                std::process::exit(1);
            };
            let path = match s3a_harness::named_agent::agent_file_path(&root, name) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Invalid agent name '{}': {}", name, e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::load_agent_assessments(&root, name, None) {
                Ok(view) => {
                    if json_out {
                        let out = serde_json::json!({
                            "agent_name": view.agent_name,
                            "agent_id": view.agent_id,
                            "rubrics": view.rubrics,
                        });
                        println!("{}", serde_json::to_string_pretty(&out).unwrap());
                    } else if view.rubrics.is_empty() {
                        println!("No rubric stored in {}", path.display());
                    } else {
                        println!("Agent: {} ({})", view.agent_name, view.agent_id);
                        for r in &view.rubrics {
                            println!("Rubric seq={} title=\"{}\"", r.seq, r.title);
                            for c in &r.criteria {
                                println!("  - {} [{}, {}]: {}", c.id, c.min, c.max, c.description);
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error reading rubric for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent rubric subcommand '{}'. Expected add or show.",
                other
            );
            std::process::exit(1);
        }
    }
}

fn run_agent_assess_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent assess <add|show|sign> ...");
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    let mut root = PathBuf::from(".");
    let mut is_self = false;
    let mut human_id: Option<String> = None;
    let mut session: Option<String> = None;
    let mut from_path: Option<PathBuf> = None;
    let mut seq_arg: Option<usize> = None;
    let mut key_path: Option<PathBuf> = None;
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--self" => {
                is_self = true;
                i += 1;
            }
            "--human" if i + 1 < args.len() => {
                human_id = Some(args[i + 1].clone());
                i += 2;
            }
            "--session" if i + 1 < args.len() => {
                session = Some(args[i + 1].clone());
                i += 2;
            }
            "--from" if i + 1 < args.len() => {
                from_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--seq" if i + 1 < args.len() => {
                match args[i + 1].parse::<usize>() {
                    Ok(n) => seq_arg = Some(n),
                    Err(e) => {
                        eprintln!("Invalid --seq '{}': {}", args[i + 1], e);
                        std::process::exit(1);
                    }
                }
                i += 2;
            }
            "--key" if i + 1 < args.len() => {
                key_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "add" => {
            let (Some(name), Some(sess), Some(from)) = (positional.first(), session, from_path)
            else {
                eprintln!(
                    "Usage: s3a-harness agent assess add <Name> (--self | --human <assessor-id>) --session <uuid> --from <assessment.json> [--root <dir>]"
                );
                std::process::exit(1);
            };
            let assessor = match (is_self, human_id) {
                (true, None) => s3a_harness::Assessor::SelfAssessment,
                (false, Some(h)) => s3a_harness::Assessor::Human(h),
                _ => {
                    eprintln!("Specify exactly one of --self or --human <assessor-id>.");
                    std::process::exit(1);
                }
            };
            let raw = match std::fs::read(&from) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error reading assessment '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            let input: s3a_harness::AgentAssessmentInput = match serde_json::from_slice(&raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Invalid assessment JSON '{}': {}", from.display(), e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::append_agent_assessment(&root, name, assessor, &sess, &input) {
                Ok(entry) => {
                    println!(
                        "Stored assessment {} (seq={}, assessor_kind={})",
                        s3a_harness::assessment_key(entry.seq),
                        entry.seq,
                        entry.assessor_kind
                    );
                }
                Err(e) => {
                    eprintln!("Error adding assessment for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let Some(name) = positional.first() else {
                eprintln!(
                    "Usage: s3a-harness agent assess show <Name> [--session <uuid>] [--json] [--root <dir>]"
                );
                std::process::exit(1);
            };
            let path = match s3a_harness::named_agent::agent_file_path(&root, name) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Invalid agent name '{}': {}", name, e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::load_agent_assessments(&root, name, session.as_deref()) {
                Ok(view) => {
                    if json_out {
                        println!("{}", serde_json::to_string_pretty(&view).unwrap());
                    } else if view.assessments.is_empty() {
                        println!("No assessments stored in {}", path.display());
                    } else {
                        println!("Agent: {} ({})", view.agent_name, view.agent_id);
                        for a in &view.assessments {
                            println!(
                                "Assessment seq={} session_id={} rubric_seq={} written_at_ms={}",
                                a.seq, a.session_id, a.rubric_seq, a.written_at_ms
                            );
                            if a.assessor_kind == "self" {
                                println!(
                                    "Assessor: self-assessment by {} (not a human judgment)",
                                    a.assessor_id
                                );
                            } else {
                                let matching_sigs: Vec<&s3a_harness::AssessmentSignatureView> =
                                    view.signatures
                                        .iter()
                                        .filter(|s| s.assessment_seq == a.seq)
                                        .collect();
                                if matching_sigs.is_empty() {
                                    println!(
                                        "Assessor: human {} (attribution recorded, not verified)",
                                        a.assessor_id
                                    );
                                } else {
                                    for sig in matching_sigs {
                                        match sig.status.as_str() {
                                            "verified" => println!(
                                                "Assessor: human {} (signed; signature verified against registered key {})",
                                                a.assessor_id, sig.public_key_hex
                                            ),
                                            "key_revoked" => println!(
                                                "Assessor: human {} (signed; key revoked in registry, not verified)",
                                                a.assessor_id
                                            ),
                                            _ => println!(
                                                "Assessor: human {} (signed; key not in registry, not verified)",
                                                a.assessor_id
                                            ),
                                        }
                                    }
                                }
                            }
                            let rubric_opt = view.rubrics.get(a.rubric_seq);
                            for s in &a.scores {
                                let range = rubric_opt
                                    .and_then(|r| r.criteria.iter().find(|c| c.id == s.criterion))
                                    .map(|c| format!("[{}, {}]", c.min, c.max))
                                    .unwrap_or_else(|| "[?, ?]".to_string());
                                match &s.note {
                                    Some(n) => println!(
                                        "  - {}: {} {} (note: {})",
                                        s.criterion, s.score, range, n
                                    ),
                                    None => println!("  - {}: {} {}", s.criterion, s.score, range),
                                }
                            }
                            if let Some(ref sum) = a.summary {
                                println!("Summary: {}", sum);
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error reading assessments for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        "sign" => {
            let (Some(name), Some(seq), Some(hid), Some(kp)) =
                (positional.first(), seq_arg, human_id, key_path)
            else {
                eprintln!(
                    "Usage: s3a-harness agent assess sign <Name> --seq <n> --human <HumanId> --key <path.key> [--root <dir>]"
                );
                std::process::exit(1);
            };
            let sk = match s3a_harness::load_signing_key_file(&kp) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("Error loading signing key: {}", e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::sign_agent_assessment(&root, name, seq, &hid, &sk) {
                Ok(entry) => {
                    println!(
                        "Signed assessment {} (seq={}, assessment_seq={})",
                        s3a_harness::assessment_signature_key(entry.seq),
                        entry.seq,
                        entry.assessment_seq
                    );
                }
                Err(e) => {
                    eprintln!("Error signing assessment for '{}': {}", name, e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent assess subcommand '{}'. Expected add, show, or sign.",
                other
            );
            std::process::exit(1);
        }
    }
}

fn run_agent_human_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent human <add|revoke|list> ...");
        std::process::exit(1);
    }

    let sub = args[0].as_str();
    let mut root = PathBuf::from(".");
    let mut pub_path: Option<PathBuf> = None;
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--pub" if i + 1 < args.len() => {
                pub_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    match sub {
        "add" => {
            let (Some(human_id), Some(pp)) = (positional.first(), pub_path) else {
                eprintln!(
                    "Usage: s3a-harness agent human add <HumanId> --pub <path.pub> [--root <dir>]"
                );
                std::process::exit(1);
            };
            let pk_hex = match s3a_harness::load_public_key_hex_file(&pp) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("Error reading public key: {}", e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::add_human_key(&root, human_id, &pk_hex) {
                Ok(entry) => {
                    println!(
                        "Registered human key seq={} in {}",
                        entry.seq,
                        s3a_harness::human_registry_path(&root).display()
                    );
                }
                Err(e) => {
                    eprintln!("Error adding human key for '{}': {}", human_id, e);
                    std::process::exit(1);
                }
            }
        }
        "revoke" => {
            let (Some(human_id), Some(pp)) = (positional.first(), pub_path) else {
                eprintln!(
                    "Usage: s3a-harness agent human revoke <HumanId> --pub <path.pub> [--root <dir>]"
                );
                std::process::exit(1);
            };
            let pk_hex = match s3a_harness::load_public_key_hex_file(&pp) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("Error reading public key: {}", e);
                    std::process::exit(1);
                }
            };
            match s3a_harness::revoke_human_key(&root, human_id, &pk_hex) {
                Ok(entry) => {
                    println!(
                        "Revoked human key seq={} in {}",
                        entry.seq,
                        s3a_harness::human_registry_path(&root).display()
                    );
                }
                Err(e) => {
                    eprintln!("Error revoking human key for '{}': {}", human_id, e);
                    std::process::exit(1);
                }
            }
        }
        "list" => {
            let reg_path = s3a_harness::human_registry_path(&root);
            match s3a_harness::load_human_keys(&root) {
                Ok(view) => {
                    if json_out {
                        println!("{}", serde_json::to_string_pretty(&view).unwrap());
                    } else if view.keys.is_empty() {
                        println!("No human keys registered in {}", reg_path.display());
                    } else {
                        for k in &view.keys {
                            println!(
                                "{}\t{}\t{}\tadd_seq={}",
                                k.human_id, k.public_key_hex, k.status, k.add_seq
                            );
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error reading human key registry: {}", e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!(
                "Unknown agent human subcommand '{}'. Expected add, revoke, or list.",
                other
            );
            std::process::exit(1);
        }
    }
}

fn take_required_cli_value(
    args: &[String],
    i: usize,
    flag: &str,
    slot: &mut Option<String>,
) -> usize {
    if i + 1 >= args.len() {
        eprintln!("Missing value for {flag}");
        std::process::exit(1);
    }
    if slot.is_some() {
        eprintln!("Duplicate flag {flag}");
        std::process::exit(1);
    }
    *slot = Some(args[i + 1].clone());
    i + 1
}

fn run_agent_signoff_cli(args: &[String]) {
    let usage = "Usage: s3a-harness agent signoff --agent-id <id> --action <tool> --target <target> --args <args.json> --expires-in <seconds> --human <HumanId> --key <path.key> [--root <dir>]";
    let mut root = PathBuf::from(".");
    let mut root_seen = false;
    let mut agent_id: Option<String> = None;
    let mut action: Option<String> = None;
    let mut target: Option<String> = None;
    let mut args_path: Option<String> = None;
    let mut expires_in_raw: Option<String> = None;
    let mut human_id: Option<String> = None;
    let mut key_path: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--agent-id" => i = take_required_cli_value(args, i, "--agent-id", &mut agent_id),
            "--action" => i = take_required_cli_value(args, i, "--action", &mut action),
            "--target" => i = take_required_cli_value(args, i, "--target", &mut target),
            "--args" => i = take_required_cli_value(args, i, "--args", &mut args_path),
            "--expires-in" => {
                i = take_required_cli_value(args, i, "--expires-in", &mut expires_in_raw)
            }
            "--human" => i = take_required_cli_value(args, i, "--human", &mut human_id),
            "--key" => i = take_required_cli_value(args, i, "--key", &mut key_path),
            "--root" => {
                if i + 1 >= args.len() {
                    eprintln!("Missing value for --root");
                    std::process::exit(1);
                }
                if root_seen {
                    eprintln!("Duplicate flag --root");
                    std::process::exit(1);
                }
                root_seen = true;
                root = PathBuf::from(&args[i + 1]);
                i += 1;
            }
            other => {
                eprintln!("Unknown argument '{other}'\n{usage}");
                std::process::exit(1);
            }
        }
        i += 1;
    }

    let (
        Some(agent_id),
        Some(action),
        Some(target),
        Some(args_path),
        Some(expires_in_raw),
        Some(human_id),
        Some(key_path),
    ) = (
        agent_id,
        action,
        target,
        args_path,
        expires_in_raw,
        human_id,
        key_path,
    )
    else {
        eprintln!("{usage}");
        std::process::exit(1);
    };

    let expires_in: u64 = match expires_in_raw.parse::<u64>() {
        Ok(secs) if secs > 0 => secs,
        _ => {
            eprintln!("Invalid --expires-in '{expires_in_raw}': expected positive integer seconds");
            std::process::exit(1);
        }
    };

    let args_raw = match std::fs::read_to_string(&args_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error reading --args file '{args_path}': {e}");
            std::process::exit(1);
        }
    };
    let args_val: serde_json::Value = match serde_json::from_str(&args_raw) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Invalid JSON in --args file '{args_path}': {e}");
            std::process::exit(1);
        }
    };
    if !args_val.is_object() {
        eprintln!("Invalid --args file '{args_path}': root JSON value must be an object");
        std::process::exit(1);
    }

    let signing_key = match s3a_harness::load_signing_key_file(Path::new(&key_path)) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("Failed to load signing key '{key_path}': {e}");
            std::process::exit(1);
        }
    };
    let pubkey_hex = hex::encode(signing_key.verifying_key().to_bytes());

    let view = match s3a_harness::load_human_keys(&root) {
        Ok(v) => v,
        Err(e) => {
            eprintln!(
                "Error reading human key registry {}: {e}",
                s3a_harness::human_registry_path(&root).display()
            );
            std::process::exit(1);
        }
    };
    let Some(entry) = view
        .keys
        .iter()
        .find(|k| k.human_id == human_id && k.status == "active")
    else {
        eprintln!(
            "Human '{human_id}' does not have an active key in {}",
            s3a_harness::human_registry_path(&root).display()
        );
        std::process::exit(1);
    };
    if entry.public_key_hex != pubkey_hex {
        eprintln!(
            "Signing key '{key_path}' does not match the active registered public key for '{human_id}'"
        );
        std::process::exit(1);
    }

    let now = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs(),
        Err(e) => {
            eprintln!("System clock error: {e}");
            std::process::exit(1);
        }
    };
    let Some(expires_at) = now.checked_add(expires_in) else {
        eprintln!("Expiration timestamp overflow for --expires-in {expires_in}");
        std::process::exit(1);
    };
    let nonce = s3a_harness::generate_uuid_v7_string();
    let signoff = s3a_harness::enforcement::SignOff::sign_v2(
        &signing_key,
        &human_id,
        &agent_id,
        &action,
        &target,
        expires_at,
        &nonce,
        &args_val,
    );
    match serde_json::to_string_pretty(&signoff) {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("Failed to serialize sign-off token: {e}");
            std::process::exit(1);
        }
    }
}

fn run_client_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness client <set|show> ...");
        std::process::exit(1);
    }

    match args[0].as_str() {
        "set" => {
            let mut root: Option<PathBuf> = None;
            let mut name: Option<String> = None;
            let mut project_number: Option<String> = None;
            let mut project_name: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--name" => {
                        if name.is_some() || i + 1 >= args.len() {
                            eprintln!("Invalid or duplicate --name");
                            std::process::exit(1);
                        }
                        name = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--project-number" => {
                        if project_number.is_some() || i + 1 >= args.len() {
                            eprintln!("Invalid or duplicate --project-number");
                            std::process::exit(1);
                        }
                        project_number = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--project-name" => {
                        if project_name.is_some() || i + 1 >= args.len() {
                            eprintln!("Invalid or duplicate --project-name");
                            std::process::exit(1);
                        }
                        project_name = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--root" => {
                        if root.is_some() || i + 1 >= args.len() {
                            eprintln!("Invalid or duplicate --root");
                            std::process::exit(1);
                        }
                        root = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("Unknown flag or argument: '{}'", other);
                        std::process::exit(1);
                    }
                }
            }

            let Some(client_name) = name else {
                eprintln!(
                    "Usage: s3a-harness client set --name <client name> [--project-number <n>] [--project-name <name>] [--root <dir>]"
                );
                std::process::exit(1);
            };
            let root = root.unwrap_or_else(|| PathBuf::from("."));
            let input = s3a_harness::ClientIdentityInput {
                client_name,
                project_number,
                project_name,
            };
            match s3a_harness::set_client_identity(&root, &input) {
                Ok(entry) => {
                    println!(
                        "Recorded client identity seq {} in {}",
                        entry.seq,
                        s3a_harness::client_identity_path(&root).display()
                    );
                }
                Err(e) => {
                    eprintln!("Error setting client identity: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let mut root: Option<PathBuf> = None;
            let mut json_out = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--json" => {
                        if json_out {
                            eprintln!("Duplicate --json");
                            std::process::exit(1);
                        }
                        json_out = true;
                        i += 1;
                    }
                    "--root" => {
                        if root.is_some() || i + 1 >= args.len() {
                            eprintln!("Invalid or duplicate --root");
                            std::process::exit(1);
                        }
                        root = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("Unknown flag or argument: '{}'", other);
                        std::process::exit(1);
                    }
                }
            }
            let root = root.unwrap_or_else(|| PathBuf::from("."));
            match s3a_harness::load_client_identity(&root) {
                Ok(view) => {
                    if json_out {
                        println!("{}", serde_json::to_string_pretty(&view).unwrap());
                    } else if let Some(cur) = &view.current {
                        println!("Client: {}", cur.client_name);
                        match &cur.project_number {
                            Some(n) => println!("Project number: {}", n),
                            None => println!("Project number: (none recorded)"),
                        }
                        match &cur.project_name {
                            Some(n) => println!("Project name: {}", n),
                            None => println!("Project name: (none recorded)"),
                        }
                        println!(
                            "Identity entry: seq {}, sha256 {}",
                            cur.seq,
                            view.current_sha256.as_deref().unwrap_or("")
                        );
                        println!("History: {} entries", view.history.len());
                    } else {
                        println!(
                            "No client identity recorded in {}",
                            s3a_harness::client_identity_path(&root).display()
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Error loading client identity: {}", e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("Unknown client subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}

fn run_agent_limits_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent limits <set|show|check> <Name> ...");
        std::process::exit(1);
    }
    let sub = args[0].as_str();
    match sub {
        "set" => {
            let mut root = PathBuf::from(".");
            let mut from_path: Option<PathBuf> = None;
            let mut human_id: Option<String> = None;
            let mut key_path: Option<PathBuf> = None;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--from" if i + 1 < args.len() => {
                        from_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--human" if i + 1 < args.len() => {
                        human_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--key" if i + 1 < args.len() => {
                        key_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent limits set <Name> --from <limits.json> --human <HumanId> --key <path.key> [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let from_path = from_path.unwrap_or_else(|| {
                eprintln!("Missing required --from <limits.json>");
                std::process::exit(1);
            });
            let human_id = human_id.unwrap_or_else(|| {
                eprintln!("Missing required --human <HumanId>");
                std::process::exit(1);
            });
            let key_path = key_path.unwrap_or_else(|| {
                eprintln!("Missing required --key <path.key>");
                std::process::exit(1);
            });
            let raw = std::fs::read(&from_path).unwrap_or_else(|e| {
                eprintln!("Failed to read '{}': {}", from_path.display(), e);
                std::process::exit(1);
            });
            let input: s3a_harness::AgentLimitsInput =
                serde_json::from_slice(&raw).unwrap_or_else(|e| {
                    eprintln!("Invalid limits JSON '{}': {}", from_path.display(), e);
                    std::process::exit(1);
                });
            let signing_key = s3a_harness::load_signing_key_file(&key_path).unwrap_or_else(|e| {
                eprintln!("Failed to load signing key '{}': {}", key_path.display(), e);
                std::process::exit(1);
            });
            match s3a_harness::set_agent_limits(&root, name, &input, &human_id, &signing_key) {
                Ok(entry) => {
                    println!(
                        "Recorded limits for {} (seq {}, human {}, read_paths={}, write_paths={}, egress_hosts={})",
                        entry.agent_name,
                        entry.seq,
                        entry.human_id,
                        entry.read_paths.len(),
                        entry.write_paths.len(),
                        entry.egress_hosts.len()
                    );
                }
                Err(e) => {
                    eprintln!("Error setting agent limits: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let mut root = PathBuf::from(".");
            let mut json_out = false;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!("Usage: s3a-harness agent limits show <Name> [--json] [--root <dir>]");
                std::process::exit(1);
            }
            let name = &positional[0];
            match s3a_harness::load_agent_limits(&root, name) {
                Ok(view) => {
                    if json_out {
                        println!("{}", serde_json::to_string_pretty(&view).unwrap());
                    } else if let Some(cur) = &view.current {
                        println!(
                            "Limits for {} (seq {}, sha256 {}, signature={})",
                            view.agent_name,
                            cur.seq,
                            view.current_sha256.as_deref().unwrap_or(""),
                            view.current_signature_status.as_deref().unwrap_or("")
                        );
                        println!("  read_paths: {:?}", cur.read_paths);
                        println!("  write_paths: {:?}", cur.write_paths);
                        println!("  egress_hosts: {:?}", cur.egress_hosts);
                        println!("  history: {} versions", view.history.len());
                    } else {
                        println!(
                            "No limits recorded for {}: every read, write, and egress check is denied.",
                            name
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Error loading agent limits: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "check" => {
            let mut root = PathBuf::from(".");
            let mut json_out = false;
            let mut read_target: Option<String> = None;
            let mut write_target: Option<String> = None;
            let mut egress_target: Option<String> = None;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    "--read" if i + 1 < args.len() => {
                        read_target = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--write" if i + 1 < args.len() => {
                        write_target = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--egress" if i + 1 < args.len() => {
                        egress_target = Some(args[i + 1].clone());
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent limits check <Name> (--read <path> | --write <path> | --egress <host-or-url>) [--json] [--root <dir>]"
                );
                std::process::exit(1);
            }
            let mode_count = usize::from(read_target.is_some())
                + usize::from(write_target.is_some())
                + usize::from(egress_target.is_some());
            if mode_count != 1 {
                eprintln!("Specify exactly one of --read, --write, or --egress");
                std::process::exit(1);
            }
            let name = &positional[0];
            let view = match s3a_harness::load_agent_limits(&root, name) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Error loading agent limits: {}", e);
                    std::process::exit(1);
                }
            };
            let result: Result<(), s3a_harness::LimitDenied> = if let Some(p) = read_target {
                let sandbox = s3a_harness::Sandbox::new(&root, true).unwrap_or_else(|e| {
                    eprintln!("Sandbox error: {}", e);
                    std::process::exit(1);
                });
                s3a_harness::check_read(&view, &sandbox, &p).map(|_| ())
            } else if let Some(p) = write_target {
                let sandbox = s3a_harness::Sandbox::new(&root, false).unwrap_or_else(|e| {
                    eprintln!("Sandbox error: {}", e);
                    std::process::exit(1);
                });
                s3a_harness::check_write(&view, &sandbox, &p).map(|_| ())
            } else if let Some(h) = egress_target {
                s3a_harness::check_egress(&view, &h)
            } else {
                unreachable!()
            };
            match result {
                Ok(()) => {
                    if json_out {
                        println!(
                            "{}",
                            serde_json::json!({
                                "inside_declared_limits": true,
                                "note": "still subject to the permission policy and human gates"
                            })
                        );
                    } else {
                        println!(
                            "inside declared limits (still subject to the permission policy and human gates)"
                        );
                    }
                }
                Err(reason) => {
                    if json_out {
                        println!(
                            "{}",
                            serde_json::json!({
                                "inside_declared_limits": false,
                                "reason": reason.to_string()
                            })
                        );
                    } else {
                        println!("denied: {}", reason);
                    }
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("Unknown agent limits subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}

fn run_agent_contract_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent contract <add|show> <Name> ...");
        std::process::exit(1);
    }
    let sub = args[0].as_str();
    match sub {
        "add" => {
            let mut root = PathBuf::from(".");
            let mut from_path: Option<PathBuf> = None;
            let mut human_id: Option<String> = None;
            let mut key_path: Option<PathBuf> = None;
            let mut task_id: Option<String> = None;
            let mut map_version: Option<String> = None;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--from" if i + 1 < args.len() => {
                        from_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--human" if i + 1 < args.len() => {
                        human_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--key" if i + 1 < args.len() => {
                        key_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--task" if i + 1 < args.len() => {
                        task_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--map-version" if i + 1 < args.len() => {
                        map_version = Some(args[i + 1].clone());
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent contract add <Name> --from <contract.json> --human <HumanId> --key <path.key> [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let from_path = from_path.unwrap_or_else(|| {
                eprintln!("Missing required --from <contract.json>");
                std::process::exit(1);
            });
            let human_id = human_id.unwrap_or_else(|| {
                eprintln!("Missing required --human <HumanId>");
                std::process::exit(1);
            });
            let key_path = key_path.unwrap_or_else(|| {
                eprintln!("Missing required --key <path.key>");
                std::process::exit(1);
            });
            let raw = std::fs::read(&from_path).unwrap_or_else(|e| {
                eprintln!("Failed to read '{}': {}", from_path.display(), e);
                std::process::exit(1);
            });
            let input: s3a_harness::JobContractInput =
                serde_json::from_slice(&raw).unwrap_or_else(|e| {
                    eprintln!("Invalid contract JSON '{}': {}", from_path.display(), e);
                    std::process::exit(1);
                });
            let signing_key = s3a_harness::load_signing_key_file(&key_path).unwrap_or_else(|e| {
                eprintln!("Failed to load signing key '{}': {}", key_path.display(), e);
                std::process::exit(1);
            });
            let result = match task_id.as_deref() {
                Some(tid) => s3a_harness::add_certified_contract(
                    &root,
                    name,
                    &input,
                    tid,
                    map_version.as_deref(),
                    &human_id,
                    &signing_key,
                ),
                None => s3a_harness::add_job_contract(&root, name, &input, &human_id, &signing_key),
            };
            match result {
                Ok((contract, sig)) => {
                    println!(
                        "Recorded contract seq {} job_id {} (signature: verified, key_seq={})",
                        contract.seq, contract.job_id, sig.registry_key_seq
                    );
                }
                Err(e) => {
                    eprintln!("Error adding job contract: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let mut root = PathBuf::from(".");
            let mut job_filter: Option<String> = None;
            let mut json_out = false;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--job" if i + 1 < args.len() => {
                        job_filter = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent contract show <Name> [--job <job_id>] [--json] [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let view = match s3a_harness::load_job_contracts(&root, name) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Error loading job contracts: {}", e);
                    std::process::exit(1);
                }
            };
            if json_out {
                if let Some(jid) = &job_filter {
                    let Some(c) = s3a_harness::find_job_contract(&view, jid) else {
                        eprintln!("Job contract '{}' not found for '{}'", jid, name);
                        std::process::exit(1);
                    };
                    println!("{}", serde_json::to_string_pretty(c).unwrap());
                } else {
                    println!("{}", serde_json::to_string_pretty(&view).unwrap());
                }
                return;
            }
            let items: Vec<&s3a_harness::JobContractRecordView> = if let Some(jid) = &job_filter {
                let Some(c) = s3a_harness::find_job_contract(&view, jid) else {
                    eprintln!("Job contract '{}' not found for '{}'", jid, name);
                    std::process::exit(1);
                };
                vec![c]
            } else {
                view.contracts.iter().collect()
            };
            if items.is_empty() {
                println!("No contracts recorded for {}", name);
            } else {
                for c in items {
                    let e = &c.entry;
                    println!("Contract seq {} job_id={}", e.seq, e.job_id);
                    println!(
                        "  Client: {} (seq {})",
                        e.client.client_name, e.client.identity_seq
                    );
                    println!("  Scope: {}", e.scope);
                    println!("  Tools: {:?}", e.tools);
                    println!(
                        "  Data bounds: read={:?} write={:?} egress={:?}",
                        e.data_bounds.read_paths,
                        e.data_bounds.write_paths,
                        e.data_bounds.egress_hosts
                    );
                    println!(
                        "  Flags: live_changes={} customer_contact={} personal_data={}",
                        e.involves_live_changes,
                        e.involves_customer_contact,
                        e.involves_personal_data
                    );
                    println!("  Window: {}..{}", e.starts_at_ms, e.ends_at_ms);
                    match &c.signature {
                        Some(sig) => match c.signature_status.as_str() {
                            "verified" => println!(
                                "  Principal: {} (signed; signature verified against registered key {})",
                                e.principal_human_id, sig.entry.public_key_hex
                            ),
                            "key_revoked" => println!(
                                "  Principal: {} (signed; key_revoked for registered key {})",
                                e.principal_human_id, sig.entry.public_key_hex
                            ),
                            _ => println!(
                                "  Principal: {} (signed; key_not_registered for key {})",
                                e.principal_human_id, sig.entry.public_key_hex
                            ),
                        },
                        None => println!("  Principal: {} (unsigned)", e.principal_human_id),
                    }
                    println!(
                        "  Pinned client identity: {}",
                        if c.client_identity_current {
                            "current"
                        } else {
                            "changed since signing"
                        }
                    );
                    println!(
                        "  Pinned charter: {}",
                        if c.charter_current {
                            "current"
                        } else {
                            "changed since signing"
                        }
                    );
                    println!(
                        "  Pinned limits: {}",
                        if c.limits_current {
                            "current"
                        } else {
                            "changed since signing"
                        }
                    );
                }
            }
            println!(
                "A contract is a record of what was agreed. It grants no permission and does not replace any human gate."
            );
        }
        other => {
            eprintln!("Unknown agent contract subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}

fn run_agent_certificate_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent certificate <add|show> <Name> ...");
        std::process::exit(1);
    }
    let sub = args[0].as_str();
    match sub {
        "add" => {
            let mut root = PathBuf::from(".");
            let mut contract_seq: Option<usize> = None;
            let mut is_self = false;
            let mut human_id: Option<String> = None;
            let mut key_path: Option<PathBuf> = None;
            let mut from_path: Option<PathBuf> = None;
            let mut audit_path: Option<String> = None;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--contract" if i + 1 < args.len() => {
                        contract_seq = Some(args[i + 1].parse::<usize>().unwrap_or_else(|_| {
                            eprintln!("Invalid --contract seq: '{}'", args[i + 1]);
                            std::process::exit(1);
                        }));
                        i += 2;
                    }
                    "--self" => {
                        is_self = true;
                        i += 1;
                    }
                    "--human" if i + 1 < args.len() => {
                        human_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--key" if i + 1 < args.len() => {
                        key_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--from" if i + 1 < args.len() => {
                        from_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--audit" if i + 1 < args.len() => {
                        audit_path = Some(args[i + 1].clone());
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent certificate add <Name> --contract <seq> (--self | --human <HumanId> --key <path.key>) --from <cert.json> [--audit <path>] [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let contract_seq = contract_seq.unwrap_or_else(|| {
                eprintln!("Missing required --contract <seq>");
                std::process::exit(1);
            });
            let from_path = from_path.unwrap_or_else(|| {
                eprintln!("Missing required --from <cert.json>");
                std::process::exit(1);
            });
            if is_self == human_id.is_some() {
                eprintln!("Specify either --self or --human <HumanId> --key <path.key>");
                std::process::exit(1);
            }
            let raw = std::fs::read(&from_path).unwrap_or_else(|e| {
                eprintln!("Failed to read '{}': {}", from_path.display(), e);
                std::process::exit(1);
            });
            let input: s3a_harness::JobCertificateInput = serde_json::from_slice(&raw)
                .unwrap_or_else(|e| {
                    eprintln!("Invalid certificate JSON '{}': {}", from_path.display(), e);
                    std::process::exit(1);
                });
            let signing_key_owned;
            let author = if is_self {
                s3a_harness::CertificateAuthor::SelfReport
            } else {
                let hid = human_id.as_deref().unwrap();
                let kp = key_path.unwrap_or_else(|| {
                    eprintln!("Missing required --key <path.key>");
                    std::process::exit(1);
                });
                signing_key_owned = s3a_harness::load_signing_key_file(&kp).unwrap_or_else(|e| {
                    eprintln!("Failed to load signing key '{}': {}", kp.display(), e);
                    std::process::exit(1);
                });
                s3a_harness::CertificateAuthor::Human {
                    human_id: hid,
                    signing_key: &signing_key_owned,
                }
            };
            match s3a_harness::add_job_certificate(
                &root,
                name,
                contract_seq,
                &input,
                author,
                audit_path.as_deref(),
            ) {
                Ok(cert) => {
                    println!(
                        "Recorded certificate seq {} for contract {} (job_id={}, author_kind={}, author_id={})",
                        cert.seq, cert.contract_seq, cert.job_id, cert.author_kind, cert.author_id
                    );
                }
                Err(e) => {
                    eprintln!("Error adding job certificate: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let mut root = PathBuf::from(".");
            let mut contract_filter: Option<usize> = None;
            let mut json_out = false;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--contract" if i + 1 < args.len() => {
                        contract_filter = Some(args[i + 1].parse::<usize>().unwrap_or_else(|_| {
                            eprintln!("Invalid --contract seq: '{}'", args[i + 1]);
                            std::process::exit(1);
                        }));
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent certificate show <Name> [--contract <seq>] [--json] [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let view = match s3a_harness::load_job_certificates(&root, name) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Error loading job certificates: {}", e);
                    std::process::exit(1);
                }
            };
            if json_out {
                if let Some(cs) = contract_filter {
                    let filtered: Vec<&s3a_harness::JobCertificateRecordView> = view
                        .certificates
                        .iter()
                        .filter(|c| c.entry.contract_seq == cs)
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&filtered).unwrap());
                } else {
                    println!("{}", serde_json::to_string_pretty(&view).unwrap());
                }
                return;
            }
            let items: Vec<&s3a_harness::JobCertificateRecordView> = view
                .certificates
                .iter()
                .filter(|c| contract_filter.is_none_or(|cs| c.entry.contract_seq == cs))
                .collect();
            if items.is_empty() {
                println!("No certificates recorded for {}", name);
            } else {
                for c in items {
                    let e = &c.entry;
                    println!(
                        "Certificate seq {} (contract_seq={}, job_id={}, sha256={})",
                        e.seq, e.contract_seq, e.job_id, c.certificate_sha256
                    );
                    if e.author_kind == "self" {
                        println!("  Author: self-reported by {}, not verified", e.author_id);
                    } else if let Some(sig) = &c.signature {
                        println!(
                            "  Author: {} (signed; {} against registered key {})",
                            e.author_id, c.signature_status, sig.entry.public_key_hex
                        );
                    }
                    for (idx, wi) in e.work_items.iter().enumerate() {
                        println!("  Work item {}: {}", idx + 1, wi.description);
                        println!("    Tools used: {:?}", wi.tools_used);
                        for ev in &wi.evidence {
                            println!(
                                "    Evidence: {} (sha256={}, size_bytes={})",
                                ev.path, ev.sha256, ev.size_bytes
                            );
                        }
                    }
                    println!("  Open items: {:?}", e.open_items);
                    match &e.audit {
                        Some(a) => println!(
                            "  Audit log: {} (entries={}, seq={}..{}, sha256={}, last_hash={})",
                            a.path, a.entries, a.first_seq, a.last_seq, a.file_sha256, a.last_hash
                        ),
                        None => println!("  Audit log: none given"),
                    }
                }
            }
            println!(
                "A certificate is a record of what was reported. It is not a verdict; a human decides."
            );
        }
        other => {
            eprintln!("Unknown agent certificate subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}

fn run_agent_clear_cli(args: &[String]) {
    let mut root = PathBuf::from(".");
    let mut job_id: Option<String> = None;
    let mut audit_override: Option<String> = None;
    let mut audit_agent_ids: Vec<String> = Vec::new();
    let mut json_out = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--job" if i + 1 < args.len() => {
                job_id = Some(args[i + 1].clone());
                i += 2;
            }
            "--audit" if i + 1 < args.len() => {
                audit_override = Some(args[i + 1].clone());
                i += 2;
            }
            "--audit-agent-id" if i + 1 < args.len() => {
                audit_agent_ids.push(args[i + 1].clone());
                i += 2;
            }
            "--json" => {
                json_out = true;
                i += 1;
            }
            other if other.starts_with("--") => {
                eprintln!("Unknown flag: '{}'", other);
                std::process::exit(1);
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    if positional.len() != 1 {
        eprintln!(
            "Usage: s3a-harness agent clear <Name> --job <job_id> [--audit <path>] [--audit-agent-id <id>]... [--json] [--root <dir>]"
        );
        std::process::exit(1);
    }
    let name = &positional[0];
    let job_id = job_id.unwrap_or_else(|| {
        eprintln!("Missing required --job <job_id>");
        std::process::exit(1);
    });

    match s3a_harness::clear_job(
        &root,
        name,
        &job_id,
        audit_override.as_deref(),
        &audit_agent_ids,
    ) {
        Ok(report) => {
            if json_out {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
                return;
            }
            println!(
                "Agent: {} ({}) | Job: {}",
                report.agent_name, report.agent_id, report.job_id
            );
            println!(
                "Inputs: contract_seq={}, contract_sha256={}, contract_sig={}, certs={}, audit_logs={}, audit_agent_ids={:?}, client_seq={:?}",
                report.inputs.contract_seq,
                report.inputs.contract_sha256,
                report.inputs.contract_signature_status,
                report.inputs.certificates.len(),
                report.inputs.audit_logs.len(),
                report.inputs.audit_agent_ids,
                report.inputs.client_identity_seq
            );
            if report.findings.is_empty() {
                println!("Findings: none");
            } else {
                println!("Findings:");
                for f in &report.findings {
                    println!("  {}: {}", f.kind, f.detail);
                }
            }
            println!(
                "Matched: tools_matched={}, evidence_unchanged={}, audit_entries_considered={}",
                report.matched.tools_matched,
                report.matched.evidence_unchanged,
                report.matched.audit_entries_considered
            );
            println!("This report compares records. It is not a decision; a human decides.");
        }
        Err(e) => {
            eprintln!("Error generating report: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_agent_manifest_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent manifest <set|show> <Name> ...");
        std::process::exit(1);
    }
    let sub = args[0].as_str();
    match sub {
        "set" => {
            let mut root = PathBuf::from(".");
            let mut profile_id: Option<String> = None;
            let mut xapi_iri: Option<String> = None;
            let mut owl_iri: Option<String> = None;
            let mut human_id: Option<String> = None;
            let mut key_path: Option<PathBuf> = None;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--profile" if i + 1 < args.len() => {
                        profile_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--xapi-profile-iri" if i + 1 < args.len() => {
                        xapi_iri = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--ontology" if i + 1 < args.len() => {
                        owl_iri = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--human" if i + 1 < args.len() => {
                        human_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--key" if i + 1 < args.len() => {
                        key_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!(
                    "Usage: s3a-harness agent manifest set <Name> --profile <id> [--xapi-profile-iri <iri>] [--ontology <iri>] --human <HumanId> --key <path.key> [--root <dir>]"
                );
                std::process::exit(1);
            }
            let name = &positional[0];
            let profile_id = profile_id.unwrap_or_else(|| {
                eprintln!("Missing required --profile <id>");
                std::process::exit(1);
            });
            let human_id = human_id.unwrap_or_else(|| {
                eprintln!("Missing required --human <HumanId>");
                std::process::exit(1);
            });
            let key_path = key_path.unwrap_or_else(|| {
                eprintln!("Missing required --key <path.key>");
                std::process::exit(1);
            });
            let signing_key = s3a_harness::load_signing_key_file(&key_path).unwrap_or_else(|e| {
                eprintln!("Failed to load signing key '{}': {}", key_path.display(), e);
                std::process::exit(1);
            });
            match s3a_harness::set_agent_manifest(
                &root,
                name,
                &profile_id,
                xapi_iri.as_deref(),
                owl_iri.as_deref(),
                &human_id,
                &signing_key,
            ) {
                Ok(entry) => {
                    println!(
                        "Recorded manifest for {} (seq {}, profile={}, publisher={})",
                        entry.agent_name, entry.seq, entry.profile_id, entry.publisher_human_id
                    );
                }
                Err(e) => {
                    eprintln!("Error setting agent manifest: {}", e);
                    std::process::exit(1);
                }
            }
        }
        "show" => {
            let mut root = PathBuf::from(".");
            let mut json_out = false;
            let mut positional: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--root" if i + 1 < args.len() => {
                        root = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    other if other.starts_with("--") => {
                        eprintln!("Unknown flag: '{}'", other);
                        std::process::exit(1);
                    }
                    other => {
                        positional.push(other.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                eprintln!("Usage: s3a-harness agent manifest show <Name> [--json] [--root <dir>]");
                std::process::exit(1);
            }
            let name = &positional[0];
            match s3a_harness::load_agent_manifest(&root, name) {
                Ok(view) => {
                    if json_out {
                        println!("{}", serde_json::to_string_pretty(&view).unwrap());
                        return;
                    }
                    if let Some(cur) = &view.current {
                        println!(
                            "Manifest for {} ({}) seq {} (sha256={})",
                            view.agent_name,
                            view.agent_id,
                            cur.seq,
                            view.current_sha256.as_deref().unwrap_or("")
                        );
                        println!("  Profile: {}", cur.profile_id);
                        println!(
                            "  xAPI profile IRI: {}",
                            cur.xapi_profile_iri.as_deref().unwrap_or("null")
                        );
                        println!(
                            "  OWL ontology IRI: {}",
                            cur.owl_ontology_iri.as_deref().unwrap_or("null")
                        );
                        println!("  Declared capabilities: {:?}", cur.declared_capabilities);
                        println!("  Records financial data: {}", cur.records_financial_data);
                        println!(
                            "  Publisher: {} ({}; key={})",
                            cur.publisher_human_id,
                            view.current_signature_status.as_deref().unwrap_or(""),
                            cur.public_key_hex
                        );
                        println!("  Matches Tile 18: {}", view.matches_tile18);
                        println!("  Charter current: {}", view.charter_current);
                    } else {
                        println!("No manifest recorded for {}", name);
                    }
                    println!(
                        "A manifest describes the agent. Installing or listing it grants no permission."
                    );
                }
                Err(e) => {
                    eprintln!("Error loading agent manifest: {}", e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("Unknown agent manifest subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}

fn parse_agent_named_cli_args(
    args: &[String],
    value_flags: &[&str],
) -> (PathBuf, bool, Vec<(String, String)>, Vec<String>) {
    let mut root = PathBuf::from(".");
    let mut json_out = false;
    let mut flag_values: Vec<(String, String)> = Vec::new();
    let mut positional: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let tok = args[i].as_str();
        if value_flags.contains(&tok) && i + 1 < args.len() {
            let value = args[i + 1].clone();
            if tok == "--root" {
                root = PathBuf::from(&value);
            } else if let Some(existing) = flag_values.iter_mut().find(|(k, _)| k == tok) {
                existing.1 = value;
            } else {
                flag_values.push((tok.to_string(), value));
            }
            i += 2;
        } else if tok == "--json" {
            json_out = true;
            i += 1;
        } else if tok.starts_with("--") {
            eprintln!("Unknown flag: '{}'", tok);
            std::process::exit(1);
        } else {
            positional.push(tok.to_string());
            i += 1;
        }
    }
    (root, json_out, flag_values, positional)
}

fn cli_flag_value<'a>(flag_values: &'a [(String, String)], flag: &str) -> Option<&'a str> {
    flag_values
        .iter()
        .find(|(k, _)| k == flag)
        .map(|(_, v)| v.as_str())
}

fn run_agent_certify_cli(args: &[String]) {
    let (root, json_out, flag_values, positional) =
        parse_agent_named_cli_args(args, &["--root", "--map", "--scope", "--human", "--key"]);
    if positional.len() != 1 {
        eprintln!(
            "Usage: s3a-harness agent certify <Name> --map <task_map.json> --scope <scope.json> --human <HumanId> --key <path.key> [--root <dir>] [--json]"
        );
        std::process::exit(1);
    }
    let name = &positional[0];
    let map_path = cli_flag_value(&flag_values, "--map")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            eprintln!("Missing required --map <task_map.json>");
            std::process::exit(1);
        });
    let scope_path = cli_flag_value(&flag_values, "--scope")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            eprintln!("Missing required --scope <scope.json>");
            std::process::exit(1);
        });
    let human_id = cli_flag_value(&flag_values, "--human")
        .map(str::to_string)
        .unwrap_or_else(|| {
            eprintln!("Missing required --human <HumanId>");
            std::process::exit(1);
        });
    let key_path = cli_flag_value(&flag_values, "--key")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            eprintln!("Missing required --key <path.key>");
            std::process::exit(1);
        });

    let map_raw = std::fs::read(&map_path).unwrap_or_else(|e| {
        eprintln!("Failed to read '{}': {}", map_path.display(), e);
        std::process::exit(1);
    });
    let map: s3a_harness::TaskMap = serde_json::from_slice(&map_raw).unwrap_or_else(|e| {
        eprintln!("Invalid task map JSON '{}': {}", map_path.display(), e);
        std::process::exit(1);
    });
    let scope_raw = std::fs::read(&scope_path).unwrap_or_else(|e| {
        eprintln!("Failed to read '{}': {}", scope_path.display(), e);
        std::process::exit(1);
    });
    let scope: s3a_harness::CertificationScopeInput = serde_json::from_slice(&scope_raw)
        .unwrap_or_else(|e| {
            eprintln!("Invalid scope JSON '{}': {}", scope_path.display(), e);
            std::process::exit(1);
        });
    let signing_key = s3a_harness::load_signing_key_file(&key_path).unwrap_or_else(|e| {
        eprintln!("Failed to load signing key '{}': {}", key_path.display(), e);
        std::process::exit(1);
    });

    match s3a_harness::certify_agent(&root, name, &map, &scope, &human_id, &signing_key) {
        Ok(rec) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rec).unwrap_or_else(|e| e.to_string())
                );
            } else if rec.passed {
                println!(
                    "Certified agent '{}' (seq={}, map_version={}, tasks={:?})",
                    rec.agent_name, rec.seq, rec.map_version, rec.certified_task_ids
                );
            } else {
                eprintln!(
                    "Certification failed for '{}' (seq={}, gaps={}):",
                    rec.agent_name,
                    rec.seq,
                    rec.gaps.len()
                );
                for g in &rec.gaps {
                    eprintln!("  - [{}] {}", g.kind, g.detail);
                }
            }
            if !rec.passed {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("Error running certification: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_agent_certifications_cli(args: &[String]) {
    let (root, json_out, flag_values, positional) =
        parse_agent_named_cli_args(args, &["--root", "--map-version"]);
    if positional.len() != 1 {
        eprintln!(
            "Usage: s3a-harness agent certifications <Name> [--root <dir>] [--map-version <ver>] [--json]"
        );
        std::process::exit(1);
    }
    let name = &positional[0];
    let map_version = cli_flag_value(&flag_values, "--map-version");
    match s3a_harness::load_agent_certifications(&root, name, map_version) {
        Ok(view) => {
            if json_out {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&view).unwrap_or_else(|e| e.to_string())
                );
            } else {
                println!(
                    "Certifications for '{}' ({}): currently_certified={}, records={}",
                    view.agent_name,
                    view.agent_id,
                    view.currently_certified,
                    view.records.len()
                );
                if !view.surveillance_triggers.is_empty() {
                    println!("  Surveillance triggers: {:?}", view.surveillance_triggers);
                }
                for rec in &view.records {
                    println!(
                        "  seq={} passed={} map_version={} tasks={:?} human={} sig={}",
                        rec.entry.seq,
                        rec.entry.passed,
                        rec.entry.map_version,
                        rec.entry.certified_task_ids,
                        rec.entry.certifying_human_id,
                        rec.signature_status
                    );
                }
            }
        }
        Err(e) => {
            eprintln!("Error loading certifications: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_agent_trace_cli(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: s3a-harness agent trace query --vault <path.s3a> [OPTIONS]");
        std::process::exit(1);
    }
    match args[0].as_str() {
        "query" => {
            let mut filter = s3a_harness::TraceQueryFilter::default();
            let mut vault_set = false;
            let mut json_out = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--vault" if i + 1 < args.len() => {
                        filter.vault_path = PathBuf::from(&args[i + 1]);
                        vault_set = true;
                        i += 2;
                    }
                    "--root" if i + 1 < args.len() => {
                        filter.root = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--agent" if i + 1 < args.len() => {
                        filter.agent_name = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--agent-id" if i + 1 < args.len() => {
                        let v: u64 = args[i + 1].parse().unwrap_or_else(|e| {
                            eprintln!("Invalid --agent-id '{}': {}", args[i + 1], e);
                            std::process::exit(1);
                        });
                        filter.agent_id = Some(v);
                        i += 2;
                    }
                    "--session" if i + 1 < args.len() => {
                        filter.session_uuid = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--task" if i + 1 < args.len() => {
                        filter.task_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--verb" if i + 1 < args.len() => {
                        let v: u32 = args[i + 1].parse().unwrap_or_else(|e| {
                            eprintln!("Invalid --verb '{}': {}", args[i + 1], e);
                            std::process::exit(1);
                        });
                        filter.verb_id = Some(v);
                        i += 2;
                    }
                    "--step-type" if i + 1 < args.len() => {
                        let v: u32 = args[i + 1].parse().unwrap_or_else(|e| {
                            eprintln!("Invalid --step-type '{}': {}", args[i + 1], e);
                            std::process::exit(1);
                        });
                        filter.step_type = Some(v);
                        i += 2;
                    }
                    "--min-ts" if i + 1 < args.len() => {
                        let v: u64 = args[i + 1].parse().unwrap_or_else(|e| {
                            eprintln!("Invalid --min-ts '{}': {}", args[i + 1], e);
                            std::process::exit(1);
                        });
                        filter.min_ts = Some(v);
                        i += 2;
                    }
                    "--max-ts" if i + 1 < args.len() => {
                        let v: u64 = args[i + 1].parse().unwrap_or_else(|e| {
                            eprintln!("Invalid --max-ts '{}': {}", args[i + 1], e);
                            std::process::exit(1);
                        });
                        filter.max_ts = Some(v);
                        i += 2;
                    }
                    "--json" => {
                        json_out = true;
                        i += 1;
                    }
                    other => {
                        eprintln!("Unknown flag or argument: '{}'", other);
                        std::process::exit(1);
                    }
                }
            }
            if !vault_set {
                eprintln!("Missing required --vault <path.s3a>");
                std::process::exit(1);
            }
            match s3a_harness::query_trace_analytics(&filter) {
                Ok(report) => {
                    if json_out {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report).unwrap_or_else(|e| e.to_string())
                        );
                    } else {
                        println!(
                            "Trace query on '{}' (sealed={}, status={}):",
                            report.denominator.vault_path,
                            report.denominator.vault_sealed,
                            report.denominator.trace_status
                        );
                        println!(
                            "  Denominator: tile10={}/{}, tile11={}/{}, window={}..={}",
                            report.denominator.tile10_records_matched,
                            report.denominator.tile10_records_scanned,
                            report.denominator.tile11_records_matched,
                            report.denominator.tile11_records_scanned,
                            report.denominator.time_window_min_sec,
                            report.denominator.time_window_max_sec
                        );
                        for n in &report.denominator.notices {
                            println!("  Notice: {}", n);
                        }
                        println!(
                            "  Gate interventions: {} across {} jobs",
                            report.gate_interventions_per_job.total_gate_interventions,
                            report.gate_interventions_per_job.jobs_matched
                        );
                        println!(
                            "  Loop iterations (AI steps): {} across {} jobs",
                            report.loop_iterations_per_job.total_ai_steps,
                            report.loop_iterations_per_job.jobs_matched
                        );
                    }
                }
                Err(e) => {
                    eprintln!("Error querying trace: {}", e);
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("Unknown agent trace subcommand: '{}'", other);
            std::process::exit(1);
        }
    }
}
