//! Task 19.47: the Images tools (part f of the case table), called through MCP with the fake
//! picture engine of the eval fixture. Tools that need an existing picture conversation are
//! given a missing one and must answer with a readable error that names it.

mod eval;

use eval::calls::{call, everything, example, part, still_answers};
use eval::cases::Area;
use eval::server::start_with;

#[tokio::test]
async fn part_f_images_tools_answer_correctly() {
    let server = start_with(everything(false)).await;
    let mut problems = Vec::new();
    for case in part(Area::Images) {
        let reply = call(&server, case.tool, example(&case, &server)).await;
        let text = reply.text();
        let short: String = text.chars().take(300).collect();
        if let Some(want) = case.mock_error {
            if !(reply.failed() && text.contains(want)) {
                problems.push(format!(
                    "{}: expected an error with {want:?}: {short}",
                    case.tool
                ));
            }
            continue;
        }
        if reply.failed() {
            problems.push(format!("{}: failed: {short}", case.tool));
        }
        for want in case.expect {
            if !text.contains(want) {
                problems.push(format!("{}: no {want:?} in: {short}", case.tool));
            }
        }
    }
    // The table has one case per tool, so image_manage's second destructive action is here.
    let clear = serde_json::json!({"action": "clear_all", "confirm": true});
    let reply = call(&server, "image_manage", clear).await;
    if !(reply.failed() && reply.text().contains("Pick an Output folder first")) {
        problems.push(format!(
            "clear_all: no Output folder refusal: {}",
            reply.text()
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    still_answers(&server).await;
}
