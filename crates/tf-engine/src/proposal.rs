//! Proposals that wait in a file (M3 gate G1, ADR-0012): what an agent did without the app, for
//! a person to review and accept later.
//!
//! A sandbox cannot be saved, but its commands can: [`write`] keeps them with the [`Base`] they
//! were made on, and [`show`] and [`accept`] run them again in a new sandbox. Both compute the
//! change list from that run, so they cannot disagree, and a file never says what it changes.
//!
//! A file is data from anywhere. It may hold only commands that agents get ([`tools::offers`]),
//! so none saves, opens or exports anything, and the only path in it is the project's.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, Prefix};

use serde::{Deserialize, Serialize};
use tf_commands::command::{DocOpen, DocSave, LayerId, SourceId};
use tf_commands::patch::FontEntity;
use tf_commands::query::SandboxId;
use tf_commands::sandbox::{Change, ChangeSelection, DiffLine, Entity, EntityChange};
use tf_commands::{Command, CommandError, ErrorCode, tools};
use tf_model::{Glyph, GlyphId, GlyphLayer, LibValue, Name, Source};
use tf_ports::{PortError, ProposalStore};

use crate::agent;
use crate::ctx::{ExecCtx, Origin};
use crate::document::DocState;
use crate::engine::{Created, DocHandle, Engine};
use crate::files::port_error;
use crate::journal::{self, MemoryJournal};
use crate::query;
use crate::reduce::Event;

/// The format this version writes, and the only one it reads.
const FORMAT: u32 = 1;

/// The most commands of one proposal. An agent's session makes 500 calls.
const MAX_COMMANDS: usize = 1_000;

/// A value with more bytes is shown by what differs, where it is a list.
const LONG: usize = 200;

/// What a proposal applies to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Base {
    /// The content of the project's files ([`FontRepository::fingerprint`]).
    ///
    /// [`FontRepository::fingerprint`]: tf_ports::FontRepository::fingerprint
    files: String,
    /// Which glyph, layer and source each ID stands for: another version of the program may
    /// give other IDs to the same files.
    ids: u64,
}

/// A proposal as it waits in its file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposalFile {
    /// [`FORMAT`] when new.
    format: u32,
    /// When it was made, in milliseconds since 1970.
    pub created_ms: u64,
    /// The name the client gave itself.
    pub client: String,
    /// The absolute path of the project.
    pub project: String,
    /// What the agent says it did.
    pub summary: String,
    pub base: Base,
    /// The commands that made the changes, in order.
    pub commands: Vec<Command>,
}

impl ProposalFile {
    pub fn new(
        created_ms: u64,
        client: String,
        project: String,
        summary: String,
        base: Base,
        commands: Vec<Command>,
    ) -> Self {
        Self {
            format: FORMAT,
            created_ms,
            client,
            project,
            summary,
            base,
            commands,
        }
    }

    fn parse(bytes: &[u8]) -> Result<Self, CommandError> {
        /// The one field every format has.
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let broken = |e: serde_json::Error| invalid(format!("the file is not a proposal: {e}"));
        let Format { format } = serde_json::from_slice(bytes).map_err(broken)?;
        if format != FORMAT {
            return Err(invalid(format!(
                "the proposal has format {format} and this version reads {FORMAT}"
            )));
        }
        let file: Self = serde_json::from_slice(bytes).map_err(broken)?;
        file.check()?;
        Ok(file)
    }

    fn check(&self) -> Result<(), CommandError> {
        let project = Path::new(&self.project);
        if !project.is_absolute() {
            return Err(invalid("the path of the project is not absolute"));
        }
        // Opening a path such as `\\host\share` signs the user in at that computer.
        if let Some(Component::Prefix(prefix)) = project.components().next()
            && !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        {
            return Err(invalid(
                "the project of a proposal has to be on a drive, not at a network path",
            ));
        }
        if self.commands.len() > MAX_COMMANDS {
            return Err(invalid(format!(
                "a proposal has at most {MAX_COMMANDS} commands"
            )));
        }
        match self.commands.iter().find(|c| !tools::offers(c.id())) {
            Some(command) => Err(invalid(format!(
                "a proposal may not hold the command {}",
                command.id().as_str()
            ))),
            None => Ok(()),
        }
    }
}

fn fingerprint(engine: &Engine, path: &str) -> Result<String, CommandError> {
    let found: Result<String, PortError> = engine.repository()?.fingerprint(path);
    found.map_err(port_error)
}

/// Opens the project at `path` for a proposal, and says what it is made on.
pub fn open(engine: &Engine, path: &str) -> Result<(Created, Base), CommandError> {
    let files = fingerprint(engine, path)?;
    let command = Command::DocOpen(DocOpen {
        path: path.to_owned(),
    });
    let created = engine.create(&command, Box::new(MemoryJournal::new()))?;
    if fingerprint(engine, path)? != files {
        return Err(CommandError::new(
            ErrorCode::ExternalChange,
            format!("{path} changed while it was opened: try again"),
        ));
    }
    let ids = journal::ids(&created.handle.snapshot().font);
    Ok((created, Base { files, ids }))
}

/// Keeps `file` in `store` and returns its ID.
pub fn write(store: &dyn ProposalStore, file: &ProposalFile) -> Result<String, CommandError> {
    file.check()?;
    let bytes = serde_json::to_vec(file).map_err(|e| invalid(e.to_string()))?;
    store.add(&bytes).map_err(|e| stored(&e))
}

/// What a list shows of a proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub created_ms: u64,
    pub client: String,
    pub project: String,
    pub summary: String,
}

/// An ID, and its proposal or why it cannot be read.
pub type Listed = (String, Result<Header, CommandError>);

/// Every proposal, the oldest first; those that cannot be read come last.
pub fn list(store: &dyn ProposalStore) -> Result<Vec<Listed>, CommandError> {
    let ids = store.list().map_err(|e| stored(&e))?;
    let mut files: Vec<Listed> = ids
        .into_iter()
        .map(|id| {
            let header = read(store, &id).map(|file| Header {
                created_ms: file.created_ms,
                client: file.client,
                project: file.project,
                summary: file.summary,
            });
            (id, header)
        })
        .collect();
    files.sort_by_key(|(_, file)| file.as_ref().map_or(u64::MAX, |file| file.created_ms));
    Ok(files)
}

/// Deletes the proposal `id`, also one that cannot be read.
pub fn discard(store: &dyn ProposalStore, id: &str) -> Result<(), CommandError> {
    store.remove(id).map_err(|e| missing(id, &e))
}

fn read(store: &dyn ProposalStore, id: &str) -> Result<ProposalFile, CommandError> {
    ProposalFile::parse(&store.read(id).map_err(|e| missing(id, &e))?)
}

/// One change, in words.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewChange {
    /// What changed, e.g. `glyph A` or `font info familyName`.
    pub what: String,
    pub change: Change,
    /// The old value, for what has one in words.
    pub before: Option<String>,
    /// The new one.
    pub after: Option<String>,
    /// For feature code: the lines that differ.
    pub lines: Vec<DiffLine>,
    /// For a glyph that is new or changed: what differs in each layer.
    pub details: Vec<Detail>,
}

impl ReviewChange {
    /// Whether a glyph that stays loses all of something, such as its outline.
    pub fn loses(&self) -> bool {
        let mut details = self.details.iter();
        details.any(|detail| detail.before.is_some() && detail.after.is_none())
    }
}

/// One difference in a layer of a glyph. When both texts are equal, it differs in a way that
/// they do not tell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    /// What differs, e.g. `width in Bold`.
    pub what: String,
    /// The old value, when there was one.
    pub before: Option<String>,
    /// The new one.
    pub after: Option<String>,
}

/// A proposal, for a person to decide on. Its texts come from the file and the font: a program
/// that prints them has to take out control characters.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub created_ms: u64,
    pub client: String,
    pub project: String,
    /// The agent's own words: the changes are what counts.
    pub summary: String,
    /// Deletions first, then glyphs that lose something.
    pub changes: Vec<ReviewChange>,
    /// What the load of the project warned of.
    pub warnings: Vec<String>,
}

/// What became of a proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accepted {
    /// The person said no. The proposal waits on.
    Declined,
    /// The project is saved and the proposal gone. What the save left out, one line each.
    Saved(Vec<String>),
}

/// The proposal `id`, run on its project. Changes nothing.
pub fn show(engine: &Engine, store: &dyn ProposalStore, id: &str) -> Result<Review, CommandError> {
    Ok(run(engine, read(store, id)?)?.review)
}

/// Brings the proposal `id` into its project and saves it, when `confirm` says yes to what it
/// changes. After an error the proposal waits on.
pub fn accept(
    engine: &Engine,
    store: &dyn ProposalStore,
    id: &str,
    confirm: impl FnOnce(&Review) -> bool,
) -> Result<Accepted, CommandError> {
    let file = read(store, id)?;
    let (path, base) = (file.project.clone(), file.base.clone());
    let Run {
        created,
        sandbox,
        review,
    } = run(engine, file)?;
    if created.read_only {
        return Err(CommandError::new(
            ErrorCode::ReadOnly,
            format!("{path} was written by a newer version, so it cannot be saved"),
        ));
    }
    if !confirm(&review) {
        return Ok(Accepted::Declined);
    }
    // The person may have taken their time.
    if fingerprint(engine, &path)? != base.files {
        return Err(stale(&path));
    }
    let (_, report) = created.handle.merge(sandbox, &ChangeSelection::default())?;
    if !report.conflicts.is_empty() {
        // The document is as it was at the fork, so there is nothing to be in conflict with.
        return Err(invalid(
            "the project did not take every change; nothing was saved",
        ));
    }
    let save = Command::DocSave(DocSave {});
    let saved = created
        .handle
        .execute(&ExecCtx::new(Origin::Cli, 0), &save)
        .map_err(|error| {
            let message = format!(
                "{}. The proposal is kept. In a project of several UFOs, those saved before the error may have its changes already: compare them with a backup before you go on",
                error.message.trim_end_matches('.')
            );
            CommandError::new(error.code, message)
        })?;
    let mut warnings: Vec<String> = saved
        .events
        .into_iter()
        .filter_map(|event| match event {
            Event::Warning { message } => Some(message),
            _ => None,
        })
        .collect();
    if let Err(error) = store.remove(id) {
        warnings.push(format!(
            "the project is saved, but the proposal {id} could not be deleted: {error}"
        ));
    }
    Ok(Accepted::Saved(warnings))
}

/// A proposal's commands, done in a sandbox of its project.
struct Run {
    created: Created,
    sandbox: SandboxId,
    review: Review,
}

fn run(engine: &Engine, file: ProposalFile) -> Result<Run, CommandError> {
    let (created, base) = open(engine, &file.project)?;
    if base != file.base {
        return Err(stale(&file.project));
    }
    let handle = &created.handle;
    let before = handle.snapshot();
    // As an agent's: without undo steps, so a long replay keeps one state.
    let (sandbox, _) = handle.fork_agent("proposal", Origin::Cli)?;
    let ctx = ExecCtx {
        sandbox: Some(sandbox),
        ..ExecCtx::new(Origin::Cli, 0)
    };
    for (n, command) in file.commands.iter().enumerate() {
        handle.execute(&ctx, command).map_err(|error| {
            let message = format!(
                "the proposal cannot be applied: command {} ({}): {}",
                n + 1,
                command.id().as_str(),
                error.message
            );
            CommandError::new(error.code, message)
        })?;
    }
    let review = Review {
        created_ms: file.created_ms,
        client: file.client,
        project: file.project,
        summary: file.summary,
        changes: changes(handle, sandbox, &before)?,
        warnings: created.warnings.clone(),
    };
    Ok(Run {
        created,
        sandbox,
        review,
    })
}

fn changes(
    handle: &DocHandle,
    sandbox: SandboxId,
    before: &DocState,
) -> Result<Vec<ReviewChange>, CommandError> {
    let found = agent::describe(handle, sandbox, before, &[], String::new())?;
    let Some((proposal, after)) = found else {
        return Err(invalid("the proposal changes nothing"));
    };
    let mut lines: BTreeMap<u32, Vec<DiffLine>> = proposal
        .features
        .into_iter()
        .map(|feature| (feature.source.0, feature.lines))
        .collect();
    let words = Words {
        before,
        after: &after,
        sources: source_names(before),
    };
    let changes = proposal.changes.into_iter().map(|change| {
        let mut review = words.change(&change);
        if let Entity::FontData {
            source,
            entity: FontEntity::Features,
        } = change.entity
        {
            review.lines = lines.remove(&source.0).unwrap_or_default();
        }
        review
    });
    let mut changes: Vec<ReviewChange> = changes.collect();
    changes.sort_by_key(|change| (change.change != Change::Removed, !change.loses()));
    Ok(changes)
}

/// How to name the place of font data, by source: nothing when there is only one.
fn source_names(state: &DocState) -> BTreeMap<u32, String> {
    let sources = query::font_summary(state).sources;
    if sources.len() < 2 {
        return BTreeMap::new();
    }
    let place = |id: SourceId, name: String| match name.as_str() {
        "" => format!(" in source {}", id.0),
        name => format!(" in {name}"),
    };
    sources
        .into_iter()
        .map(|source| (source.id.0, place(source.id, source.name)))
        .collect()
}

struct Words<'a> {
    before: &'a DocState,
    after: &'a DocState,
    sources: BTreeMap<u32, String>,
}

impl Words<'_> {
    fn change(&self, change: &EntityChange) -> ReviewChange {
        let mut review = ReviewChange {
            what: String::new(),
            change: change.change,
            before: None,
            after: None,
            lines: Vec::new(),
            details: Vec::new(),
        };
        match &change.entity {
            Entity::Glyph { glyph } => {
                let id = GlyphId(glyph.0);
                let [old, new] = [self.before, self.after].map(|state| state.font.glyph(id));
                review.what = format!("glyph {}", named(old.map_or("", |g| g.name.as_str())));
                if change.renamed {
                    [review.before, review.after] = [old, new].map(|g| Some(g?.name.to_string()));
                }
                if let Some(new) = new {
                    review.details = self.details(&change.layers, old.map(|g| &**g), new);
                }
            }
            Entity::NewGlyph { name } => {
                review.what = format!("glyph {}", named(name));
                let glyphs = self.after.font.glyphs();
                if let Some(new) = glyphs.id_of(name).and_then(|id| glyphs.get(id)) {
                    let layers: Vec<LayerId> = new.layers.keys().map(|l| LayerId(l.0)).collect();
                    review.details = self.details(&layers, None, new);
                }
            }
            Entity::FontData { source, entity } => {
                let place = self.sources.get(&source.0).map_or("", String::as_str);
                review.what = format!("{}{place}", entity_name(entity));
                let [old, new] = [self.before, self.after]
                    .map(|state| state.font.source(tf_model::SourceId(source.0)));
                [review.before, review.after] =
                    values(old.map(|s| &**s), new.map(|s| &**s), entity);
            }
            Entity::Designspace => "designspace".clone_into(&mut review.what),
        }
        review
    }

    /// What differs between `old` and `new` in `layers`.
    fn details(&self, layers: &[LayerId], old: Option<&Glyph>, new: &Glyph) -> Vec<Detail> {
        let mut details = Vec::new();
        for layer in layers {
            let place = self.layer(*layer);
            let id = tf_model::LayerId(layer.0);
            let [old, new] =
                [old, Some(new)].map(|glyph| glyph?.layers.get(&id).map(|layer| &**layer));
            for (name, same, text) in FIELDS {
                if let (Some(old), Some(new)) = (old, new)
                    && same(old, new)
                {
                    continue;
                }
                let [before, after] = [old, new].map(|layer| layer.and_then(text));
                if before.is_some() || after.is_some() {
                    details.push(Detail {
                        what: format!("{name}{place}"),
                        before,
                        after,
                    });
                }
            }
        }
        details
    }

    /// The source and the layer `id`, as far as the font has more than one.
    fn layer(&self, id: LayerId) -> String {
        for state in [self.after, self.before] {
            for (source, data) in state.font.sources() {
                if let Some(layer) = data.layers.iter().find(|layer| layer.id.0 == id.0) {
                    let source = self.sources.get(&source.0).map_or("", String::as_str);
                    return match data.layers.len() {
                        1 => source.to_owned(),
                        _ => format!("{source} (layer {})", named(layer.name.as_str())),
                    };
                }
            }
        }
        String::new()
    }
}

/// A part of a glyph layer: its name, whether two layers have the same, and its text, if any.
type Field = (
    &'static str,
    fn(&GlyphLayer, &GlyphLayer) -> bool,
    fn(&GlyphLayer) -> Option<String>,
);

/// Every part: one that is missing here would change unseen.
const FIELDS: [Field; 10] = [
    (
        "width",
        |a, b| a.width == b.width,
        |layer| Some(layer.width.to_string()),
    ),
    (
        "height",
        |a, b| a.height == b.height,
        |layer| (layer.height != 0.0).then(|| layer.height.to_string()),
    ),
    (
        "code points",
        |a, b| a.codepoints == b.codepoints,
        |layer| {
            let points = layer.codepoints.iter();
            some(points.map(|c| format!("U+{:04X}", u32::from(*c))))
        },
    ),
    ("outline", |a, b| a.contours == b.contours, outline),
    (
        "components",
        |a, b| a.components == b.components,
        |layer| {
            some(layer.components.iter().map(|c| {
                let t = &c.transform;
                format!(
                    "{} [{} {} {} {} {} {}]",
                    named(c.base.as_str()),
                    t.x_scale,
                    t.xy_scale,
                    t.yx_scale,
                    t.y_scale,
                    t.x_offset,
                    t.y_offset
                )
            }))
        },
    ),
    (
        "anchors",
        |a, b| a.anchors == b.anchors,
        |layer| {
            some(layer.anchors.iter().map(|a| {
                let name = a.name.as_ref().map_or("", |name| name.as_str());
                format!("{} [{} {}]", named(name), a.x, a.y)
            }))
        },
    ),
    (
        "guidelines",
        |a, b| a.guidelines == b.guidelines,
        |layer| count(layer.guidelines.len()),
    ),
    ("note", |a, b| a.note == b.note, |layer| layer.note.clone()),
    (
        "image",
        |a, b| a.image == b.image,
        |layer| Some(layer.image.as_ref()?.file_name.clone()),
    ),
    ("lib", |a, b| a.lib == b.lib, |layer| count(layer.lib.len())),
];

/// The size of the outline of `layer`, and the box around its points.
fn outline(layer: &GlyphLayer) -> Option<String> {
    let points = || layer.contours.iter().flat_map(|contour| &contour.points);
    let first = points().next()?;
    let mut area = [first.x, first.y, first.x, first.y];
    for point in points() {
        area = [
            area[0].min(point.x),
            area[1].min(point.y),
            area[2].max(point.x),
            area[3].max(point.y),
        ];
    }
    let [left, bottom, right, top] = area;
    Some(format!(
        "{} contours, {} points in [{left} {bottom} {right} {top}]",
        layer.contours.len(),
        points().count()
    ))
}

fn count(items: usize) -> Option<String> {
    (items > 0).then(|| items.to_string())
}

fn some(parts: impl Iterator<Item = String>) -> Option<String> {
    Some(listed(parts)).filter(|text| !text.is_empty())
}

/// `name`, in quotes unless it is a plain word: a name with spaces could pass for a sentence.
fn named(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-@".contains(c);
    if !name.is_empty() && name.chars().all(plain) {
        return name.to_owned();
    }
    format!("\"{}\"", name.replace('"', "\\\""))
}

fn entity_name(entity: &FontEntity) -> String {
    match entity {
        FontEntity::Info { key } => format!("font info {}", named(key)),
        FontEntity::KerningPair { left, right } => {
            format!("kerning {} {}", named(left), named(right))
        }
        FontEntity::Group { name } => format!("group {}", named(name)),
        FontEntity::Features => "feature code".to_owned(),
        FontEntity::Lib { key } => format!("lib entry {}", named(key)),
        FontEntity::Layers => "layer list".to_owned(),
    }
}

/// The old and the new value of `entity`. Of two long lists only what one has and the other has
/// not: a rename would show the whole glyph order twice.
fn values(old: Option<&Source>, new: Option<&Source>, entity: &FontEntity) -> [Option<String>; 2] {
    let texts = [old, new].map(|source| value(source?, entity));
    if !texts.iter().flatten().any(|text| text.len() > LONG) {
        return texts;
    }
    let lists = [old, new].map(|source| items(source?, entity));
    let [Some(old), Some(new)] = lists else {
        return texts;
    };
    let without = |all: &[String], other: &[String]| {
        let other: BTreeSet<&String> = other.iter().collect();
        let only: Vec<&str> = all
            .iter()
            .filter(|item| !other.contains(item))
            .map(String::as_str)
            .collect();
        match only.len() {
            0 => format!("{} items", all.len()),
            _ => format!("{} items, with {}", all.len(), only.join(", ")),
        }
    };
    [Some(without(&old, &new)), Some(without(&new, &old))]
}

/// The items of `entity` in `source`, when it is a list.
fn items(source: &Source, entity: &FontEntity) -> Option<Vec<String>> {
    let value = match entity {
        FontEntity::Info { key } => source.font_info.fields.get(key.as_str())?,
        FontEntity::Lib { key } => source.lib.get(key.as_str())?,
        FontEntity::Group { name } => {
            let members = source.groups.get(&Name::new(name).ok()?)?;
            return Some(members.iter().map(Name::to_string).collect());
        }
        _ => return None,
    };
    match value {
        LibValue::Array(values) => Some(values.iter().map(text).collect()),
        LibValue::Dict(dict) => Some(
            dict.iter()
                .map(|(key, value)| format!("{key}: {}", text(value)))
                .collect(),
        ),
        _ => None,
    }
}

/// The value of `entity` in `source`; `None` when it has none there, and for feature code,
/// which is shown line by line.
fn value(source: &Source, entity: &FontEntity) -> Option<String> {
    match entity {
        FontEntity::Info { key } => source.font_info.fields.get(key.as_str()).map(text),
        FontEntity::Lib { key } => source.lib.get(key.as_str()).map(text),
        FontEntity::KerningPair { left, right } => {
            let pair = (Name::new(left).ok()?, Name::new(right).ok()?);
            source.kerning.get(&pair).map(f64::to_string)
        }
        FontEntity::Group { name } => {
            let members = source.groups.get(&Name::new(name).ok()?)?;
            Some(listed(members.iter().map(Name::to_string)))
        }
        FontEntity::Layers => Some(listed(source.layers.iter().map(|l| l.name.to_string()))),
        FontEntity::Features => None,
    }
}

fn text(value: &LibValue) -> String {
    match value {
        LibValue::String(text) | LibValue::Date(text) => text.clone(),
        LibValue::Integer(number) => number.to_string(),
        LibValue::Real(number) => number.to_string(),
        LibValue::Boolean(yes) => yes.to_string(),
        LibValue::Data(bytes) => format!("{} bytes", bytes.len()),
        LibValue::Array(values) => format!("[{}]", listed(values.iter().map(text))),
        LibValue::Dict(dict) => {
            let entries = dict
                .iter()
                .map(|(key, value)| format!("{key}: {}", text(value)));
            format!("{{{}}}", listed(entries))
        }
    }
}

fn listed(parts: impl Iterator<Item = String>) -> String {
    parts.collect::<Vec<_>>().join(", ")
}

fn stale(path: &str) -> CommandError {
    CommandError::new(
        ErrorCode::StaleBase,
        format!(
            "{path} changed since the proposal was made, so the proposal no longer fits: discard it and ask for a new one"
        ),
    )
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new(ErrorCode::InvalidField, message)
}

fn missing(id: &str, error: &io::Error) -> CommandError {
    if error.kind() == io::ErrorKind::NotFound {
        return CommandError::new(ErrorCode::Io, format!("there is no proposal {id}"));
    }
    stored(error)
}

fn stored(error: &io::Error) -> CommandError {
    CommandError::new(ErrorCode::Io, format!("the proposals folder: {error}"))
}
