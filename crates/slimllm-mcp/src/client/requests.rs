//! Requests from MCP servers to SlimLLM (task 6.10): sampling (a server asks the local model
//! for a completion), elicitation (a server asks the user for input) and roots (the folders
//! the user listed). Sampling and elicitation always go through the front end, which shows
//! them to the user; without a front end (`slimllm chat`) they are refused.

use serde_json::{Map, Value};
use slimllm_core::client::ClientSettings;
use tokio::sync::{mpsc, oneshot};

/// What the front end must answer.
#[derive(Debug)]
pub enum ServerRequest {
    Sampling {
        server: String,
        request: SamplingRequest,
        respond: oneshot::Sender<SamplingAnswer>,
    },
    Elicitation {
        server: String,
        form: ElicitForm,
        respond: oneshot::Sender<ElicitAnswer>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SamplingRequest {
    pub system: Option<String>,
    /// (role, text); non-text content is a short note.
    pub messages: Vec<(String, String)>,
    pub max_tokens: u32,
    /// The server's model name hints, best first.
    pub hints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SamplingAnswer {
    /// Answer with this model (`None`: the server's hints or the default model).
    Approve {
        model: Option<String>,
    },
    Deny,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElicitForm {
    pub message: String,
    pub fields: Vec<ElicitField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElicitField {
    pub name: String,
    pub title: Option<String>,
    pub kind: FieldKind,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Integer,
    Boolean,
    /// One of these values.
    Choice(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ElicitAnswer {
    Accept(Map<String, Value>),
    Decline,
    Cancel,
}

/// How the client side reaches the user and the local model.
#[derive(Clone, Debug, Default)]
pub struct ClientHooks {
    /// Where sampling and elicitation requests go; `None` refuses them.
    pub requests: Option<mpsc::UnboundedSender<ServerRequest>>,
    /// The engine that answers sampling requests.
    pub chat: Option<ClientSettings>,
}

/// Reads an elicitation `requestedSchema` (an object of primitive properties).
pub fn parse_form(message: String, schema: &Value) -> ElicitForm {
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let fields = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, property)| {
            let options: Vec<String> = property["enum"]
                .as_array()
                .or_else(|| property["oneOf"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|o| {
                    o.as_str()
                        .or_else(|| o["const"].as_str())
                        .map(str::to_owned)
                })
                .collect();
            let kind = if options.is_empty() {
                match property["type"].as_str() {
                    Some("number") => FieldKind::Number,
                    Some("integer") => FieldKind::Integer,
                    Some("boolean") => FieldKind::Boolean,
                    _ => FieldKind::Text,
                }
            } else {
                FieldKind::Choice(options)
            };
            ElicitField {
                name: name.clone(),
                title: property["title"].as_str().map(str::to_owned),
                kind,
                required: required.contains(&name.as_str()),
            }
        })
        .collect();
    ElicitForm { message, fields }
}

/// Turns typed form text into JSON values; empty optional fields are left out.
pub fn form_values(form: &ElicitForm, texts: &[String]) -> Result<Map<String, Value>, String> {
    let mut values = Map::new();
    for (field, text) in form.fields.iter().zip(texts) {
        let text = text.trim();
        if text.is_empty() {
            if field.required {
                return Err(format!("'{}' is required.", field.name));
            }
            continue;
        }
        let bad = |what: &str| format!("'{}': '{text}' is not {what}.", field.name);
        let value = match &field.kind {
            FieldKind::Text => Value::String(text.to_owned()),
            FieldKind::Number => text
                .parse::<f64>()
                .map(Value::from)
                .map_err(|_| bad("a number"))?,
            FieldKind::Integer => text
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| bad("a whole number"))?,
            FieldKind::Boolean => match text.to_ascii_lowercase().as_str() {
                "y" | "yes" | "true" => Value::Bool(true),
                "n" | "no" | "false" => Value::Bool(false),
                _ => return Err(bad("yes or no")),
            },
            FieldKind::Choice(options) => {
                if !options.iter().any(|o| o == text) {
                    return Err(format!(
                        "'{}' must be one of: {}.",
                        field.name,
                        options.join(", ")
                    ));
                }
                Value::String(text.to_owned())
            }
        };
        values.insert(field.name.clone(), value);
    }
    Ok(values)
}

/// The first local model whose id contains a hint (case-insensitive).
#[must_use]
pub fn model_for_hints(hints: &[String], local: &[String]) -> Option<String> {
    hints.iter().find_map(|hint| {
        let hint = hint.to_ascii_lowercase();
        local
            .iter()
            .find(|id| id.to_ascii_lowercase().contains(&hint))
            .cloned()
    })
}

/// `file:///` URI of a folder, with `\` turned into `/` and unsafe bytes encoded.
#[must_use]
pub fn file_uri(path: &std::path::Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    let encoded: String = text
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    let slash = if encoded.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{encoded}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn forms_parse_and_validate() {
        let schema = json!({"type": "object", "required": ["name"], "properties": {
            "name": {"type": "string", "title": "Name"},
            "age": {"type": "integer"},
            "ok": {"type": "boolean"},
            "color": {"type": "string", "enum": ["red", "blue"]}}});
        let form = parse_form("Who?".into(), &schema);
        assert_eq!(form.fields.len(), 4);
        let texts = |v: [&str; 4]| v.map(str::to_owned).to_vec();
        // Fields come in key order: age, color, name, ok.
        let values = form_values(&form, &texts(["42", "red", "Ada", "yes"])).unwrap();
        assert_eq!(
            Value::Object(values),
            json!({"age": 42, "color": "red", "name": "Ada", "ok": true})
        );
        assert!(
            form_values(&form, &texts(["", "", "", ""]))
                .unwrap_err()
                .contains("'name' is required")
        );
        assert!(
            form_values(&form, &texts(["x", "", "Ada", ""]))
                .unwrap_err()
                .contains("whole number")
        );
        assert!(
            form_values(&form, &texts(["", "green", "Ada", ""]))
                .unwrap_err()
                .contains("red, blue")
        );
    }

    #[test]
    fn hints_and_uris() {
        let local = ["Qwen3-Coder-30B".to_owned(), "mock-model-2".to_owned()];
        assert_eq!(
            model_for_hints(&["claude".into(), "MODEL-2".into()], &local).as_deref(),
            Some("mock-model-2")
        );
        assert_eq!(model_for_hints(&["gpt".into()], &local), None);
        assert_eq!(
            file_uri(std::path::Path::new(r"E:\My Data")),
            "file:///E:/My%20Data"
        );
        assert_eq!(
            file_uri(std::path::Path::new("/home/me")),
            "file:///home/me"
        );
    }
}
