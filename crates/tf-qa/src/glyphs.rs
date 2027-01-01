//! Checks of glyphs and metrics: `.notdef`, the space, code points, contours, components,
//! numbers and clipping.

use std::collections::BTreeMap;

use tf_commands::command::{
    Command, FontSetInfo, GlyphCreate, GlyphSetCodepoints, InfoField, InfoValue, SourceId,
};
use tf_commands::query::{ExportProfile, Severity};
use tf_model::{PointKind, Warning};

use crate::export::{self, Problem, Reach};
use crate::subject::{At, Subject, glyph_id};

/// fontc draws a box when the font has no `.notdef`.
pub(crate) fn notdef(subject: &mut Subject) {
    if !subject.glyph_names().contains(".notdef") {
        subject.report(
            Severity::Info,
            At::default(),
            "the font has no glyph \".notdef\", so the export draws a plain box for missing \
             characters",
            "Draw one to choose how it looks",
        );
    }
}

pub(crate) fn space(subject: &mut Subject) {
    let mapped = |layer: &tf_model::GlyphLayer| layer.codepoints.contains(&' ');
    if subject.layers().iter().any(|(_, _, layer)| mapped(layer)) {
        return;
    }
    let font = subject.font;
    let id = font.glyphs().id_of("space");
    let command = match id {
        Some(id) => {
            let codepoints = font.codepoints(id).iter().chain([&' ']);
            Command::GlyphSetCodepoints(GlyphSetCodepoints {
                id: glyph_id(id),
                codepoints: codepoints.map(|&c| u32::from(c)).collect(),
            })
        }
        None => {
            let source = font.source(font.default_source());
            let em = source.and_then(|s| s.font_info.units_per_em());
            Command::GlyphCreate(GlyphCreate {
                name: "space".into(),
                codepoints: vec![0x20],
                width: (em.unwrap_or(1000.0) / 4.0).round(),
            })
        }
    };
    let at = At {
        glyph: id.map(|_| "space"),
        command: Some(command),
        ..At::default()
    };
    subject.report(
        Severity::Warning,
        at,
        "the font has no glyph for the space character (U+0020)",
        "Add a glyph \"space\" with this code point",
    );
}

/// fontc refuses a font in which two glyphs have the same code point.
pub(crate) fn codepoints(subject: &mut Subject) {
    // Per master: a glyph can have other code points in each UFO. Masters mostly agree, so the
    // same clash is reported once.
    let mut clashes: BTreeMap<(&str, &str), (usize, Vec<char>)> = BTreeMap::new();
    let mut owners: BTreeMap<(usize, char), &str> = BTreeMap::new();
    for (master, name, layer) in subject.layers() {
        for &c in &layer.codepoints {
            let owner = *owners.entry((master, c)).or_insert(name);
            if owner != name {
                let clash = clashes.entry((name, owner)).or_insert((master, Vec::new()));
                if !clash.1.contains(&c) {
                    clash.1.push(c);
                }
            }
        }
    }
    for ((name, owner), (master, shared)) in clashes {
        let font = subject.font;
        let command = font.glyphs().id_of(name).map(|id| {
            let codepoints = font.codepoints(id).iter();
            Command::GlyphSetCodepoints(GlyphSetCodepoints {
                id: glyph_id(id),
                codepoints: codepoints
                    .filter(|c| !shared.contains(c))
                    .map(|&c| u32::from(c))
                    .collect(),
            })
        });
        let listed: Vec<String> = shared
            .iter()
            .map(|&c| format!("U+{:04X}", u32::from(c)))
            .collect();
        let at = At {
            master: Some(master),
            glyph: Some(name),
            command,
        };
        let problem = format!(
            "the glyph {owner:?} has the same code point {}",
            listed.join(", ")
        );
        subject.report(
            Severity::Blocking,
            at,
            &problem,
            "Remove it from one of them",
        );
    }
}

/// An OTF closes every contour and cannot hold one without on-curve points.
pub(crate) fn contours(subject: &mut Subject) {
    let (severity, otf) = match subject.profile {
        ExportProfile::Desktop => (Severity::Blocking, true),
        ExportProfile::Web | ExportProfile::Variable => (Severity::Warning, false),
    };
    for (master, name, layer) in subject.layers() {
        let open = layer.contours.iter().filter(|c| !c.is_closed()).count();
        let on_curve =
            |c: &tf_model::Contour| c.points.iter().any(|p| p.kind != PointKind::OffCurve);
        let at = || At {
            master: Some(master),
            glyph: Some(name),
            command: None,
        };
        if open > 0 {
            let problem = format!("{open} of its contours are open");
            subject.report(severity, at(), &problem, "Close or remove them");
        }
        let closed = layer.contours.iter().filter(|c| c.is_closed());
        if otf
            && closed
                .into_iter()
                .any(|c| !c.points.is_empty() && !on_curve(c))
        {
            subject.report(
                severity,
                at(),
                "one of its contours has no on-curve point, which an OTF cannot hold",
                "Add on-curve points at its extremes",
            );
        }
    }
}

/// The component rules of [`export`], and components without a base glyph in layers that the
/// export does not read.
pub(crate) fn components(subject: &mut Subject) {
    let problems = export::components(&subject.project);
    blocking(subject, problems);
    for warning in subject.font.warnings() {
        let Warning::DanglingComponent { glyph, layer, base } = warning else {
            continue;
        };
        let font = subject.font;
        let read = subject.masters.iter().any(|(_, used)| *used == layer);
        let (Some(glyph), false) = (font.glyph(glyph), read) else {
            continue;
        };
        let source = font.layer_source(layer).and_then(|id| font.source(id));
        let layer = source.and_then(|source| source.layer(layer));
        let at = At {
            glyph: Some(glyph.name.as_str()),
            ..At::default()
        };
        let problem = format!(
            "in the layer {:?}, it uses the component {:?}, but the font has no such glyph",
            layer.map(|l| l.name.as_str()).unwrap_or_default(),
            base.as_str()
        );
        subject.report(Severity::Warning, at, &problem, "Remove the component");
    }
}

pub(crate) fn numbers(subject: &mut Subject) {
    let problems = export::numbers(&subject.project);
    blocking(subject, problems);
}

fn blocking(subject: &mut Subject, problems: Vec<Problem>) {
    for found in problems {
        let at = At {
            master: Some(found.master),
            glyph: found.glyph.as_deref(),
            command: None,
        };
        subject.report(Severity::Blocking, at, &found.problem, &found.fix);
    }
}

/// Windows cuts off what lies above `winAscent` or below `winDescent`.
///
/// shortcut: counts off-curve points as part of the outline, so a handle that sticks out warns
/// too; measure the curves if that turns out to be common.
pub(crate) fn clipping(subject: &mut Subject) {
    for (master, source) in subject.sources() {
        let info = &source.font_info;
        let number = |key| info.number(key);
        // What fontc 3.0.0 writes when the source does not say.
        let em = info.units_per_em().unwrap_or(1000.0);
        let ascender = info.ascender().unwrap_or(0.8 * em);
        let descender = info.descender().unwrap_or(-0.2 * em);
        let gap = number("openTypeOS2TypoLineGap")
            .unwrap_or_else(|| ((em * 1.2).trunc() - ascender + descender).max(0.0));
        let ascent = number("openTypeOS2WinAscent").unwrap_or(ascender + gap);
        let descent = number("openTypeOS2WinDescent").unwrap_or(descender.abs());

        let mut top: Option<(f64, &str)> = None;
        let mut bottom: Option<(f64, &str)> = None;
        let reaches = export::reaches(&subject.project, master, &mut Vec::new());
        for (index, reach) in reaches.iter().enumerate() {
            let (Reach::Box(rect), Some(name)) = (reach, subject.project.glyphs.name(index)) else {
                continue;
            };
            if rect.y1 > ascent && top.is_none_or(|(y, _)| rect.y1 > y) {
                top = Some((rect.y1, name));
            }
            if -rect.y0 > descent && bottom.is_none_or(|(y, _)| -rect.y0 > y) {
                bottom = Some((-rect.y0, name));
            }
        }
        let found = [
            (top, "above", "openTypeOS2WinAscent", ascent),
            (bottom, "below", "openTypeOS2WinDescent", descent),
        ];
        let found = found.map(|(furthest, side, key, limit)| {
            furthest.map(|(y, name)| (y, name.to_owned(), side, key, limit))
        });
        for (y, name, side, key, limit) in found.into_iter().flatten() {
            let command = Command::FontSetInfo(FontSetInfo {
                source: subject.masters.get(master).map(|(id, _)| SourceId(id.0)),
                fields: vec![InfoField {
                    key: key.into(),
                    // At most 32,767: a larger reach is no `Reach::Box`.
                    value: Some(InfoValue::Integer(y.ceil() as i32)),
                }],
            });
            let at = At {
                master: Some(master),
                glyph: Some(&name),
                command: Some(command),
            };
            let problem = format!(
                "it reaches {y} units {side} the baseline, but {key} is {limit}: Windows cuts \
                 off the rest"
            );
            let fix = format!("Set {key} to {}", y.ceil());
            subject.report(Severity::Warning, at, &problem, &fix);
        }
    }
}
