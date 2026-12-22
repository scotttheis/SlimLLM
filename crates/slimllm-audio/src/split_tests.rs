use crate::split::{SplitMode, split_long, split_text};

#[test]
fn paragraph_mode_joins_single_newlines_and_preserves_blank_line_boundaries() {
    assert_eq!(
        split_text(
            "  First line\r\n second line. Still here.\r\n \t\r\nThird\nline\n\n\nLast  ",
            SplitMode::Paragraph,
        ),
        ["First line second line. Still here.", "Third line", "Last"]
    );
}

#[test]
fn sentence_mode_respects_paragraph_breaks_without_terminal_punctuation() {
    assert_eq!(
        split_text("First\nline\n \nSecond\nline", SplitMode::Sentence),
        ["First line", "Second line"]
    );
}

#[test]
fn sentence_mode_joins_physical_newlines_before_finding_boundaries() {
    assert_eq!(
        split_text("One\nline.\nAnother line! Last?", SplitMode::Sentence),
        ["One line.", "Another line!", "Last?"]
    );
}

#[test]
fn every_listed_abbreviation_keeps_its_following_word() {
    for abbreviation in [
        "Mr.", "Mrs.", "Ms.", "Dr.", "Prof.", "Sr.", "Jr.", "St.", "vs.", "etc.", "e.g.", "i.e.",
        "Inc.", "Ltd.", "No.",
    ] {
        let first = format!("Read {abbreviation} Next word.");
        let text = format!("{first} End.");
        assert_eq!(
            split_text(&text, SplitMode::Sentence),
            [first.as_str(), "End."],
            "{abbreviation}"
        );
    }
}

#[test]
fn abbreviations_work_next_to_opening_and_closing_quotes() {
    assert_eq!(
        split_text(
            "Ask \"Dr.\" Smith. Use (e.g. this). Next.",
            SplitMode::Sentence
        ),
        ["Ask \"Dr.\" Smith.", "Use (e.g. this).", "Next."]
    );
}

#[test]
fn a_capital_initial_does_not_end_a_sentence() {
    assert_eq!(
        split_text(
            "A. B. Smith met (C. Jones). Then left.",
            SplitMode::Sentence
        ),
        ["A. B. Smith met (C. Jones).", "Then left."]
    );
}

#[test]
fn decimal_and_thousands_numbers_stay_intact() {
    assert_eq!(
        split_text(
            "It costs 3.5 or 1,000.50. Pay 2.75 now.",
            SplitMode::Sentence
        ),
        ["It costs 3.5 or 1,000.50.", "Pay 2.75 now."]
    );
}

#[test]
fn lowercase_continuation_after_an_ellipsis_stays_in_the_sentence() {
    assert_eq!(
        split_text("Wait... perhaps later. Done... Next.", SplitMode::Sentence),
        ["Wait... perhaps later.", "Done...", "Next."]
    );
}

#[test]
fn ellipsis_continuations_can_start_with_quotes_and_unicode_lowercase() {
    assert_eq!(
        split_text(
            "Wait... \"perhaps\" later. Oui... éclair arrives.",
            SplitMode::Sentence
        ),
        ["Wait... \"perhaps\" later.", "Oui... éclair arrives."]
    );
}

#[test]
fn punctuation_runs_are_kept_together_even_after_an_abbreviation_or_initial() {
    assert_eq!(
        split_text(
            "Really?! Yes!!! Dr.?! Next. A.?! Last.",
            SplitMode::Sentence
        ),
        ["Really?!", "Yes!!!", "Dr.?!", "Next.", "A.?!", "Last."]
    );
}

#[test]
fn closing_quotes_and_brackets_stay_with_the_sentence() {
    assert_eq!(
        split_text(
            "He said \"Go!\" Next. (Why?!) [Fine.] {Done!} ‘Yes.’ “Sure?!” End.",
            SplitMode::Sentence,
        ),
        [
            "He said \"Go!\"",
            "Next.",
            "(Why?!)",
            "[Fine.]",
            "{Done!}",
            "‘Yes.’",
            "“Sure?!”",
            "End."
        ]
    );
}

#[test]
fn nested_immediate_closers_are_retained_as_a_unit() {
    assert_eq!(
        split_text("(She said \"Go!\") Next.", SplitMode::Sentence),
        ["(She said \"Go!\")", "Next."]
    );
}

#[test]
fn spaced_closing_quote_does_not_become_an_unspeakable_line() {
    assert_eq!(
        split_text(
            "\u{201c}Go now. \u{201d}\n\nNext paragraph.",
            SplitMode::Sentence
        ),
        ["\u{201c}Go now. \u{201d}", "Next paragraph."]
    );
    assert_eq!(
        split_text("She said \"Go! \"", SplitMode::Sentence),
        ["She said \"Go! \""]
    );
    assert_eq!(
        split_text("Done. \"Next sentence.\"", SplitMode::Sentence),
        ["Done.", "\"Next sentence.\""]
    );
}

#[test]
fn punctuation_requires_whitespace_after_the_run_and_closers() {
    assert_eq!(
        split_text("One.Two!Three?Four.\"Next\" End.", SplitMode::Sentence),
        ["One.Two!Three?Four.\"Next\" End."]
    );
}

#[test]
fn unicode_whitespace_is_a_sentence_boundary() {
    assert_eq!(
        split_text("First.\u{2003}Second!\tThird?", SplitMode::Sentence),
        ["First.", "Second!", "Third?"]
    );
}

#[test]
fn empty_and_whitespace_only_input_has_no_results() {
    for text in ["", " \t\r\n \n\u{2003}"] {
        assert!(split_text(text, SplitMode::Sentence).is_empty());
        assert!(split_text(text, SplitMode::Paragraph).is_empty());
        assert!(split_long(text, 10).is_empty());
        assert!(split_long(text, 0).is_empty());
    }
}

#[test]
fn long_split_keeps_short_input_intact_including_internal_spacing() {
    assert_eq!(
        split_long("  Short.  Still short.  ", 20),
        ["Short.  Still short."]
    );
    assert_eq!(split_long("Exact fit.", 10), ["Exact fit."]);
}

#[test]
fn long_split_packs_whole_sentences_before_using_word_boundaries() {
    assert_eq!(
        split_long("One. Two. Longer third.", 12),
        ["One. Two.", "Longer", "third."]
    );
    assert_eq!(
        split_long("Alpha beta. Gamma delta.", 17),
        ["Alpha beta.", "Gamma delta."]
    );
}

#[test]
fn long_split_prefers_commas_to_later_spaces() {
    assert_eq!(
        split_long("Alpha, beta gamma delta", 16),
        ["Alpha,", "beta gamma delta"]
    );
    assert_eq!(split_long("A, B, C, D", 6), ["A, B,", "C, D"]);
}

#[test]
fn long_split_does_not_use_thousands_commas_as_phrase_boundaries() {
    assert_eq!(
        split_long("Pay 1,000.50 today", 10),
        ["Pay", "1,000.50", "today"]
    );
}

#[test]
fn long_split_uses_spaces_when_no_sentence_or_comma_fits() {
    assert_eq!(
        split_long("alpha beta gamma delta", 10),
        ["alpha beta", "gamma", "delta"]
    );
}

#[test]
fn long_split_counts_unicode_characters_instead_of_bytes() {
    assert_eq!(split_long("éé éé éé", 5), ["éé éé", "éé"]);
    assert_eq!(split_long("🙂🙂🙂🙂🙂", 2), ["🙂🙂", "🙂🙂", "🙂"]);
}

#[test]
fn long_split_zero_limit_always_makes_progress() {
    assert_eq!(split_long("ab cd", 0), ["a", "b", "c", "d"]);
}
