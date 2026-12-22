use std::fs;
use std::path::Path;

use crate::AudioError;
use crate::words::{WordRule, apply_rules, list_names, load_list, save_list};

fn rule(find: &str, replace: &str, whole_word: bool, match_case: bool) -> WordRule {
    WordRule {
        find: find.into(),
        replace: replace.into(),
        whole_word,
        match_case,
    }
}

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| (*line).into()).collect()
}

#[test]
fn rules_run_in_order_and_replace_each_nonoverlapping_match_once() {
    let rules = [
        rule("cat", "dog", false, true),
        rule("dog", "fox", false, true),
    ];
    assert_eq!(
        apply_rules(&lines(&["cat cat", "catapult"]), &rules),
        vec![Some("fox fox".into()), Some("foxapult".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["aaa"]), &[rule("a", "aa", false, true)]),
        vec![Some("aaaaaa".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["aaa"]), &[rule("aa", "b", false, true)]),
        vec![Some("ba".into())]
    );
}

#[test]
fn whole_words_use_unicode_letters_digits_and_underscores() {
    for match_case in [true, false] {
        let input = "cat écat caté 猫cat cat猫 ٣cat cat٣ _cat cat_ 2cat cat2 (cat),cat!";
        assert_eq!(
            apply_rules(&lines(&[input]), &[rule("cat", "dog", true, match_case)]),
            vec![Some(
                "dog écat caté 猫cat cat猫 ٣cat cat٣ _cat cat_ 2cat cat2 (dog),dog!".into()
            )],
            "match_case={match_case}"
        );
    }
}

#[test]
fn case_sensitive_rules_match_the_exact_unicode_text() {
    assert_eq!(
        apply_rules(
            &lines(&["Cat cat CAT ÉTÉ été"]),
            &[rule("cat", "dog", false, true)]
        ),
        vec![Some("Cat dog CAT ÉTÉ été".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["ÉTÉ été"]), &[rule("ÉTÉ", "summer", true, true)]),
        vec![Some("summer été".into())]
    );
}

#[test]
fn case_insensitive_rules_preserve_unmatched_text_and_literal_replacements() {
    assert_eq!(
        apply_rules(
            &lines(&["ÉTÉ Été été — CAT cat Cat", "a.b axb"]),
            &[
                rule("été", "$1", true, false),
                rule("cat", "Dog", false, false),
                rule("a.b", "X", false, false)
            ]
        ),
        vec![Some("$1 $1 $1 — Dog Dog Dog".into()), Some("X axb".into())]
    );
}

#[test]
fn unicode_case_expansions_keep_original_byte_boundaries() {
    assert_eq!(
        apply_rules(&lines(&["İ CAT İ cat"]), &[rule("cat", "dog", true, false)]),
        vec![Some("İ dog İ dog".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["İ i\u{307}"]), &[rule("İ", "X", false, false)]),
        vec![Some("X X".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["İi"]), &[rule("i", "X", false, false)]),
        vec![Some("İX".into())]
    );
}

#[test]
fn results_align_with_input_and_report_only_final_changes() {
    assert_eq!(
        apply_rules(
            &lines(&["cat", "untouched", "", "cat cat"]),
            &[rule("cat", "", false, true)]
        ),
        vec![Some(String::new()), None, None, Some(" ".into())]
    );
    assert_eq!(
        apply_rules(&lines(&["cat"]), &[rule("cat", "cat", false, true)]),
        vec![None]
    );
    assert_eq!(
        apply_rules(
            &lines(&["cat"]),
            &[
                rule("cat", "dog", false, true),
                rule("dog", "cat", false, true)
            ]
        ),
        vec![None]
    );
}

#[test]
fn empty_find_rules_and_inputs_are_safe() {
    let empty_find = [rule("", "insert", false, false)];
    assert_eq!(apply_rules(&[], &empty_find), Vec::<Option<String>>::new());
    assert_eq!(apply_rules(&lines(&["", "cat"]), &[]), vec![None, None]);
    assert_eq!(
        apply_rules(&lines(&["", "cat"]), &empty_find),
        vec![None, None]
    );
}

#[test]
fn invalid_names_are_rejected_before_any_files_are_written() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "",
        " ",
        ".",
        "..",
        "../escape",
        "nested/list",
        "nested\\list",
        "a..b",
        "C:escape",
        "bad\0name",
    ] {
        assert!(save_list(dir.path(), name, &[]).is_err(), "save {name:?}");
        assert!(load_list(dir.path(), name).is_err(), "load {name:?}");
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn lists_round_trip_unicode_and_overwrite_existing_json() {
    let dir = tempfile::tempdir().unwrap();
    let original = vec![
        rule("é", "猫\n\"", true, false),
        rule("Cat", "dog", false, true),
    ];
    save_list(dir.path(), "Reading é", &original).unwrap();
    assert_eq!(load_list(dir.path(), "Reading é").unwrap(), original);
    let path = dir.path().join("audio/word_lists/Reading é.json");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(json[0]["find"], "é");
    assert_eq!(json[0]["whole_word"], true);
    assert_eq!(json[1]["match_case"], true);

    let replacement = vec![rule("new", "value", false, false)];
    save_list(dir.path(), "Reading é", &replacement).unwrap();
    assert_eq!(load_list(dir.path(), "Reading é").unwrap(), replacement);
    save_list(dir.path(), "Reading é", &[]).unwrap();
    assert_eq!(load_list(dir.path(), "Reading é").unwrap(), vec![]);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn missing_and_empty_list_directories_return_no_names() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(list_names(dir.path()).unwrap(), Vec::<String>::new());
    let lists = dir.path().join("audio/word_lists");
    assert!(!lists.exists());
    fs::create_dir_all(&lists).unwrap();
    assert_eq!(list_names(dir.path()).unwrap(), Vec::<String>::new());
}

#[test]
fn listing_returns_sorted_loadable_json_names_only() {
    let dir = tempfile::tempdir().unwrap();
    save_list(dir.path(), "zebra", &[]).unwrap();
    save_list(dir.path(), "alpha", &[]).unwrap();
    let lists = dir.path().join("audio/word_lists");
    fs::write(lists.join("notes.txt"), "ignore").unwrap();
    fs::write(lists.join("unfinished.tmp"), "ignore").unwrap();
    fs::write(lists.join("bad..name.json"), "[]").unwrap();
    fs::create_dir(lists.join("folder.json")).unwrap();
    assert_eq!(list_names(dir.path()).unwrap(), vec!["alpha", "zebra"]);
}

fn assert_import_path(error: AudioError, expected: &Path) {
    assert!(
        matches!(error, AudioError::Import { path, reason } if path == expected && !reason.is_empty())
    );
}

#[test]
fn missing_and_malformed_lists_report_the_source_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio/word_lists/broken.json");
    assert_import_path(load_list(dir.path(), "broken").unwrap_err(), &path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[{}").unwrap();
    assert_import_path(load_list(dir.path(), "broken").unwrap_err(), &path);
    fs::write(&path, "[{}]").unwrap();
    assert_import_path(load_list(dir.path(), "broken").unwrap_err(), &path);
}

#[test]
fn failed_save_cleans_up_its_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio/word_lists/occupied.json");
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("keep.txt"), "keep").unwrap();
    assert_import_path(save_list(dir.path(), "occupied", &[]).unwrap_err(), &path);
    assert_eq!(fs::read_to_string(path.join("keep.txt")).unwrap(), "keep");
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn invalid_list_directory_returns_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio/word_lists");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "file blocking the directory").unwrap();
    assert_import_path(list_names(dir.path()).unwrap_err(), &path);
    assert!(save_list(dir.path(), "list", &[]).is_err());
}
