# crates/tf-compile/src/preflight/

The checks that run before fontc, for TTF and OTF (ADR-0006, amendment of 2027-01-01). Every
rule runs, so an export is refused with all its problems. Up: [src/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `mod.rs` | `check(path, shared_features)`: loads the `Project` and runs every `Rule` on it. `Finding` (file, glyph, problem, fix) and the text of `CompileError::Preflight` (the first 20 findings). States what the checks do not cover |
| `project.rs` | `Project`: the masters as fontc reads them (only the layers it uses), the default master, the glyph names it exports, the component graph over all masters, the feature files. A master that cannot be read is a finding |
| `graph.rs` | `measure`: loops, depth and expanded size of things that use each other, with its own stack, each node once; used for components and for includes |
| `components.rs` | Rule: no component loops, at most 64 levels, at most 1,000,000 expanded points, every base glyph exists |
| `numbers.rs` | Rule: coordinates, anchors, advances, kerning, metrics and bit numbers fit the field a font stores them in, em size 16 to 16,384; outlines with their components written out fit too, and are at most 32,767 wide and high |
| `includes.rs` | Rule: feature code includes only existing files in the source's folder or the caller's shared folder (links resolved), without loops, at most 16 MiB expanded. `FeatureFiles` finds the files the way fontc does, with fea-rs, and reads none outside |
