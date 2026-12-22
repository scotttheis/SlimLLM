use super::*;

#[test]
fn table_ids_are_repeatable_and_distinct() {
    let ids = [
        scroll_area_id(),
        line_number_id("1"),
        text_edit_id("1"),
        narrator_dropdown_id("1"),
        narrator_option_id("1", "Avery"),
        status_id("1"),
        regen_id("1"),
        clear_lines_id(),
        clear_narrator_id(),
        clear_generated_id(),
    ];

    assert_eq!(scroll_area_id(), ids[0]);
    for first in 0..ids.len() {
        for second in first + 1..ids.len() {
            assert_ne!(ids[first], ids[second]);
        }
    }
}
