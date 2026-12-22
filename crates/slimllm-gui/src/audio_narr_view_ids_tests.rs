use super::*;

#[test]
fn narrator_widget_ids_are_repeatable_and_namespaced() {
    let ids = [
        filter_button_id(),
        manage_button_id(),
        narrator_entry_id("Avery"),
        manage_narrator_entry_id("Avery"),
        new_name_id(),
        add_preset_id(),
        add_clip_id(),
        add_prompt_id(),
        apply_id(),
        delete_id(),
    ];

    assert_eq!(filter_button_id(), ids[0]);
    for first in 0..ids.len() {
        for second in first + 1..ids.len() {
            assert_ne!(ids[first], ids[second]);
        }
    }
}
