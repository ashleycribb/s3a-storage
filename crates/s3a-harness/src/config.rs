use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentConfig {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub model: String,
    pub escalation_model: Option<String>,
    pub limits: RunLimits,
    pub thresholds: DecisionThresholds,
    pub safe_defaults: SafeDefaults,
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub require_grant: bool,
    #[serde(default)]
    pub network: NetworkConfig,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            id: "default_agent".to_string(),
            name: "Default Agent".to_string(),
            system_prompt: "You are a rigorous, evidence-grounded research assistant.".to_string(),
            model: "llama3.2:3b".to_string(),
            escalation_model: None,
            limits: RunLimits::default(),
            thresholds: DecisionThresholds::default(),
            safe_defaults: SafeDefaults::default(),
            allowed_tools: vec![
                "s3a_search_library".to_string(),
                "s3a_get_synthesis_matrix".to_string(),
                "preflight_check".to_string(),
                "ask_human".to_string(),
            ],
            require_grant: false,
            network: NetworkConfig::default(),
        }
    }
}

/// Network egress and host allowlist configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct NetworkConfig {
    #[serde(default)]
    pub default_environment: Option<String>,
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub environments: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub proxy_url: Option<String>,
}

impl NetworkConfig {
    /// Retrieve allowed hosts for a specific environment (e.g. "dev", "prod", "staging").
    /// Falls back to default_environment when env is None, then global allowed_hosts.
    pub fn allowed_hosts_for_env(&self, env: Option<&str>) -> Vec<String> {
        let target_env = env.or(self.default_environment.as_deref());
        if let Some(e) = target_env {
            if let Some(hosts) = self.environments.get(e) {
                return hosts.clone();
            }
        }
        self.allowed_hosts.clone()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunLimits {
    pub max_turns: usize,
    pub max_tool_calls: usize,
    pub timeout_secs: u64,
    pub token_budget: usize,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            max_turns: 15,
            max_tool_calls: 30,
            timeout_secs: 300,
            token_budget: 32_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DecisionThresholds {
    pub tool_selection: f64,
    pub trimming: f64,
    pub stuck_detection: f64,
    pub escalation: f64,
}

impl Default for DecisionThresholds {
    fn default() -> Self {
        Self {
            tool_selection: 0.70,
            trimming: 0.65,
            stuck_detection: 0.80,
            escalation: 0.75,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SafeDefaults {
    pub tool_selection: String,
    pub trimming: String,
    pub stuck_detection: bool,
    pub escalation: bool,
}

impl Default for SafeDefaults {
    fn default() -> Self {
        Self {
            tool_selection: "ask_human".to_string(),
            trimming: "head_tail_trim".to_string(),
            stuck_detection: false,
            escalation: false,
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    ParseError(String),
    MissingField(String),
    InvalidValue(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Configuration I/O error: {}", e),
            Self::ParseError(msg) => write!(f, "Configuration parse error: {}", msg),
            Self::MissingField(field) => {
                write!(f, "Missing required configuration field: '{}'", field)
            }
            Self::InvalidValue(msg) => write!(f, "Invalid configuration value: {}", msg),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl AgentConfig {
    /// Load agent configuration from a TOML file with automatic validation.
    pub fn load_file<P: AsRef<Path>>(path: P) -> Result<Self, ConfigError> {
        let content = fs::read_to_string(path)?;
        let cfg = Self::parse_toml(&content)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates configuration fields, thresholds in [0.0, 1.0], positive limits, and non-empty allowed tools.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.id.trim().is_empty() {
            return Err(ConfigError::InvalidValue(
                "agent.id cannot be empty".to_string(),
            ));
        }
        if self.model.trim().is_empty() {
            return Err(ConfigError::InvalidValue(
                "agent.model cannot be empty".to_string(),
            ));
        }
        if self.limits.max_turns == 0 {
            return Err(ConfigError::InvalidValue(
                "limits.max_turns must be > 0".to_string(),
            ));
        }
        if self.limits.max_tool_calls == 0 {
            return Err(ConfigError::InvalidValue(
                "limits.max_tool_calls must be > 0".to_string(),
            ));
        }
        if self.limits.timeout_secs == 0 {
            return Err(ConfigError::InvalidValue(
                "limits.timeout_secs must be > 0".to_string(),
            ));
        }
        if self.limits.token_budget == 0 {
            return Err(ConfigError::InvalidValue(
                "limits.token_budget must be > 0".to_string(),
            ));
        }
        for (name, val) in [
            ("tool_selection", self.thresholds.tool_selection),
            ("trimming", self.thresholds.trimming),
            ("stuck_detection", self.thresholds.stuck_detection),
            ("escalation", self.thresholds.escalation),
        ] {
            if !(0.0..=1.0).contains(&val) {
                return Err(ConfigError::InvalidValue(format!(
                    "decision_thresholds.{} ({}) must be between 0.0 and 1.0",
                    name, val
                )));
            }
        }
        if self.allowed_tools.is_empty() {
            return Err(ConfigError::InvalidValue(
                "tools.allowed cannot be empty".to_string(),
            ));
        }
        Ok(())
    }

    /// Parse AgentConfig from a TOML string.
    pub fn parse_toml(input: &str) -> Result<Self, ConfigError> {
        let sections = parse_toml_sections(input)?;

        let agent_sec = sections
            .get("agent")
            .ok_or_else(|| ConfigError::MissingField("[agent] section".to_string()))?;

        let id = agent_sec
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ConfigError::MissingField("agent.id".to_string()))?
            .to_string();

        let name = agent_sec
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&id)
            .to_string();

        let system_prompt = agent_sec
            .get("system_prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("You are a rigorous, evidence-grounded research assistant.")
            .to_string();

        let model = agent_sec
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("llama3.2:3b")
            .to_string();

        let escalation_model = agent_sec
            .get("escalation_model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let mut limits = RunLimits::default();
        if let Some(lim) = sections.get("limits") {
            if let Some(v) = lim.get("max_turns").and_then(|v| v.as_int()) {
                limits.max_turns = v as usize;
            }
            if let Some(v) = lim.get("max_tool_calls").and_then(|v| v.as_int()) {
                limits.max_tool_calls = v as usize;
            }
            if let Some(v) = lim.get("timeout_secs").and_then(|v| v.as_int()) {
                limits.timeout_secs = v as u64;
            }
            if let Some(v) = lim.get("token_budget").and_then(|v| v.as_int()) {
                limits.token_budget = v as usize;
            }
        }

        let mut thresholds = DecisionThresholds::default();
        if let Some(dt) = sections.get("decision_thresholds") {
            if let Some(v) = dt.get("tool_selection").and_then(|v| v.as_float()) {
                thresholds.tool_selection = v;
            }
            if let Some(v) = dt.get("trimming").and_then(|v| v.as_float()) {
                thresholds.trimming = v;
            }
            if let Some(v) = dt.get("stuck_detection").and_then(|v| v.as_float()) {
                thresholds.stuck_detection = v;
            }
            if let Some(v) = dt.get("escalation").and_then(|v| v.as_float()) {
                thresholds.escalation = v;
            }
        }

        let mut safe_defaults = SafeDefaults::default();
        if let Some(sd) = sections.get("safe_defaults") {
            if let Some(v) = sd.get("tool_selection").and_then(|v| v.as_str()) {
                safe_defaults.tool_selection = v.to_string();
            }
            if let Some(v) = sd.get("trimming").and_then(|v| v.as_str()) {
                safe_defaults.trimming = v.to_string();
            }
            if let Some(v) = sd.get("stuck_detection").and_then(|v| v.as_bool()) {
                safe_defaults.stuck_detection = v;
            }
            if let Some(v) = sd.get("escalation").and_then(|v| v.as_bool()) {
                safe_defaults.escalation = v;
            }
        }

        let mut allowed_tools = vec![
            "s3a_search_library".to_string(),
            "s3a_get_synthesis_matrix".to_string(),
            "preflight_check".to_string(),
            "ask_human".to_string(),
        ];
        if let Some(tools_sec) = sections.get("tools") {
            if let Some(arr) = tools_sec.get("allowed").and_then(|v| v.as_string_array()) {
                allowed_tools = arr;
            }
        }

        let mut network = NetworkConfig::default();
        if let Some(net_sec) = sections.get("network") {
            if let Some(arr) = net_sec
                .get("allowed_hosts")
                .and_then(|v| v.as_string_array())
            {
                network.allowed_hosts = arr;
            }
            if let Some(env_str) = net_sec.get("environment").and_then(|v| v.as_str()) {
                network.default_environment = Some(env_str.to_string());
            }
            if let Some(proxy) = net_sec.get("proxy_url").and_then(|v| v.as_str()) {
                network.proxy_url = Some(proxy.to_string());
            }
        }

        // Support per-environment tables, e.g. [network.dev], [network.prod], [network.environments.dev]
        for (sec_name, sec_values) in &sections {
            let env_name = sec_name
                .strip_prefix("network.environments.")
                .or_else(|| sec_name.strip_prefix("network."));

            if let Some(env) = env_name {
                if let Some(arr) = sec_values
                    .get("allowed_hosts")
                    .and_then(|v| v.as_string_array())
                {
                    network.environments.insert(env.to_string(), arr);
                }
            }
        }

        Ok(AgentConfig {
            id,
            name,
            system_prompt,
            model,
            escalation_model,
            limits,
            thresholds,
            safe_defaults,
            allowed_tools,
            require_grant: false,
            network,
        })
    }
}

#[derive(Debug, Clone)]
enum TomlValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<String>),
}

impl TomlValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_string_array(&self) -> Option<Vec<String>> {
        match self {
            Self::Array(a) => Some(a.clone()),
            _ => None,
        }
    }
}

fn parse_toml_sections(
    input: &str,
) -> Result<HashMap<String, HashMap<String, TomlValue>>, ConfigError> {
    let mut sections: HashMap<String, HashMap<String, TomlValue>> = HashMap::new();
    let mut current_section = "agent".to_string();

    for (line_no, line) in input.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].trim().to_string();
            sections.entry(current_section.clone()).or_default();
            continue;
        }

        let parts: Vec<&str> = trimmed.splitn(2, '=').collect();
        if parts.len() != 2 {
            continue;
        }

        let key = parts[0].trim().to_string();
        let raw_val = parts[1].trim();

        let val = parse_val(raw_val).map_err(|e| {
            ConfigError::ParseError(format!(
                "Line {}: {} (value: '{}')",
                line_no + 1,
                e,
                raw_val
            ))
        })?;

        sections
            .entry(current_section.clone())
            .or_default()
            .insert(key, val);
    }

    Ok(sections)
}

fn parse_val(raw: &str) -> Result<TomlValue, String> {
    let val_str = if let Some(idx) = raw.find('#') {
        // Only strip # if outside quotes
        if !raw.starts_with('"') {
            raw[..idx].trim()
        } else {
            raw
        }
    } else {
        raw
    };

    if val_str.starts_with('"') {
        if val_str.ends_with('"') && val_str.len() >= 2 {
            let inner = &val_str[1..val_str.len() - 1];
            let unescaped = inner.replace("\\\"", "\"").replace("\\n", "\n");
            return Ok(TomlValue::Str(unescaped));
        } else {
            return Err("Unclosed string quote".to_string());
        }
    }

    if val_str.starts_with('[') && val_str.ends_with(']') {
        let inner = &val_str[1..val_str.len() - 1];
        let items: Vec<String> = inner
            .split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_matches('"').to_string())
            .collect();
        return Ok(TomlValue::Array(items));
    }

    if val_str == "true" {
        return Ok(TomlValue::Bool(true));
    }
    if val_str == "false" {
        return Ok(TomlValue::Bool(false));
    }

    if let Ok(i) = val_str.parse::<i64>() {
        return Ok(TomlValue::Int(i));
    }

    if let Ok(f) = val_str.parse::<f64>() {
        return Ok(TomlValue::Float(f));
    }

    Ok(TomlValue::Str(val_str.to_string()))
}
