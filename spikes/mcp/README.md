# Spike 11: the MCP server

Throwaway code. Report: [docs/spikes/11-mcp.md](../../docs/spikes/11-mcp.md).

```sh
cargo test                                   # seven protocol-level checks, ~1 s
cargo build && ./target/debug/hocus-owl-spike seed demo-store
./target/debug/hocus-owl-spike undo demo-store     # the window's "Annuler"
```
