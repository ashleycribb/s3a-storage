//! Independent verifier binary: `s3a-agentfile-verify <dir> [--json]`.
//!
//! Prints the verification report as JSON. With `--json` the report is
//! the whole output; without it, a short human summary precedes the
//! JSON. A root that fails verification prints
//! `{"outcome":"error","error_class":"..."}` and exits non-zero.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let mut dir: Option<PathBuf> = None;
    let mut json = false;
    for arg in args.by_ref() {
        match arg.as_str() {
            "--json" => json = true,
            other => {
                if dir.is_none() {
                    dir = Some(PathBuf::from(other));
                }
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("usage: s3a-agentfile-verify <dir> [--json]");
        return ExitCode::from(2);
    };
    match s3a_agentfile_verify::verify_agent_root(&dir) {
        Ok(report) => {
            let out = serde_json::to_string(&report).expect("report serializes");
            if json {
                println!("{out}");
            } else {
                println!(
                    "agent {} ({})",
                    report.agent_name.as_deref().unwrap_or("?"),
                    report.agent_id.as_deref().unwrap_or("?")
                );
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(class) => {
            println!(
                "{{\"outcome\":\"error\",\"error_class\":\"{}\"}}",
                class.as_str()
            );
            ExitCode::from(1)
        }
    }
}
