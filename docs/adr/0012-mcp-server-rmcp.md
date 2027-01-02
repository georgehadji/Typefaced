# ADR-0012: MCP server via `rmcp`; off by default; sandboxed writes
Status: Accepted · Date: 2026-09-29

Source: [implementation plan](../implementation-plan.md) §2 (principle 1), §4.1, §4.3, §6.7, §6.9, §11.1, §14 (M3, M8).

## Context

- Power users and AI-assisted workflows, including the developer's own, want to drive Typefaced from Claude Code and Claude Desktop. The MCP server also works as a public integration surface (§6.9).
- Abuse of the MCP server is a listed threat (§11.1).

## Decision

- **Library:** `rmcp`, the official Rust MCP SDK (MIT), in the driver crate `tf-mcp` (§6.9, §4.1).
- **Transports** (§6.9):
  - stdio, for Claude Desktop and Claude Code (`typefaced mcp`, headless);
  - streamable HTTP on localhost only, while the app is open.
- **Tools come from the same command registry** as the in-app agent ([ADR-0004](0004-commands-as-single-api.md), §6.9).
- **Off by default** (§6.9):
  - each client needs its own bearer token;
  - read-only clients can be granted separately.
- **Sandboxed writes:** every mutation lands in a sandbox that needs approval in the app ([ADR-0010](0010-ai-edits-as-sandbox-proposals.md)), unless the user enables "trusted automation" for that session (§6.9).
- **The AI kill switch also disables the MCP server** (§6.7).

## Consequences

- External agents work under the same rules as internal ones (§4.3).
- Open point: approval happens in the app, but the stdio transport runs headless (`typefaced mcp`). The plan does not yet say how a headless session gets its sandboxes approved; `tf-mcp` must settle this when it is built in M3.
- Tokens, the localhost binding and read-only grants are part of the attack surface that the M8 security review covers (§14).

## Alternatives considered

- The plan records no rejected alternative.

## Validation

- **M3 exit criterion** (§14): Claude Code, through MCP, can add ligatures as a reviewable proposal.
- **Review rule:** MCP tools come only from the command registry (§6.9); `CLAUDE.md` forbids back doors for MCP.
- **Revisit** if users need access beyond localhost, or if "trusted automation" proves too broad.

## Amendment (M3 Step 5, 2027-01-02)

This settles the open point: how a person approves what a headless session did.

- **The session leaves a proposal file** in the user's data folder: the recorded commands, the client's name, the agent's summary, the project's path, and the base they fit. A sandbox cannot be saved, but its commands can, and a replay equals the merge (ADR-0010).
- **A person answers it on the command line:** `typefaced proposal list`, `show`, `accept` and `discard`. The app can read the same files later. MCP offers no tool to accept.
- **`accept` needs a terminal** for its input and its output, shows the changes with deletions first, asks, and saves the project. There is no `--yes`.
- **The base** is a SHA-256 over the names and bytes of every file of the project, and a hash of which glyph, layer and source each ID stands for. When either differs the proposal is refused (`E_STALE_BASE`), and so it is when the project changes while the person decides. Files that feature code includes from outside the project are not covered.
- **The change list is not in the file.** `show` and `accept` compute it from the replay. A changed glyph says what differs in each layer, and one that loses its outline, components or code points comes right after the deletions.
- **A file is untrusted data.** It may hold only commands that agents get, so nothing in it saves, opens or exports; the only path is the project's. A project at a network path is refused, because opening it signs the user in at another computer. Control characters and invisible characters are shown as escapes, values are in quotes, a text is cut after 200 characters (`show --json` has all of it), and the number of deletions stands beside the question.
- **A failed save keeps the proposal.** In a designspace with several UFOs, those saved before the error stay changed, and the message says so.
- **Limits:** 100 waiting proposals, 32 MB and 1,000 commands each.

**What this guard is not.** It stops accidents, not a hostile agent: one that has a shell can edit the UFO files itself, or start a terminal of its own.
