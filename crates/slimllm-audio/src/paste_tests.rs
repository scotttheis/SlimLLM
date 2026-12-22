use crate::paste::{html_to_text, paste_to_text};

#[test]
fn paragraphs_headings_and_list_items_become_separate_blocks() {
    let html = "<h1>Title</h1><p>First paragraph.</p><p>Second paragraph.</p>\
                <ul><li>One</li><li>Two</li></ul>\
                <h2>Two</h2><h3>Three</h3><h4>Four</h4><h5>Five</h5><h6>Six</h6>";

    assert_eq!(
        html_to_text(html),
        "Title\n\nFirst paragraph.\n\nSecond paragraph.\n\nOne\n\nTwo\n\nTwo\n\nThree\n\nFour\n\nFive\n\nSix"
    );
}

#[test]
fn breaks_preserve_physical_lines_inside_a_block() {
    assert_eq!(
        html_to_text("<p> First \n line <br> second\t line<br><br>fourth </p><p>Next</p>"),
        "First line\nsecond line\n\nfourth\n\nNext"
    );
}

#[test]
fn inline_markup_preserves_word_boundaries_and_collapses_source_whitespace() {
    assert_eq!(
        html_to_text("<p> \n A <em>small</em>\t sentence with inter<b>rupt</b>ions. </p>"),
        "A small sentence with interruptions."
    );
}

#[test]
fn html_entities_are_decoded_before_whitespace_normalization() {
    assert_eq!(
        html_to_text("<p>A&nbsp;&amp; B &lt; C &quot;quoted&quot; &#65; &#x1F642;</p>"),
        "A & B < C \"quoted\" A \u{1f642}"
    );
}

#[test]
fn head_script_and_style_content_is_omitted() {
    let html = "<!doctype html><html><head><title>Hidden title</title>\
                <style>hidden { color: red }</style><script>hidden()</script></head>\
                <body><h1>Visible</h1><p>Before<script>hidden()</script>\
                <style>hidden { color: red }</style> after</p></body></html>";

    assert_eq!(html_to_text(html), "Visible\n\nBefore after");
}

#[test]
fn html5_parsing_recovers_unclosed_paragraphs_and_list_items() {
    assert_eq!(
        html_to_text("<P>First<p>Second<ul><li>One<li>Two</ul>"),
        "First\n\nSecond\n\nOne\n\nTwo"
    );
}

#[test]
fn paste_prefers_readable_html() {
    assert_eq!(
        paste_to_text(Some("<p>HTML<br>lines</p>"), "plain version"),
        "HTML\nlines"
    );
}

#[test]
fn paste_fallback_preserves_plain_text_physical_lines_exactly() {
    let plain = "  First\r\nsecond\n\nthird\rfourth\n ";
    for html in [
        None,
        Some(""),
        Some(" \t\n "),
        Some("<p> &nbsp; </p><br>"),
        Some("<head><title>Hidden</title></head><script>hidden()</script><style>hidden</style>"),
    ] {
        assert_eq!(paste_to_text(html, plain), plain, "{html:?}");
    }
}

#[test]
fn empty_and_whitespace_only_html_yields_no_text() {
    for html in ["", " \r\n\t ", "<p> </p><h1>\n</h1><li>&nbsp;</li>"] {
        assert_eq!(html_to_text(html), "", "{html:?}");
    }
}

#[test]
fn paste_handles_empty_and_whitespace_only_inputs() {
    for plain in ["", " \r\n\t "] {
        assert_eq!(paste_to_text(None, plain), plain);
        assert_eq!(paste_to_text(Some(""), plain), plain);
        assert_eq!(paste_to_text(Some(" \n\t "), plain), plain);
    }
    assert_eq!(paste_to_text(Some("<p>Readable</p>"), ""), "Readable");
}
