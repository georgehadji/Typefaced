//! What the rules look at: the masters of a source as fontc will read them, the components of
//! its glyphs and its feature files, loaded once.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use norad::designspace::{Axis, DesignSpaceDocument, Source};
use norad::{DataRequest, Font, Glyph, Layer};

use super::Finding;
use super::graph::{Measured, Node, measure};
use super::includes::FeatureFiles;

pub(super) struct Project {
    /// The sources of a designspace, or the one UFO; each pair of UFO and layer once.
    pub masters: Vec<Master>,
    /// The master whose glyph set and font-wide values the font gets. `None` when no source is
    /// at the default location; fontc refuses such a designspace.
    pub default: Option<usize>,
    /// The glyphs fontc compiles, by name: those of the default master. It ignores any other.
    pub glyphs: Glyphs,
    /// How these glyphs use each other, over all masters.
    pub components: Measured,
    pub features: FeatureFiles,
}

/// Glyph names with their numbers in [`Project::components`].
#[derive(Debug, Default)]
pub(super) struct Glyphs {
    names: Vec<String>,
    index: HashMap<String, usize>,
}

impl Glyphs {
    pub fn name(&self, index: usize) -> Option<&str> {
        self.names.get(index).map(String::as_str)
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
}

impl FromIterator<String> for Glyphs {
    fn from_iter<I: IntoIterator<Item = String>>(names: I) -> Self {
        let mut glyphs = Self::default();
        for name in names {
            if !glyphs.index.contains_key(&name) {
                glyphs.index.insert(name.clone(), glyphs.names.len());
                glyphs.names.push(name);
            }
        }
        glyphs
    }
}

pub(super) struct Master {
    /// The UFO.
    pub path: PathBuf,
    /// The layer, when the designspace names one. Such a source only adds glyphs: fontc reads
    /// its metrics and kerning from the sources without a layer.
    pub layer: Option<String>,
    font: Font,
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
        let mut masters: Vec<Master> = Vec::new();
        let mut problems = Vec::new();
        let mut seen = HashSet::new();
        for source in &sources {
            if seen.insert((&source.filename, &source.layer)) {
                match Master::load(ufo(source), source.layer.clone()) {
                    Ok(master) => masters.push(master),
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
                .position(|m| m.path == path && m.layer == source.layer)
        });

        let glyphs = exported_glyphs(&masters, default);
        let components = measure(component_nodes(&masters, &glyphs));
        let mut roots: Vec<PathBuf> = Vec::new();
        for master in &masters {
            if !roots.contains(&master.path) {
                roots.push(master.path.clone());
            }
        }
        let features = FeatureFiles::load(&roots, folder, shared_features);
        Ok(Self {
            masters,
            default,
            glyphs,
            components,
            features,
        })
    }

    /// Every glyph fontc compiles, in every master that has it.
    pub fn glyph_layers(&self) -> impl Iterator<Item = (&Master, &str, &Glyph)> {
        self.masters.iter().flat_map(|master| {
            self.glyphs.names.iter().filter_map(move |name| {
                let glyph = master.glyphs().get_glyph(name)?;
                Some((master, name.as_str(), glyph))
            })
        })
    }

    /// The file to name for a problem of the whole font.
    pub fn main_source(&self) -> PathBuf {
        let main = self.default.and_then(|index| self.masters.get(index));
        main.or(self.masters.first())
            .map(|master| master.path.clone())
            .unwrap_or_default()
    }
}

impl Master {
    fn load(path: PathBuf, layer: Option<String>) -> Result<Self, Finding> {
        // Other layers stay unread: fontc does not use them, and one that is broken must not
        // stop an export.
        let named = layer.clone();
        let whole = named.is_none();
        let request = DataRequest::none()
            .default_layer(whole)
            .filter_layers(move |name, _| Some(name) == named.as_deref())
            .groups(whole)
            .kerning(whole);
        let font = Font::load_requested_data(&path, request).map_err(|e| unreadable(&path, &e))?;
        if let Some(name) = &layer
            && font.layers.get(name).is_none()
        {
            return Err(Finding {
                source: path,
                glyph: None,
                problem: format!("it has no layer {name:?}, which the designspace uses"),
                fix: "Correct the layer's name in the designspace".into(),
            });
        }
        Ok(Self { path, layer, font })
    }

    pub fn glyphs(&self) -> &Layer {
        self.layer
            .as_ref()
            .and_then(|name| self.font.layers.get(name))
            .unwrap_or(self.font.default_layer())
    }

    /// The font-wide data, which fontc reads from this master unless it is only a layer.
    pub fn font(&self) -> Option<&Font> {
        self.layer.is_none().then_some(&self.font)
    }

    pub fn finding(&self, glyph: Option<&str>, problem: String, fix: impl Into<String>) -> Finding {
        Finding {
            source: self.path.clone(),
            glyph: glyph.map(str::to_owned),
            problem: match &self.layer {
                Some(layer) => format!("in the layer {layer:?}, {problem}"),
                None => problem,
            },
            fix: fix.into(),
        }
    }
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

/// The default master's glyphs, or every glyph when there is no default master.
fn exported_glyphs(masters: &[Master], default: Option<usize>) -> Glyphs {
    let masters = match default.and_then(|index| masters.get(index)) {
        Some(master) => std::slice::from_ref(master),
        None => masters,
    };
    masters
        .iter()
        .flat_map(|master| master.glyphs().iter())
        .map(|glyph| glyph.name().to_string())
        .collect()
}

/// The component graph over all masters. fontc follows the components of every master, so a
/// loop that only two masters together close counts too. A glyph gets the most points, and the
/// most uses of each base, that it has in any master.
fn component_nodes(masters: &[Master], glyphs: &Glyphs) -> Vec<Node> {
    let node = |name: &String| {
        let mut own = 0;
        let mut uses: BTreeMap<usize, u64> = BTreeMap::new();
        for glyph in masters.iter().filter_map(|m| m.glyphs().get_glyph(name)) {
            let points: usize = glyph.contours.iter().map(|c| c.points.len()).sum();
            own = own.max(points as u64);
            let mut here: BTreeMap<usize, u64> = BTreeMap::new();
            for component in &glyph.components {
                if let Some(base) = glyphs.index(component.base.as_str()) {
                    *here.entry(base).or_default() += 1;
                }
            }
            for (base, count) in here {
                let most = uses.entry(base).or_default();
                *most = count.max(*most);
            }
        }
        Node {
            own,
            uses: uses.into_iter().collect(),
        }
    };
    glyphs.names.iter().map(node).collect()
}
