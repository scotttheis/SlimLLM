use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::chat::ToolFunction;

fn store() -> (tempfile::TempDir, JsonChatStore) {
    let tmp = tempfile::tempdir().unwrap();
    // A folder that does not exist yet: save creates it, list treats it as empty.
    let store = JsonChatStore::new(tmp.path().join("chats"));
    (tmp, store)
}

fn chat_with_tools() -> Chat {
    let mut chat = Chat::new();
    chat.title = "Tools".into();
    chat.model = Some("chimera".into());
    chat.system_prompt = Some("Be brief.".into());
    chat.messages.push(ChatMessage::new("user", "add 2 and 3"));
    let mut call = ChatMessage::new("assistant", "");
    call.tool_calls.push(ToolCall {
        id: "c1".into(),
        kind: "function".into(),
        function: ToolFunction {
            name: "mock__add".into(),
            arguments: r#"{"a":2,"b":3}"#.into(),
        },
    });
    chat.messages.push(call);
    let mut result = ChatMessage::new("tool", "5");
    result.tool_call_id = Some("c1".into());
    chat.messages.push(result);
    chat.messages
        .push(ChatMessage::new("assistant", "It is 5."));
    chat
}

#[test]
fn save_and_load_round_trip_including_tool_calls() {
    let (_tmp, store) = store();
    assert!(store.list().unwrap().chats.is_empty());
    let mut chat = chat_with_tools();
    store.save(&mut chat).unwrap();
    assert_eq!(store.load(&chat.id).unwrap(), chat);

    // The file is plain, versioned OpenAI-style JSON (the export format).
    let path = store.dir.join(format!("{}.json", chat.id));
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(file["format_version"], 1);
    assert_eq!(file["messages"][1]["tool_calls"][0]["type"], "function");
    assert_eq!(file["messages"][2]["tool_call_id"], "c1");
    assert!(file["messages"][0].get("tool_calls").is_none());
    assert!(file["messages"][0]["time"].as_str().unwrap().ends_with('Z'));

    // Wire messages carry the tool fields but not the time.
    let wire = serde_json::to_value(chat.messages[1].to_wire()).unwrap();
    assert_eq!(wire["tool_calls"][0]["function"]["name"], "mock__add");
    assert!(wire.get("time").is_none());
    let user = serde_json::to_value(chat.messages[0].to_wire()).unwrap();
    assert_eq!(user, json!({"role": "user", "content": "add 2 and 3"}));
}

#[test]
fn list_is_newest_first_and_reports_broken_files() {
    let (_tmp, store) = store();
    let mut old = Chat::new();
    old.title = "old".into();
    store.save(&mut old).unwrap();
    let mut new = chat_with_tools();
    store.save(&mut new).unwrap();
    // Force distinct times without sleeping.
    let mut old = store.load(&old.id).unwrap();
    old.updated = "2000-01-01T00:00:00Z".into();
    fs::write(
        store.dir.join(format!("{}.json", old.id)),
        serde_json::to_string(&old).unwrap(),
    )
    .unwrap();
    fs::write(store.dir.join("broken.json"), "{not json").unwrap();
    fs::write(store.dir.join("notes.txt"), "ignored").unwrap();

    let list = store.list().unwrap();
    let titles: Vec<_> = list.chats.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["Tools", "old"]);
    assert_eq!(list.chats[0].message_count, 4);
    assert_eq!(list.problems.len(), 1);
    assert!(
        list.problems[0].contains("broken.json"),
        "{:?}",
        list.problems
    );
}

#[test]
fn save_replaces_atomically_and_delete_removes() {
    let (_tmp, store) = store();
    let mut chat = Chat::new();
    store.save(&mut chat).unwrap();
    chat.title = "renamed".into();
    store.save(&mut chat).unwrap();
    assert_eq!(store.load(&chat.id).unwrap().title, "renamed");
    let leftovers: Vec<_> = fs::read_dir(&store.dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(leftovers, [format!("{}.json", chat.id)]);

    store.delete(&chat.id).unwrap();
    assert!(store.list().unwrap().chats.is_empty());
    assert!(store.load(&chat.id).is_err());
}

#[test]
fn ids_cannot_escape_the_folder_and_newer_formats_are_refused() {
    let (_tmp, store) = store();
    for id in ["../x", "a/b", "", "a.b"] {
        assert!(store.load(id).is_err(), "{id}");
        assert!(store.delete(id).is_err(), "{id}");
    }
    let mut chat = Chat::new();
    chat.format_version = 99;
    store.save(&mut chat).unwrap();
    let error = store.load(&chat.id).unwrap_err().to_string();
    assert!(error.contains("format_version 99"), "{error}");
}

#[test]
fn new_ids_are_valid_and_distinct() {
    let a = Chat::new();
    let b = Chat::new();
    assert_ne!(a.id, b.id);
    assert_eq!(a.id.len(), "20261109-211500-a1b2c3".len());
    assert!(JsonChatStore::new(".").path(&a.id).is_ok());
}

#[test]
fn days_between_uses_the_local_calendar_day() {
    let at = |s: &str, hours: i8| {
        let date = time::Date::from_calendar_date(2026, time::Month::December, 4).unwrap();
        let clock = time::Time::from_hms(s.parse().unwrap(), 0, 0).unwrap();
        date.with_time(clock)
            .assume_offset(time::UtcOffset::from_hms(hours, 0, 0).unwrap())
    };
    // 20:00 local (UTC-5) on Dec 4: a stamp from 01:00 UTC Dec 5 is still "today".
    let now = at("20", -5);
    assert_eq!(days_between("2026-12-05T01:00:00Z", now), Some(0));
    assert_eq!(days_between("2026-12-04T03:00:00Z", now), Some(1));
    assert_eq!(days_between("2026-11-20T12:00:00Z", now), Some(14));
    assert_eq!(days_between("not a date", now), None);
    assert_eq!(days_between("2026-13-01T00:00:00Z", now), None);
}

#[test]
fn import_keeps_the_chats_own_dates() {
    let (_tmp, store) = store();
    let mut chat = Chat::new();
    chat.created = "2020-03-04T10:00:00Z".into();
    chat.updated = "2020-03-05T11:00:00Z".into();
    store.import(&mut chat).expect("import");
    let back = store.load(&chat.id).expect("load");
    assert_eq!(back.updated, "2020-03-05T11:00:00Z");
    assert_eq!(back.created, "2020-03-04T10:00:00Z");
    // No readable date: stamped now rather than left blank.
    let mut dateless = Chat::new();
    dateless.updated = "garbage".into();
    store.import(&mut dateless).expect("import");
    assert!(days_ago(&store.load(&dateless.id).expect("load").updated).is_some());
}

#[test]
fn a_second_list_follows_files_changed_and_removed_by_another_program() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JsonChatStore::new(tmp.path());
    let other = JsonChatStore::new(tmp.path());
    let mut chat = Chat::new();
    chat.title = "first".into();
    store.save(&mut chat).unwrap();
    assert_eq!(store.list().unwrap().chats[0].title, "first");

    chat.title = "renamed elsewhere".into();
    other.save(&mut chat).unwrap();
    assert_eq!(store.list().unwrap().chats[0].title, "renamed elsewhere");

    other.delete(&chat.id).unwrap();
    assert!(store.list().unwrap().chats.is_empty());
}
