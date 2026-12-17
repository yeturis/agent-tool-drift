pub mod baseline;
pub mod canonical;
pub mod compare;
pub mod config;
pub mod mcp;
pub mod safety;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BASELINE_FORMAT: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Probe {
    pub id: String,
    pub tool: String,
    pub arguments: Value,
    #[serde(default = "default_repeat")]
    pub repeat: usize,
    #[serde(default)]
    pub threshold: Option<f64>,
}

const fn default_repeat() -> usize {
    3
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Baseline {
    pub format_version: u32,
    pub server: Value,
    pub tools: Vec<ToolBaseline>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolBaseline {
    pub probe_id: String,
    pub tool: String,
    pub arguments: Value,
    pub schema: Value,
    pub observations: Vec<Value>,
    pub noise: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckReport {
    pub baseline: String,
    pub drift_detected: bool,
    pub probes: Vec<ProbeReport>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProbeReport {
    pub probe_id: String,
    pub status: ProbeStatus,
    pub distance: Option<f64>,
    pub threshold: Option<f64>,
    pub baseline_noise: Option<f64>,
    pub current_noise: Option<f64>,
    pub evidence: EvidenceCount,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Pass,
    Drift,
    Abstain,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceCount {
    pub baseline: usize,
    pub current: usize,
    pub required: usize,
}

pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;
