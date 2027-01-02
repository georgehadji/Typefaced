# plans/

Construction plans, one per milestone (rolling-wave: the next milestone's plan is
written at the end of the current one), plus the fix plan that followed the M1 bug audit. Up: [root CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `typefaced-m3-ai-platform.md` | M3 blueprint. The status table at the top lists every step (tool definitions, AI settings and budgets, shaping, agent sessions, proposal files, MCP server, native key prompt, orchestrator and playbooks, desktop IPC, minimal chat, evals, shaping comparison with fontmake, exit review), then parallel waves, carry-over, scope fence, deviations, the user gates (G1–G11), and a self-contained brief per step |
| `typefaced-m2-build-pipeline.md` | M2 blueprint. The status table at the top lists every step (export baseline, norad 0.19, the `FontCompiler` port, preflight, instancer, glyph operations, the `tf-build` pipeline and report, WOFF2 and ttfautohint, CFF gaps, `export.build` and `typefaced build`, CI corpus verification, fontmake differential tests, exit review), then parallel waves, M0/M1 carry-over, scope fence, deviations, the user gates (G1–G11), and a self-contained brief per step |
| `typefaced-m1-fixes.md` | Fixes for the 21 bugs of the 2026-12-31 audit of M1. The status table at the top lists the 12 steps with their PRs, then the patterns used per crate, the user gates, a self-contained brief per step, the bug table and the change log |
| `typefaced-m1-headless-engine.md` | M1 blueprint. The status table at the top lists every step (`tf-model`, boolean adapter, command catalog, engine core, reducers, sandboxes, actor and journal, UFO/designspace/`.typefaced` I/O, incremental save, CLI, exit review), then parallel waves, M0 carry-over, scope fence, deviations, the user gates, and a self-contained brief per step |
| `typefaced-m0-foundations-and-spikes.md` | M0 blueprint. The status table at the top lists every step (bootstrap, skeleton, gates, CI, ADRs, fixtures, six technical spikes, exit review) with dependencies and status, followed by parallel waves, preflight findings and a self-contained brief per step |
