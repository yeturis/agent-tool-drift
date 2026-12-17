use agent_tool_drift::baseline::{check, snapshot};
use agent_tool_drift::config::Config;
use agent_tool_drift::{Baseline, ProbeStatus};
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage:
  agent-tool-drift snapshot --config <file> --output <file> [--sandbox]
  agent-tool-drift check --config <file> --baseline <file> [--output <file>] [--sandbox]

--sandbox may be used only for an isolated sandbox. It permits advertised destructive tools and
tools without read-only annotations.";

#[derive(Default)]
struct Options {
    config: Option<String>,
    output: Option<String>,
    baseline: Option<String>,
    sandbox: bool,
}

fn main() -> ExitCode {
    if env::var_os("AGENT_TOOL_DRIFT_TEST_FIXTURE").is_some() {
        return fixture_main();
    }
    match run(env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("a command is required".to_owned());
    };
    if command == "--help" || command == "-h" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let options = parse_options(&args[1..])?;
    let config = Config::load(options.config.as_deref().ok_or("--config is required")?)
        .map_err(|error| error.to_string())?;

    match command {
        "snapshot" => {
            let output = options.output.ok_or("--output is required for snapshot")?;
            let baseline = snapshot(&config, options.sandbox).map_err(|error| error.to_string())?;
            write_json(&output, &baseline)?;
            println!("wrote baseline to {output}");
            Ok(ExitCode::SUCCESS)
        }
        "check" => {
            let baseline_path = options
                .baseline
                .as_deref()
                .ok_or("--baseline is required for check")?;
            let baseline: Baseline = serde_json::from_slice(
                &fs::read(baseline_path)
                    .map_err(|error| format!("could not read {baseline_path}: {error}"))?,
            )
            .map_err(|error| format!("invalid baseline {baseline_path}: {error}"))?;
            let report = check(
                &config,
                &baseline,
                baseline_path.to_owned(),
                options.sandbox,
            )
            .map_err(|error| error.to_string())?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("could not encode report: {error}"))?;
            if let Some(output) = options.output {
                write_text(&output, &format!("{json}\n"))?;
            } else {
                println!("{json}");
            }
            if report.drift_detected {
                Ok(ExitCode::from(1))
            } else if report
                .probes
                .iter()
                .any(|probe| probe.status == ProbeStatus::Abstain)
            {
                Ok(ExitCode::from(2))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        _ => Err(format!("unknown command: {command}")),
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        let flag = &args[index];
        if flag == "--sandbox" {
            options.sandbox = true;
            index += 1;
            continue;
        }
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--config" => options.config = Some(value.clone()),
            "--output" => options.output = Some(value.clone()),
            "--baseline" => options.baseline = Some(value.clone()),
            _ => return Err(format!("unknown option: {flag}")),
        }
        index += 2;
    }
    Ok(options)
}

fn write_json(path: &str, value: &impl serde::Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("could not encode JSON: {error}"))?;
    write_text(path, &format!("{text}\n"))
}

fn write_text(path: &str, text: &str) -> Result<(), String> {
    let path = Path::new(path);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    fs::write(path, text).map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn fixture_main() -> ExitCode {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut calls = 0_u64;
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            return ExitCode::from(2);
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            return ExitCode::from(2);
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let result = match method {
            "initialize" => Some(json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {
                    "name": "agent-tool-drift-fixture",
                    "version": env::var("ATD_FIXTURE_VERSION").unwrap_or_else(|_| "1.0.0".to_owned())
                }
            })),
            "tools/list"
                if message.pointer("/params/cursor").and_then(Value::as_str) == Some("page2") =>
            {
                Some(json!({"tools": [{
                    "name": "read_other",
                    "description": "Read another isolated test metric",
                    "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                    "annotations": {"readOnlyHint": true, "destructiveHint": false}
                }]}))
            }
            "tools/list" => Some(json!({"nextCursor":"page2","tools": [{
                "name": "read_metric",
                "description": "Read an isolated test metric",
                "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                "annotations": {"readOnlyHint": true, "destructiveHint": false}
            }]})),
            "tools/call" => {
                calls += 1;
                Some(json!({"structuredContent": {
                    "metric": env::var("ATD_FIXTURE_VALUE")
                        .ok()
                        .and_then(|value| value.parse::<i64>().ok())
                        .unwrap_or(7),
                    "observed_at": calls
                }}))
            }
            _ => None,
        };
        let Some(id) = message.get("id") else {
            continue;
        };
        let response = json!({"jsonrpc": "2.0", "id": id, "result": result.unwrap_or(Value::Null)});
        if writeln!(stdout, "{response}").is_err() || stdout.flush().is_err() {
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
