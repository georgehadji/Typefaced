# .github/workflows/

GitHub Actions workflows. Up: [.github/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `ci.yml` | CI on every PR and on pushes to `main`. Job `windows` (windows-latest): install, WASM package build with `wasm-pack`, frontend build, fmt, clippy (also with the `bench` feature), Rust tests, the `tf-model` benchmarks (fail on a missed 50 µs budget), bindings are up to date, `pnpm lint && pnpm typecheck && pnpm test:ci`, `cargo xtask check-deps`, no API keys committed, tests do not write into the repository; on `main` it also builds the debug app. Job `corpus` (ubuntu-latest): restores `tests/corpus/.cache` with `actions/cache` (keyed on `tests/corpus/manifest.toml`), `cargo xtask corpus fetch`, then the ignored `tf-io` tests in a release build (the G1 UFO round trip on the corpus and the full-load timing), installs the Ubuntu package `ttfautohint`, prints its version and runs the ignored hinting test of `tf-compile` with it. Job `gates` (ubuntu-latest): `cargo deny check`, `cargo xtask licenses-npm`, `cargo xtask context check` (the `CONTEXT.md` maps), clippy for every crate except the desktop one (the Linux code paths), the `tf-cli` tests, `cargo xtask coverage` (which also runs the tests of the domain, application and adapter crates on Linux); it never builds the desktop crate |
