use std::sync::OnceLock;

use super::*;

/// Building the dictionary takes a moment; share one for the read-only tests.
fn speller() -> &'static Speller {
    static SPELLER: OnceLock<Speller> = OnceLock::new();
    SPELLER.get_or_init(|| Speller::load(None))
}

fn wrong(text: &str) -> Vec<String> {
    speller().check(text).into_iter().map(|m| m.word).collect()
}

#[test]
fn stems_and_their_affix_forms_are_known() {
    let s = speller();
    assert!(s.len() > 100_000, "{} forms", s.len());
    for word in [
        "walk",
        "walked",
        "walking",
        "walks",
        "carry",
        "carried",
        "carries",
        "happiness",
        "unhappy",
        "rewrite",
        "making",
        "model's",
        "don't",
        "Paris",
        "The",
        "it’s",
    ] {
        assert!(s.is_correct(word), "{word} should be correct");
    }
    for word in ["teh", "recieve", "walkked", "paris", "alot"] {
        assert!(!s.is_correct(word), "{word} should be wrong");
    }
}

#[test]
fn check_finds_misspellings_with_their_byte_ranges() {
    let text = "I recieve teh mesage, thanks.";
    let found = speller().check(text);
    let words: Vec<&str> = found.iter().map(|m| m.word.as_str()).collect();
    assert_eq!(words, ["recieve", "teh", "mesage"]);
    for m in &found {
        assert_eq!(&text[m.start..m.end], m.word);
    }
    // Ranges stay right after multi-byte characters; accented spellings are accepted.
    let text = "Café – naïve frend, Résumé";
    let found = speller().check(text);
    let words: Vec<&str> = found.iter().map(|m| &text[m.start..m.end]).collect();
    assert_eq!(words, ["frend"]);
}

#[test]
fn code_paths_links_numbers_and_acronyms_are_not_checked() {
    assert!(wrong("Run `cargo fmtt` then ```\nlet xyzzy = 1;\n``` ok").is_empty());
    assert!(wrong("See C:\\SlimLLM\\crats or https://exmaple.com/pagge").is_empty());
    assert!(wrong("Mail me@exmaple.com about mian.rs and v2beta at 3pm").is_empty());
    assert!(wrong("The GPU has VRAM; SlimLLM and iPhone are names").is_empty());
    assert!(wrong("a I x").is_empty());
    // A missing closing backtick only hides the rest of that line.
    assert_eq!(wrong("open `quote\nbut teh next line"), ["teh"]);
}

#[test]
fn hyphenated_words_and_quotes_are_split_into_words() {
    assert_eq!(wrong("a well-knwon 'quoted' word"), ["knwon"]);
    assert!(wrong("\"Hello,\" she said (twice).").is_empty());
}

#[test]
fn suggestions_put_the_likely_word_first_and_keep_capitals() {
    let s = speller();
    assert_eq!(s.suggest("teh", 5).first().map(String::as_str), Some("the"));
    assert_eq!(
        s.suggest("recieve", 5).first().map(String::as_str),
        Some("receive")
    );
    assert_eq!(
        s.suggest("alot", 6).first().map(String::as_str),
        Some("a lot")
    );
    // A one-letter fix beats splitting into two words ("me sage").
    assert_eq!(
        s.suggest("mesage", 5).first().map(String::as_str),
        Some("message")
    );
    assert_eq!(
        s.suggest("inthe", 5).first().map(String::as_str),
        Some("in the")
    );
    assert_eq!(
        s.suggest("Recieve", 5).first().map(String::as_str),
        Some("Receive")
    );
    assert!(s.suggest("pariss", 5).contains(&"Paris".to_owned()));
    assert!(s.suggest("teh", 3).len() <= 3);
    assert!(s.suggest("qqqqqqqqqqqqqqqqqqqq", 5).is_empty());
}

#[test]
fn added_words_are_accepted_and_kept_in_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("data").join(USER_WORDS_FILE);
    let speller = Speller::load(Some(&file));
    assert!(!speller.is_correct("Ollamo"));
    assert!(speller.add_word("Ollamo").unwrap());
    assert!(speller.is_correct("Ollamo") && speller.is_correct("ollamo"));
    assert!(!speller.add_word("ollamo").unwrap(), "already known");
    assert!(!speller.add_word("walk").unwrap(), "in the dictionary");
    for bad in ["", "two words", &"x".repeat(65), "123"] {
        assert!(speller.add_word(bad).is_err(), "{bad:?} accepted");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "Ollamo");
    // A new speller reads the file; comments and blank lines are ignored.
    std::fs::write(&file, "# mine\n\nOllamo\nSlimmo\n").unwrap();
    let again = Speller::load(Some(&file));
    assert!(again.is_correct("slimmo") && again.is_correct("Ollamo"));
    assert!(again.suggest("slimo", 5).contains(&"slimmo".to_owned()));
}

#[cfg(windows)]
#[test]
fn the_windows_checker_marks_mistakes_and_accepts_the_users_words() {
    let tmp = tempfile::tempdir().unwrap();
    let speller = Speller::system(Some(&tmp.path().join("words.txt")));
    let language = speller.system_language().expect("Windows spelling checker");
    if !language.starts_with("en") {
        return; // The words below are English.
    }
    let found: Vec<String> = speller
        .check("I recieve the mesage, don't I? `cargo fmtt` GPU")
        .into_iter()
        .map(|m| m.word)
        .collect();
    assert_eq!(found, ["recieve", "mesage"]);
    assert!(
        speller
            .suggest("recieve", 6)
            .contains(&"receive".to_owned())
    );
    assert!(speller.add_word("Ollamo").unwrap());
    assert!(speller.is_correct("Ollamo") && speller.is_correct("Ollamo's"));
}
