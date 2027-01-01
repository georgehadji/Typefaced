//! What the rules look at: the masters of a source as fontc will read them, the components of
//! its glyphs and its feature files, loaded once.

use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use norad::designspace::{Axis, DesignSpaceDocument, Source};
use norad::{DataRequest, Font, FontInfo, Glyph};
use tf_qa::export;

use super::Finding;
use super::includes::FeatureFiles;

/// The UFO 3 lib key with the y of a glyph's vertical origin.
const VERTICAL_ORIGIN: &str = "public.verticalOrigin";

pub(super) struct Project {
    /// The UFO of each master and its layer, when the designspace names one.
    masters: Vec<(PathBuf, Option<String>)>,
    /// The masters' numbers and components.
    pub data: export::Project,
    pub features: FeatureFiles,
}

impl Project {
    /// Reads the source at `path`, a `.ufo` or a `.designspace`. The error lists every master
    /// that cannot be read.
    pub fn load(path: &Path, shared_features: Option<&Path>) -> Result<Self, Vec<Finding>> {
        let folder = path.parent().unwrap_or(Path::new(""));
        let is_designspace = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("designspace"));
        let (axes, sources) = if is_designspace {
            let document =
                DesignSpaceDocument::load(path).map_err(|e| vec![unreadable(path, &e)])?;
            (document.axes, document.sources)
        } else {
            let filename = path.file_name().unwrap_or_default().to_string_lossy();
            let source = Source {
                filename: filename.into_owned(),
                ..Source::default()
            };
            (Vec::new(), vec![source])
        };

        // Not through the lossy `filename`: the path of a single UFO may hold any bytes.
        let ufo = |source: &Source| match is_designspace {
            true => folder.join(&source.filename),
            false => path.to_path_buf(),
        };
        let mut masters: Vec<(PathBuf, Option<String>)> = Vec::new();
        let mut data = Vec::new();
        let mut problems = Vec::new();
        let mut seen = HashSet::new();
        for source in &sources {
            if seen.insert((&source.filename, &source.layer)) {
                let path = ufo(source);
                match load_master(&path, source.layer.as_deref()) {
                    Ok(master) => {
                        masters.push((path, source.layer.clone()));
                        data.push(master);
                    }
                    Err(problem) => problems.push(problem),
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let default = default_source(&axes, &sources).and_then(|source| {
            let path = ufo(source);
            masters
                .iter()
                .position(|(ufo, layer)| *ufo == path && *layer == source.layer)
        });

        let mut roots: Vec<PathBuf> = Vec::new();
        for (ufo, _) in &masters {
            if !roots.contains(ufo) {
                roots.push(ufo.clone());
            }
        }
        let features = FeatureFiles::load(&roots, folder, shared_features);
        Ok(Self {
            masters,
            data: export::Project::new(data, default),
            features,
        })
    }

    /// A problem of a master, with the file it is in.
    pub fn finding(&self, found: export::Problem) -> Finding {
        let master = self.masters.get(found.master);
        Finding {
            source: master.map(|(ufo, _)| ufo.clone()).unwrap_or_default(),
            glyph: found.glyph,
            problem: match master {
                Some((_, Some(layer))) => format!("in the layer {layer:?}, {}", found.problem),
                _ => found.problem,
            },
            fix: found.fix,
            outside_project: false,
        }
    }
}

/// Reads the numbers of a UFO, or of one layer of it.
fn load_master(path: &Path, layer: Option<&str>) -> Result<export::Master, Finding> {
    // Other layers stay unread: fontc does not use them, and one that is broken must not stop
    // an export.
    let named = layer.map(str::to_owned);
    let whole = named.is_none();
    let request = DataRequest::none()
        .default_layer(whole)
        .filter_layers(move |name, _| Some(name) == named.as_deref())
        .groups(whole)
        .kerning(whole);
    let font = Font::load_requested_data(path, request).map_err(|e| unreadable(path, &e))?;
    let glyphs = match layer {
        None => font.default_layer(),
        Some(name) => font.layers.get(name).ok_or_else(|| Finding {
            source: path.to_path_buf(),
            glyph: None,
            problem: format!("it has no layer {name:?}, which the designspace uses"),
            fix: "Correct the layer's name in the designspace".into(),
            outside_project: false,
        })?,
    };
    let kerning = font.kerning.iter().flat_map(|(first, seconds)| {
        seconds
            .iter()
            .map(move |(second, value)| (first.to_string(), second.to_string(), *value))
    });
    let data = match whole {
        true => Some(export::FontData {
            info: info_numbers(&font.font_info).map_err(|e| unreadable(path, &e))?,
            kerning: kerning.collect(),
        }),
        false => None,
    };
    Ok(export::Master {
        label: path.display().to_string(),
        glyphs: glyphs
            .iter()
            .map(|glyph| (glyph.name().to_string(), glyph_numbers(glyph)))
            .collect(),
        font: data,
    })
}

fn glyph_numbers(glyph: &Glyph) -> export::Glyph {
    let points = glyph.contours.iter().flat_map(|contour| &contour.points);
    export::Glyph {
        width: glyph.width,
        height: glyph.height,
        vertical_origin: glyph.lib.get(VERTICAL_ORIGIN).and_then(number),
        points: points.map(|p| (p.x, p.y)).collect(),
        anchors: glyph
            .anchors
            .iter()
            .map(|a| (a.name.as_ref().map(ToString::to_string), (a.x, a.y)))
            .collect(),
        components: glyph
            .components
            .iter()
            .map(|c| (c.base.to_string(), c.transform.into()))
            .collect(),
    }
}

/// The numbers in `fontinfo.plist`, under the keys of the file.
fn info_numbers(info: &FontInfo) -> Result<BTreeMap<String, Vec<f64>>, plist::Error> {
    let written = plist::to_value(info)?;
    let fields = written.as_dictionary().into_iter().flatten();
    Ok(fields
        .map(|(key, value)| {
            let numbers = match value.as_array() {
                None => number(value).into_iter().collect(),
                Some(list) => list
                    .iter()
                    .filter_map(|item| match item.as_dictionary() {
                        Some(record) => record.get("rangeMaxPPEM").and_then(number),
                        None => number(item),
                    })
                    .collect(),
            };
            (key.clone(), numbers)
        })
        .collect())
}

fn number(value: &plist::Value) -> Option<f64> {
    let integer = || value.as_signed_integer().map(|n| n as f64);
    value.as_real().or_else(integer)
}

fn unreadable(path: &Path, error: &dyn Error) -> Finding {
    let mut problem = format!("it cannot be read: {error}");
    let mut cause = error.source();
    while let Some(error) = cause {
        problem.push_str(&format!(": {error}"));
        cause = error.source();
    }
    Finding {
        source: path.to_path_buf(),
        glyph: None,
        problem,
        fix: "Repair this file or remove it from the font".into(),
        outside_project: false,
    }
}

/// The first source whose place on every axis is the axis default, in design coordinates: how
/// fontc picks the default master.
fn default_source<'a>(axes: &[Axis], sources: &'a [Source]) -> Option<&'a Source> {
    let design_default = |axis: &Axis| match &axis.map {
        None => Some(axis.default),
        Some(map) => map
            .iter()
            .find(|entry| entry.input == axis.default)
            .map(|entry| entry.output),
    };
    sources.iter().find(|source| {
        axes.iter().all(|axis| {
            let place = source.location.iter().rfind(|d| d.name == axis.name);
            place.is_some_and(|d| d.xvalue.is_some() && d.xvalue == design_default(axis))
        })
    })
}
