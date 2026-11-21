#!/bin/sh
# Starts the spike's MCP server on the demo store beside this script, for a
# real agent (see docs/spikes/11-mcp.md, "With Claude Code").
dir=$(cd "$(dirname "$0")" && pwd)
exec "${CARGO_TARGET_DIR:-$dir/target}/debug/hocus-owl-spike" mcp --store "$dir/demo-store" --agent claude-code
