# crates/tf-interp/src/

Up: [tf-interp/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Public names and `InterpError` |
| `axes.rs` | Locations: user to design values through the axis `<map>`, then to −1…1. Refuses locations off the axis, discrete axes and avar2 mappings |
| `model.rs` | `VariationModel`: master order, regions and the weight of each master at a location, as in fontTools `varLib.models` |
| `glyphs.rs` | `instance_glyphs`: every glyph of the default master at a location, over the masters that have it (each anchor over the masters that have the anchor) |
| `compat.rs` | `check_compatibility`: contours, point types, component bases and anchor names that differ between masters. Closed contours line up at their first on-curve point. Only anchor differences let an instance through |
