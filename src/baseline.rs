use crate::canonical::canonicalize;
use crate::compare::{distance, medoid, noise};
use crate::config::Config;
use crate::mcp::McpClient;
use crate::safety::{authorize, schema_signature};
use crate::{
    BASELINE_FORMAT, Baseline, BoxError, CheckReport, EvidenceCount, Probe, ProbeReport,
    ProbeStatus, ToolBaseline,
};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn snapshot(config: &Config, sandbox: bool) -> Result<Baseline, BoxError> {
    let mut client = McpClient::start(&config.server)?;
    let identity = server_identity(&client.initialize()?);
    let tools = index_tools(client.list_tools()?)?;
    let mut baselines = Vec::new();

    for probe in &config.probes {
        let tool = tools.get(&probe.tool);
        authorize(tool, sandbox)?;
        let tool = tool.ok_or("tool disappeared after tools/list")?;
        if tool.get("inputSchema").is_none() {
            return Err(format!("tool {} has no inputSchema", probe.tool).into());
        }
        let schema = schema_signature(tool);
        let observations = observe(&mut client, probe, &config.ignore_paths);
        if observations.len() < config.min_evidence {
            return Err(format!(
                "probe {} has insufficient successful baseline observations",
                probe.id
            )
            .into());
        }
        baselines.push(ToolBaseline {
            probe_id: probe.id.clone(),
            tool: probe.tool.clone(),
            arguments: probe.arguments.clone(),
            schema,
            noise: noise(&observations),
            observations,
        });
    }

    Ok(Baseline {
        format_version: BASELINE_FORMAT,
        server: identity,
        tools: baselines,
    })
}

pub fn check(
    config: &Config,
    baseline: &Baseline,
    baseline_name: String,
    sandbox: bool,
) -> Result<CheckReport, BoxError> {
    if baseline.format_version != BASELINE_FORMAT {
        return Err(format!(
            "unsupported baseline format {}, expected {}",
            baseline.format_version, BASELINE_FORMAT
        )
        .into());
    }
    let mut client = McpClient::start(&config.server)?;
    let identity = server_identity(&client.initialize()?);
    let tools = index_tools(client.list_tools()?)?;
    let old: BTreeMap<_, _> = baseline
        .tools
        .iter()
        .map(|probe| (&probe.probe_id, probe))
        .collect();
    let mut reports = Vec::new();

    for probe in &config.probes {
        let Some(previous) = old.get(&probe.id) else {
            reports.push(abstain(
                probe,
                config.min_evidence,
                0,
                "the probe is not present in the baseline",
            ));
            continue;
        };
        let tool = tools.get(&probe.tool);
        let safety = authorize(tool, sandbox);
        if let Err(error) = safety {
            reports.push(abstain(
                probe,
                config.min_evidence,
                previous.observations.len(),
                &error.to_string(),
            ));
            continue;
        }
        if identity != baseline.server {
            reports.push(abstain(
                probe,
                config.min_evidence,
                previous.observations.len(),
                "server protocol or version changed; observations are not comparable",
            ));
            continue;
        }
        if probe.tool != previous.tool || probe.arguments != previous.arguments {
            reports.push(abstain(
                probe,
                config.min_evidence,
                previous.observations.len(),
                "tool or arguments changed; the probe is not comparable",
            ));
            continue;
        }
        let schema = schema_signature(tool.expect("authorized tool exists"));
        if tool
            .expect("authorized tool exists")
            .get("inputSchema")
            .is_none()
        {
            reports.push(abstain(
                probe,
                config.min_evidence,
                previous.observations.len(),
                "tool has no inputSchema",
            ));
            continue;
        }
        if schema != previous.schema {
            reports.push(abstain(
                probe,
                config.min_evidence,
                previous.observations.len(),
                "tool input/output schema changed; observations are not comparable",
            ));
            continue;
        }

        let observations = observe(&mut client, probe, &config.ignore_paths);
        reports.push(compare_probe(config, probe, previous, observations));
    }

    Ok(CheckReport {
        baseline: baseline_name,
        drift_detected: reports
            .iter()
            .any(|report| report.status == ProbeStatus::Drift),
        probes: reports,
    })
}

fn compare_probe(
    config: &Config,
    probe: &Probe,
    previous: &ToolBaseline,
    observations: Vec<Value>,
) -> ProbeReport {
    let baseline_noise = noise(&previous.observations);
    let current_noise = noise(&observations);
    let required = config.min_evidence;
    let evidence = EvidenceCount {
        baseline: previous.observations.len(),
        current: observations.len(),
        required,
    };
    if evidence.baseline < required || evidence.current < required {
        return ProbeReport {
            probe_id: probe.id.clone(),
            status: ProbeStatus::Abstain,
            distance: None,
            threshold: None,
            baseline_noise: Some(baseline_noise),
            current_noise: Some(current_noise),
            evidence,
            reason: "insufficient successful observations".to_owned(),
        };
    }
    if baseline_noise > config.max_noise || current_noise > config.max_noise {
        return ProbeReport {
            probe_id: probe.id.clone(),
            status: ProbeStatus::Abstain,
            distance: None,
            threshold: None,
            baseline_noise: Some(baseline_noise),
            current_noise: Some(current_noise),
            evidence,
            reason: format!("noise exceeds the configured maximum {}", config.max_noise),
        };
    }
    let baseline_medoid = medoid(&previous.observations).expect("evidence was checked");
    let current_medoid = medoid(&observations).expect("evidence was checked");
    let measured = distance(baseline_medoid, current_medoid);
    let threshold = probe.threshold.unwrap_or(config.threshold);
    let drift = measured > threshold;
    ProbeReport {
        probe_id: probe.id.clone(),
        status: if drift {
            ProbeStatus::Drift
        } else {
            ProbeStatus::Pass
        },
        distance: Some(measured),
        threshold: Some(threshold),
        baseline_noise: Some(baseline_noise),
        current_noise: Some(current_noise),
        evidence,
        reason: if drift {
            "observed behavior distance exceeds the threshold".to_owned()
        } else {
            "observed behavior distance is within the threshold".to_owned()
        },
    }
}

fn abstain(probe: &Probe, required: usize, baseline: usize, reason: &str) -> ProbeReport {
    ProbeReport {
        probe_id: probe.id.clone(),
        status: ProbeStatus::Abstain,
        distance: None,
        threshold: None,
        baseline_noise: None,
        current_noise: None,
        evidence: EvidenceCount {
            baseline,
            current: 0,
            required,
        },
        reason: reason.to_owned(),
    }
}

fn observe(client: &mut McpClient, probe: &Probe, ignore_paths: &[String]) -> Vec<Value> {
    let mut values = Vec::new();
    for _ in 0..probe.repeat {
        if let Ok(value) = client.call_tool(&probe.tool, &probe.arguments)
            && let Ok(value) = canonicalize(&value, ignore_paths)
        {
            values.push(value);
        }
    }
    values
}

fn server_identity(initialize: &Value) -> Value {
    serde_json::json!({
        "protocolVersion": initialize.get("protocolVersion").cloned().unwrap_or(Value::Null),
        "serverInfo": initialize.get("serverInfo").cloned().unwrap_or(Value::Null)
    })
}

fn index_tools(tools: Vec<Value>) -> Result<BTreeMap<String, Value>, BoxError> {
    let mut indexed = BTreeMap::new();
    for tool in tools {
        if let Some(name) = tool.get("name").and_then(Value::as_str) {
            let name = name.to_owned();
            if indexed.insert(name.clone(), tool).is_some() {
                return Err(format!("duplicate MCP tool name: {name}").into());
            }
        }
    }
    Ok(indexed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use serde_json::json;

    fn config(probe: Probe) -> Config {
        Config {
            server: ServerConfig {
                command: "unused".to_owned(),
                args: Vec::new(),
                env: BTreeMap::new(),
                cwd: None,
            },
            probes: vec![probe],
            ignore_paths: Vec::new(),
            min_evidence: 3,
            max_noise: 0.15,
            threshold: 0.2,
        }
    }

    fn probe() -> Probe {
        Probe {
            id: "read".to_owned(),
            tool: "read".to_owned(),
            arguments: json!({}),
            repeat: 3,
            threshold: None,
        }
    }

    #[test]
    fn stable_results_pass() {
        let config = config(probe());
        let baseline = ToolBaseline {
            probe_id: "read".to_owned(),
            tool: "read".to_owned(),
            arguments: json!({}),
            schema: json!({}),
            observations: vec![json!({"count": 1}); 3],
            noise: 0.0,
        };
        let result = compare_probe(
            &config,
            &config.probes[0],
            &baseline,
            vec![json!({"count": 1}); 3],
        );
        assert_eq!(result.status, ProbeStatus::Pass);
    }

    #[test]
    fn changed_stable_results_drift() {
        let config = config(probe());
        let baseline = ToolBaseline {
            probe_id: "read".to_owned(),
            tool: "read".to_owned(),
            arguments: json!({}),
            schema: json!({}),
            observations: vec![json!({"count": 1}); 3],
            noise: 0.0,
        };
        let result = compare_probe(
            &config,
            &config.probes[0],
            &baseline,
            vec![json!({"count": 9}); 3],
        );
        assert_eq!(result.status, ProbeStatus::Drift);
    }

    #[test]
    fn noisy_evidence_abstains() {
        let config = config(probe());
        let baseline = ToolBaseline {
            probe_id: "read".to_owned(),
            tool: "read".to_owned(),
            arguments: json!({}),
            schema: json!({}),
            observations: vec![json!({"count": 1}); 3],
            noise: 0.0,
        };
        let result = compare_probe(
            &config,
            &config.probes[0],
            &baseline,
            vec![
                json!({"count": 1}),
                json!({"count": 2}),
                json!({"count": 3}),
            ],
        );
        assert_eq!(result.status, ProbeStatus::Abstain);
    }
}
