# crates/tf-cli/tests/

Tests that run the `typefaced` binary (`CARGO_BIN_EXE_typefaced`) on
`tests/fixtures/min.ufo`, writing only into the system temp dir. Up:
[tf-cli/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `cli.rs` | `info` as text and JSON; `convert` UFO → `.typefaced` → UFO reads back equal in norad; an existing output is `E_TARGET_EXISTS` (exit 1) until `--force`; a missing input exits 1 with `E_IO`; `build` with each profile, existing files, a missing hinter and refused options; a proposal listed, shown and discarded, and not accepted without a terminal; usage errors exit 2; load and save warnings on the error stream, and in the JSON; a closed pipe exits 0, a full disk 1 (Linux), an argument that is not Unicode 2 (Unix) |
