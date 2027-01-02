# crates/tf-build/tests/

Up: [tf-build/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `adapters.rs` | The real compiler, WOFF2 codec and folder: `tests/fixtures/min.ufo` as Desktop and Web, two copies of it as a variable font; tables, names, licence and the report of the files on the disk |
| `build.rs` | The pipeline with a fake compiler, hinter, WOFF2 codec and sink that record what they get, and the real boolean engine: files per profile, file names, the report, prepared outlines, findings, error codes, progress and cancelling |
| `corpus.rs` | Builds Inria Sans, Source Sans 3 and Exo 2 Italic with the real adapters into `target/tmp/corpus-fonts/`; every OTF draws the prepared outlines exactly, every TTF within its tolerance, every WOFF2 what its TTF draws. Ignored: needs the corpus |
