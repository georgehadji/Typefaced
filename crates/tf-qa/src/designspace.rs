//! Checks of the designspace: what the instancer refuses, masters that do not interpolate, and
//! what fontc 3.0.0 cannot make a variable font from (M2 gate G3, recorded in ADR-0006).

use std::collections::{BTreeMap, BTreeSet};

use tf_commands::query::{ExportProfile, Severity};
use tf_interp::{InterpError, Mismatch, check_compatibility, check_instance};
use tf_model::Instance;

use crate::subject::{At, Subject};

/// The axes, master locations and instances. The instancer itself judges them, so what passes
/// here can be instanced. What it refuses, fontc refuses, ignores or panics on too.
pub(crate) fn designspace(subject: &mut Subject) {
    let font = subject.font;
    let Some(designspace) = font.designspace() else {
        if subject.profile == ExportProfile::Variable {
            subject.report(
                Severity::Blocking,
                At::default(),
                "a variable font needs a designspace with at least two masters",
                "Export this font as desktop or web fonts",
            );
        }
        return;
    };
    if !subject.interpolates() {
        return;
    }
    if let Err(error) = check_instance(font, &Instance::default()) {
        subject.report(
            Severity::Blocking,
            At::default(),
            &error.to_string(),
            fix(&error),
        );
        return;
    }
    if subject.profile == ExportProfile::Variable {
        return;
    }
    for instance in &designspace.instances {
        if let Err(error) = check_instance(font, instance) {
            let name = instance.stylename.as_ref().or(instance.name.as_ref());
            let name = name.map(String::as_str).unwrap_or_default();
            let problem = format!("the instance {name:?} cannot be made: {error}");
            subject.report(Severity::Blocking, At::default(), &problem, fix(&error));
        }
    }
}

fn fix(error: &InterpError) -> &'static str {
    match error {
        InterpError::DiscreteAxis { .. } => {
            "Make a designspace of its own for each value of this axis"
        }
        InterpError::AxisMappings => {
            "Remove the mappings from the designspace; a <map> on one axis is supported"
        }
        InterpError::NoDefaultMaster => "Add a master where every axis is at its default",
        InterpError::DuplicateLocation => "Move or remove one of them",
        InterpError::MissingSubstitute { .. } => "Add the glyph, or change the rule",
        InterpError::SharedSubstitute { .. } => "Give each glyph a substitute of its own",
        _ => "Correct it in the designspace",
    }
}

/// Glyphs whose masters do not match: the instancer's own rule.
pub(crate) fn compatibility(subject: &mut Subject) {
    let font = subject.font;
    let Some(designspace) = font.designspace() else {
        return;
    };
    let needed = subject.interpolates();
    for found in check_compatibility(font) {
        // Masters that share a layer are one master here.
        let layer = designspace.masters.get(found.master).and_then(|m| {
            let first = || Some(font.source(m.source)?.layers.first()?.id);
            Some((m.source, m.layer.or_else(first)?))
        });
        let master = subject.masters.iter().position(|m| Some(*m) == layer);
        // Each anchor interpolates over the masters that have it.
        let stops = needed && found.reason != Mismatch::Anchors;
        let severity = match stops {
            true => Severity::Blocking,
            false => Severity::Warning,
        };
        let at = At {
            master,
            glyph: Some(found.name.as_str()),
            command: None,
        };
        let problem = format!("it does not match the first master: {}", found.reason);
        subject.report(severity, at, &problem, "Make the masters match");
    }
}

/// fontc merges the feature code of the masters, which may differ only in positions.
pub(crate) fn features(subject: &mut Subject) {
    let sources = subject.sources();
    // A source without feature code takes no part in the merge.
    let mut codes = sources
        .iter()
        .filter(|(_, source)| !source.features.is_empty())
        .map(|(master, source)| (*master, Code::read(&source.features)));
    let Some((_, Some(first))) = codes.next() else {
        return;
    };
    for (master, code) in codes {
        let Some(statement) = code.as_ref().and_then(|code| first.difference(code)) else {
            continue;
        };
        let at = At {
            master: Some(master),
            ..At::default()
        };
        let shown: String = statement.chars().take(80).collect();
        let problem = format!(
            "the feature code differs from the first master in more than positions: {shown:?}"
        );
        let fix = "Give every master the same languages, features, lookups and substitutions, \
                   in the same order";
        subject.report(Severity::Blocking, at, &problem, fix);
    }
}

/// The feature code of one master, without what fontc 3.0.0 lets differ: positions, classes,
/// anchors, values, tables and other ways to write the same.
///
/// shortcut: finds only differences that always stop the merge, never one that might not.
/// Others (the order of lookups, what a class holds) are left for fontc to refuse.
#[derive(Default)]
struct Code {
    /// Features, lookups, scripts, languages and flags, each with how often it is there.
    structure: BTreeMap<String, usize>,
    /// The features that `aalt` names, in order.
    references: Vec<String>,
    /// `None` when a rule uses a class: the same rule can then be written in many ways.
    substitutions: Option<BTreeSet<String>>,
}

impl Code {
    /// `None` when the code includes files, which are not read here.
    fn read(code: &str) -> Option<Self> {
        let mut read = Self {
            substitutions: Some(BTreeSet::new()),
            ..Self::default()
        };
        let mut statement = String::new();
        let mut quoted = false;
        // In a `table` block, and then until the `;` after it.
        let (mut table, mut table_end) = (false, false);
        let mut chars = code.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    quoted = !quoted;
                    statement.push(c);
                }
                _ if quoted => statement.push(c),
                '#' => {
                    chars.by_ref().find(|c| *c == '\n');
                    statement.push(' ');
                }
                ';' | '{' | '}' => {
                    let words = std::mem::take(&mut statement);
                    if table {
                        (table, table_end) = (c != '}', c == '}');
                    } else if table_end {
                        table_end = false;
                    } else {
                        let words: Vec<&str> = words.split_whitespace().collect();
                        if words.first().is_some_and(|w| w.starts_with("include")) {
                            return None;
                        }
                        table = c == '{' && words.first() == Some(&"table");
                        if !table {
                            read.add(&words, c == '{');
                        }
                    }
                }
                _ => statement.push(c),
            }
        }
        Some(read)
    }

    fn add(&mut self, words: &[&str], block: bool) {
        let text = words.join(" ");
        let class = text.contains(['@', '[']);
        match words {
            [] => {}
            ["sub" | "substitute" | "rsub" | "reversesub", ..]
            | ["ignore", "sub" | "substitute", ..] => {
                if class {
                    self.substitutions = None;
                }
                if let Some(rules) = &mut self.substitutions {
                    rules.insert(
                        text.replace("substitute", "sub")
                            .replace("reversesub", "rsub"),
                    );
                }
            }
            [
                "pos" | "position" | "enum" | "enumerate" | "ignore" | "subtable",
                ..,
            ]
            | ["markClass" | "anchorDef" | "valueRecordDef", ..]
            | ["languagesystem", "DFLT", "dflt"]
            | ["script", "DFLT"]
            | ["language", "dflt"] => {}
            ["lookupflag", flag, ..] if class || flag.parse::<u16>().is_ok() => {}
            [first, ..] if first.starts_with('@') => {}
            ["feature", _] if !block => self.references.push(text),
            _ => *self.structure.entry(text).or_default() += 1,
        }
    }

    /// A statement that only one of the two has, or has in another place.
    fn difference<'a>(&'a self, other: &'a Self) -> Option<&'a String> {
        let (ours, theirs) = (&self.structure, &other.structure);
        let counted = |statement: &&String| ours.get(*statement) != theirs.get(*statement);
        let rules = match (&self.substitutions, &other.substitutions) {
            (Some(ours), Some(theirs)) => ours.symmetric_difference(theirs).next(),
            _ => None,
        };
        let (longer, shorter) = match self.references.len() > other.references.len() {
            true => (&self.references, &other.references),
            false => (&other.references, &self.references),
        };
        let mut references = longer.iter().enumerate();
        (ours.keys().chain(theirs.keys()).find(counted))
            .or(rules)
            .or_else(|| Some(references.find(|(i, r)| shorter.get(*i) != Some(*r))?.1))
    }
}
