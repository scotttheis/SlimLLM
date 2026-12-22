use super::*;

fn block(text: &str) -> Vec<String> {
    let mut splitter = SentenceSplitter::new();
    let mut out = splitter.push(text);
    out.extend(splitter.finish());
    out
}

fn by_char(text: &str) -> Vec<String> {
    let mut splitter = SentenceSplitter::new();
    let mut out = Vec::new();
    for c in text.chars() {
        out.extend(splitter.push(&c.to_string()));
    }
    out.extend(splitter.finish());
    out
}

const SAMPLE: &str = "Hello there, my friend. How are you doing today? I am fine!\n\
    Here is a list: first, second, third. Costs are 3.5 dollars, e.g. a coffee. \
    Dr. Smith said so (really.) And then \"it ended.\" Done...\nShort.\nThe end of the answer";

#[test]
fn character_by_character_matches_one_block() {
    assert_eq!(by_char(SAMPLE), block(SAMPLE));
    assert!(block(SAMPLE).len() >= 5);
}

#[test]
fn every_split_of_the_text_in_two_matches_one_block() {
    let expected = block(SAMPLE);
    let chars: Vec<char> = SAMPLE.chars().collect();
    for cut in 0..=chars.len() {
        let (a, b): (String, String) =
            (chars[..cut].iter().collect(), chars[cut..].iter().collect());
        let mut splitter = SentenceSplitter::new();
        let mut out = splitter.push(&a);
        out.extend(splitter.push(&b));
        out.extend(splitter.finish());
        assert_eq!(out, expected, "cut at {cut}");
    }
}

#[test]
fn abbreviations_decimals_and_list_numbers_do_not_split() {
    let got = block(
        "It costs 3.5 dollars, e.g. about a coffee and Dr. Smith agrees. Next one here please.",
    );
    assert_eq!(
        got,
        vec![
            "It costs 3.5 dollars, e.g. about a coffee and Dr. Smith agrees.".to_string(),
            "Next one here please.".to_string()
        ]
    );
    assert_eq!(
        block("1. First item of the list goes here. 2. Second item of the list.").len(),
        2
    );
}

#[test]
fn short_sentences_join_the_next_one() {
    assert_eq!(
        block("Yes. It really is a very long way to go."),
        vec!["Yes. It really is a very long way to go.".to_string()]
    );
}

#[test]
fn newline_and_colon_end_a_sentence() {
    assert_eq!(
        block("This line has enough text.\nAnother line with enough text"),
        vec![
            "This line has enough text.".to_string(),
            "Another line with enough text".to_string()
        ]
    );
    assert_eq!(
        block("Here is what you need to do: open the settings."),
        vec![
            "Here is what you need to do:".to_string(),
            "open the settings.".to_string()
        ]
    );
}

#[test]
fn long_text_is_cut_at_a_comma_then_a_space() {
    let with_commas = "word, ".repeat(80);
    for piece in block(&with_commas) {
        assert!(piece.chars().count() <= MAX_SENTENCE_CHARS, "{piece}");
    }
    let no_commas = "word ".repeat(100);
    let pieces = block(&no_commas);
    assert!(pieces.len() >= 2);
    assert!(
        pieces
            .iter()
            .all(|p| p.chars().count() <= MAX_SENTENCE_CHARS)
    );
    assert_eq!(by_char(&no_commas), pieces);
    assert_eq!(by_char(&with_commas), block(&with_commas));
    let one_word = "x".repeat(700);
    assert_eq!(block(&one_word).concat(), one_word);
}

#[test]
fn clear_forgets_waiting_text() {
    let mut splitter = SentenceSplitter::new();
    assert!(splitter.push("This has no ending yet").is_empty());
    splitter.clear();
    assert_eq!(splitter.finish(), None);
}
