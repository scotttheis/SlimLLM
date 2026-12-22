use super::*;

fn filter_block(text: &str) -> String {
    let mut f = CodeFilter::new();
    let mut out = f.push(text);
    out.push_str(&f.finish());
    out
}

fn filter_by_char(text: &str) -> String {
    let mut f = CodeFilter::new();
    let mut out = String::new();
    for c in text.chars() {
        out.push_str(&f.push(&c.to_string()));
    }
    out.push_str(&f.finish());
    out
}

const ANSWER: &str = "# Title here\nSome text first.\n```rust\nfn main() { println!(\"x. y\"); }\n```\n\
    After the code.\n- item one\n- item two\n> quoted line\n**Bold** start and -5 degrees.\n\
    ~~~\nsecond block\n~~~\nEnd with `inline` code";

#[test]
fn code_blocks_become_one_code_omitted() {
    let out = filter_block(ANSWER);
    assert_eq!(out.matches("Code omitted.").count(), 2, "{out}");
    assert!(!out.contains("println") && !out.contains("second block"));
    assert!(out.contains("After the code."));
}

#[test]
fn line_markers_are_dropped_but_numbers_and_bold_stay() {
    let out = filter_block(ANSWER);
    assert!(out.starts_with("Title here\n"), "{out}");
    assert!(out.contains("\nitem one\nitem two\nquoted line\n"), "{out}");
    assert!(out.contains("**Bold** start and -5 degrees."), "{out}");
}

#[test]
fn filter_gives_the_same_text_one_character_at_a_time() {
    assert_eq!(filter_by_char(ANSWER), filter_block(ANSWER));
}

#[test]
fn an_unclosed_code_block_stays_omitted() {
    let out = filter_block("Intro line.\n```\nlet x = 1;\nmore code");
    assert!(out.contains("Code omitted."));
    assert!(!out.contains("let x"));
}

#[test]
fn links_keep_their_text_and_urls_become_hosts() {
    assert_eq!(
        clean_sentence(
            "See [the docs](https://example.com/a/b) and https://www.rust-lang.org/learn, ok."
        ),
        "See the docs and rust-lang.org, ok."
    );
    assert_eq!(
        clean_sentence("![a cat](http://x.org/c.png) sits"),
        "a cat sits"
    );
}

#[test]
fn emphasis_code_tags_and_tables_are_stripped() {
    assert_eq!(
        clean_sentence("This is **very** _nice_ and `code`."),
        "This is very nice and code."
    );
    assert_eq!(
        clean_sentence("keep snake_case and 2*3 words"),
        "keep snake_case and 2*3 words"
    );
    assert_eq!(clean_sentence("<b>bold</b> | a | b |"), "bold a b");
}

#[test]
fn nothing_speakable_gives_an_empty_string() {
    assert_eq!(clean_sentence("---"), "");
    assert_eq!(clean_sentence("| --- | --- |"), "");
}
