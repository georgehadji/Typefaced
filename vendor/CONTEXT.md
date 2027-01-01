# vendor/

Changed copies of third-party crates, for faults that no release fixes. The `[patch.crates-io]`
table in the root `Cargo.toml` puts each one in place of the published crate. They are not part
of the workspace (`exclude`), so our formatting, tests and coverage gates leave them alone. Up:
[root CONTEXT.md](../CONTEXT.md).

| Subfolder | Context |
|---|---|
| `linesweeper/` | [CONTEXT.md](linesweeper/CONTEXT.md): the boolean engine behind `tf-boolean` (ADR-0008) |

Rules for a copy: only crates whose licence is MIT, Apache-2.0 or as permissive, with the licence
files kept (MPL-2.0 crates are never changed); only changes that fix a fault, each one listed in
the copy's `CONTEXT.md`; the copy goes when a release has the fixes. `cargo deny` checks the
licence of a copy but knows no security advisories for it.
