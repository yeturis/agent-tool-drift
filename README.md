# agent-tool-drift

`agent-tool-drift` detects semantic behavior drift in MCP tools whose protocol or server version and tool input/output schema have not changed. It runs repeatable tool calls, removes configured volatile fields, and compares stable observations with a saved baseline.

This is a standalone Rust CLI and plugin manifest. It does not infer intent from a tool name, and it does not call destructive or unclassified tools by default.

## Safety model

Before a probe runs, the target must appear in `tools/list`. Without `--sandbox`, it must advertise `annotations.readOnlyHint: true` and must not advertise `annotations.destructiveHint: true`. Missing annotations are unknown, not safe.

`--sandbox` explicitly allows calls that would otherwise be denied. Use it only when the target is isolated and the probe inputs cannot affect persistent or external state. The flag is not a claim that the process is sandboxed.

The stdio adapter sends only MCP initialization, tool discovery, and configured `tools/call` requests. It does not invoke shell commands on the agent's behalf; the configured server process is the command that the operator chooses to run.

## Install and run

Rust 1.88 or later is required.

```powershell
cargo build --release
.\target\release\agent-tool-drift.exe snapshot --config .\examples\probe-config.json --output .\baseline.json
.\target\release\agent-tool-drift.exe check --config .\examples\probe-config.json --baseline .\baseline.json
```

`check` exits with:

- `0` when every probe passes
- `1` when any probe reports drift
- `2` when any probe abstains, no drift is reported, or the invocation fails

Use `--output report.json` to write a machine-readable check report instead of stdout. Snapshots contain no wall-clock timestamp so equivalent runs are deterministic when the probe is deterministic.

## Configuration

```json
{
  "server": {
    "command": "my-mcp-server",
    "args": ["--stdio"],
    "env": {},
    "cwd": null
  },
  "probes": [
    {
      "id": "status-shape",
      "tool": "repository_status",
      "arguments": {"path": "."},
      "repeat": 3,
      "threshold": 0.2
    }
  ],
  "ignore_paths": ["/request_id", "/items/*/observed_at"],
  "min_evidence": 3,
  "max_noise": 0.15,
  "threshold": 0.2
}
```

`ignore_paths` uses RFC 6901 JSON Pointer syntax. A nonstandard `*` token removes the next path from every object member or array element. Ignore paths apply to tool results, not the input arguments or schema.

For each result, the comparison:

1. parses JSON `structuredContent`, a single JSON text content item, or plain text;
2. removes ignored fields and sorts object keys;
3. measures recursive structural distance from 0 to 1;
4. takes the medoid sample and compares it with the baseline medoid.

Object distance is the mean distance over union keys. Array distance is positional and includes length differences. Numeric distance is relative to the larger magnitude. The distance treats strings and booleans as equal or different.

`min_evidence` applies to successful observations from both baseline and current runs. Pairwise median distance above `max_noise` is inconclusive. A probe also abstains if the server identity, version, tool, arguments, or input/output schema changed. Abstention never produces a drift finding.

MCP stdio transport uses newline-delimited JSON-RPC 2.0 and a 30-second total response timeout. The adapter supports `initialize`, `notifications/initialized`, `tools/list`, and `tools/call`. It follows `nextCursor` pagination and rejects repeated cursors or duplicate tool names.

## Baselines

Commit baselines only when probe inputs and their read-only status are reviewed. Snapshot fails if a probe has fewer successful observations than `min_evidence`. A baseline is evidence for a specific server identity and tool schema; it is not portable across unrelated servers.

## Research context

ProbeID, arXiv:2610.33633, provides research context for measuring MCP tool behavior. This project uses its own probe, canonicalization, noise, and distance implementation and does not copy ProbeID's implementation: <https://arxiv.org/abs/2610.33633>.

## Development

```powershell
cargo fmt --check
cargo test --offline --locked
cargo clippy --offline --all-targets --all-features --locked -- -D warnings
```

The integration tests spawn the built CLI as a real MCP stdio fixture process. The fixture is enabled only by a private test environment variable and is not a CLI command.

## License

MIT. See [LICENSE](LICENSE).
