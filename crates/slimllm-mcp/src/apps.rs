//! "Apps only when needed": instead of every tool of every `[[mcp]]` server, the model gets
//! four small tools (list the apps, find a tool, describe it, use it). An app's MCP server
//! starts when the model first asks for that app. Using a tool goes through the same
//! approval, allow/deny and per-chat switches as calling it directly (the project plan Rule 16).

use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

use crate::client::{McpManager, NAME_SEPARATOR, ServerStatus};

pub const LIST: &str = "apps__list";
pub const FIND: &str = "apps__find_tools";
pub const DESCRIBE: &str = "apps__describe_tool";
pub const USE: &str = "apps__use_tool";

/// Longest answer of the three looking-up tools, in characters.
const MAX_RESULT: usize = 12_000;
/// Longest description line in a list of tools.
const LINE_CHARS: usize = 160;

#[must_use]
pub fn handles(name: &str) -> bool {
    [LIST, FIND, DESCRIBE, USE].contains(&name)
}

/// The three tools that only look things up.
#[must_use]
pub fn is_lookup(name: &str) -> bool {
    [LIST, FIND, DESCRIBE].contains(&name)
}

/// The four tools; `apps` are the names of the configured, enabled servers.
#[must_use]
pub fn tools(apps: &[String]) -> Vec<(String, Tool)> {
    if apps.is_empty() {
        return Vec::new();
    }
    let names = apps.join(", ");
    let app = json!({"type": "string", "description": "The app's name", "enum": apps});
    let tool_name = json!({"type": "string", "description": "A tool name from apps__find_tools"});
    [
        tool(
            LIST,
            format!(
                "List the user's apps. They are: {names}. An app starts when you first use it."
            ),
            json!({}),
            &[],
        ),
        tool(
            FIND,
            format!(
                "Find the tools of one of the user's apps ({names}). Give words in `query` to \
                 narrow the list."
            ),
            json!({"app": app, "query": {"type": "string", "description": "Words to look for"}}),
            &["app"],
        ),
        tool(
            DESCRIBE,
            "Show what one app tool does and which arguments it takes. Do this before using it."
                .into(),
            json!({"app": app, "tool": tool_name}),
            &["app", "tool"],
        ),
        tool(
            USE,
            "Run one app tool.".into(),
            json!({"app": app, "tool": tool_name, "arguments": {
                "type": "object", "description": "The arguments apps__describe_tool listed"
            }}),
            &["app", "tool"],
        ),
    ]
    .into()
}

fn tool(name: &str, description: String, properties: Value, required: &[&str]) -> (String, Tool) {
    let mut schema = JsonObject::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), properties);
    schema.insert("required".into(), json!(required));
    (
        name.to_owned(),
        Tool::new(name.to_owned(), description, schema),
    )
}

fn text_arg<'a>(args: &'a JsonObject, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("'{key}' (text) is required"))
}

/// The real call behind `apps__use_tool`: `<app>__<tool>` and its arguments as JSON text.
pub fn target(args: &JsonObject) -> Result<(String, String), String> {
    let app = text_arg(args, "app")?;
    let tool = text_arg(args, "tool")?;
    // Models sometimes repeat the app in front of the tool name.
    let tool = tool
        .strip_prefix(app)
        .and_then(|rest| rest.strip_prefix(NAME_SEPARATOR))
        .unwrap_or(tool);
    let arguments = match args.get("arguments") {
        None | Some(Value::Null) => "{}".to_owned(),
        // Some models write the object as text.
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
    };
    Ok((format!("{app}{NAME_SEPARATOR}{tool}"), arguments))
}

/// Runs `apps__list`, `apps__find_tools` or `apps__describe_tool`.
pub async fn look_up(
    manager: &McpManager,
    name: &str,
    args: &JsonObject,
    off: impl Fn(&str) -> bool,
) -> Result<String, String> {
    if name == LIST {
        let lines: Vec<String> = manager
            .servers()
            .await
            .iter()
            .filter(|s| s.status != ServerStatus::Disabled)
            .map(|s| match &s.status {
                ServerStatus::Ready => format!("{}: running, {} tools", s.name, s.tools.len()),
                ServerStatus::Failed(why) => format!("{}: could not start ({why})", s.name),
                _ => format!("{}: ready to start", s.name),
            })
            .collect();
        return Ok(lines.join("\n"));
    }
    let app = text_arg(args, "app")?;
    manager.ensure_started(app).await?;
    let tools: Vec<Tool> = manager
        .servers()
        .await
        .into_iter()
        .find(|s| s.name == app)
        .map(|s| s.tools)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !off(&format!("{app}{NAME_SEPARATOR}{}", t.name)))
        .collect();
    if name == DESCRIBE {
        let wanted = text_arg(args, "tool")?;
        let tool = tools
            .iter()
            .find(|t| t.name == wanted)
            .ok_or_else(|| format!("{app} has no tool named '{wanted}'; try {FIND}"))?;
        return Ok(cut(&format!(
            "{}\n{}\nArguments (JSON schema): {}",
            tool.name,
            tool.description.as_deref().unwrap_or(""),
            Value::Object((*tool.input_schema).clone())
        )));
    }
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    Ok(list_tools(app, &tools, query))
}

/// The tools that match `query`, best first: names with a line of description, or names
/// only when that would be too long.
fn list_tools(app: &str, tools: &[Tool], query: &str) -> String {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut found: Vec<(usize, &Tool)> = tools
        .iter()
        .filter_map(|t| {
            let name = t.name.to_lowercase();
            let about = t.description.as_deref().unwrap_or("").to_lowercase();
            let score: usize = words
                .iter()
                .map(|w| usize::from(name.contains(w)) * 2 + usize::from(about.contains(w)))
                .sum();
            (words.is_empty() || score > 0).then_some((score, t))
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    if found.is_empty() {
        return format!(
            "No tool of {app} matches '{query}'. Call {FIND} without a query to see all {}.",
            tools.len()
        );
    }
    let long: Vec<String> = found
        .iter()
        .map(|(_, t)| {
            let line = t.description.as_deref().unwrap_or("").lines().next();
            let line: String = line.unwrap_or("").chars().take(LINE_CHARS).collect();
            format!("{}: {line}", t.name)
        })
        .collect();
    let long = long.join("\n");
    if long.chars().count() <= MAX_RESULT {
        return long;
    }
    let names: Vec<&str> = found.iter().map(|(_, t)| t.name.as_ref()).collect();
    cut(&format!(
        "{} tools. Names only; give a query for descriptions.\n{}",
        names.len(),
        names.join(", ")
    ))
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_RESULT) {
        Some((end, _)) => format!("{}\n[cut at {MAX_RESULT} characters]", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> JsonObject {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn four_tools_and_none_without_apps() {
        assert!(tools(&[]).is_empty());
        let names: Vec<String> = tools(&["draw".into()]).into_iter().map(|t| t.0).collect();
        assert_eq!(names, [LIST, FIND, DESCRIBE, USE]);
    }

    #[test]
    fn the_real_call_is_named_like_a_direct_one() {
        let args = object(json!({"app": "draw", "tool": "line", "arguments": {"x": 1}}));
        assert_eq!(
            target(&args).unwrap(),
            ("draw__line".to_owned(), r#"{"x":1}"#.to_owned())
        );
        let args = object(json!({"app": "draw", "tool": "draw__line", "arguments": "{}"}));
        assert_eq!(target(&args).unwrap().0, "draw__line");
        assert!(target(&object(json!({"tool": "line"}))).is_err());
    }

    #[test]
    fn a_query_narrows_the_list_and_long_lists_keep_names() {
        let described = |name: &str, about: &str| {
            let mut t = tool(name, about.into(), json!({}), &[]).1;
            t.name = name.to_owned().into();
            t
        };
        let small = [
            described("add_box", "Make a box"),
            described("save", "Save the file"),
        ];
        assert_eq!(list_tools("m", &small, "box"), "add_box: Make a box");
        assert!(list_tools("m", &small, "zebra").contains("No tool"));
        let many: Vec<Tool> = (0..200)
            .map(|i| described(&format!("tool_{i}"), &"long ".repeat(40)))
            .collect();
        let listed = list_tools("m", &many, "");
        assert!(listed.starts_with("200 tools. Names only"), "{listed}");
    }
}
