//! What the checks look at: the font, the masters an export reads and their numbers, and the
//! findings so far.

use std::collections::HashSet;

use tf_commands::command::{self as dto, Command};
use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_model::{Font, GlyphId, GlyphLayer, LayerId, LibValue, Source, SourceId};

use crate::export;

/// The UFO 3 lib key with the y of a glyph's vertical origin.
const VERTICAL_ORIGIN: &str = "public.verticalOrigin";

pub(crate) struct Subject<'a> {
    pub(crate) font: &'a Font,
    pub(crate) profile: ExportProfile,
    /// The source and layer of each master of `project`, each pair once.
    pub(crate) masters: Vec<(SourceId, LayerId)>,
    pub(crate) project: export::Project,
    /// Id of the check that is running.
    pub(crate) check: &'static str,
    pub(crate) findings: Vec<Finding>,
}

/// Where a finding is, and the command that fixes it.
#[derive(Default)]
pub(crate) struct At<'a> {
    /// Index of the master.
    pub(crate) master: Option<usize>,
    pub(crate) glyph: Option<&'a str>,
    pub(crate) command: Option<Command>,
}

impl<'a> Subject<'a> {
    pub(crate) fn new(font: &'a Font, profile: ExportProfile) -> Self {
        let (masters, project) = project(font);
        Self {
            font,
            profile,
            masters,
            project,
            check: "",
            findings: Vec::new(),
        }
    }

    /// Whether the export computes glyphs between the masters.
    pub(crate) fn interpolates(&self) -> bool {
        let designspace = self.font.designspace();
        designspace
            .is_some_and(|d| self.profile == ExportProfile::Variable || !d.instances.is_empty())
    }

    /// The glyph layers the export reads: of the glyphs of the default master, in every master
    /// that has them.
    pub(crate) fn layers(&self) -> Vec<(usize, &'a str, &'a GlyphLayer)> {
        let layers = self.project.glyph_layers();
        layers
            .filter_map(|(master, name, _)| {
                let glyph = self.font.glyph(self.font.glyphs().id_of(name)?)?;
                let layer = glyph.layers.get(&self.masters.get(master)?.1)?;
                Some((master, glyph.name.as_str(), &**layer))
            })
            .collect()
    }

    /// The sources the export reads font-wide data from, with the index of their master.
    pub(crate) fn sources(&self) -> Vec<(usize, &'a Source)> {
        let masters = self.masters.iter().enumerate();
        masters
            .filter_map(|(index, (id, layer))| {
                let source = self.font.source(*id)?;
                (source.layers.first()?.id == *layer).then_some((index, &**source))
            })
            .collect()
    }

    /// Adds a finding. `problem` and `fix` are sentences without their full stops.
    pub(crate) fn report(&mut self, severity: Severity, at: At, problem: &str, fix: &str) {
        let id = |name: &str| self.font.glyphs().id_of(name);
        let glyph = at.glyph.map(|name| format!("glyph {name:?}: "));
        let master = at.master.filter(|_| self.project.masters.len() > 1);
        let master = master.and_then(|index| self.project.masters.get(index));
        let master = master.map(|master| format!("in the master {}, ", master.label));
        self.findings.push(Finding {
            check: self.check.to_owned(),
            severity,
            glyph: at.glyph.and_then(id).map(glyph_id),
            message: format!(
                "{}{}{problem}. {fix}.",
                glyph.unwrap_or_default(),
                master.unwrap_or_default()
            ),
            fix: at.command,
        });
    }

    /// The names of the glyphs the export writes.
    pub(crate) fn glyph_names(&self) -> HashSet<&'a str> {
        self.layers().into_iter().map(|(_, name, _)| name).collect()
    }
}

/// What the rules of [`export`] look at in `font`, and the source and layer of each of its
/// masters, by index.
#[must_use]
pub fn project(font: &Font) -> (Vec<(SourceId, LayerId)>, export::Project) {
    let mut masters = Vec::new();
    let mut data = Vec::new();
    let mut add = |id: SourceId, layer: Option<LayerId>, label: Option<&str>| {
        let Some(source) = font.source(id) else {
            return;
        };
        let Some(first) = source.layers.first() else {
            return;
        };
        let layer = layer.unwrap_or(first.id);
        if masters.contains(&(id, layer)) {
            return;
        }
        masters.push((id, layer));
        let label = label.or(source.font_info.style_name());
        data.push(export::Master {
            label: format!("{:?}", label.unwrap_or_default()),
            glyphs: glyphs(font, layer),
            font: (layer == first.id).then(|| font_data(source)),
        });
    };
    match font.designspace() {
        Some(designspace) if !designspace.masters.is_empty() => {
            for m in &designspace.masters {
                let label = m.name.as_deref().or(m.stylename.as_deref());
                add(m.source, m.layer, label.or(Some(&m.filename)));
            }
        }
        _ => add(font.default_source(), None, None),
    }
    let default = (font.default_source(), font.default_layer());
    let default = masters.iter().position(|master| *master == default);
    (masters, export::Project::new(data, default))
}

pub(crate) fn glyph_id(id: GlyphId) -> dto::GlyphId {
    dto::GlyphId(id.0)
}

fn glyphs(font: &Font, layer: LayerId) -> std::collections::BTreeMap<String, export::Glyph> {
    let glyphs = font.glyphs().iter();
    glyphs
        .filter_map(|(_, glyph)| {
            let layer = glyph.layers.get(&layer)?;
            Some((glyph.name.to_string(), glyph_numbers(layer)))
        })
        .collect()
}

fn glyph_numbers(layer: &GlyphLayer) -> export::Glyph {
    let points = layer.contours.iter().flat_map(|contour| &contour.points);
    export::Glyph {
        width: layer.width,
        height: layer.height,
        vertical_origin: layer.lib.get(VERTICAL_ORIGIN).and_then(LibValue::as_f64),
        points: points.map(|p| (p.x, p.y)).collect(),
        anchors: layer
            .anchors
            .iter()
            .map(|a| (a.name.as_ref().map(ToString::to_string), (a.x, a.y)))
            .collect(),
        components: layer
            .components
            .iter()
            .map(|c| {
                let t = &c.transform;
                let transform = [
                    t.x_scale, t.xy_scale, t.yx_scale, t.y_scale, t.x_offset, t.y_offset,
                ];
                (c.base.to_string(), kurbo::Affine::new(transform))
            })
            .collect(),
    }
}

fn font_data(source: &Source) -> export::FontData {
    let fields = source.font_info.fields.iter();
    let numbers = |value: &LibValue| match value {
        LibValue::Array(list) => list
            .iter()
            .filter_map(|item| match item {
                LibValue::Dict(record) => record.get("rangeMaxPPEM")?.as_f64(),
                number => number.as_f64(),
            })
            .collect(),
        number => number.as_f64().into_iter().collect(),
    };
    export::FontData {
        info: fields.map(|(k, v)| (k.clone(), numbers(v))).collect(),
        kerning: source
            .kerning
            .iter()
            .map(|((first, second), value)| (first.to_string(), second.to_string(), *value))
            .collect(),
    }
}
