use super::*;

fn plain(text: &str) -> (String, Style) {
    (text.to_owned(), Style::default())
}

fn styled(text: &str, change: impl FnOnce(&mut Style)) -> (String, Style) {
    let mut style = Style::default();
    change(&mut style);
    (text.to_owned(), style)
}

#[test]
fn block_kinds_are_recognised() {
    let text = "# Title\n## Sub\nPlain line\n\n- one\n  * nested\n3. third\n10) tenth\n> quoted\n---\n#hashtag";
    assert_eq!(
        blocks(text),
        vec![
            Block::Heading {
                level: 1,
                text: "Title"
            },
            Block::Heading {
                level: 2,
                text: "Sub"
            },
            Block::Text("Plain line"),
            Block::Blank,
            Block::Bullet {
                depth: 0,
                text: "one"
            },
            Block::Bullet {
                depth: 1,
                text: "nested"
            },
            Block::Numbered {
                depth: 0,
                number: "3",
                text: "third"
            },
            Block::Numbered {
                depth: 0,
                number: "10",
                text: "tenth"
            },
            Block::Quote("quoted"),
            Block::Rule,
            Block::Text("#hashtag"),
        ]
    );
}

#[test]
fn bold_italic_code_and_strike() {
    assert_eq!(
        spans("a **bold** and *it* with `x*y` ~~gone~~"),
        vec![
            plain("a "),
            styled("bold", |s| s.bold = true),
            plain(" and "),
            styled("it", |s| s.italic = true),
            plain(" with "),
            styled("x*y", |s| s.code = true),
            plain(" "),
            styled("gone", |s| s.strike = true),
        ]
    );
}

#[test]
fn roleplay_actions_become_italic() {
    assert_eq!(
        spans("*waves* Hello"),
        vec![styled("waves", |s| s.italic = true), plain(" Hello")]
    );
}

#[test]
fn unclosed_or_spaced_markers_stay_as_written() {
    assert_eq!(spans("2 * 3 = 6"), vec![plain("2 * 3 = 6")]);
    assert_eq!(spans("**not closed"), vec![plain("**not closed")]);
    assert_eq!(spans("a ` b"), vec![plain("a ` b")]);
    assert_eq!(spans("snake_case_name"), vec![plain("snake_case_name")]);
    assert_eq!(spans(r"\*literal\*"), vec![plain("*literal*")]);
}

#[test]
fn bold_inside_a_list_item() {
    let rows = blocks("- **Drop sources:** anywhere");
    let Block::Bullet { text, .. } = rows[0] else {
        panic!("not a bullet: {rows:?}");
    };
    assert_eq!(
        spans(text),
        vec![
            styled("Drop sources:", |s| s.bold = true),
            plain(" anywhere")
        ]
    );
}

#[test]
fn empty_and_marker_only_lines_do_not_panic() {
    for text in ["", "*", "**", "`", "~~", "_", "# ", "-", "1.", ">", "***"] {
        let _ = blocks(text);
        let _ = spans(text);
    }
}
