//! The typefaces: Inter for the interface (regular, medium and semibold) and JetBrains Mono
//! for code. Both are SIL Open Font License 1.1 and are built into the binary, so the app
//! looks the same on every PC. egui's own fonts stay behind them as a fallback for symbols
//! and emoji the two families do not have.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

/// Family names for the heavier weights (egui has only "proportional" and "monospace").
const MEDIUM: &str = "inter-medium";
const SEMIBOLD: &str = "inter-semibold";

/// Installs the fonts. Called once at start, before the first frame.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

pub(crate) fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    // egui's defaults (body font, icons, emoji) become the fallback chain.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mono_fallback = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        ("inter-regular", INTER_REGULAR),
        (MEDIUM, INTER_MEDIUM),
        (SEMIBOLD, INTER_SEMIBOLD),
        ("jetbrains-mono", MONO_REGULAR),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    let chain = |first: &str| {
        let mut list = vec![first.to_owned()];
        list.extend(fallback.iter().cloned());
        list
    };
    fonts
        .families
        .insert(FontFamily::Proportional, chain("inter-regular"));
    fonts
        .families
        .insert(FontFamily::Name(MEDIUM.into()), chain(MEDIUM));
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), chain(SEMIBOLD));
    let mut mono = vec!["jetbrains-mono".to_owned()];
    mono.extend(mono_fallback);
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts
}

/// Inter Medium: buttons, tabs and emphasised labels.
pub fn medium_family() -> FontFamily {
    FontFamily::Name(MEDIUM.into())
}

/// Inter SemiBold: titles and section headings.
pub fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, medium_family())
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}
