# crates/tf-ports/src/

Up: [tf-ports/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs, `JournalStore` (append one opaque line, flush, read every complete line; a torn last line is dropped) and `complete_lines`, the line split that drops a torn tail |
