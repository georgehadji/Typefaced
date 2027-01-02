# crates/tf-interp/src/

Up: [tf-interp/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Public names and `InterpError` |
| `axes.rs` | Locations: user and design values through the axis `<map>`, and −1…1. Refuses locations off the axis, discrete axes and avar2 mappings |
| `model.rs` | `VariationModel`: master order, regions and the weight of each master at a location, as in fontTools `varLib.models` |
| `masters.rs` | `Masters`: the layers of the masters and their weights at the target location, kept per set of masters |
| `instance.rs` | `instance`: an `<instance>` as a font with one source. Puts the parts below together. `check_instance`: whether its location and rules can be used, without making it. `master`: one source as a font, without interpolation |
| `glyphs.rs` | `instance_glyphs`: every glyph of the default master at a location, over the masters that have it (each anchor over the masters that have the anchor) |
| `kerning.rs` | Kerning over the union of the masters' pairs; a pair a master lacks takes its group value there, or 0 |
| `info.rs` | Font info: interpolated metrics, the names of the instance, OS/2 weight and width class from the axes |
| `rules.rs` | Designspace rules: a glyph and its substitute trade drawings, with the components, kerning and groups that refer to them |
| `compat.rs` | `check_compatibility`: contours, point types, component bases and anchor names that differ between masters. Closed contours line up at their first on-curve point. Only anchor differences let an instance through |
