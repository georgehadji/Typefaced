# crates/tf-compile/src/preflight/

The checks that run before fontc, for TTF and OTF (ADR-0006, amendment of 2027-01-01). Every
rule runs, so an export is refused with all its problems. Up: [src/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `mod.rs` | `check(path, shared_features)`: loads the `Project`, then runs the component and number rules of `tf-qa` and the include rule on it. `Finding` (file, glyph, problem, fix, whether it is an include from outside) and the text of `CompileError::Preflight` (the first 20 findings). States what the checks do not cover |
| `project.rs` | `Project`: the masters as fontc reads them (only the layers it uses), their numbers as a `tf_qa::export::Project`, the feature files. Gives a problem of a master its file. A master that cannot be read is a finding |
| `includes.rs` | Rule: feature code includes only existing files in the source's folder or the caller's shared folder (links resolved), without loops, at most 16 MiB expanded. `FeatureFiles` finds the files the way fontc does, with fea-rs, and reads none outside; it also takes feature code that is not on disk, and gives a copy of every file whose includes lead to the other copies |
