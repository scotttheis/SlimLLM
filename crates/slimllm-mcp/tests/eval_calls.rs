//! Task 14.2: every tool, good and bad input, table-driven from `tests/eval/cases.rs`.
//! Every call has a time limit (no hang), the server must keep answering afterwards (no
//! crash), and no reply may contain the planted secrets (`eval::server::SECRETS`).
//! The sweeps here cover ALL tools; part (a) is the Engine area. Part (b) is in
//! `eval_chat.rs`; the shared calling code is `eval/calls.rs`.

mod eval;

use serde_json::{Map, Value, json};

use eval::calls::{call, everything, example, good_input, part, still_answers};
use eval::cases::{Area, Need, cases};
use eval::server::{Options, Switches, start_with};
/// A value of a type the schema does not allow for this property, or None for "anything".
fn wrong_type(property: &Value) -> Option<Value> {
    let types: Vec<&str> = match property.get("type") {
        Some(Value::String(one)) => vec![one.as_str()],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ if property.get("$ref").is_some() || property.get("anyOf").is_some() => vec!["object"],
        _ => return None,
    };
    let candidates = [
        json!("not the right type"),
        json!(12345),
        json!([1, 2]),
        json!({"x": 1}),
        json!(true),
    ];
    candidates.into_iter().find(|value| {
        let kind = match value {
            Value::String(_) => "string",
            Value::Number(_) => "integer",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
            _ => "boolean",
        };
        !types.contains(&kind) && !(kind == "integer" && types.contains(&"number"))
    })
}

fn properties(tool: &rmcp::model::Tool) -> (Map<String, Value>, Vec<String>) {
    let schema = &tool.input_schema;
    let props = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    (props, required)
}

/// Missing and wrong-type input is refused for every tool, before it does anything; the
/// server keeps answering and never returns a secret. Runs with the engine down, so even a
/// tool that wrongly accepted the input could not reach anything.
#[tokio::test]
async fn bad_input_is_refused_for_every_tool() {
    let server = start_with(everything(false)).await;
    let table = cases();
    let tools = server.tools().await;
    let mut checked = 0;
    for tool in &tools {
        let case = table.iter().find(|c| c.tool == tool.name).unwrap();
        let (props, required) = properties(tool);
        if required.is_empty() {
            continue;
        }
        let reply = call(&server, &tool.name, json!({})).await;
        assert!(
            reply.failed(),
            "{}: accepted no input: {}",
            tool.name,
            reply.text()
        );
        for name in &required {
            let Some(bad) = wrong_type(&props[name]) else {
                continue;
            };
            let mut args = example(case, &server);
            args[name.as_str()] = bad;
            let reply = call(&server, &tool.name, args).await;
            assert!(
                reply.failed(),
                "{}: accepted a wrong type for `{name}`: {}",
                tool.name,
                reply.text()
            );
            checked += 1;
        }
    }
    // Without the Audio feature there are fewer tools.
    let least = if cfg!(feature = "audio") { 60 } else { 40 };
    assert!(checked > least, "only {checked} wrong-type checks ran");
    still_answers(&server).await;
}

/// Numbers far out of range are refused or clamped, never a hang or crash. Tools that
/// reach the Internet are left out (open world; 14.3/14.4 cover them).
#[tokio::test]
async fn out_of_range_numbers_are_refused_or_clamped() {
    let server = start_with(everything(false)).await;
    let table = cases();
    for tool in server.tools().await {
        let case = table.iter().find(|c| c.tool == tool.name).unwrap();
        if case.open_world {
            continue;
        }
        let (props, _) = properties(&tool);
        for (name, prop) in &props {
            let is_int = match prop.get("type") {
                Some(Value::String(t)) => t == "integer",
                Some(Value::Array(t)) => t.iter().any(|t| t == "integer"),
                _ => false,
            };
            if !is_int {
                continue;
            }
            for value in [json!(-1), json!(4_294_967_296_u64)] {
                let mut args = example(case, &server);
                args[name.as_str()] = value.clone();
                // Either answer is fine; what matters is an answer in time without a secret.
                let _ = call(&server, &tool.name, args).await;
            }
        }
    }
    still_answers(&server).await;
}

/// Part (a): each Engine-area tool with its example against the mock engine: the result
/// holds what the case says, or (for tools that start the real program) the expected error.
#[tokio::test]
async fn part_a_engine_tools_answer_correctly() {
    let server = start_with(everything(true)).await;
    let problems = good_input(&server, Area::Engine).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    still_answers(&server).await;
}

/// Part (a) with the engine down: tools that need it fail with a readable error, in time.
#[tokio::test]
async fn part_a_engine_tools_with_the_engine_down() {
    let server = start_with(everything(false)).await;
    for case in part(Area::Engine) {
        if !case.needs.contains(&Need::Engine) {
            continue;
        }
        let reply = call(&server, case.tool, example(&case, &server)).await;
        assert!(reply.failed(), "{}: worked without an engine", case.tool);
        assert!(
            !reply.text().trim().is_empty(),
            "{}: failed without saying why",
            case.tool
        );
    }
    still_answers(&server).await;
}

/// Disabled features: with every switch off, each gated tool (engine control, Audio, Voice)
/// is refused quickly instead of running.
#[tokio::test]
async fn gated_tools_are_refused_when_their_switch_is_off() {
    let off = Options {
        switches: Switches {
            audio: false,
            voice: false,
            engine_control: false,
        },
        engine: true,
    };
    let server = start_with(off).await;
    let mut refused = 0;
    for case in cases() {
        if case.gate == eval::cases::Gate::Always {
            continue;
        }
        let reply = call(&server, case.tool, example(&case, &server)).await;
        assert!(reply.failed(), "{}: ran while switched off", case.tool);
        refused += 1;
    }
    assert!(refused > 50, "only {refused} gated tools were tried");
    still_answers(&server).await;
}

/// Nothing found: a model the engine does not list is a readable error, not a hang.
#[tokio::test]
async fn part_a_unknown_model_is_reported() {
    let server = start_with(everything(true)).await;
    for tool in ["load_model", "unload_model"] {
        let reply = call(&server, tool, json!({"model": "no-such-model"})).await;
        assert!(reply.failed(), "{tool} accepted an unknown model");
        assert!(
            reply.text().contains("no-such-model"),
            "{tool}: the error does not name the model: {}",
            reply.text()
        );
    }
}

/// Found in 14.4: unloading a model that is not loaded (the router had already pushed it out
/// for another model) was an error, although `unload_model` claims to be idempotent. The real
/// router answers 400 "model is not running"; the mock now does too. Unknown models still fail.
#[tokio::test]
async fn unload_model_twice_is_not_an_error() {
    let server = start_with(everything(true)).await;
    let model = mock_engine::MOCK_MODEL_2_ID;
    for round in 1..=2 {
        let reply = call(&server, "unload_model", json!({"model": model})).await;
        assert!(!reply.failed(), "unload {round}: {}", reply.text());
    }
    let reply = call(&server, "unload_model", json!({"model": "no-such-model"})).await;
    assert!(
        reply.failed() && reply.text().contains("no-such-model"),
        "{}",
        reply.text()
    );
    still_answers(&server).await;
}
