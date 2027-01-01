# tests/corpus/

The pinned font corpus for tests and benchmarks. The fonts are not committed:
`cargo xtask corpus fetch` downloads each source into `.cache/` and `cargo xtask corpus
verify` checks the digests. Never shipped with Typefaced. Up: [tests/CONTEXT.md](../CONTEXT.md).

To add a source: follow "Adding a source" at the end of `SOURCES.md` (pinned commit,
license checked at that commit, digest copied from the first fetch), and add its row there.

| File | What it does |
|---|---|
| `manifest.toml` | One `[[entry]]` per source: name, GitHub repo, pinned commit, path, optional extra files or folders, license (OFL-1.1, Apache-2.0 or MIT only), SHA-256 digest, purpose. Sources: `fontc-testdata` (compiler edge cases), `inria-sans` (static UFO family), `source-sans-upright` (variable designspace, with the feature files it shares with the italic family), `exo-2` (variable families, one of whose masters share one feature file) |
| `SOURCES.md` | Human-readable list of the sources with license links and notes, and how to add a source |
| `.gitignore` | Ignores `.cache/`, where the corpus is downloaded |
