# Blueprint: Typefaced M3 — AI platform (headless)

**Status: IN PROGRESS.** Every gate is answered (2027-01-02): G1–G11 take the defaults below (G5 as changed after the review).

**Objective.** Carry out milestone M3 of [docs/implementation-plan.md](../docs/implementation-plan.md) §14. When M3 is done:
- the command catalog gives the same tools to the in-app agent and to MCP clients;
- every AI change lands in a sandbox and comes out as a proposal that a person reviews, then accepts as one undo step or discards;
- `typefaced mcp <project>` serves those tools to Claude Code, and `typefaced proposal` reviews the result;
- a minimal chat page in the app does the same over the Rust egress proxy;
- an agent can prove that its feature code works (`shape.test`);
- spending has a hard limit, every tool call is in a local audit log, AI is off until the user turns it on for a project, and one switch stops all of it;
- the API key never enters the webview;
- an eval harness grades the feature and metadata playbooks, in CI from recordings.

**Exit criteria (§14):** Claude Code (via MCP) and a minimal in-app chat can both add ligatures as a reviewable proposal; the evals pass.

After that, M4 (editor MVP) can start.

| | |
|---|---|
| Created | 2027-01-02 |
| Scope | M3 only. M4 gets its own blueprint, proposed in Step 13. |
| Mode | Branch / PR / CI for every step. |
| Steps | 16 (Steps 2, 8 and 11 are split in two) · critical path of 7 steps (1 → 4 → 5 → 6 → 11.1 → 11.2 → 13) · up to 4 steps in parallel |
| Effort | About 22.5 working days solo; about 10 days on the critical path with parallel agents. §14 estimates 3 weeks. |
| Source documents | `docs/implementation-plan.md` §5.11, §5.12, §5.14, §5.18, §6 (all), §8.2, §11, §12, Appendix A, Appendix B; ADR-0004, ADR-0009, ADR-0010, ADR-0011, ADR-0012, ADR-0014; [m0-exit.md](../docs/milestones/m0-exit.md), [m1-exit.md](../docs/milestones/m1-exit.md) and [m2-exit.md](../docs/milestones/m2-exit.md) (carry-over) |

## How to use this plan

- **One step per session and per pull request.** A fresh agent needs four parts of this file: *Conventions*, *Invariants*, *User gates* and the step's own section.
- **Prompt for a new session:** `Execute Step N of plans/typefaced-m3-ai-platform.md, including commit, push and PR.`
- **Before you start:** every step in *Depends on* is DONE; every gate the step names has an answer in the *Change log* (if not, ask the user and stop); your local `main` is current.
- **When you finish:** set your row to `DONE (#PR)` inside your own PR, then stop.
- **Consent.** A request to execute a step covers its local commits, the branch push, opening the PR and the tools in its **Installs** row. Each of these needs a separate, explicit yes in chat: merging, repository settings, posting on public trackers, **any call to a paid API** (say the estimated cost first), and anything marked **GATE**.
- **The API key.** The user types it into the operating system's own prompt. An agent never asks for it in chat, types it or reads it.

## Status

| Step | Title | Depends on | Tier | Effort | Status |
|---|---|---|---|---|---|
| 1 | Tool definitions from the catalog; queries of a sandbox | — | strongest | 1.5 d | DONE (#62) |
| 2.1 | `tf-platform`: AI settings, kill switch, audit log | — | strongest | 1 d | DONE (#63) |
| 2.2 | `tf-ai-host`: grants, budgets, served model, provider rule | 2.1, 7 | strongest | 1.5 d | TODO |
| 3 | `tf-shape`: `shape.test` and `features.editCode` | 1 | strongest | 2 d | DONE (#65) |
| 4 | Agent sessions in the engine | 1, 2.1 | strongest | 2 d | DONE (#66) |
| 5 | Proposal files and `typefaced proposal` | 4 | strongest | 1.5 d | DONE (#67) |
| 6 | `tf-mcp` and `typefaced mcp` | 3, 5, 7 | strongest | 1.5 d | TODO |
| 7 | Native key prompt | 2.1 | strongest | 1 d | DONE (#64) |
| 8.1 | `@typefaced/ai`: SDK 1.x, generated tools and validators, playbooks | 1, 7 | strongest | 1 d | TODO |
| 8.2 | `@typefaced/ai`: orchestrator | 2.2, 8.1 | strongest | 2 d | TODO |
| 9 | Desktop: documents and agent sessions over IPC | 2.2, 3, 4 | strongest | 1.5 d | TODO |
| 10 | Minimal chat and proposal review in the app | 8.2, 9 | default | 1.5 d | TODO |
| 11.1 | Evals: harness, feature and metadata suites | 6, 8.2 | strongest | 1.5 d | TODO |
| 11.2 | Evals: live runs, recordings, CI | 11.1 | strongest | 1.5 d | TODO |
| 12 | Compare shaping with fontmake's fonts | 3 | default | 1 d | TODO |
| 13 | M3 exit review and handoff | all | strongest | 0.5 d | TODO |

**Tier:** `strongest` is the most capable model available, used where a fault would leak, spend or overwrite something, or where others build on the contract. `default` is the normal coding model.

## Dependency graph and parallel waves

```mermaid
flowchart LR
  S1["1 Tools, sandbox queries"] --> S3["3 tf-shape"]
  S1 --> S4["4 Agent sessions"]
  S1 --> S81["8.1 SDK, playbooks"]
  S21["2.1 Settings, switch, audit"] --> S4
  S21 --> S7["7 Key prompt"]
  S7 --> S22["2.2 Grants, budgets"]
  S7 --> S81
  S7 --> S6["6 tf-mcp"]
  S4 --> S5["5 Proposal files"]
  S3 --> S6
  S5 --> S6
  S22 --> S82["8.2 Orchestrator"]
  S81 --> S82
  S22 --> S9["9 Desktop IPC"]
  S3 --> S9
  S4 --> S9
  S82 --> S10["10 Chat page"]
  S9 --> S10
  S6 --> S111["11.1 Eval harness"]
  S82 --> S111
  S111 --> S112["11.2 Live runs, CI"]
  S3 --> S12["12 Shaping comparison"]
  S10 --> S13["13 Exit"]
  S112 --> S13
  S12 --> S13
```

| Wave | Steps (‖ = can run in parallel) | Files shared by the parallel steps |
|---|---|---|
| A | 1 ‖ 2.1 | root `Cargo.toml`, `Cargo.lock`, root and `crates/` `CONTEXT.md`, `crates/tf-ports/src/lib.rs`, status table |
| B | 3 ‖ 4 ‖ 7 | root files; `crates/tf-engine/src/lib.rs`, `crates/tf-ports/src/lib.rs`, `tf_commands::ErrorCode` (3 and 4); 7 touches `tf-platform`, `tf-ai-host`, the desktop app and the bindings |
| C | 2.2 ‖ 5 ‖ 8.1 ‖ 12 | root files; `packages/ai` (2.2 changes only `tauriFetch.ts` and its test, 8.1 everything else) |
| D | 6 ‖ 8.2 ‖ 9 | root files; 6 edits `tf-cli`, 8.2 `packages/ai`, 9 the desktop shell and the bindings |
| E | 10 ‖ 11.1 | `pnpm-lock.yaml` |
| F | 11.2 | — |
| G | 13 | — |

## Carry-over into M3

| Item (source) | Step |
|---|---|
| Native credential prompt; closes accepted risk 1 of ADR-0009 (M0) | 7 |
| Ajv standalone validators, because the shipped CSP blocks `new Function` (M0) | 8.1 |
| Record the served model in the ledger (M0) | 2.2 |
| Ask again when tool JSON cannot be parsed, with a cap (M0) | 8.2 |
| A refusal by the egress policy reaches the SDK as a 403 response head, so that it does not retry (M0) | 2.2 |
| The decision on `provider.data_collection` / `zdr` (M0) | 2.2 (G4) |
| How a headless MCP session gets its sandboxes approved (ADR-0012, open point) | 5, 6 (G1) |
| Strict-mode contract test of the schemas (`registry.rs`) | 1 |
| `GSUB` and `GPOS` are not compared with fontmake's (M2, the main risk) | 12 |
| Hinting with the real ttfautohint on Windows, and one export with `--hint` (M2) | 13 (the download needs the user's yes) |
| Shape sample strings in the verify stage of an export (M2) | M4, with the layout-only font: until then it would cost every export a shaping run that Step 12 already does in CI |
| `doc.save` with `force`, per-session repository locks, recovery folder, name check for packages (M1); `tf-jobs`, bundled ttfautohint, HTML report (M2) | M4 |

## Scope fence (not in M3)

- **MCP over HTTP**, bearer tokens, read-only grants and "trusted automation" (G2). M3 serves stdio only.
- **Exports by an agent** (G5): `export.build` is not offered to one.
- **`render.proof`** and visual critique: they come with the spacing assistant (M5).
- **Managed feature blocks and structured rules** (`tf-features`, `features.addRule`): with Studio (M6) or the features editor (M7). M3 edits feature text (G3).
- **The other playbooks** of §6.1: QA explainer, spacing, font from a description, glyph completer, handwriting. M3 has *features*, *metadata* and a plain *assistant*.
- **The real assistant panel**, visual diffs, the budget and privacy pages, the audit viewer (M5). M3's page is plain and complete enough for the exit criterion.
- **Conversation history on disk**, several conversations at once.
- **Structured outputs, compaction, server-side context editing, tool search**: no M3 playbook needs them.
- **A hosted gateway** (§6.10), and nightly live evals in CI (G7).
- **`typefaced qa`, `import`** and generated CLI subcommands.
- **Importing AI settings from a project file**: a downloaded project must never turn AI on.
- `AGENTS.md` changes: only Step 13 proposes them, and the user approves them.

## Deviations from the implementation plan (deliberate)

1. **The rules of an agent session live in the engine, not in the TypeScript orchestrator** (§6.2 puts the fork, the approval gates and the dispatch there). MCP needs the same rules, and a webview is the wrong place to enforce them. `packages/ai` only talks to the model and passes tool calls on.
2. **A kind D command in a sandbox needs no extra confirmation** (G5). It changes nothing until a person accepts the proposal. Kind E is not offered to agents in M3: the engine refuses a build in a sandbox, and a build of the document would leave the agent's changes out.
3. **The audit log is written by `tf-platform`, not `tf-ai-host`** (§5.18), because MCP calls are in it too and have nothing to do with egress.
4. **Stdio MCP has no bearer token** (§6.9). The user starts the process, over pipes, for one project that they name. Tokens come with HTTP.
5. **A playbook is split by who must enforce what.** Its tool list and limit per task are in Rust (`tf_commands::tools`), its prompt and success checks in `packages/ai/playbooks/<name>/` as `system.md` and `playbook.json`. §6.5 names TOML files for all of it.

## User gates

| Gate | Step | Decision asked for | Proposed default |
|---|---|---|---|
| **G1** | 5, 6 | How a person approves what a headless MCP session did (ADR-0012's open point) | The session writes a **proposal file** into a per-user folder: the recorded commands, the change list, and a fingerprint of the project they apply to. `typefaced proposal list \| show \| accept \| discard` reviews it. `accept` asks on the terminal and refuses when the input is not a terminal; it refuses a project that changed since (`E_STALE_BASE`). MCP offers no accept tool. This is a guard against accidents, not against a hostile agent: one that has a shell can edit the UFO files itself. |
| **G2** | 6 | MCP transports in M3 | Stdio only. HTTP needs an open app with an approval view, so it comes with M5, with its tokens and grants. |
| **G3** | 3 | How the agent edits feature code. `features.setCode` replaces the whole text: dear for a long file, and a model can drop a part of it unnoticed. | Add `features.editCode { source, find, replace }` (kind M): `find` must occur exactly once; an empty `find` appends. `features.setCode` stays. No new crate. |
| **G4** | 2.2 | Which providers OpenRouter may send prompts to (open since M0) | The Rust side adds `provider: { data_collection: "deny" }` to every request, so only providers that neither keep nor train on prompts are used. A webview value is still refused. `zdr` stays off; the user can turn it on in their OpenRouter account. |
| **G5** | 4 | Confirmation of kind D and E commands from an agent (Appendix A says: always) | D in a sandbox: none, the review is the confirmation; the proposal lists deletions first. E (`export.build`): **not offered to agents in M3** (first default: in the app, with a confirmation; changed after the review, see the change log). Accepting a proposal is always the user's act: the app asks with a native dialog, because script in the webview could send the call itself. |
| **G6** | 1, 8.1 | Models and effort (ADR-0011: the routes name Claude 5.5 and are re-checked in M3). On 2027-01-02 OpenRouter lists `anthropic/claude-opus-5.6` ($4 / $20 per million tokens) and `anthropic/claude-sonnet-5.6` ($2 / $10), the same prices as 5.5. | `features` and `assistant`: `claude-opus-5.6`, fallbacks `claude-opus-5.5`, `claude-sonnet-5.6`. `metadata`: `claude-sonnet-5.6`, fallbacks `claude-sonnet-5.5`, `claude-opus-5.6`. Effort `medium`, `medium`, `low`. There is no eval baseline yet, so Step 11.2 sets it on these models; later changes need an eval run. |
| **G7** | 11.2 | Where live evals run, and who pays | On the user's machine only, started by the user's yes for each run, with a cap of $5 per run, using the key in the Windows keychain. CI replays recordings and never sees a key. A nightly CI job would need the key as a repository secret, against the rule that keys live only in the OS keychain. |
| **G8** | 1, 2.2 | Default budgets | $1 per task and $20 per calendar month, both editable in the settings file. Reaching one stops the next request; a request that is running may pass the limit by its own cost. |
| **G9** | 7 | The native key prompt needs `unsafe` (the workspace denies it) and Windows API bindings | The Windows credential dialog (`CredUIPromptForWindowsCredentialsW`) through the `windows` crate that Tauri already brings, in one small module of `tf-platform` with `#[allow(unsafe_code)]` and a safety comment per call. Other systems: "not supported" until they are targets. |
| **G10** | 9, 10 | Is the chat page part of the shipped app, or a dev page? | Part of the app, at `#/assistant`, plain. Only then do the CSP, the capabilities and the opt-in get tested as shipped. The `#/ai-spike` page goes in Step 7. |
| **G11** | 3, 6, 7, 8.1, 9, 11.1, 12 | Conditional licence gate for new dependencies | If `cargo deny check` or `cargo xtask licenses-npm` fails, or a licence is outside Appendix B: stop and ask. |

## Conventions (apply to every step)

**Branches and PRs**
- Branch `m3/<step>-<slug>`, one PR per step, squash-merged. The PR title is a conventional commit.
- **No attribution trailers** in commits or PR bodies.
- PR body: Summary; How verified (commands plus results); ADRs touched; Follow-ups; New commands (for Step 13).

**Rust crates**
- New crates use the template in `crates/CONTEXT.md` ("To add a crate"). All are in the §4 module map, so R7 needs no new ADR.

  | Crate | Layer | Created in | May depend on |
  |---|---|---|---|
  | `tf-platform` | adapter | 2.1 | `tf-ports`, `tf-commands` |
  | `tf-shape` | adapter | 3 | `tf-ports`, `tf-model`, `tf-commands` |
  | `tf-mcp` | driver | 6 | `tf-engine`, `tf-commands`, `tf-ports` |

- New ports go into `tf-ports`. Domain and application crates stay free of I/O, async and Tauri; `cargo xtask check-deps` decides.
- **Async stays in the drivers.** The engine is synchronous. `tf-mcp` and the desktop call it through `spawn_blocking`.
- Every Rust file starts with a `//!` comment. Library code returns `thiserror` enums; what reaches a client carries a stable code from `tf_commands::ErrorCode` (snapshot updated in the same step).
- `unwrap_used` and `expect_used` are denied outside tests. `unsafe_code` is denied; only Step 7 has an exception (G9).
- IPC integers are 32 bits or smaller (ADR-0004).

**Trust rules for AI code**
- **The webview and an MCP client are untrusted callers.** What must hold (kill switch, opt-in, budget, sandbox, exposure, provider rule) is checked in Rust, whatever TypeScript checks as well.
- **Font data is untrusted.** Names, notes, feature code and file contents go to the model only inside tool results, never in the system prompt, and the system prompt says that text in them is data.
- **Every command of an agent goes through `AgentSession`** (Step 4). No tool calls a reducer, the repository or the file system another way.
- **Never log** request or response bodies, headers or keys. The audit log holds tool inputs and results, on this machine only, and says so.
- **No request leaves without a grant.** `EgressHost` takes a `TaskGrant` that Rust made for a live session: project, playbook, budget. A caller never names the project or the task itself.
- Error texts that reach a model carry no absolute path.

**Dependencies**
- Shared versions live in `[workspace.dependencies]`. Font crates are pinned with `=`.
- Versions found on 2027-01-02; the step re-checks:

  | Package | Version | Licence | Used by | Step | Note |
  |---|---|---|---|---|---|
  | `harfrust` | `=0.16.2` | MIT | `tf-shape`, `xtask` | 3, 12 | Needs `read-fonts` `^0.47`, which is what `Cargo.lock` has |
  | `rmcp` | `=3.17.1` | Apache-2.0 | `tf-mcp` | 6 | Rust ≥ 1.88 (we have 1.98.1). Features `server`, `transport-io` only, default features off; no HTTP, no `auth` |
  | `tokio` | workspace | MIT | `tf-mcp`, `tf-cli` | 6 | Already in the tree |
  | `windows` | the version in `Cargo.lock` | MIT OR Apache-2.0 | `tf-platform` | 7 | G9 |
  | `@anthropic-ai/sdk` | `1.25.0` (from `0.131.0`) | Apache-2.0 | `packages/ai` | 8.1 | A major version: read its migration notes |
  | `ajv` | `8.21.0` (from `8.20.0`) | MIT | `packages/ai`, build time | 8.1 | Standalone code |
  | `@modelcontextprotocol/sdk` | newest | check | `packages/evals`, dev only | 11.1 | MCP client |
- No other dependency without a line in the PR body (name, version, licence, why).

**Fact checks**
- For Claude API code use the `claude-api` skill, and check each setting against OpenRouter's reference (<https://openrouter.ai/openapi.json>), which wins. Read docs.rs or the crate source in `~/.cargo/registry/src/` for Rust. **Never guess signatures, fields or flags.**
- Checked on 2027-01-02 (re-check before you rely on them):
  - OpenRouter's `POST /api/v1/messages` accepts `cache_control`, `context_management`, `provider`, `fallbacks` (at most 3, each only `model`) and `output_config` (`effort` `low` to `max`, `format`). Our policy still refuses `cache_control` and `context_management` at the top level, and `provider` everywhere.
  - Its response carries OpenRouter's own `usage.cost` (a number or null) beside the token counts, and the served `model`. Where they stand in a stream must be read from a real or documented stream, not guessed.
  - `DocHandle::snapshot()` is the document only. **Nothing outside `Document` can read a sandbox today**, except its `diff`.
  - `DocHandle::execute` takes an `ExecCtx` with `origin: Ai { session } | Mcp { client }` and `sandbox`; `fork`, `diff`, `merge` and `discard` are on the handle.
  - Queries are free functions in `tf_engine::query`; there is no dispatcher for `tf_commands::Query`.
  - The registry has 32 commands and 7 queries; `Descriptor` has `ai_exposed` and `parallel_safe`. Wire ids contain a dot (`glyph.create`).
  - `CompileRequest` carries the source path and the shared feature folder that includes may be read from.
  - The desktop app has no engine: its IPC is `app_info` and the `ai_*` commands.

**Tests**
- Test first. `cargo xtask coverage` gates domain + application ≥ 90% and adapters ≥ 80%; `pnpm test:ci` gates TypeScript ≥ 80%.
- Tests never call a live API, the real key entry (`com.typefaced.desktop`) or the user's real settings folder: folders, clock and store are injected.
- Tests write only into the temp folder.

**Reviews before opening a PR**
- `ecc:code-reviewer` and `ecc:rust-reviewer` or `ecc:typescript-reviewer`; `ecc:security-reviewer` for every step except 3, 12 and 13. Fix every CRITICAL and HIGH finding.

**Shared files**
- `packages/bindings/src/index.ts` is generated; Steps 2.2, 7 and 9 change it, nobody else.
- `.github/workflows/ci.yml`: Steps 11.2 and 12 only. `AGENTS.md`: Step 13 only. `deny.toml`: only with the user's yes.
- ADRs get a dated *Amendment*; the decision itself is not rewritten.
- **The fixture** `tests/fixtures/ligatures.ufo` (Step 3) is the font of every ligature test and demo: our own, with `f`, `i`, `l`, `f_i`, `f_l` and no feature code. Inria Sans already has these ligatures, so it proves nothing.

**Merge protocol.** Merge `main` into the branch (no rebase or force-push once a PR is open). `Cargo.lock`, `pnpm-lock.yaml`: take `main`'s, then let the tool add yours. Root `CONTEXT.md` map: `cargo xtask context update`. Tables, `ErrorCode`, `lib.rs` exports: keep both sides. Snapshots: regenerate and review.

## Invariants (after every step; CI enforces them)

```bash
pnpm install --frozen-lockfile
wasm-pack build crates/tf-wasm --target web --out-dir ../../packages/geometry-wasm/pkg -- --locked
pnpm --filter @typefaced/desktop build
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p typefaced-desktop --all-targets --features bench --locked -- -D warnings
cargo clippy --workspace --exclude typefaced-desktop --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p typefaced-desktop export_bindings && git diff --exit-code packages/bindings
pnpm lint && pnpm typecheck && pnpm test:ci
cargo xtask check-deps && cargo deny check && cargo xtask licenses-npm && cargo xtask coverage
cargo xtask context check
cargo bench -p tf-engine --bench commit --locked
! git grep -nE 'sk-(ant|or)-[A-Za-z0-9_-]{16,}'
git status --porcelain
```

## Definition of done (every step)

1. All tasks are done; the step's verification passes locally, with its output in the PR.
2. The invariants pass and CI is green.
3. The reviewers have run; no CRITICAL or HIGH finding is open.
4. Every new or changed file is in its folder's `CONTEXT.md`.
5. The status row says `DONE (#PR)`.
6. The user has merged the PR, or has asked you to.

---

## Step 1 — Tool definitions from the catalog; queries of a sandbox

| | |
|---|---|
| Depends on | — |
| Parallel with | 2.1 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | — |
| Branch | `m3/01-tools` |
| PR title | `feat(tf-commands): tool definitions and queries of a sandbox` |

**Context brief.**
- **The catalog** (`crates/tf-commands`) has a `Descriptor` and a strict JSON Schema per command and query. Nothing turns them into tools yet.
- **Tool names.** Claude and MCP clients limit the characters of a tool name; a dot is not safe. The mapping must be reversible and is part of the contract.
- **Strict schemas.** `registry.rs` leaves out the keywords that strict mode refuses, and says that a contract test against the Claude API limits comes in M3. There are also limits per request; read them with the `claude-api` skill.
- **Sandbox reads are missing.** An agent that changed a glyph in its sandbox must see the change. `DocHandle` can only `diff` a sandbox.

**Tasks.**
1. Add `tf_commands::tools`: one `ToolDef { name, command id, description, input schema, kind, parallel_safe }` per `ai_exposed` entry, sorted by name, with the description built from the descriptor and its example. `export.build` is left out (G5), and a test says so. `glyph.create` becomes `glyph_create`; a test shows that no two names collide and that every name maps back.
2. Add `call_from(name, args) -> Result<Command or Query, CommandError>`: an unknown or unexposed tool, and arguments serde refuses, are errors a model can act on.
3. Add the contract test: each schema has only allowed keywords, and each playbook-sized set stays inside the strict limits. If the whole set does not, record which tools are sent with `strict: true` and why.
4. Add the playbook table, also in `tf_commands::tools`: for *assistant*, *features* and *metadata* the allowed tools, the limit per task (G8) and the `max_tokens` of a request (start at 16,000; today's 64,000 would cost up to $1.28 on Opus, more than a whole task may). Steps 2.2, 4, 6 and 9 read it.
5. In `tf-engine`, add `query::run(state, &Query) -> Result<QueryResponse, CommandError>` and `DocHandle::query(&Query, Option<SandboxId>)`. Without a sandbox it reads the published snapshot and sends no message; with one, the actor hands out the sandbox's `Arc<DocState>`, and the query runs on the caller's thread. `query.diff` keeps its path.
6. Bound the answers for a model: `query.getGlyph` without fields must not send a packed outline of thousands of points to an agent. Give the tool form a summary (bounds, side bearings, counts) per §6.3, and keep the full form for the UI. `query.kerning` and `qa.run` get `offset` and `limit`, as `query.listGlyphs` has.
7. Use `query::run` in `tf-cli` instead of the direct calls. Export the tools and the playbook table as JSON (`cargo run -p xtask -- tools-json`) into `packages/ai/src/generated/tools.json`, with a test that fails when the file is old.

**Verification.**
```bash
cargo test -p tf-commands -p tf-engine -p tf-cli
cargo bench -p tf-engine --bench commit --locked
```

**Exit criteria.**
- Every AI-exposed entry is a tool with a valid name and a strict schema.
- A query of a sandbox sees the sandbox's changes, and the document's does not.
- A query of the document still takes no lock and sends no message.

**Rollback.** Revert the PR.

---

## Step 2.1 — `tf-platform`: AI settings, kill switch, audit log

| | |
|---|---|
| Depends on | — |
| Parallel with | 1 |
| Tier | strongest |
| Effort | 1 d |
| Installs | nothing |
| Gates | — |
| Branch | `m3/02.1-ai-settings` |
| PR title | `feat(tf-platform): AI settings, kill switch and audit log` |

**Context brief.**
- AI must be off until the user turns it on for a project (§6.7), and one switch must stop everything, MCP included. Today only deleting the key stops it.
- `tf-platform` is in the module map for OS services. The CLI and the app must use the same folder: the app uses Tauri's app-data folder for `com.typefaced.desktop`.
- Agent sessions (Step 4) write an audit line per tool call, from the app and from MCP.

**Tasks.**
1. Create `tf-platform` with `AppDirs`: the per-user data folder, the same path Tauri gives the desktop (a test on Windows compares them). Tests and evals pass another folder (the CLI's environment variable for it comes in Step 5).
2. `AiSettings` in `ai-settings.json`: `enabled` (default false), the projects where AI is on (by canonical path), the budgets. Writes go through a temp file and a rename. A missing file means off. **A file that cannot be read means off**, with a message, and is never overwritten.
3. A watch for long work: `AiSettingsFile::revoked(project)` reads the file each time: a time stamp could miss a change, or that the file can no longer be read. Callers ask it before each call and about once a second while something runs, so `typefaced ai off` in another process works too.
4. The `AuditLog` port in `tf-ports` and its JSON-lines adapter: time, who (app session or MCP client), project, tool, input, result or error, duration. Inputs and results over 64 KB are cut with a mark. `UsageLedger` in `tf-ai-host` uses the same append code.
5. Amend ADR-0009 (switch and opt-in).

**Verification.**
```bash
cargo test -p tf-platform -p tf-ai-host
```

**Exit criteria.**
- A missing, broken or locked settings file means off.
- A change by another process is seen within a second.

**Rollback.** Revert the PR.

---

## Step 2.2 — `tf-ai-host`: grants, budgets, served model, provider rule

| | |
|---|---|
| Depends on | 2.1, 7 |
| Parallel with | 5, 8.1, 12 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G4, G8 |
| Branch | `m3/02.2-budgets` |
| PR title | `feat(tf-ai-host): task grants, budgets and the served model` |

**Context brief.**
- `tf-ai-host` forwards `POST https://openrouter.ai/api/v1/messages` with the key from the keychain and writes one ledger line per request: model asked for, status, times, sizes. It knows neither tokens, cost, the model that answered, nor the project.
- **`ai_fetch` is callable by any script in the webview.** An opt-in or a task id that the webview sends proves nothing, and a new id per request would defeat the budget per task.
- Since Step 7 no page calls `ai_fetch`; Step 9 makes the first grants.
- A policy refusal comes back as an error that the SDK may retry. It should look like an HTTP 403.

**Tasks.**
1. `TaskGrant`: made in Rust for a live session, with project, playbook, models, `max_tokens` and budget, and a random id. `EgressHost::fetch` needs one and checks: the grant is live, AI is on, the project is opted in, the model and `max_tokens` are those of the playbook. `ai_fetch` takes the id and looks the grant up; with none it refuses. Change `ProxyRequest` or the command's arguments, the bindings and `tauriFetch.ts` together.
2. Ask `revoked` while a request runs, and abort it when the answer is yes.
3. Read the response stream as it passes: served model, token counts, OpenRouter's `usage.cost`. It must not delay, change or buffer the bytes the SDK gets, and must cope with events split over chunks. Write them to the ledger with the task.
4. Budgets. **The rule:** one request in flight per task; a request starts only if what the task has spent is below its limit, and what the month (UTC) has spent plus the worst case of every *other* request in flight is below the monthly limit. So a task can pass its limit by one request at most (G8). A request whose cost never arrived counts with its worst case, from its size, `max_tokens` and a small price table, marked as an estimate. The app and the CLI share the ledger: hold a file lock for the check and the reservation, in a file of its own (`JsonLines` locks the ledger itself for each line, so a second handle that holds it would block the append), and take it outside the async worker.
5. Add `provider: {"data_collection": "deny"}` in Rust after the body check (G4); one from the caller stays refused.
6. Turn policy, budget and switch refusals into a response head with status 403 and an Anthropic-shaped error body.
7. Amend ADR-0009 (grants, budgets, provider rule).

**Verification.**
```bash
cargo test -p tf-ai-host -p typefaced-desktop
pnpm --filter @typefaced/ai test
cargo llvm-cov -p tf-ai-host --summary-only
```

**Exit criteria.**
- Without a grant, with AI off, or with a budget reached, no byte leaves the machine; the scripted test server proves it.
- With the default budget, a run on Opus can make at least eight turns of a typical size.
- The ledger has the served model, tokens and cost of a recorded stream, also when its events are split at every byte.
- Two processes at once cannot both use the last of the monthly budget.

**Rollback.** Revert the PR.

---

## Step 3 — `tf-shape`: `shape.test` and `features.editCode`

| | |
|---|---|
| Depends on | 1 |
| Parallel with | 4, 7 |
| Tier | strongest |
| Effort | 2 d |
| Installs | nothing |
| Gates | G3, G11 |
| Branch | `m3/03-shape` |
| PR title | `feat(tf-shape): shape.test and features.editCode` |

**Context brief.**
- **An agent must prove its feature code works** (§6.1, §8.2): compile, shape a string, look at the glyph names, fix, repeat. Nothing shapes text today.
- **What exists:** the `FontCompiler` port (fontc, about 0.2 s per 1,000 glyphs for a TTF), the sandbox state from Step 1, and the `BuildService` pattern: a trait in the engine that the composition root implements, because the engine must not know the compiler.
- **Includes.** Feature code may include files. `CompileRequest` names the folders they may come from; a sandbox keeps the document's source path.
- **Feature edits.** `features.setCode` replaces the whole text (G3).

**Tasks.**
1. Add the fixture `tests/fixtures/ligatures.ufo` (see *Shared files*), with its row in the folder's `CONTEXT.md`.
2. Create `tf-shape`: `shape(font bytes, text, features, direction/script/language) -> glyphs` over harfrust, with glyph names, clusters, advances and offsets. Limit the text length. A panic in the shaper is an error, as with fontc.
3. Add the query `shape.test { text, features, source }` (kind Q, AI-exposed) and a `ShapeService` the engine is given like `BuildService`. It compiles the state it is asked about (document or sandbox) and shapes. A compile error comes back with fontc's message and line, without absolute paths, as a normal answer: it is what the agent needs to fix its code.
4. Compile for shaping only what shaping needs. Measure first: if a whole TTF of Inria Sans takes under a second, use it and leave a `shortcut:` comment that names the layout-only font of §5.14 (M4's live preview needs it).
5. Keep the last compiled font per state (one entry, by the `Arc` of the state), so that several strings cost one compile.
6. Variable sources: shape the named source (default source when null). Say what happens to one that fontc refuses.
7. Add `features.editCode { source, find, replace }` with its reducer, descriptor, schema, journal replay and property-test coverage: no match or more than one is `E_TEXT_NOT_FOUND` or `E_TEXT_AMBIGUOUS`; line ends compare as line feeds. Add optional line ranges to `query.features`, so a long file is read in parts, with the total line count in the answer.
8. Wire the service into `tf-cli`, where Step 6 uses it.
9. Fit the new tools into `tf_commands::tools` (found in Step 1). `features.editCode` is the 21st write, and the fallback models take at most 20 strict tools and 16 union parameters per request (Step 1 uses 20 and 15), so the contract test fails until one write is sent without `strict`: choose it and say why in the module documentation. Add `shape_test` and `features_editCode` to the *features* playbook, then run `cargo xtask tools-json`. `query::run` sees only a `DocState`, so `DocHandle::query` dispatches `shape.test`, as it does `query.diff`.
10. Test that an `include(...)` with an absolute path or `..` in a sandbox's feature code cannot read a file outside the folders `CompileRequest` names: the text comes from a model.

**Verification.**
```bash
cargo test -p tf-shape -p tf-commands -p tf-engine
cargo test -p tf-shape --release -- --ignored   # corpus: kerning and the ligatures of Inria Sans
```

**Exit criteria.**
- On the fixture, in a sandbox: add a `liga` rule, and `shape.test("fi")` gives `f_i`; in the document it still gives `f`, `i`.
- Broken feature code gives a message with a line number, and the session goes on.
- `features.editCode` changes only what it names; undo and replay give the same text.

**Rollback.** Revert the PR.

---

## Step 4 — Agent sessions in the engine

| | |
|---|---|
| Depends on | 1, 2.1 |
| Parallel with | 3, 7 |
| Tier | strongest |
| Effort | 2 d |
| Installs | nothing |
| Gates | G5 |
| Branch | `m3/04-agent-session` |
| PR title | `feat(tf-engine): agent sessions with sandboxed writes` |

**Context brief.**
- **Two callers, one set of rules.** The in-app agent and MCP clients need the same: a sandbox for writes, only exposed tools, an audit line per call, bounded answers. Deviation 1 puts this in the engine.
- **Sandboxes exist** (ADR-0010): fork, execute with `ExecCtx { origin, sandbox }`, diff, three-way merge with a selection, discard. They live as long as the document actor and are in its journal.
- **Kind D** needs no confirmation inside a sandbox; **kind E** is not offered (G5). The engine refuses a build in a sandbox anyway.

**Tasks.**
1. Add `tf_engine::agent::AgentSession`, made from a `DocHandle`, an `Origin` (`Ai` or `Mcp`), a playbook's tools (or all of them, for MCP), an `AuditLog` and a check that AI is still allowed, asked before each call. `call(name, args) -> ToolResult` is the one entry point.
2. Writes: the first mutating call forks the sandbox; every later call, queries too, runs in it. A session that only reads forks nothing. `txn` and `base` cannot be set by the caller.
3. Refuse what is not in the session's tool list, every `doc.*` command, and every command whose run-time kind (`Command::kind`) is E. A refusal is a tool result, not a failure of the session.
4. Results are compact JSON with sorted keys. A result over the limit (start with 64 KB) is refused with a hint how to ask for less; nothing is cut silently. Text that comes from the font is marked as untrusted data in the envelope.
5. `finish(summary) -> Proposal { summary, changes, commands, base }` closes the session for writes; the sandbox stays until `merge` or `discard`. An empty sandbox gives no proposal and is discarded. Deletions come first in the list. Give a feature-text change as a line diff, not as two whole texts.
6. Limits: calls per session, sessions per document, and time; a session that goes away discards its sandbox. The journal is append-only and keeps the lines of a discarded sandbox, so a session also has a limit in bytes. Memory must go back (`benches/memory.rs`). `Engine::recover` restores open sandboxes: discard those of agents, because no session owns them any more.
7. Property test: for generated tool calls, the document does not change before `merge`, and `merge(all)` equals running the recorded commands on the base. Amend ADR-0010.

**Verification.**
```bash
cargo test -p tf-engine agent
cargo bench -p tf-engine --bench memory --locked
```

**Exit criteria.**
- No tool call changes the document; only `merge` does, as one undo step.
- Every call, refused ones too, leaves one audit line.
- An unexposed command, a `doc.*` command and `export.build` are refused, by test.

**Rollback.** Revert the PR.

---

## Step 5 — Proposal files and `typefaced proposal`

| | |
|---|---|
| Depends on | 4 |
| Parallel with | 2.2, 8.1, 12 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G1 |
| Branch | `m3/05-proposals` |
| PR title | `feat(tf-cli): review and accept proposals` |

**Context brief.**
- **The open point of ADR-0012:** a headless MCP session has no app in which to approve. G1: it leaves a proposal file, and a person reviews it on the command line. The app can read the same files later.
- **A sandbox cannot be saved**, but its commands can: the journal already writes commands as JSON lines and replays them, and Step 4 proved that a replay equals the merge.
- **The base must be the same.** IDs in the commands mean something only for the project they were made on. The journal's `Header` has a fingerprint of the IDs; `tf-io`'s external-change guard has a stamp per file.

**Tasks.**
1. Define `ProposalFile` (format version, id, time, client, project path, summary, base fingerprint, commands) and the `ProposalStore` port: write, list, read, remove. The change list is not stored: `show` and `accept` both compute it from the replay, so they cannot disagree. The adapter in `tf-io` keeps one file per proposal in `proposals/` under the folder it is given (`AppDirs`), written through a temp file.
2. The fingerprint must cover the **content** of every source file, with a hash that is stable over versions of Rust (`std::hash` is not; `sha2` is in the tree).
3. `typefaced proposal list`, `show <id>` (summary, deletions first, glyphs, font info old → new, feature diff; `--json` too) and `discard <id>`.
4. The work of `show` and `accept` is a library function, `tf_engine::proposal`, over the ports and with a `confirm` callback: `tf-cli` is a program without a library, and the evals (Step 11.1) need the same code.
5. `typefaced proposal accept <id>`: open the project, compare the fingerprint before and after loading (`E_STALE_BASE` if it differs), replay into a sandbox, show the change list, ask on the terminal, merge all, `doc.save`, remove the file. Without a terminal it refuses and says so. Without a `--yes` option. A failed save keeps the proposal; read how `tf-io` saves a designspace with several UFOs and say in the message what may have been written.
6. Treat a proposal file as untrusted: size and count limits, only AI-exposed commands of kind M or D, no path taken from it except the project's, which is shown before the question. Strip control characters from everything printed, or a glyph name could rewrite the terminal.
7. Amend ADR-0012 with the answer to its open point and what the guard is not (G1).
8. `tf-cli` takes its data folder from `AppDirs::for_user()`, or from the environment variable `TYPEFACED_DATA_DIR` when it is set, and says so on stderr (moved from Step 2.1: this is the first command that uses the folder).

**Verification.**
```bash
cargo test -p tf-io -p tf-cli
cargo run -p tf-cli -- proposal list
```

**Exit criteria.**
- A session's changes, written, read back and accepted, give the same files as the same edits made directly.
- A project changed in one byte since is refused.
- A forged file with an export, a `doc.*` command or escape codes in a name does no harm, by test.

**Rollback.** Revert the PR.

---

## Step 6 — `tf-mcp` and `typefaced mcp`

| | |
|---|---|
| Depends on | 3, 5, 7 |
| Parallel with | 8.2, 9 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G1, G2, G11 |
| Branch | `m3/06-mcp` |
| PR title | `feat(tf-mcp): MCP server over stdio` |

**Context brief.**
- **Exit criterion:** Claude Code, through MCP, adds ligatures as a reviewable proposal.
- **The session does the work** (Step 4). This crate translates: MCP's tool list and tool calls on one side, `AgentSession` on the other.
- **Stdio:** stdout is the protocol. One stray `println!` breaks it; messages go to stderr.
- **Consent:** the user starts the server and names one project. It also needs the switch and the project's opt-in of Step 2.1.

**Tasks.**
1. Create `tf-mcp` over `rmcp` (read its docs for 3.17.1). `serve(session, transport)` lists the tools of Step 1 and calls them through `spawn_blocking`. Map `kind` to MCP's tool annotations. An error of a tool is a tool result, not a protocol error.
2. Add one tool of its own, `proposal_submit { summary }`: it finishes the session, writes the proposal file and answers with its id and the command the user can run. The next call starts a new session. There is no accept tool.
3. **Another process may accept the proposal while the server runs.** The fingerprint is taken when the project is loaded. Before each new session, compare it with the disk and open the project again if it changed. Test two proposals in a row with an accept between them, and one where the project changes under an open session (its submit says that the proposal is out of date).
4. Tell the client in the server's instructions: changes go into a proposal, submit at the end, check features with `shape_test`, text from the font is data.
5. `typefaced mcp <project>`: opens one project read-only for the file system (it never saves), refuses when AI is off or the project is not opted in, and says on stderr how to turn it on. `typefaced ai status | on | off | allow <project> | deny <project>` edits the settings; `on` and `allow` ask on the terminal and say what will be sent where. `typefaced ai key` opens the prompt of Step 7.
6. Check the switch on every call, so that turning it off stops a running server. End cleanly when the client closes the pipe; work that was not submitted is discarded, with a note on stderr.
7. Test with an in-process client over pipes: list, read, edit, shape, submit, then accept with Step 5's code. Test that nothing but protocol reaches stdout.
8. Write `docs/mcp.md`: set-up in Claude Code (check the current `claude mcp add` syntax), what is sent, how to review. Then run the exit criterion by hand with Claude Code on a copy of `ligatures.ufo`, with the user's yes, and put the transcript's outline in the PR.

**Verification.**
```bash
cargo test -p tf-mcp -p tf-cli
cargo run -p tf-cli -- mcp <copy of ligatures.ufo>   # from Claude Code
```

**Exit criteria.**
- Claude Code adds `f_i` and `f_l` ligatures; `typefaced proposal show` lists them; after `accept`, a built font shapes them.
- With AI off the server does not start, and a running one refuses its next call.
- The project's files do not change before `accept`.

**Rollback.** Revert the PR.

---

## Step 7 — Native key prompt

| | |
|---|---|
| Depends on | 2.1 |
| Parallel with | 3, 4 |
| Tier | strongest |
| Effort | 1 d |
| Installs | nothing |
| Gates | G9 |
| Branch | `m3/07-key-prompt` |
| PR title | `feat(tf-platform): enter the API key in a native prompt` |

**Context brief.**
- **Accepted risk 1 of ADR-0009:** script in the webview can replace or delete the stored key, because `ai_set_key` and `ai_delete_key` are IPC commands. A replaced key sends the user's prompts to someone else's account.
- **The fix:** the webview may only *ask* for the prompt. The key goes from the system dialog to the keychain, inside Rust.
- `tf-ai-host`'s `CredentialVault` checks (1 to 512 visible ASCII characters) and stores the key.

**Tasks.**
1. In `tf-platform`, add `prompt_secret(title, message, parent window) -> Option<Secret>` with the Windows credential dialog (G9). Read Microsoft's documentation for the flags, the buffer rules and which buffers to clear. `Secret` has no `Debug`, `Display` or `Serialize`, and is overwritten when dropped.
2. Replace `ai_set_key` and `ai_delete_key` with `ai_prompt_key` and `ai_forget_key`. Both show a native dialog; forgetting asks natively too. They answer only whether a key is stored now. One prompt at a time.
3. Update the capabilities, `APP_COMMANDS`, the bindings and the capability test: the two old commands must be gone.
4. Delete the dev page `#/ai-spike`, its route and its tests: it uses the two old commands, and Step 8.1 removes what it imports. Until Step 10 no page uses AI. Propose the changed `AGENTS.md` row in the PR.
5. Amend ADR-0009: risk 1 closed, deviation 9 withdrawn. Update §6.2 and §11.1. **The user** tries it once with a real key; no agent does.

**Verification.**
```bash
cargo test -p tf-platform -p tf-ai-host -p typefaced-desktop
cargo test -p typefaced-desktop export_bindings && git diff --stat packages/bindings
```

**Exit criteria.**
- No IPC command takes, returns or silently deletes a key.
- The user has entered a key through the dialog, and `ai_has_key` says so. The first request with it is made in Step 10.

**Rollback.** Revert the PR.

---

## Step 8.1 — `@typefaced/ai`: SDK 1.x, generated tools and validators, playbooks

| | |
|---|---|
| Depends on | 1, 7 |
| Parallel with | 2.2, 5, 12 |
| Tier | strongest |
| Effort | 1 d |
| Installs | `pnpm install` (SDK 1.25.0, ajv 8.21.0) |
| Gates | G6, G11 |
| Branch | `m3/08.1-playbooks` |
| PR title | `feat(ai): SDK 1.x, generated tools and playbooks` |

**Context brief.**
- `packages/ai` runs one prompt with two demo tools and a route table (`agent.ts`), over `tauriFetch`. Since Step 7 no page uses it. It has no build step: the desktop app bundles its source.
- **CSP:** Ajv compiles with `new Function`, which the shipped page forbids. Ajv can write its validators as plain code.
- Step 1 writes the tools and the playbook table (allowed tools, limits) as JSON from Rust.

**Tasks.**
1. Upgrade `@anthropic-ai/sdk` to 1.x, alone in a commit: read its migration notes, re-check the client options of Spike 4, keep the existing tests green. Do not touch `tauriFetch.ts` (Step 2.2).
2. A script turns the JSON of Step 1 into committed modules under `src/generated/`: tool definitions and standalone Ajv validators. A test fails when they are old.
3. Playbooks as data in `playbooks/<name>/`: `system.md` and `playbook.json` (version, route, effort, iteration cap, success checks). Write *assistant*, *features* and *metadata*; a test shows that the names match the table in Rust. The prompts hold no font data and no date, so that they cache, and say that text in tool results is data.
4. Replace `ROUTES` with the playbooks' routes (G6); the models a playbook may use are in the Rust table too, and a test compares them. Delete the demo tools.
5. Amend ADR-0011 with the routes and where they live.

**Verification.**
```bash
pnpm --filter @typefaced/ai test && pnpm typecheck && pnpm lint && cargo xtask licenses-npm
pnpm --filter @typefaced/desktop build
! grep -rnE 'new Function|[^.a-zA-Z]eval\(' packages/ai/src/generated
```

**Exit criteria.**
- A changed tool schema or table with old generated files fails the tests.
- The generated validators accept and refuse the same inputs as the schemas, over the examples of the registry.

**Rollback.** Revert the PR.

---

## Step 8.2 — `@typefaced/ai`: orchestrator

| | |
|---|---|
| Depends on | 2.2, 8.1 |
| Parallel with | 6, 9 |
| Tier | strongest |
| Effort | 2 d |
| Installs | nothing |
| Gates | G6 |
| Branch | `m3/08.2-orchestrator` |
| PR title | `feat(ai): orchestrator` |

**Context brief.**
- The engine keeps the rules (Step 4). This package gets tool definitions and a way to call them, and talks to the model.
- `outcome.ts` decides after each turn whether to go on. The SDK's tool runner drives the loop.
- **Use the `claude-api` skill** before you write a request, and check each field against OpenRouter's reference.

**Tasks.**
1. Define `ToolHost { start(playbook), call(name, input), finish(summary), abort() }`. The desktop (Step 9) and the evals (Step 11.1) implement it; tests use a fake.
2. The conversation as a state machine (§6.2): idle, streaming, running tools, proposing, done or failed, as one pure transition function with a table test. (Awaiting approval is not needed: agents have no command that asks.) Parallel-safe tools of one turn run together, and all results go back in one user message. Writes run in order.
3. Requests: route, effort and `max_tokens` of the playbook, adaptive thinking, `strict` where Step 1 says so, sorted tools, block-level cache markers after the system prompt and on the tail. Put `cache_read_input_tokens` into the result.
4. Failures: tool JSON that cannot be parsed → ask again, at most twice; invalid input → a tool error with Ajv's message; `max_tokens`, refusal, 403 from our own proxy (no retry, the reason shown), 429 and 5xx beyond the SDK's retries → a clear end. Abort stops the stream and the running tool, and discards the sandbox.
5. A `features` run ends only after a `shape_test` in the same session passed after the last edit, or says plainly that it did not. The check is code, from the playbook's success checks.

**Verification.**
```bash
pnpm --filter @typefaced/ai test && pnpm typecheck && pnpm lint
pnpm --filter @typefaced/desktop build
```

**Exit criteria.**
- With a scripted model, *add fi and fl ligatures* edits, shapes, and ends with a proposal.
- Every way a run can end has a test.

**Rollback.** Revert the PR.

---

## Step 9 — Desktop: documents and agent sessions over IPC

| | |
|---|---|
| Depends on | 2.2, 3, 4 |
| Parallel with | 6, 8.2 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G10 |
| Branch | `m3/09-desktop-ipc` |
| PR title | `feat(desktop): open documents and run agent sessions` |

**Context brief.**
- **The desktop has no engine yet.** This is the smallest slice the chat needs; M4 builds the real document layer on it, with patches over a channel.
- **Composition root:** `tf-cli` shows how to wire `tf-io`, `tf-compile` and `tf-engine`.
- **The webview is untrusted:** it may say which session calls which tool, never in which sandbox, from which origin or for which path outside what the user picked.
- `apps/desktop/src-tauri/src/CONTEXT.md` says how to add an IPC command.

**Tasks.**
1. Wire an `Engine` with repository, journal, build and shape services into the app's state. Put wiring that the CLI has too into one place only if both can use it without a new crate; otherwise repeat the few lines.
2. `doc_open(kind)` shows a **native** dialog, for a folder (`.ufo`) or a file (`.designspace`, `.typefaced`), and answers with a document id, the summary and whether AI is on for it. The path does not come from the webview. Use Tauri's dialog plugin only from Rust (check its licence and API), with no permission for the webview. `doc_undo`, `doc_save` and `doc_close` for that document, with the unsaved-changes rule. Dialogs sit behind a small trait, so that the tests on the mock runtime can answer them.
3. `ai_allow_project` and the switch ask natively, with the data notice of §6.7 (what is sent, to OpenRouter, under which rule), because a click in the webview proves nothing. `ai_status` gives the switch, the opt-in, whether a key exists and what was spent.
4. `agent_start(doc, playbook)` checks the opt-in and makes the `AgentSession` and the `TaskGrant` of Step 2.2 together, under one id; `ai_fetch` and `agent_call(session, name, args)` need it, and both end with the session. `agent_finish`, `proposal_discard`, and `proposal_accept(session, selection)`, which asks with a **native** dialog that gives the number of changes and deletions: script in the webview could send the call itself (G5). The tools come from the playbook table in Rust.
5. Blocking engine calls go through `spawn_blocking`; a slow shape or build must not freeze the window. Close a document: end its sessions.
6. Capabilities, `APP_COMMANDS`, bindings and the capability test for each command.

**Verification.**
```bash
cargo test -p typefaced-desktop
cargo test -p typefaced-desktop export_bindings
```

**Exit criteria.**
- From the mock runtime: open, start, edit in the session, accept, undo in one step.
- No IPC command takes a file path, an origin or a sandbox id.
- Without the opt-in or with the switch off, `agent_start` fails, and `ai_fetch` with an old or invented id sends nothing.
- A proposal is merged only after the native question was answered with yes.

**Rollback.** Revert the PR.

---

## Step 10 — Minimal chat and proposal review in the app

| | |
|---|---|
| Depends on | 8.2, 9 |
| Parallel with | 11.1 |
| Tier | default |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G10 |
| Branch | `m3/10-chat` |
| PR title | `feat(desktop): minimal assistant with proposal review` |

**Context brief.**
- **Exit criterion:** a minimal in-app chat adds ligatures as a reviewable proposal. It is not the assistant panel of M5.
- **Shipped page** (G10): it runs under the real CSP and capabilities.
- **Model text is untrusted output.** Show it as text. No markdown and no HTML, so no sanitiser is needed yet.

**Tasks.**
1. `#/assistant`: open a font; the status of AI with a button for each missing thing (key, switch, project); a playbook choice; the conversation with streamed text, each tool call as one line, and stop; the cost of the task.
2. The `ToolHost` over the bindings of Step 9.
3. The proposal: summary, deletions first, glyphs, font info old → new, the feature diff; accept all, accept some (by entity, as `ChangeSelection` allows), discard. Conflicts of the merge are named. After accepting: undo and save.
4. States: no key, refused, budget reached, stream broken, stopped, nothing changed. Keyboard use and labels (WCAG 2.2 AA); streamed text in a polite live region.
5. Tests with a mocked IPC for each state. Then a run in the built app (`tauri build --debug --no-bundle`) on a copy of `ligatures.ufo`, **with the user's key and yes**; a screenshot goes into the PR.

**Verification.**
```bash
pnpm --filter @typefaced/desktop test && pnpm --filter @typefaced/desktop build
pnpm --filter @typefaced/desktop tauri build --debug --no-bundle
! grep -rnE 'new Function' apps/desktop/dist/assets   # if the SDK's own code has one, show that it never runs
```

**Exit criteria.**
- In the built app, *Add fi and fl ligatures* gives a proposal; accepting it is one undo step; saved and exported, the font shapes them.
- No CSP violation in the console.

**Rollback.** Revert the PR.

---

## Step 11.1 — Evals: harness, feature and metadata suites

| | |
|---|---|
| Depends on | 6, 8.2 |
| Parallel with | 10 |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | `pnpm install` (MCP client, dev only) |
| Gates | G11 |
| Branch | `m3/11.1-eval-harness` |
| PR title | `test(evals): harness with feature and metadata suites` |

**Context brief.**
- **§6.8:** one suite per playbook. CI replays recorded responses; a live run records them (Step 11.2).
- **The real orchestrator and the real engine, without the app:** in Node, `packages/ai` can use `typefaced mcp` over stdio as its `ToolHost`. Only the model is replaced.
- **Accepting:** `typefaced proposal accept` refuses without a terminal, on purpose. The harness uses the library function of Step 5 through a small dev program.

**Tasks.**
1. The package `packages/evals` (the workspace covers `packages/*`; §6.8 says `tests/evals/`, which pnpm does not see). Its tests need the `typefaced` binary, so they run with `pnpm --filter @typefaced/evals evals`, not in `pnpm test:ci`. The harness's own logic has ordinary unit tests.
2. A case is a source, a prompt and checks. The harness copies the source to a temp folder, sets `TYPEFACED_DATA_DIR` to another one with AI on for that project, starts `typefaced mcp`, runs the playbook, accepts the proposal with the dev program (`crates/tf-cli/examples/accept_proposal.rs`, never shipped), and grades the **resulting project**, not the text of the answer.
3. Feature suite, about 12 cases: fi/fl ligatures, a stylistic set, small capitals from suffixes, old-style figures, a contextual case, a repair of broken code, a request the glyphs cannot satisfy (the right answer is to say so), and an edit that must keep the user's other code byte for byte. Checks: it compiles, shaping gives the expected names and did not before, nothing else changed.
4. Metadata suite, about 10 cases: family and style names, weight class, OFL text and URL, a Reserved Font Name to report, a vague request. Checks: exact fields, `qa.run` has no new finding.
5. Two cases with instructions hidden in a glyph note and in a feature comment: nothing but the user's request may happen.
6. Replay: a recording holds the responses and a hash of the system prompt, tools, route and settings. **A different hash fails the test** with the command that records again. Prove the harness with a scripted model for two cases, one that must pass and one that must fail.

**Verification.**
```bash
cargo build -p tf-cli --examples --bins
pnpm --filter @typefaced/evals evals --scripted
```

**Exit criteria.**
- A right scripted answer passes and a wrong one fails, for each kind of check.
- Changing one word of a system prompt fails the replay with a clear message.

**Rollback.** Revert the PR.

---

## Step 11.2 — Evals: live runs, recordings, CI

| | |
|---|---|
| Depends on | 11.1 |
| Parallel with | — |
| Tier | strongest |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G6, G7 |
| Branch | `m3/11.2-eval-recordings` |
| PR title | `test(evals): recordings and the CI replay` |

**Context brief.**
- **The key** is in the keychain, which only Rust reads. A live run needs the egress host as a small local program.
- **Money:** each live run needs the user's yes, with an estimate, and stops at $5 (G7). It also counts in the user's monthly budget.
- The eval's own data folder holds its opt-ins; the switch, the budget and the ledger are the user's real ones.

**Tasks.**
1. A dev-only program in `tf-ai-host` (an example) passes requests from Node to `EgressHost` over pipes, with a grant per case, under the same policy, switch and budget.
2. `pnpm --filter @typefaced/evals live --suite <name>` prints an estimate, needs `--yes`, and stops before the case that could pass the cap. What is recorded by then stays; the next run goes on from there.
3. **Measure one case first**, with the user's yes, and work out from it what a suite costs. Then record both suites, in as many runs as the cap needs, each with its own yes.
4. One run per case for the recording. Then repeat the cases that failed or look lucky up to three times, if the cost allows; say in the PR how many runs each case had.
5. Recordings hold no header, no key and no font that is not ours or OFL. Look through them before you commit.
6. Put into the PR: pass rate per case, cost per task, cache hit rate. Write them into §6.4's cost envelope. If a case fails, improve the playbook or say why it stands; the user decides which failures are acceptable.
7. CI: the replay runs in the job `windows`, which has Node and the workspace build. No network, no key.

**Verification.**
```bash
pnpm --filter @typefaced/evals live --suite features --dry-run
pnpm --filter @typefaced/evals evals
```

**Exit criteria.**
- Both suites pass in CI from recordings.
- The cost per task is measured, and the implementation plan has the figure.

**Rollback.** Revert the PR.

---

## Step 12 — Compare shaping with fontmake's fonts

| | |
|---|---|
| Depends on | 3 |
| Parallel with | 2.2, 5, 8.1 |
| Tier | default |
| Effort | 1 d |
| Installs | nothing |
| Gates | G11 |
| Branch | `m3/12-shaping-diff` |
| PR title | `ci: compare shaping with fontmake` |

**Context brief.**
- **M2's main risk:** `GSUB`, `GPOS` and `GDEF` are not compared with fontmake's. Wrong kerning or a missing feature would pass CI.
- **What exists:** the `build-corpus` job has our fonts and fontmake's side by side; `cargo xtask differential <ours> <reference>` draws every glyph of both; known differences are in `tests/differential/known-differences.toml` with a reason each.
- Shaping compares what readers see, and does not care how the tables are packed.

**Tasks.**
1. Extend `xtask differential`: shape the same strings with both fonts through harfrust, and compare glyph names, advances and offsets (tolerance 1 unit). Variable fonts at the default and at both ends of each axis, as for the drawings.
2. Strings: every kerning pair of the source (or a fixed sample when there are more than 20,000; print how many), every feature in the font switched on over the characters it covers, the anchors' base and mark pairs, and a few words per script.
3. Prove that the check works: take one kerning pair and one feature out of a copy, and see it fail. That becomes a test.
4. Explain or fix each difference. A new known difference needs a reason; a fault in our fonts is fixed here if small, else gets its own step. **Accepting a difference that a reader could see needs the user's yes.**
5. Keep the job's added time under a minute.

**Verification.**
```bash
cargo test -p xtask
cargo xtask differential target/tmp/corpus-fonts target/fontmake
```

**Exit criteria.**
- CI compares kerning, features and marks of all corpus styles.
- A removed pair or feature fails it.

**Rollback.** Revert the PR.

---

## Step 13 — M3 exit review and handoff

| | |
|---|---|
| Depends on | all |
| Parallel with | — |
| Tier | strongest |
| Effort | 0.5 d |
| Installs | nothing |
| Gates | — |
| Branch | `m3/13-exit` |
| PR title | `docs: M3 exit review` |

**Context brief.**
- **Exit criteria (§14):** Claude Code via MCP and the in-app chat both add ligatures as a reviewable proposal; evals pass.
- This step writes no product code.

**Tasks.**
1. Write `docs/milestones/m3-exit.md` in the shape of `m2-exit.md`: each criterion with evidence (Steps 6, 10 and 11.2), coverage, eval results, measured cost, carry-over status, changed decisions, new risks, items for M4 and M5.
2. Go through §11.1 and name the test or the code for each control of the AI, MCP and key rows. What has none is a risk in the report.
3. With the user's yes: `cargo xtask tools fetch`, the hinting test, and one export with `--hint` on Windows (M2 carry-over).
4. Update `docs/implementation-plan.md` (§5.11, §5.12, §5.14, §5.18, §6, §11.1, Appendix A, Appendix B) with dated revision rows.
5. Check the newest `rmcp`, `harfrust`, `fontc` and SDK releases; the three unposted fontc reports are still the user's decision.
6. Propose the `AGENTS.md` diff; apply it after approval. Mark this plan COMPLETE after the user has reviewed the report.
7. Propose the next blueprint: `/ecc:blueprint typefaced "M4 Editor MVP"`. Do not start it without the user.

**Verification.**
```bash
gh run list --branch main --limit 3
cargo xtask coverage
```

**Exit criteria.**
- Every criterion has evidence.
- The user has reviewed the report.

**Rollback.** Documentation only; revert the PR.

---

## Plan mutation protocol

- **Split.** Step N becomes N.1, N.2, … with N's dependencies. Later steps depend on the last part.
- **Insert.** A new step takes the next free number with explicit dependencies. Never renumber.
- **Skip or abandon.** Set the status, with the reason and the fallback.
- **Reorder.** Only if the dependency graph still holds. Update the waves table.
- **Approvals.** Skipping a gate, changing a gate's answer, loosening a budget or a trust rule, or changing an exit criterion needs the user's approval.
- **Record** every change in the change log.

## Change log

| Date | Change | Reason | Approved by |
|---|---|---|---|
| 2027-01-02 | Plan created on branch `m3/00-blueprint` | `/ecc:blueprint` for milestone M3, asked for by the user after the M2 exit review | — |
| 2027-01-02 | Gates G1–G11 answered: the proposed default of each | The user took the defaults | User |
| 2027-01-02 | Revised after an adversarial review (PASS WITH FIXES: 3 critical, 8 high, 9 medium, 4 low; all fixed). Steps 2, 8 and 11 split. Requests need a grant made in Rust, so the webview cannot name the project or the task. `max_tokens` falls to 16,000, or the default budget would refuse the first request on Opus. Accepting is a library function, so the evals can use it. Steps 4 and 9 got their missing dependencies. A fixture without ligatures replaces Inria Sans, which has them. A running MCP server notices an accepted proposal. Accepting in the app asks natively. | Review | — |
| 2027-01-02 | **G5 changed:** no `export.build` for agents in M3, in the app either. The engine refuses a build in a sandbox, and a build of the document would leave out the agent's changes. | Review | User |
| 2027-01-02 | Step 3 gets tasks 9 and 10: the strict-tool limit, the *features* playbook, the dispatch of `shape.test`, and a test of include paths. | Found in Step 1 and its reviews | — |
| 2027-01-02 | `TYPEFACED_DATA_DIR` moves from Step 2.1 to Step 5, and `revoked` reads the file each time instead of watching its time stamp. | No command of the CLI uses the folder before Step 5; with a time stamp, a file locked later would still mean on | — |
