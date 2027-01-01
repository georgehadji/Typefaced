# crates/tf-io/tests/common/

Up: [tests/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `mod.rs` | `TempDir`, folder copy and listing, `write_edited` (`min.ufo` with one text replaced), and `check_g1`: (a) byte-identical to `norad::Font::save` on the files norad writes, (b) fixpoint, (c) norad reads the output equal to the input, (d) the loss report (file set, plist key paths, XML comments, `metainfo.plist` creator, the layer-folder files tf-io reports as unlisted); `check_output` ((a), (c), (d) of one saved UFO) and `check_g1_designspace` (the designspace file kept byte for byte, every UFO through `check_output`, a byte fixpoint of the whole project); `link_dir` (fails in CI when the OS refuses a link) and `link_file` |
| `rich.rs` | Builds the rich test UFO with norad (layers, object libs, guidelines, kerning, data, images, unknown files) and `assert_code` |
