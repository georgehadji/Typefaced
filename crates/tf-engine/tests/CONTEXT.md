# crates/tf-engine/tests/

Integration tests of `tf-engine` on real files, through `tf-io`. They write only into the
system temp dir. Up: [tf-engine/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `saved_files.rs` | Property test: after any commands with any text and numbers, the document saves to a UFO whose XML files hold only characters XML allows, and that reads back equal, without warnings |
