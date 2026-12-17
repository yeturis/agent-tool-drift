use serde_json::{Value, json};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("integration-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_agent-tool-drift")
}

fn write_config(directory: &TestDirectory, value: i64, version: &str) -> PathBuf {
    let path = directory.0.join("config.json");
    let config = json!({
        "server": {
            "command": binary(),
            "env": {
                "AGENT_TOOL_DRIFT_TEST_FIXTURE": "1",
                "ATD_FIXTURE_VALUE": value.to_string(),
                "ATD_FIXTURE_VERSION": version
            }
        },
        "ignore_paths": ["/observed_at"],
        "min_evidence": 3,
        "max_noise": 0.15,
        "threshold": 0.1,
        "probes": [{
            "id": "metric",
            "tool": "read_metric",
            "arguments": {},
            "repeat": 3
        }]
    });
    fs::write(&path, serde_json::to_vec_pretty(&config).unwrap()).unwrap();
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(binary()).args(args).output().unwrap()
}

#[test]
fn real_stdio_process_detects_unchanged_schema_semantic_drift() {
    let directory = TestDirectory::new();
    let config = write_config(&directory, 7, "1.0.0");
    let baseline = directory.0.join("baseline.json");
    let snapshot = run(&[
        "snapshot",
        "--config",
        config.to_str().unwrap(),
        "--output",
        baseline.to_str().unwrap(),
    ]);
    assert!(snapshot.status.success(), "{snapshot:?}");

    write_config(&directory, 7, "1.0.0");
    let stable = run(&[
        "check",
        "--config",
        config.to_str().unwrap(),
        "--baseline",
        baseline.to_str().unwrap(),
    ]);
    assert!(stable.status.success(), "{stable:?}");
    let stable_report: Value = serde_json::from_slice(&stable.stdout).unwrap();
    assert_eq!(stable_report["probes"][0]["status"], "pass");

    write_config(&directory, 9, "1.0.0");
    let drifted = run(&[
        "check",
        "--config",
        config.to_str().unwrap(),
        "--baseline",
        baseline.to_str().unwrap(),
    ]);
    assert_eq!(drifted.status.code(), Some(1), "{drifted:?}");
    let report: Value = serde_json::from_slice(&drifted.stdout).unwrap();
    assert_eq!(report["probes"][0]["status"], "drift");
    assert_eq!(report["drift_detected"], true);
}

#[test]
fn real_stdio_process_abstains_when_version_changes() {
    let directory = TestDirectory::new();
    let config = write_config(&directory, 7, "1.0.0");
    let baseline = directory.0.join("baseline.json");
    assert!(
        run(&[
            "snapshot",
            "--config",
            config.to_str().unwrap(),
            "--output",
            baseline.to_str().unwrap(),
        ])
        .status
        .success()
    );

    write_config(&directory, 7, "2.0.0");
    let output = run(&[
        "check",
        "--config",
        config.to_str().unwrap(),
        "--baseline",
        baseline.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["probes"][0]["status"], "abstain");
}

#[test]
fn real_stdio_process_follows_tool_pagination() {
    let directory = TestDirectory::new();
    let config = write_config(&directory, 7, "1.0.0");
    let mut value: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    value["probes"][0]["tool"] = json!("read_other");
    fs::write(&config, serde_json::to_vec(&value).unwrap()).unwrap();
    let baseline = directory.0.join("baseline.json");
    let output = run(&[
        "snapshot",
        "--config",
        config.to_str().unwrap(),
        "--output",
        baseline.to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
}
