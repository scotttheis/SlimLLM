//! Task 14.1: contract checks that stay. Every tool `slimllm mcp` offers, in every on/off
//! combination of Audio, Voice and engine control, must have a case in
//! `tests/eval/cases.rs`, descriptions for itself and its parameters, a schema that accepts
//! the case's example, hints that match the case's effect (Rule 16), and a line in
//! docs/MCP.md and docs/MCP_COVERAGE.md. A new tool without a case fails here (Rule 17).

mod eval;

use std::path::PathBuf;

use eval::cases::cases;
use eval::checks::{check_catalog, check_docs, check_offered, check_table, check_tool};
use eval::server::{Switches, start};

fn docs(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn fail_on(problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{} contract problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[tokio::test]
async fn every_offered_tool_meets_the_contract_in_every_combination() {
    let table = cases();
    let mut problems = check_table(&table);
    for switches in Switches::all() {
        let server = start(switches).await;
        let tools = server.tools().await;
        let names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
        problems.extend(check_offered(switches, &names, &table));
        for tool in &tools {
            if let Some(case) = table.iter().find(|case| case.tool == tool.name) {
                problems.extend(check_tool(tool, case));
            }
        }
    }
    problems.sort();
    problems.dedup();
    fail_on(problems);
}

#[test]
fn every_tool_is_in_both_mcp_docs() {
    let table = cases();
    let mut problems = check_catalog("docs/MCP.md", &docs("MCP.md"), &table);
    problems.extend(check_docs(
        "docs/MCP_COVERAGE.md",
        &docs("MCP_COVERAGE.md"),
        &table,
    ));
    fail_on(problems);
}

#[tokio::test]
async fn the_table_covers_every_name_the_server_knows() {
    // ALL_TOOLS is what `enabled_tools` and grants are checked against; it must match too.
    let table = cases();
    let names: Vec<&str> = slimllm_mcp::server::ALL_TOOLS.to_vec();
    for case in &table {
        #[allow(clippy::match_like_matches_macro)] // cfg! is a constant only without features
        let in_build = match case.gate {
            eval::cases::Gate::Audio => cfg!(feature = "audio"),
            eval::cases::Gate::Voice => cfg!(feature = "voice"),
            _ => true,
        };
        assert_eq!(names.contains(&case.tool), in_build, "{}", case.tool);
    }
    for name in names {
        assert!(
            table.iter().any(|case| case.tool == name),
            "{name} has no case"
        );
    }
}

// The checks above must be able to fail (14.1 acceptance).

#[tokio::test]
async fn removing_one_case_is_caught() {
    let mut table = cases();
    let removed = table.remove(0);
    let server = start(Switches::everything()).await;
    let names: Vec<String> = server
        .tools()
        .await
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    let problems = check_offered(Switches::everything(), &names, &table);
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with(removed.tool) && p.contains("no entry")),
        "{problems:?}"
    );
}

#[test]
fn removing_one_tool_line_from_mcp_md_is_caught() {
    let table = cases();
    // `unload_model` is also mentioned in that row's notes and in the settings example;
    // only its place in the tool column counts.
    let text = docs("MCP.md").replacen(
        "`load_model`, `unload_model`, `start_engine`, `stop_engine`, `open_cli` (",
        "`load_model`, `start_engine`, `stop_engine`, `open_cli` (",
        1,
    );
    let problems = check_catalog("docs/MCP.md", &text, &table);
    assert_eq!(
        problems,
        ["unload_model: not listed in the docs/MCP.md tool table"]
    );
}

#[tokio::test]
async fn a_wrong_hint_or_a_rejected_example_is_caught() {
    let server = start(Switches::everything()).await;
    let tools = server.tools().await;
    let tool = tools.iter().find(|t| t.name == "delete_index").unwrap();
    let mut case = cases()
        .into_iter()
        .find(|c| c.tool == "delete_index")
        .unwrap();
    case.effect = eval::cases::Effect::Read;
    case.example = r#"{"name": 7}"#;
    let problems = check_tool(tool, &case);
    assert!(
        problems.iter().any(|p| p.contains("readOnlyHint")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("rejects its own example")),
        "{problems:?}"
    );
}
