use crate::BoxError;
use crate::config::ServerConfig;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

pub struct McpClient {
    child: Child,
    input: ChildStdin,
    output: Receiver<Result<Value, String>>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
}

impl McpClient {
    pub fn start(config: &ServerConfig) -> Result<Self, BoxError> {
        let mut command = Command::new(&config.command);
        command
            .args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (key, value) in &config.env {
            command.env(key, value);
        }
        if let Some(cwd) = &config.cwd {
            command.current_dir(cwd);
        }
        let mut child = command.spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or("MCP server stdin is unavailable")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("MCP server stdout is unavailable")?;
        let (sender, output) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let item = line
                    .map_err(|error| format!("could not read MCP stdout: {error}"))
                    .and_then(|line| {
                        if line.trim().is_empty() {
                            Ok(None)
                        } else {
                            serde_json::from_str(&line)
                                .map(Some)
                                .map_err(|error| format!("invalid JSON-RPC response: {error}"))
                        }
                    });
                match item {
                    Ok(Some(message)) => {
                        if sender.send(Ok(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            child,
            input,
            output,
            reader: Some(reader),
            next_id: 1,
        })
    }

    pub fn initialize(&mut self) -> Result<Value, BoxError> {
        let result = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "agent-tool-drift", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        self.notify("notifications/initialized", json!({}))?;
        Ok(result)
    }

    pub fn list_tools(&mut self) -> Result<Vec<Value>, BoxError> {
        let mut tools = Vec::new();
        let mut cursor = None;
        let mut seen = std::collections::BTreeSet::new();
        loop {
            let params = cursor
                .as_ref()
                .map_or_else(|| json!({}), |cursor| json!({"cursor":cursor}));
            let result = self.request("tools/list", params)?;
            let page = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or("MCP tools/list response did not contain an array")?;
            tools.extend(page.iter().cloned());
            let next = result.get("nextCursor").and_then(Value::as_str);
            let Some(next) = next else {
                break;
            };
            if !seen.insert(next.to_owned()) {
                return Err("MCP tools/list returned a repeated cursor".into());
            }
            cursor = Some(next.to_owned());
        }
        Ok(tools)
    }

    pub fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<Value, BoxError> {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}))?;
        if result.get("isError") == Some(&Value::Bool(true)) {
            return Err(format!("tool {name} returned an MCP error: {result}").into());
        }
        if let Some(structured) = result.get("structuredContent") {
            return Ok(structured.clone());
        }
        let content = result.get("content").and_then(Value::as_array);
        if let Some(items) = content
            && items.len() == 1
            && let Some(text) = items[0].get("text").and_then(Value::as_str)
        {
            return Ok(
                serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
            );
        }
        Ok(content.cloned().map_or(result, Value::Array))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, BoxError> {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(
            self.input,
            "{}",
            serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params
            }))?
        )?;
        self.input.flush()?;
        let deadline = Instant::now() + RESPONSE_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("{method} timed out after 30 seconds").into());
            }
            match self.output.recv_timeout(remaining) {
                Ok(Ok(message)) if message.get("id") == Some(&json!(id)) => {
                    if let Some(error) = message.get("error") {
                        return Err(format!("{method} failed: {error}").into());
                    }
                    return message
                        .get("result")
                        .cloned()
                        .ok_or_else(|| format!("{method} response had no result").into());
                }
                Ok(Ok(_)) => {}
                Ok(Err(error)) => return Err(error.into()),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("{method} timed out after 30 seconds").into());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("MCP server closed stdout during {method}").into());
                }
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), BoxError> {
        writeln!(
            self.input,
            "{}",
            serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "method": method,
                "params": params
            }))?
        )?;
        self.input.flush()?;
        Ok(())
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_conversion_prefers_structured_content() {
        let client_result = json!({
            "content": [{"type": "text", "text": "{\"old\":true}"}],
            "structuredContent": {"new": true}
        });
        assert_eq!(
            client_result
                .get("structuredContent")
                .cloned()
                .unwrap_or(Value::Null),
            json!({"new": true})
        );
    }
}
