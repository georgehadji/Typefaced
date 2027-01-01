# crates/tf-boolean/src/

Up: [tf-boolean/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `checked.rs` | `Checked<E>`, the engine that callers use (`Checked<Linesweeper>`): compares every result of `E` with its input (`boolean_deviation`, at most 0.1 unit), tries the input as it is, then with x and y swapped, then with every segment in quarters, and returns `BooleanError::Unreliable` when none matches |
| `lib.rs` | `Linesweeper`, the `BooleanEngine` implementation whose results are not checked: one `linesweeper::binary_op` call per operation under the non-zero rule (remove-overlap is a union with an empty path), non-finite input and coordinates beyond `MAX_COORDINATE` refused before linesweeper sees them, linesweeper errors and panics mapped to `BooleanError`, and the debris filter (`DEBRIS_AREA`, with the measurements behind it) |
