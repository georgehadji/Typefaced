//! `cargo xtask differential <ours> <reference>`: draws every glyph of two builds of the same
//! fonts with skrifa and a software rasteriser and compares the pixels (M2 gate G7). Glyphs that
//! differ on purpose are in `tests/differential/known-differences.toml`.

use std::collections::BTreeMap;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Mask, Point};

/// Pixels per em.
pub const SIZES: [f32; 3] = [12.0, 24.0, 96.0];
/// The largest part of the pixels of a glyph's box that may differ.
pub const LIMIT: f64 = 0.01;

/// A glyph that differs too much.
#[derive(Debug, PartialEq)]
pub struct Difference {
    pub glyph: String,
    /// The size and the place on the axes where it differs most.
    pub at: String,
    /// The coverage that differs, as a part of the glyph's box.
    pub part: f64,
}

/// An outline in pixels.
#[derive(Default)]
struct Path {
    commands: Vec<Command>,
    /// Left, bottom, right and top of all points, handles included.
    bounds: Option<[f32; 4]>,
}

impl Path {
    fn point(&mut self, x: f32, y: f32) -> Point {
        let [l, b, r, t] = self.bounds.unwrap_or([x, y, x, y]);
        self.bounds = Some([l.min(x), b.min(y), r.max(x), t.max(y)]);
        Point::new(x, y)
    }
}

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.push(Command::MoveTo(to));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.push(Command::LineTo(to));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let (control, to) = (self.point(a, b), self.point(x, y));
        self.commands.push(Command::QuadTo(control, to));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (first, second, to) = (self.point(a, b), self.point(c, d), self.point(x, y));
        self.commands.push(Command::CurveTo(first, second, to));
    }
    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

fn draw(font: &FontRef, glyph: GlyphId, size: f32, at: LocationRef) -> Result<Path, String> {
    let mut path = Path::default();
    let outline = font.outline_glyphs().get(glyph).ok_or("no outline")?;
    outline
        .draw(DrawSettings::unhinted(Size::new(size), at), &mut path)
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// The sum of the coverage differences of all pixels, as a part of the box around both.
fn difference(a: &Path, b: &Path) -> f64 {
    let boxes = [a.bounds, b.bounds].into_iter().flatten();
    let Some([l, b_, r, t]) = boxes.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }) else {
        return 0.0;
    };
    // Whole pixels, so that the glyph keeps its place on the grid.
    let (left, bottom) = (l.floor(), b_.floor());
    let side = |from: f32, to: f32| ((to.ceil() - from) as u32).max(1);
    let (width, height) = (side(left, r), side(bottom, t));
    let render = |path: &Path| {
        let mut mask = Mask::new(&path.commands[..]);
        // Upside down, which does not matter for a comparison.
        mask.size(width, height).render_offset((-left, -bottom));
        mask.render().0
    };
    let (first, second) = (render(a), render(b));
    let sum: u64 = first
        .iter()
        .zip(&second)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / 255.0 / f64::from(width * height)
}

/// The places on the axes to compare at: the default one, and each end of each axis.
fn places(font: &FontRef) -> Vec<(String, Vec<(skrifa::Tag, f32)>)> {
    let mut places = vec![(String::new(), Vec::new())];
    for axis in font.axes().iter() {
        for value in [axis.min_value(), axis.max_value()] {
            places.push((
                format!(" {}={value}", axis.tag()),
                vec![(axis.tag(), value)],
            ));
        }
    }
    places
}

/// The glyphs of two fonts that look different, compared by name.
pub fn compare(ours: &[u8], reference: &[u8]) -> Result<Vec<Difference>, String> {
    let open = |bytes| FontRef::new(bytes).map_err(|e| e.to_string());
    let (ours, theirs) = (open(ours)?, open(reference)?);
    let names = |font: &FontRef| -> Vec<(String, GlyphId)> {
        let names = font.glyph_names();
        names
            .iter()
            .map(|(id, name)| (name.to_string(), id))
            .collect()
    };
    let (first, second) = (names(&ours), names(&theirs));
    let second: BTreeMap<_, _> = second.into_iter().collect();
    let same = first.iter().all(|(name, _)| second.contains_key(name));
    if !same || first.len() != second.len() {
        return Err("the fonts do not have the same glyphs".into());
    }
    let places = places(&ours);
    let mut found = Vec::new();
    for (glyph, id) in first {
        let other = second[&glyph];
        let mut worst = Difference {
            glyph,
            at: String::new(),
            part: 0.0,
        };
        for (place, settings) in &places {
            let here = ours.axes().location(settings.iter().copied());
            let there = theirs.axes().location(settings.iter().copied());
            for size in SIZES {
                let part = difference(
                    &draw(&ours, id, size, (&here).into())?,
                    &draw(&theirs, other, size, (&there).into())?,
                );
                if part > worst.part {
                    (worst.part, worst.at) = (part, format!("{size} ppem{place}"));
                }
            }
        }
        if worst.part > LIMIT {
            found.push(worst);
        }
    }
    Ok(found)
}

/// One accepted difference.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    /// A file name, or its start and `*`.
    pub font: String,
    pub glyph: String,
    /// The most that may differ.
    pub part: f64,
    /// For the reader of the file.
    #[expect(dead_code)]
    reason: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KnownFile {
    #[serde(default)]
    render: Vec<Known>,
}

/// The entries of `known-differences.toml`.
pub fn parse_known(text: &str) -> Result<Vec<Known>, String> {
    let file: KnownFile = toml::from_str(text).map_err(|e| e.to_string())?;
    Ok(file.render)
}

impl Known {
    fn covers(&self, font: &str, difference: &Difference) -> bool {
        let font_fits = match self.font.strip_suffix('*') {
            Some(start) => font.starts_with(start),
            None => font == self.font,
        };
        font_fits && self.glyph == difference.glyph && difference.part <= self.part
    }
}

/// A line for each difference that no entry covers, and for each entry that covers none.
/// `found` is by file name.
pub fn violations(found: &[(String, Vec<Difference>)], known: &[Known]) -> Vec<String> {
    let all = || {
        found
            .iter()
            .flat_map(|(font, d)| d.iter().map(move |d| (font, d)))
    };
    let new = all().filter(|(font, d)| !known.iter().any(|k| k.covers(font, d)));
    let new =
        new.map(|(font, d)| format!("{font}: {} differs by {:.4} at {}", d.glyph, d.part, d.at));
    let unused = known
        .iter()
        .filter(|k| !all().any(|(font, d)| k.covers(font, d)));
    let unused = unused.map(|k| format!("known difference not found: {} {}", k.font, k.glyph));
    new.chain(unused).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(left: f32, size: f32) -> Path {
        let mut path = Path::default();
        path.move_to(left, 1.0);
        path.line_to(left + size, 1.0);
        path.line_to(left + size, 1.0 + size);
        path.line_to(left, 1.0 + size);
        path.close();
        path
    }

    #[test]
    fn the_difference_is_the_part_of_the_box_that_changed() {
        assert_eq!(difference(&square(1.0, 4.0), &square(1.0, 4.0)), 0.0);
        // Half a pixel less on the left and more on the right, of 4 by 5 pixels.
        let moved = difference(&square(1.0, 4.0), &square(1.5, 4.0));
        assert!((moved - 0.2).abs() < 0.01, "{moved}");
        assert_eq!(difference(&square(-3.0, 2.0), &Path::default()), 1.0);
        assert_eq!(difference(&Path::default(), &Path::default()), 0.0);
    }

    #[test]
    fn only_a_known_difference_of_the_known_size_is_accepted() {
        let known = |font: &str, glyph: &str, part| {
            let text = format!(
                "[[render]]\nfont = {font:?}\nglyph = {glyph:?}\npart = {part}\nreason = \"r\"\n"
            );
            parse_known(&text).unwrap()
        };
        let difference = Difference {
            glyph: "a".into(),
            at: "12 ppem".into(),
            part: 0.02,
        };
        let found = [("F-Bold.ttf".to_owned(), vec![difference])];

        assert_eq!(
            violations(&found, &[]),
            ["F-Bold.ttf: a differs by 0.0200 at 12 ppem"]
        );
        assert!(violations(&found, &known("F-Bold.*", "a", 0.03)).is_empty());
        for other in [
            known("F-Bold.*", "a", 0.01),
            known("F-Bold.otf", "a", 0.03),
            known("F-Bold.*", "b", 0.03),
        ] {
            assert_eq!(violations(&found, &other).len(), 2, "{other:?}");
        }
        assert!(parse_known("[[render]]\nfont = \"f\"").is_err());
    }
}
