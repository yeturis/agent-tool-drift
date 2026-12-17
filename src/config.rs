use crate::{BoxError, Probe};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub server: ServerConfig,
    #[serde(default)]
    pub probes: Vec<Probe>,
    #[serde(default)]
    pub ignore_paths: Vec<String>,
    #[serde(default = "default_min_evidence")]
    pub min_evidence: usize,
    #[serde(default = "default_max_noise")]
    pub max_noise: f64,
    #[serde(default = "default_threshold")]
    pub threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

const fn default_min_evidence() -> usize {
    3
}

const fn default_max_noise() -> f64 {
    0.15
}

const fn default_threshold() -> f64 {
    0.2
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, BoxError> {
        let config = serde_json::from_slice(&fs::read(path)?)?;
        Self::validate(config)
    }

    pub fn validate(config: Self) -> Result<Self, BoxError> {
        if config.server.command.trim().is_empty() {
            return Err("server.command must not be empty".into());
        }
        if config.probes.is_empty() {
            return Err("at least one probe is required".into());
        }
        if config.min_evidence == 0 {
            return Err("min_evidence must be greater than zero".into());
        }
        if !(0.0..=1.0).contains(&config.max_noise) {
            return Err("max_noise must be between 0 and 1".into());
        }
        if !(0.0..=1.0).contains(&config.threshold) {
            return Err("threshold must be between 0 and 1".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for probe in &config.probes {
            if probe.id.trim().is_empty() || !ids.insert(&probe.id) {
                return Err(format!("probe ids must be non-empty and unique: {}", probe.id).into());
            }
            if probe.tool.trim().is_empty() {
                return Err(format!("probe {} has no tool", probe.id).into());
            }
            if probe.repeat == 0 {
                return Err(format!("probe {} repeat must be greater than zero", probe.id).into());
            }
            if let Some(threshold) = probe.threshold
                && !(0.0..=1.0).contains(&threshold)
            {
                return Err(format!("probe {} threshold must be between 0 and 1", probe.id).into());
            }
        }
        for path in &config.ignore_paths {
            crate::canonical::validate_pointer(path)
                .map_err(|message| format!("invalid ignore path {path:?}: {message}"))?;
        }
        Ok(config)
    }

    pub fn from_value(value: Value) -> Result<Self, BoxError> {
        Self::validate(serde_json::from_value(value)?)
    }
}
