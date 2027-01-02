//! The tools of an agent, made from the catalog: one [`ToolDef`] per AI-exposed command and
//! query, for the in-app agent and MCP clients alike, and the [`Playbook`] table with what each
//! kind of task may use and spend (implementation plan §6.3, §6.5).
//!
//! A tool's name is the wire id with `_` for the dot (`glyph.create` is `glyph_create`), because
//! clients allow only letters, digits, `_` and `-`. No wire id has a `_`, so the name maps back.
//!
//! # Strict tools
//!
//! Writes are sent with `strict: true`, queries are not. The fallback models (Claude 5.5) take at
//! most 20 strict tools and 16 parameters with a union type per request; later models take 256
//! strict tools. There are 21 writes, so the whole set fits only without the queries and one
//! write. A query's arguments are short, and a wrong one costs a retry; a write has the nested
//! payloads that are easy to get wrong. The write left out is `features.setCode`: two flat
//! fields, nearly all of it one free text, which a grammar does not make better. [`call_from`]
//! checks the arguments of every tool.

use serde::Serialize;
use serde_json::{Value, json};

use crate::registry::{self, Descriptor, Kind};
use crate::{Command, CommandError, CommandId, ErrorCode, Query, QueryId};

/// One tool, as a client lists it for a model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDef {
    /// Tool name, e.g. `glyph_create`.
    pub name: String,
    /// Wire id of the command or query, e.g. `glyph.create`.
    pub command: &'static str,
    /// What it does, with an example of its arguments.
    pub description: String,
    /// The strict JSON Schema of the arguments.
    pub input_schema: schemars::Schema,
    /// Side-effect class.
    pub kind: Kind,
    /// Can run in parallel with other calls.
    pub parallel_safe: bool,
    /// Sent to Claude with `strict: true` (see the module documentation).
    pub strict: bool,
}

/// What a tool call asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// A change.
    Command(Command),
    /// A read.
    Query(Query),
}

/// A kind of task for the in-app agent: what it may use and spend. Its prompt is in
/// `packages/ai/playbooks/`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playbook {
    /// Its name, e.g. `features`.
    pub name: &'static str,
    /// The tools it may call, sorted.
    pub tools: Vec<String>,
    /// OpenRouter ids of the models it may use: the main one, then its fallbacks.
    pub models: &'static [&'static str],
    /// Largest `max_tokens` of a request.
    pub max_tokens: u32,
    /// Most that one task may cost, in millionths of a US dollar.
    pub max_cost_micro_usd: u32,
}

const OPUS_FIRST: &[&str] = &[
    "anthropic/claude-opus-5.6",
    "anthropic/claude-opus-5.5",
    "anthropic/claude-sonnet-5.6",
];
const SONNET_FIRST: &[&str] = &[
    "anthropic/claude-sonnet-5.6",
    "anthropic/claude-sonnet-5.5",
    "anthropic/claude-opus-5.6",
];

/// The one write without `strict` (see the module documentation).
const NOT_STRICT: &str = "features.setCode";

/// Agents get the exposed entries except `export.build`, which writes outside the project.
fn offered(descriptor: &Descriptor) -> bool {
    descriptor.ai_exposed && descriptor.kind != Kind::E
}

/// Whether agents may call the command.
pub fn offers(command: CommandId) -> bool {
    offered(&registry::command(command))
}

fn tool_name(id: &str) -> String {
    id.replace('.', "_")
}

fn tool(descriptor: Descriptor, input_schema: schemars::Schema) -> ToolDef {
    // Cut from the text: a parsed value would sort the keys or not, as serde_json's features say.
    let example = descriptor.example.split_once("\"args\":");
    let example = example.and_then(|(_, args)| args.strip_suffix('}'));
    ToolDef {
        name: tool_name(descriptor.id),
        command: descriptor.id,
        description: format!(
            "{} Example arguments: {}",
            descriptor.description,
            example.unwrap_or_default()
        ),
        input_schema,
        kind: descriptor.kind,
        parallel_safe: descriptor.parallel_safe,
        strict: descriptor.kind != Kind::Q && descriptor.id != NOT_STRICT,
    }
}

/// Every tool, sorted by name, so that a prompt cache stays valid.
pub fn tools() -> Vec<ToolDef> {
    let commands = CommandId::ALL
        .iter()
        .map(|&id| (registry::command(id), id.schema()));
    let queries = QueryId::ALL
        .iter()
        .map(|&id| (registry::query(id), id.schema()));
    let mut tools: Vec<ToolDef> = commands
        .chain(queries)
        .filter(|(descriptor, _)| offered(descriptor))
        .map(|(descriptor, schema)| tool(descriptor, schema))
        .collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    tools
}

/// The command or query of a tool call. The error says what to change, for the model to read.
pub fn call_from(name: &str, args: Value) -> Result<Call, CommandError> {
    let invalid = |why: String| {
        CommandError::new(
            ErrorCode::InvalidField,
            format!("the arguments of {name} are not valid: {why}"),
        )
    };
    let is_tool = |d: Descriptor| offered(&d) && tool_name(d.id) == name;
    let command = CommandId::ALL
        .iter()
        .find(|&&id| is_tool(registry::command(id)));
    let query = QueryId::ALL
        .iter()
        .find(|&&id| is_tool(registry::query(id)));
    if command.is_none() && query.is_none() {
        return Err(CommandError::new(
            ErrorCode::UnknownTool,
            format!("there is no tool {name}; use one of the listed tools"),
        ));
    }
    // Serde would also take a list as the fields in order.
    if !args.is_object() {
        return Err(invalid("they must be a JSON object".to_owned()));
    }
    if let Some(id) = command {
        serde_json::from_value(json!({ "id": id.as_str(), "args": args })).map(Call::Command)
    } else {
        let id = query.map(|id| id.as_str());
        serde_json::from_value(json!({ "id": id, "args": args })).map(Call::Query)
    }
    .map_err(|e| invalid(e.to_string()))
}

/// Every playbook. The assistant has all tools.
pub fn playbooks() -> Vec<Playbook> {
    let playbook = |name, mut tools: Vec<String>, models| {
        tools.sort();
        Playbook {
            name,
            tools,
            models,
            max_tokens: 16_000,
            max_cost_micro_usd: 1_000_000,
        }
    };
    let named = |ids: &[&str]| ids.iter().map(|id| tool_name(id)).collect();
    vec![
        playbook(
            "assistant",
            tools().into_iter().map(|t| t.name).collect(),
            OPUS_FIRST,
        ),
        playbook(
            "features",
            named(&[
                "query.fontSummary",
                "query.listGlyphs",
                "query.getGlyph",
                "query.features",
                "features.setCode",
                "features.editCode",
                "shape.test",
                "qa.run",
            ]),
            OPUS_FIRST,
        ),
        playbook(
            "metadata",
            named(&[
                "query.fontSummary",
                "query.listGlyphs",
                "query.getGlyph",
                "font.setInfo",
                "font.setVerticalMetrics",
                "qa.run",
            ]),
            SONNET_FIRST,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn names() -> Vec<String> {
        tools().into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn every_exposed_entry_but_export_build_is_a_tool_and_its_name_maps_back() {
        let exposed: BTreeSet<&str> = CommandId::ALL
            .iter()
            .map(|&id| registry::command(id))
            .chain(QueryId::ALL.iter().map(|&id| registry::query(id)))
            .filter(|d| d.ai_exposed && d.id != "export.build")
            .map(|d| d.id)
            .collect();
        let tools = tools();

        assert_eq!(
            tools.iter().map(|t| t.command).collect::<BTreeSet<_>>(),
            exposed
        );
        assert_eq!(tools.len(), exposed.len());
        for tool in &tools {
            assert_eq!(tool.name.replace('_', "."), tool.command);
            assert!(tool.name.len() <= 64);
            assert!(
                tool.name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            );
        }
        assert!(tools.iter().all(|t| t.kind != Kind::E));
    }

    #[test]
    fn the_tools_are_sorted_and_have_unique_names() {
        let names = names();
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]), "{names:?}");
    }

    #[test]
    fn a_description_ends_with_arguments_that_the_tool_accepts() {
        for tool in tools() {
            let (text, example) = tool.description.split_once(" Example arguments: ").unwrap();
            assert!(!text.is_empty());
            let call = call_from(&tool.name, serde_json::from_str(example).unwrap()).unwrap();
            let id = match &call {
                Call::Command(command) => command.id().as_str(),
                Call::Query(query) => query.id().as_str(),
            };
            assert_eq!(id, tool.command);
            assert_eq!(matches!(call, Call::Query(_)), tool.kind == Kind::Q);
        }
    }

    #[test]
    fn a_name_that_is_no_tool_is_refused() {
        for name in [
            "glyph_paint",
            "",
            "glyph.create",
            "export_build",
            "doc_save",
            "query_diff",
            "glyph_movePoints",
        ] {
            let error = call_from(name, json!({})).unwrap_err();
            assert_eq!(error.code, ErrorCode::UnknownTool, "{name}");
        }
    }

    #[test]
    fn arguments_that_do_not_fit_are_refused_with_the_reason() {
        let refused = |args: Value| {
            let error = call_from("glyph_setWidth", args).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidField);
            error.message
        };
        let good = json!({ "id": 1, "layer": 0, "width": 500 });
        assert!(call_from("glyph_setWidth", good).is_ok());

        assert!(refused(json!({ "id": 1, "layer": 0 })).contains("width"));
        assert!(refused(json!({ "id": 1, "layer": 0, "width": 5, "x": 1 })).contains("`x`"));
        assert!(refused(json!({ "id": -1, "layer": 0, "width": 5 })).contains("-1"));
        assert!(refused(json!([1, 0, 500])).contains("object"));
        assert!(refused(Value::Null).contains("object"));
    }

    /// The keywords a strict tool schema may have: what our schemas use of the supported ones.
    const ALLOWED: &[&str] = &[
        "$schema",
        "additionalProperties",
        "anyOf",
        "const",
        "description",
        "enum",
        "items",
        "properties",
        "required",
        "title",
        "type",
    ];

    /// Checks `schema` and returns its parameters with a union type.
    fn unions(schema: &Value, at: &str) -> usize {
        let object = schema
            .as_object()
            .unwrap_or_else(|| panic!("{at}: {schema}"));
        for key in object.keys() {
            assert!(ALLOWED.contains(&key.as_str()), "{at}: {key}");
        }
        if object.contains_key("anyOf") {
            // The API refuses `anyOf` beside keywords that are not annotations.
            for key in ["type", "properties", "enum", "const", "items"] {
                assert!(!object.contains_key(key), "{at}: anyOf beside {key}");
            }
        }
        let mut count = usize::from(
            object.contains_key("anyOf") || object.get("type").is_some_and(Value::is_array),
        );
        if let Some(properties) = object.get("properties") {
            let properties = properties.as_object().unwrap();
            let required = object["required"].as_array().unwrap();
            assert_eq!(object["additionalProperties"], false, "{at}");
            assert_eq!(
                required.len(),
                properties.len(),
                "{at}: optional parameters"
            );
            count += properties.values().map(|p| unions(p, at)).sum::<usize>();
        }
        if let Some(items) = object.get("items") {
            count += unions(items, at);
        }
        for branch in object
            .get("anyOf")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            count += unions(branch, at);
        }
        count
    }

    /// Limits per request of Claude 5.5, read on 2027-01-02 from
    /// <https://platform.claude.com/docs/en/build-with-claude/structured-outputs/earlier-models>.
    #[test]
    fn every_schema_is_strict_and_every_playbook_fits_the_strict_limits() {
        let tools = tools();
        for tool in &tools {
            unions(tool.input_schema.as_value(), &tool.name);
        }
        for playbook in playbooks() {
            let strict: Vec<&ToolDef> = tools
                .iter()
                .filter(|t| t.strict && playbook.tools.contains(&t.name))
                .collect();
            let unions: usize = strict
                .iter()
                .map(|t| unions(t.input_schema.as_value(), &t.name))
                .sum();
            assert!(
                strict.len() <= 20,
                "{}: {} tools",
                playbook.name,
                strict.len()
            );
            assert!(unions <= 16, "{}: {unions} unions", playbook.name);
        }
    }

    #[test]
    fn a_playbook_names_only_tools_and_a_main_model_with_at_most_three_fallbacks() {
        let names = names();
        let playbooks = playbooks();
        assert_eq!(
            playbooks.iter().map(|p| p.name).collect::<Vec<_>>(),
            ["assistant", "features", "metadata"]
        );
        for playbook in &playbooks {
            assert!(
                playbook.tools.iter().all(|t| names.contains(t)),
                "{}",
                playbook.name
            );
            assert!(playbook.tools.windows(2).all(|pair| pair[0] < pair[1]));
            assert!((1..=4).contains(&playbook.models.len()));
        }
        assert_eq!(playbooks[0].tools, names);
    }
}
