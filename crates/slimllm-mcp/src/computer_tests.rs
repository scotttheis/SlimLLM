use serde_json::{Value, json};

use super::*;

async fn call(tools: &ComputerTools, name: &str, args: Value) -> Result<String, String> {
    let Value::Object(args) = args else {
        panic!("arguments must be an object");
    };
    tools.call(name, &args).await
}

#[tokio::test]
async fn writes_edits_reads_and_lists_in_the_starting_folder() {
    let dir = tempfile::tempdir().unwrap();
    let tools = ComputerTools::new(dir.path());
    let args = json!({"path": "sub/a.txt", "content": "one\r\ntwo\r\n"});
    call(&tools, WRITE, args).await.unwrap();
    let args = json!({"path": "sub/a.txt", "old_text": "one\ntwo", "new_text": "1\n2"});
    call(&tools, EDIT, args).await.unwrap();
    let on_disk = std::fs::read_to_string(dir.path().join("sub/a.txt")).unwrap();
    assert_eq!(on_disk, "1\r\n2\r\n");
    let args = json!({"path": "sub/a.txt", "start_line": 2});
    assert_eq!(call(&tools, READ, args).await.unwrap(), "2\n");
    assert_eq!(
        call(&tools, LIST, json!({"path": "."})).await.unwrap(),
        "sub/"
    );
}

#[tokio::test]
async fn an_edit_that_is_not_unique_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "x x").unwrap();
    let tools = ComputerTools::new(dir.path());
    let args = json!({"path": "a.txt", "old_text": "x", "new_text": "y"});
    let error = call(&tools, EDIT, args).await.unwrap_err();
    assert!(error.contains("2 times"), "{error}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "x x"
    );
}

#[tokio::test]
async fn runs_a_command_in_the_starting_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("marker.txt"), "").unwrap();
    let tools = ComputerTools::new(dir.path());
    let out = call(&tools, RUN, json!({"command": "ls"})).await.unwrap();
    assert!(out.starts_with("exit code 0"), "{out}");
    assert!(out.contains("marker.txt"), "{out}");
}

#[tokio::test]
async fn a_slow_command_times_out() {
    let tools = ComputerTools::new(std::env::temp_dir());
    let command = if cfg!(windows) {
        "Start-Sleep 30"
    } else {
        "sleep 30"
    };
    let args = json!({"command": command, "timeout_secs": 1});
    let error = call(&tools, RUN, args).await.unwrap_err();
    assert!(error.contains("longer than 1 s"), "{error}");
}

#[tokio::test]
async fn long_results_are_cut_and_can_be_continued() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("big.txt"), "abcdefghi\n".repeat(3000)).unwrap();
    let tools = ComputerTools::new(dir.path());
    let out = call(&tools, READ, json!({"path": "big.txt"}))
        .await
        .unwrap();
    assert!(
        out.contains("continue with start_line = 1201"),
        "{}",
        out.len()
    );
}

#[test]
fn every_offered_tool_is_handled() {
    let tools = ComputerTools::tools();
    assert_eq!(tools.len(), 5);
    assert!(tools.iter().all(|(name, _)| ComputerTools::handles(name)));
}
