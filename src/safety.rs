use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbePermission {
    ReadOnly,
    Sandbox,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SafetyError {
    ToolMissing,
    UnknownTool,
    DestructiveTool,
}

impl std::fmt::Display for SafetyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::ToolMissing => "the configured tool is not advertised",
            Self::UnknownTool => {
                "the tool does not advertise readOnlyHint=true; use --sandbox only in an isolated environment"
            }
            Self::DestructiveTool => {
                "the tool advertises destructiveHint=true; use --sandbox only in an isolated environment"
            }
        };
        formatter.write_str(text)
    }
}

impl std::error::Error for SafetyError {}

pub fn authorize(tool: Option<&Value>, sandbox: bool) -> Result<ProbePermission, SafetyError> {
    let Some(tool) = tool else {
        return Err(SafetyError::ToolMissing);
    };
    if sandbox {
        return Ok(ProbePermission::Sandbox);
    }
    let annotations = tool.get("annotations");
    if annotations
        .and_then(|value| value.get("destructiveHint"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Err(SafetyError::DestructiveTool);
    }
    if annotations
        .and_then(|value| value.get("readOnlyHint"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Ok(ProbePermission::ReadOnly);
    }
    Err(SafetyError::UnknownTool)
}

pub fn schema_signature(tool: &Value) -> Value {
    tool.get("inputSchema")
        .cloned()
        .map(|input| {
            let mut signature = serde_json::Map::new();
            signature.insert("inputSchema".to_owned(), input);
            if let Some(output) = tool.get("outputSchema") {
                signature.insert("outputSchema".to_owned(), output.clone());
            }
            Value::Object(signature)
        })
        .unwrap_or_else(|| Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn read_only_annotation_is_allowed() {
        let tool = json!({"annotations": {"readOnlyHint": true}});
        assert_eq!(authorize(Some(&tool), false), Ok(ProbePermission::ReadOnly));
    }

    #[test]
    fn destructive_tool_requires_explicit_sandbox() {
        let tool = json!({"annotations": {"destructiveHint": true, "readOnlyHint": true}});
        assert_eq!(
            authorize(Some(&tool), false),
            Err(SafetyError::DestructiveTool)
        );
        assert_eq!(authorize(Some(&tool), true), Ok(ProbePermission::Sandbox));
    }

    #[test]
    fn unknown_tool_is_rejected_without_sandbox() {
        assert_eq!(
            authorize(Some(&json!({})), false),
            Err(SafetyError::UnknownTool)
        );
    }
}
