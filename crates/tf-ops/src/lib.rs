//! `tf-ops`: pure operations that prepare a font for export (implementation plan §5.3 and
//! §5.13, stage 3). Each takes a [`Font`] and returns a new one with the glyphs it changed:
//! [`decompose`], [`remove_overlaps`], [`round`] and [`set_direction`].
//!
//! # Order and direction
//!
//! For a static font: decompose, remove overlaps, round, then set the direction.
//! [`set_direction`] tells outer contours from counters by how they nest, so it is right
//! only for outlines without overlaps.
//!
//! Prepared outlines are in the **PostScript direction** ([`Direction::PostScript`]: outer
//! contours counter-clockwise, counters clockwise) for TTF and OTF alike, because fontc
//! reverses every contour when it writes `glyf` (checked in fontc 3.0.0).
//! [`Direction::TrueType`] is for callers that write TrueType outlines themselves.
//!
//! # What is prepared
//!
//! Only layers that reach a font: the default layer of every source and the layers the
//! designspace's masters name. Background layers stay as they are. Whether a glyph is
//! decomposed is decided once for all its layers, so masters stay compatible;
//! [`remove_overlaps`] works layer by layer and is for static fonts only.
//!
//! Glyphs are independent, so each operation runs them in parallel. The result, and the
//! error when several glyphs fail (the first in glyph order), never depend on the threads.

mod decompose;
mod direction;
mod error;
mod outline;
mod overlap;
mod round;
#[cfg(test)]
mod test_fonts;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rayon::prelude::*;
use tf_model::{Font, Glyph, GlyphId, GlyphLayer, LayerId};

pub use decompose::{ComponentPolicy, decompose, layer_bounds};
pub use direction::{Direction, set_direction};
pub use error::OpError;
pub use overlap::remove_overlaps;
pub use round::round;

/// What an operation returns: the new font and the glyphs that differ from the old one, in
/// ID order.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub font: Font,
    pub glyphs: Vec<GlyphId>,
}

/// The layers that reach a font: every source's default layer, the font's default layer and
/// the layers the designspace's masters name.
fn export_layers(font: &Font) -> BTreeSet<LayerId> {
    let masters = font.designspace().into_iter().flat_map(|d| &d.masters);
    font.sources()
        .filter_map(|(_, source)| source.layers.first().map(|layer| layer.id))
        .chain(masters.filter_map(|master| master.layer))
        .chain([font.default_layer()])
        .collect()
}

/// Runs `edit` on every export layer of every glyph, in parallel. `edit` returns the new
/// layer, or `None` to keep the old one.
fn edit_layers(
    font: &Font,
    edit: impl Fn(&Glyph, LayerId, &GlyphLayer) -> Result<Option<GlyphLayer>, OpError> + Sync,
) -> Result<Changed, OpError> {
    let layers = export_layers(font);
    let edit_glyph = |glyph: &Arc<Glyph>| -> Result<Option<Arc<Glyph>>, OpError> {
        let mut edited: Option<Glyph> = None;
        for (&id, layer) in glyph.layers.iter().filter(|(id, _)| layers.contains(id)) {
            if let Some(new) = edit(glyph, id, layer)?.filter(|new| *new != **layer) {
                edited
                    .get_or_insert_with(|| Glyph::clone(glyph))
                    .layers
                    .insert(id, Arc::new(new));
            }
        }
        Ok(edited.map(Arc::new))
    };
    let glyphs: Vec<_> = font.glyphs().iter().collect();
    // Results first, errors after: collecting into a `Result` would return whichever
    // error a thread meets first.
    let results: Vec<_> = glyphs
        .par_iter()
        .map(|(id, glyph)| (*id, edit_glyph(glyph)))
        .collect();
    let mut changes = BTreeMap::new();
    for (id, result) in results {
        if let Some(glyph) = result? {
            changes.insert(id, Some(glyph));
        }
    }
    let mut font = font.clone();
    font.set_glyphs(&changes)?;
    Ok(Changed {
        font,
        glyphs: changes.into_keys().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts::{component, font, layer, mirror, one_layer, square};
    use proptest::prelude::*;
    use tf_geometry::{BooleanEngine, BooleanError};
    use tf_model::{Designspace, Master, Name, Source, SourceId, SourceLayer};

    fn on_threads<T: Send>(threads: usize, run: impl FnOnce() -> T + Send) -> T {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(run)
    }

    #[test]
    fn the_first_error_in_glyph_order_wins() {
        let glyphs: Vec<_> = (0..50)
            .map(|i| {
                (
                    format!("g{i}"),
                    layer(vec![], vec![component("none", mirror())]),
                )
            })
            .collect();
        let font = one_layer(glyphs);
        for _ in 0..10 {
            let error =
                on_threads(4, || decompose(&font, ComponentPolicy::DecomposeAll)).unwrap_err();
            assert!(error.to_string().starts_with("glyph g0,"), "{error}");
        }
    }

    #[test]
    fn only_layers_that_reach_a_font_are_prepared() {
        let l = |id, name: &str| SourceLayer::new(LayerId(id), Name::new(name).unwrap());
        let mut source = Source::new(l(0, "public.default"));
        source.layers.extend([l(1, "sparse"), l(2, "background")]);
        let mut font = Font::new(SourceId(0), source).unwrap();
        let mut glyph = Glyph::new(Name::new("a").unwrap());
        for id in 0..3 {
            let data = layer(vec![square(0.4, 0.0, 10.0)], vec![]);
            glyph.layers.insert(LayerId(id), Arc::new(data));
        }
        let id = font.insert_glyph(Arc::new(glyph)).unwrap();
        let mut space = Designspace::default();
        space.masters.push(Master {
            name: None,
            familyname: None,
            stylename: None,
            filename: "a.ufo".into(),
            source: SourceId(0),
            layer: Some(LayerId(1)),
            localised_family_names: vec![],
            location: vec![],
        });
        font.set_designspace(Some(space)).unwrap();

        let out = round(&font).unwrap().font;

        let x = |layer| out.glyph(id).unwrap().layers[&LayerId(layer)].contours[0].points[0].x;
        assert_eq!((x(0), x(1), x(2)), (0.0, 0.0, 0.4));
    }

    /// Hands back what it gets.
    struct Same;

    impl BooleanEngine for Same {
        fn remove_overlap(&self, path: &kurbo::BezPath) -> Result<kurbo::BezPath, BooleanError> {
            Ok(path.clone())
        }
        fn union(
            &self,
            _: &kurbo::BezPath,
            _: &kurbo::BezPath,
        ) -> Result<kurbo::BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
        fn intersection(
            &self,
            a: &kurbo::BezPath,
            _: &kurbo::BezPath,
        ) -> Result<kurbo::BezPath, BooleanError> {
            Ok(a.clone())
        }
        fn difference(
            &self,
            _: &kurbo::BezPath,
            _: &kurbo::BezPath,
        ) -> Result<kurbo::BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
    }

    proptest! {
        /// Any valid font gives a valid font or an error, the same on one thread and on
        /// four, and the list names exactly the glyphs that differ.
        #[test]
        fn operations_hold_on_any_font(font in tf_model::testing::font()) {
            type Op = fn(&Font) -> Result<Changed, OpError>;
            let ops: [Op; 7] = [
                |f| decompose(f, ComponentPolicy::Keep),
                |f| decompose(f, ComponentPolicy::DecomposeNested),
                |f| decompose(f, ComponentPolicy::DecomposeMixed),
                |f| decompose(f, ComponentPolicy::DecomposeAll),
                |f| remove_overlaps(f, &Same),
                round,
                |f| set_direction(f, Direction::PostScript),
            ];
            for op in ops {
                let serial = on_threads(1, || op(&font));
                prop_assert_eq!(&serial, &on_threads(4, || op(&font)));
                if let Ok(out) = serial {
                    let differ: Vec<_> = font
                        .glyphs()
                        .iter()
                        .filter(|(id, glyph)| out.font.glyph(*id) != Some(glyph))
                        .map(|(id, _)| id)
                        .collect();
                    prop_assert_eq!(out.glyphs, differ);
                }
            }
        }
    }

    #[test]
    fn an_empty_font_stays_as_it_is() {
        let empty = font(1, vec![]);
        assert_eq!(round(&empty).unwrap().font, empty);
    }
}
