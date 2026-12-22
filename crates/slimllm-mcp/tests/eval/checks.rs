//! The 14.1 contract rules as plain functions that return a list of problems, so the
//! contract test can run them on the live tool list and its self-tests can show that a
//! missing case or a missing docs line is caught.

use std::collections::BTreeSet;

use rmcp::model::Tool;
use serde_json::{Map, Value};

use super::cases::{Case, Effect, Gate};
use super::schema;
use super::server::Switches;

/// Whether a case's tool must be offered with these switches in this build.
pub fn offered(case: &Case, switches: Switches) -> bool {
    match case.gate {
        Gate::Always => true,
        Gate::EngineControl => switches.engine_control,
        Gate::Audio => cfg!(feature = "audio") && switches.audio,
        Gate::Voice => cfg!(feature = "voice") && switches.voice,
    }
}

/// The table itself: no tool twice, every example is JSON.
pub fn check_table(cases: &[Case]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    for case in cases {
        if !seen.insert(case.tool) {
            problems.push(format!("{}: listed twice in the case table", case.tool));
        }
        if serde_json::from_str::<Value>(case.example).is_err() {
            problems.push(format!("{}: example is not JSON", case.tool));
        }
    }
    problems
}

/// The offered tools are exactly the cases whose gate is open: a tool without a case, or a
/// case whose tool is missing (a stale case or a broken gate), is a problem.
pub fn check_offered(switches: Switches, names: &[String], cases: &[Case]) -> Vec<String> {
    let offered_names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let mut problems = Vec::new();
    for name in &offered_names {
        if !cases.iter().any(|case| case.tool == *name) {
            problems.push(format!(
                "{name}: offered ({switches:?}) but has no entry in tests/eval/cases.rs (Rule 17)"
            ));
        }
    }
    for case in cases.iter().filter(|case| offered(case, switches)) {
        if !offered_names.contains(case.tool) {
            problems.push(format!(
                "{}: has a case but is not offered ({switches:?})",
                case.tool
            ));
        }
    }
    for case in cases.iter().filter(|case| !offered(case, switches)) {
        if offered_names.contains(case.tool) {
            problems.push(format!(
                "{}: offered although its gate is closed ({switches:?})",
                case.tool
            ));
        }
    }
    problems
}

/// Descriptions, schema against the example, and hints against the case's effect.
pub fn check_tool(tool: &Tool, case: &Case) -> Vec<String> {
    let name = &tool.name;
    let mut problems = Vec::new();
    if tool
        .description
        .as_deref()
        .is_none_or(|d| d.trim().len() < 20)
    {
        problems.push(format!("{name}: missing or too short description"));
    }
    for missing in undescribed_parameters(&tool.input_schema) {
        problems.push(format!("{name}: parameter `{missing}` has no description"));
    }
    if let Err(error) = schema::validate(&case.example_json(), &tool.input_schema) {
        problems.push(format!("{name}: schema rejects its own example: {error}"));
    }
    let Some(hints) = &tool.annotations else {
        problems.push(format!("{name}: no annotations"));
        return problems;
    };
    if hints.title.as_deref().is_none_or(str::is_empty) {
        problems.push(format!("{name}: no title"));
    }
    let read_only = case.effect == Effect::Read;
    if hints.read_only_hint != Some(read_only) {
        problems.push(format!(
            "{name}: readOnlyHint is {:?}, the case says {:?}",
            hints.read_only_hint, case.effect
        ));
    }
    if !read_only {
        let destructive = case.effect == Effect::Destructive;
        if hints.destructive_hint != Some(destructive) {
            problems.push(format!(
                "{name}: destructiveHint is {:?}, the case says {:?} (unset means true)",
                hints.destructive_hint, case.effect
            ));
        }
    }
    if hints.idempotent_hint.unwrap_or(false) != case.idempotent {
        problems.push(format!(
            "{name}: idempotentHint is {:?}, the case says {}",
            hints.idempotent_hint, case.idempotent
        ));
    }
    if hints.open_world_hint != Some(case.open_world) {
        problems.push(format!(
            "{name}: openWorldHint is {:?}, the case says {} (unset means true)",
            hints.open_world_hint, case.open_world
        ));
    }
    problems
}

/// Every parameter, also inside `$defs` objects, needs a description.
fn undescribed_parameters(schema: &Map<String, Value>) -> Vec<String> {
    let mut missing = Vec::new();
    let mut scan = |prefix: &str, object: &Map<String, Value>| {
        if let Some(Value::Object(properties)) = object.get("properties") {
            for (name, field) in properties {
                let described = field
                    .get("description")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.trim().is_empty());
                if !described {
                    missing.push(format!("{prefix}{name}"));
                }
            }
        }
    };
    scan("", schema);
    for key in ["$defs", "definitions"] {
        if let Some(Value::Object(defs)) = schema.get(key) {
            for (def_name, def) in defs {
                if let Value::Object(def) = def {
                    scan(&format!("{def_name}."), def);
                }
            }
        }
    }
    missing
}

/// docs/MCP.md's catalog: every tool is listed in the tool column (the second cell) of a
/// row of the `### Tools` table, and every name listed there has a case. Mentions elsewhere
/// in the file do not count, so removing a tool from its row is caught.
pub fn check_catalog(doc: &str, text: &str, cases: &[Case]) -> Vec<String> {
    let mut listed = BTreeSet::new();
    let mut in_tools = false;
    for line in text.lines() {
        if line.starts_with("### ") {
            in_tools = line.trim() == "### Tools";
            continue;
        }
        if !in_tools || !line.starts_with('|') {
            continue;
        }
        if let Some(cell) = line.split('|').nth(2) {
            for (index, piece) in cell.split('`').enumerate() {
                let is_name =
                    !piece.is_empty() && piece.chars().all(|c| c.is_ascii_lowercase() || c == '_');
                if index % 2 == 1 && is_name {
                    listed.insert(piece.to_owned());
                }
            }
        }
    }
    let mut problems: Vec<String> = cases
        .iter()
        .filter(|case| !listed.contains(case.tool))
        .map(|case| format!("{}: not listed in the {doc} tool table", case.tool))
        .collect();
    for name in &listed {
        if !cases.iter().any(|case| case.tool == name.as_str()) {
            problems.push(format!(
                "{name}: listed in the {doc} tool table but has no case"
            ));
        }
    }
    problems
}

/// Every tool is named in a docs file as `` `tool` ``.
pub fn check_docs(doc: &str, text: &str, cases: &[Case]) -> Vec<String> {
    cases
        .iter()
        .filter(|case| !text.contains(&format!("`{}`", case.tool)))
        .map(|case| format!("{}: not named in {doc}", case.tool))
        .collect()
}
