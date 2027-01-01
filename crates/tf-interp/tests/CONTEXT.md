# crates/tf-interp/tests/

Up: [tf-interp/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `instances.rs` | Midpoint, avar, off-corner, sparse-master, anchor and start-point cases, every incompatibility and refusal, and the property that an instance at a master is that master |
| `fonts.rs` | Whole instances: kerning with missing pairs and groups, metrics and names, axis classes, location labels, rules |
| `corpus.rs` | Ignored, needs the corpus: every instance of Source Sans 3 and Exo 2 builds; three Source Sans 3 glyphs match fontTools within 1 unit |

| Subfolder | Context |
|---|---|
| `common/` | [CONTEXT.md](common/CONTEXT.md): the designspace builder of the tests |
| `data/` | [CONTEXT.md](data/CONTEXT.md): the fontTools reference and its script |
