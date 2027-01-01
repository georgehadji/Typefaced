# vendor/linesweeper/src/sweep/

Third-party code with local changes: [linesweeper/CONTEXT.md](../../CONTEXT.md) lists them.

| File | What it does |
|---|---|
| `mod.rs` | Re-exports |
| `sweep_line.rs` | The sweep: the segments on the current line, the events (enter, leave, cross), and the steps from one height to the next |
| `range.rs` | The part of a sweep line whose order changes at one height |
| `output_event.rs` | What one segment does at one height |
