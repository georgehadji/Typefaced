# crates/tf-qa/

Crate `tf-qa`, layer `application`: the checks of a font before an export (implementation plan
§5.13, §5.15). Pure: it reads a `tf-model` `Font` and returns the findings of `qa.run`
(`tf-commands`), each with the command that fixes it when there is one. Its component and number
rules also check the files `tf-compile` is about to compile. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model`, `tf-commands`, `tf-interp` (what can be instanced), `kurbo` (transforms); `norad` and `tf-io` for tests |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the list of checks, the checks, the shared export rules |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): a passing and a failing font per check; the corpus families |
