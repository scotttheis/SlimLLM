use std::collections::BTreeMap;

use slimllm_core::window::{PopupReply, Request, StopWhat, read_state};

use super::WindowLink;
use crate::view::tests::state;

#[test]
fn the_window_tells_what_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = state();
    let mut link = WindowLink::default();
    link.publish(&state, dir.path());
    let seen = read_state(dir.path()).unwrap();
    assert_eq!((seen.tab.as_str(), seen.answering), ("chat", false));
    assert!(seen.popup.is_none());
    state.streaming = Some(1);
    link.publish(&state, dir.path());
    assert!(read_state(dir.path()).unwrap().answering);
}

#[test]
fn an_answer_for_a_popup_that_is_gone_does_nothing() {
    let mut state = state();
    let actions = state.apply_window_request(Request::Popup {
        id: 7,
        reply: PopupReply::Answer,
        values: BTreeMap::new(),
    });
    assert!(actions.is_empty());
    let actions = state.apply_window_request(Request::Stop {
        what: StopWhat::Answer,
    });
    assert!(actions.is_empty(), "nothing is being answered");
}

/// Every button and switch label in the window's source must be in docs/MCP_COVERAGE.md,
/// so a new one cannot arrive without saying how MCP reaches it.
#[test]
fn every_button_has_a_line_in_the_mcp_coverage_list() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let doc = std::fs::read_to_string(source.join("../../../docs/MCP_COVERAGE.md")).unwrap();
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name.starts_with("shot") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // Test modules at the end of a file make buttons of their own.
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        for label in labels(text) {
            if !doc.contains(&format!("`{label}`")) {
                missing.push(format!("{name}: `{label}`"));
            }
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "add these to the button list in docs/MCP_COVERAGE.md:\n{}",
        missing.join("\n")
    );
}

/// The literal text of each control: the first string shortly after a widget call.
fn labels(source: &str) -> Vec<String> {
    const CALLS: [&str; 10] = [
        "Button::new(",
        ".button(",
        ".small_button(",
        "Toggle::new(",
        ".selectable_label(",
        ".link(",
        ".checkbox(",
        "wide_button(",
        "item(ui,",
        "Kind::",
    ];
    let mut found = Vec::new();
    for call in CALLS {
        for (at, _) in source.match_indices(call) {
            let label = if call == "Kind::" {
                // ("Label", Kind::Primary)
                let before = source[..at].trim_end().trim_end_matches(',').trim_end();
                before
                    .strip_suffix('"')
                    .and_then(|b| b.rsplit_once('"'))
                    .map(|(_, label)| label.to_owned())
            } else {
                let rest = &source[at + call.len()..];
                let end = rest.find([';', '{']).unwrap_or(rest.len());
                rest[..end]
                    .split_once('"')
                    .and_then(|(_, rest)| rest.split_once('"'))
                    .map(|(label, _)| label.to_owned())
            };
            if let Some(label) = label.filter(|l| l.chars().any(char::is_alphabetic)) {
                found.push(label);
            }
        }
    }
    found
}
