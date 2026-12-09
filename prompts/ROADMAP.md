# Roadmap: all green

Goal: a self-hosted version of the Claude Managed Agents topology (client apps, agent server, sandboxes pulling a work queue, state store, MCP tools, observability, model calls) with S3A as the signed state store. The general S3A record viewer is the demo that exercises every piece.

| # | Item | Was | Prompt |
|---|------|-----|--------|
| 3 | Graph as shared memory | green | 003 |
| 5 | One-command self-hosted stack | green | 008 |
| 6 | Sandboxes pulling a work queue | green | 004 |
| 7 | Credential proxy + host allowlist | green | 005 |
| 8 | MCP App (S3A record viewer) | green | 007 |
| 9 | OpenTelemetry export | green | 006 |
| 10 | Reproducible research records | green | 009 |

002 (open/export PDF + STEP) is the prerequisite for the viewer.
Run in order. Each prompt must keep S3A core database-only (domain logic in packs), no money or crypto, and the rule: agents suggest, humans decide.
