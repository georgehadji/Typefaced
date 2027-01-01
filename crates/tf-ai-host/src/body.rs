//! Checks a POST body before it is forwarded: one JSON object, no duplicate keys, only
//! the top-level fields the webview client sends, an `anthropic/<model>` ID and at most three
//! fallback models in OpenRouter's shape, the client's `max_tokens` and `thinking` limits,
//! no server-side tools or MCP servers, and no
//! content `source` the API would fetch from elsewhere (only inline `base64`, `text` and
//! `content` sources; what a tool's schema or a tool call's input holds is data, not
//! content). The tests are in `policy.rs`, through `EgressPolicy::prepare`.

use std::collections::HashSet;

use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};

use crate::policy::PolicyError;

/// Content `source` types the API reads inline. Any other (`url`, `file`, …) makes the
/// API fetch something on the caller's behalf.
const INLINE_SOURCES: [&str; 3] = ["base64", "text", "content"];

/// The start of serde's `Error::unknown_field` text (serde 1.x), which
/// `deny_unknown_fields` raises after JSON escapes in the name are decoded. If the
/// wording ever changed, such bodies would be refused as `BadBody` instead.
const UNKNOWN_FIELD: &str = "unknown field";

/// Longest string kept by the walk; every `type` value is far shorter.
const MAX_TYPE_BYTES: usize = 64;

/// Most fallback models OpenRouter takes on `/api/v1/messages`.
const MAX_FALLBACKS: usize = 3;

/// Longest model ID accepted; real ones are about 40 bytes.
const MAX_MODEL_BYTES: usize = 100;

/// The only model vendor the client routes to (`packages/ai` `ROUTES`): Claude models.
/// Any other vendor, and OpenRouter's own routers, are refused (cost and data control).
const ALLOWED_VENDOR: &str = "anthropic";

/// The client's `max_tokens`; a larger value could only raise the cost.
const MAX_OUTPUT_TOKENS: u32 = 64_000;

/// Refuses bodies that ask for server-side tools, MCP servers or content the API would
/// fetch from elsewhere, bodies with a top-level field the client does not send, bodies
/// without an allowed model, and bodies that are not one JSON object without duplicate
/// keys. Returns the requested model, for the usage ledger.
pub(crate) fn check_body(body: Option<&str>) -> Result<String, PolicyError> {
    let body = body.ok_or(PolicyError::BadBody)?;
    // serde would also read a JSON array into a struct, by position.
    if !body.trim_start().starts_with('{') {
        return Err(PolicyError::BadBody);
    }
    if walk(body).map_err(|_| PolicyError::BadBody)?.fetches {
        return Err(PolicyError::FetchedSource);
    }
    let fields: BodyFields = serde_json::from_str(body).map_err(|error| {
        if error.to_string().starts_with(UNKNOWN_FIELD) {
            PolicyError::BodyField
        } else {
            PolicyError::BadBody
        }
    })?;
    let model = fields
        .model
        .0
        .filter(|m| model_allowed(m))
        .ok_or(PolicyError::Model)?;
    let fallbacks = fields.fallbacks.0.unwrap_or_default();
    if fallbacks.len() > MAX_FALLBACKS || !fallbacks.iter().all(|f| model_allowed(&f.model)) {
        return Err(PolicyError::Model);
    }
    // The client sends adaptive thinking only; a fixed budget could raise the cost.
    let thinking_allowed = fields
        .thinking
        .0
        .is_none_or(|t| t == serde_json::json!({ "type": "adaptive" }));
    if fields.max_tokens.0.is_some_and(|m| m > MAX_OUTPUT_TOKENS) || !thinking_allowed {
        return Err(PolicyError::Setting);
    }
    let server_tool = fields
        .tools
        .iter()
        .flatten()
        .any(|tool| match &tool.kind.0 {
            None => false,
            Some(kind) => kind.as_str() != Some("custom"),
        });
    if fields.mcp_servers.0.is_some() || server_tool {
        return Err(PolicyError::ServerTools);
    }
    Ok(model)
}

/// One OpenRouter model ID `anthropic/<model>`, the model part in lower case. No
/// `:variant` suffix: variants switch on OpenRouter features the policy refuses
/// elsewhere (`:online` is the web plugin; `:nitro`, `:floor` and `:free` pick
/// providers). Other vendors and OpenRouter's routers (`openrouter/...`) are refused.
fn model_allowed(id: &str) -> bool {
    id.len() <= MAX_MODEL_BYTES
        && id.split_once('/').is_some_and(|(vendor, model)| {
            vendor == ALLOWED_VENDOR
                && model
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && model
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        })
}

/// Walks the whole body, from [`Place::Body`] down.
fn walk(body: &str) -> serde_json::Result<Walk> {
    let mut json = serde_json::Deserializer::from_str(body);
    let walk = Place::Body.deserialize(&mut json)?;
    json.end()?;
    Ok(walk)
}

/// Where a value sits in the body: the way to the two members that hold data of the
/// client's own tools, a tool's `input_schema` and a tool call's `input`. Every other
/// value is `Other`, and so is all that is inside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The body itself.
    Body,
    /// The body's `tools`.
    Tools,
    /// An entry of the body's `tools`.
    Tool,
    /// The body's `messages`.
    Messages,
    /// An entry of the body's `messages`.
    Message,
    /// The `content` of a message.
    Content,
    /// An entry of a message's `content`.
    Block,
    /// Anywhere else.
    Other,
}

impl Place {
    /// The place of the member `key` of an object here.
    fn member(self, key: &str) -> Self {
        match (self, key) {
            (Self::Body, "tools") => Self::Tools,
            (Self::Body, "messages") => Self::Messages,
            (Self::Message, "content") => Self::Content,
            _ => Self::Other,
        }
    }

    /// The place of an entry of an array here.
    fn entry(self) -> Self {
        match self {
            Self::Tools => Self::Tool,
            Self::Messages => Self::Message,
            Self::Content => Self::Block,
            _ => Self::Other,
        }
    }
}

/// What the walk keeps of a JSON value, for the object or array around it: the value if it
/// is a short string, whether it is an object, an object's `type` if that is a string,
/// and whether the API would fetch a source that the value holds.
#[derive(Default)]
struct Walk {
    /// The value is a string, of any length.
    text: bool,
    string: Option<String>,
    object: bool,
    kind: Option<String>,
    /// Somewhere inside is an object whose `source` is not inline. Only the object
    /// around it knows whether that is content or a tool's data, so it is passed up.
    fetches: bool,
}

impl Walk {
    /// Whether the API would read this value, as a `source`, without fetching anything.
    /// A string (a citation's) is never fetched; an object must be of an inline type; any
    /// other value (array, number, null) is not accepted.
    fn inline_source(&self) -> bool {
        let kind = self.kind.as_deref().unwrap_or_default();
        self.text || (self.object && INLINE_SOURCES.contains(&kind))
    }
}

/// Walks any JSON value. Duplicate keys are an error in every object, because the API
/// might read a different copy.
impl<'de> DeserializeSeed<'de> for Place {
    type Value = Walk;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Walk, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Place {
    type Value = Walk;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Walk, A::Error> {
        let mut keys = HashSet::new();
        let mut kind = None;
        let mut fetches = false;
        let mut input_fetches = false;
        // Keys arrive with JSON escapes decoded.
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(self.member(&key))?;
            let fetched = value.fetches || (key == "source" && !value.inline_source());
            match (self, key.as_str()) {
                // The schema of a client tool: server tools are refused by their `type`.
                (Self::Tool, "input_schema") => {}
                // Decided below: the block's `type` may come after its `input`.
                (Self::Block, "input") => input_fetches = fetched,
                _ => fetches |= fetched,
            }
            if key == "type" {
                kind = value.string;
            }
            if !keys.insert(key) {
                return Err(A::Error::custom("duplicate key"));
            }
        }
        // The input of a client tool's call; any other block's `input` is content.
        let tool_call = kind.as_deref() == Some("tool_use");
        Ok(Walk {
            object: true,
            kind,
            fetches: fetches || (input_fetches && !tool_call),
            ..Walk::default()
        })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Walk, A::Error> {
        let mut fetches = false;
        while let Some(entry) = seq.next_element_seed(self.entry())? {
            fetches |= entry.fetches;
        }
        Ok(Walk {
            fetches,
            ..Walk::default()
        })
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Walk, E> {
        // Only short strings can be a `type`; long ones (base64 data) are not copied.
        Ok(Walk {
            text: true,
            string: (v.len() <= MAX_TYPE_BYTES).then(|| v.to_owned()),
            ..Walk::default()
        })
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Walk, E> {
        Ok(Walk::default())
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Walk, E> {
        Ok(Walk::default())
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Walk, E> {
        Ok(Walk::default())
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Walk, E> {
        Ok(Walk::default())
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Walk, E> {
        Ok(Walk::default())
    }
}

/// The top-level fields of a messages body. Only the fields the webview client sends
/// (`packages/ai`) are allowed; any other is refused (`deny_unknown_fields`).
/// `mcp_servers` is listed only to be refused as a server feature; OpenRouter's own
/// extensions (`plugins`, `provider`, `models`, `route`, …) are not listed, so they are
/// refused like any other unknown field. Field matching sees
/// JSON escapes decoded, and a duplicate field is an error, so the API cannot read a
/// different copy than this check did.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "most fields exist only to be allowed; never read")]
struct BodyFields {
    #[serde(default)]
    mcp_servers: Present,
    #[serde(default)]
    tools: Option<Vec<ToolFields>>,
    #[serde(default)]
    model: Present<String>,
    #[serde(default)]
    max_tokens: Present<u32>,
    #[serde(default)]
    messages: Present,
    #[serde(default)]
    system: Present,
    #[serde(default)]
    thinking: Present<serde_json::Value>,
    #[serde(default)]
    output_config: Present,
    #[serde(default)]
    stream: Present,
    /// OpenRouter's fallback list (checked in `check_body`).
    #[serde(default)]
    fallbacks: Present<Vec<Fallback>>,
}

/// One OpenRouter fallback. Only `model`: per-attempt overrides could change the tools.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fallback {
    model: String,
}

#[derive(Deserialize)]
struct ToolFields {
    /// Absent for client tools; `"custom"` is the explicit client-tool type.
    #[serde(rename = "type", default)]
    kind: Present<serde_json::Value>,
}

/// Whether a field was present (with any value, `null` included), and its value.
#[derive(Default)]
struct Present<T = serde::de::IgnoredAny>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Present<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}
