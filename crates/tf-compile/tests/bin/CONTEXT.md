# crates/tf-compile/tests/bin/

Programs the integration tests start. Up: [tests/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `fake_hinter.rs` | The binary `fake-hinter`, which stands in for ttfautohint: the value of `--hinting-limit` makes it copy the font, fail, hang, write nothing or write too much |
