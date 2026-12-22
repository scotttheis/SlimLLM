use super::AudioRibbonTab;

#[test]
fn audio_tabs_keep_the_documented_order_and_labels() {
    assert_eq!(
        AudioRibbonTab::ALL.map(AudioRibbonTab::label),
        ["Tools", "View", "Help"]
    );
}
