use super::*;

/// WCAG relative luminance of an sRGB color.
fn luminance(c: Color32) -> f32 {
    let channel = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn text_is_readable_in_both_themes() {
    for dark in [false, true] {
        let p = palette(dark);
        for background in [p.canvas, p.panel, p.surface, p.hover] {
            assert!(contrast(p.text, background) >= 7.0, "dark={dark}");
            assert!(contrast(p.muted, background) >= 4.5, "dark={dark}");
        }
        assert!(contrast(p.ai_text, p.ai_bubble) >= 7.0);
        assert!(contrast(p.accent_text, p.accent) >= 3.0);
    }
}

#[test]
fn fonts_install_every_family_with_fallbacks() {
    let fonts = crate::theme_fonts::definitions();
    for family in [
        FontFamily::Proportional,
        FontFamily::Monospace,
        crate::theme_fonts::medium_family(),
        crate::theme_fonts::semibold_family(),
    ] {
        let chain = fonts.families.get(&family).expect("family installed");
        assert!(chain.len() > 1, "{family:?} keeps egui's fallback fonts");
        assert!(fonts.font_data.contains_key(&chain[0]));
    }
}

#[test]
fn styles_apply_to_a_headless_context() {
    let ctx = egui::Context::default();
    apply(&ctx);
    for (theme, dark) in [(egui::Theme::Light, false), (egui::Theme::Dark, true)] {
        let style = ctx.style_of(theme);
        assert_eq!(style.visuals.panel_fill, palette(dark).panel);
        assert_eq!(style.visuals.window_shadow, shadow(&palette(dark), 36));
        assert_eq!(
            style.text_styles[&TextStyle::Button].family,
            crate::theme_fonts::medium_family()
        );
    }
}

#[test]
fn layers_step_apart_in_both_themes() {
    // Dark: canvas below panel below cards. Light: a grey panel under white cards, and an
    // off-white canvas between them. Neighbours must differ enough to see.
    let d = palette(true);
    assert!(luminance(d.canvas) < luminance(d.panel));
    assert!(luminance(d.panel) < luminance(d.surface));
    assert!(contrast(d.panel, d.surface) >= 1.1);
    let l = palette(false);
    assert!(luminance(l.panel) < luminance(l.canvas));
    assert!(luminance(l.canvas) < luminance(l.surface));
    assert!(contrast(l.panel, l.surface) >= 1.08);
    for p in [d, l] {
        // Hover and pressed shades show on a panel and on a card.
        assert!(contrast(p.hover, p.panel) >= 1.05);
        assert!(contrast(p.pressed, p.surface) >= 1.15);
        // Section labels (muted leaning to the accent) stay readable on the panel.
        assert!(contrast(accent_label(&p), p.panel) >= 4.5);
    }
}

#[test]
fn modes_have_their_own_tints() {
    let p = palette(false);
    assert_eq!(mode_color(&p, Mode::Idle), None);
    assert_eq!(mode_color(&p, Mode::Active), Some(p.accent));
    assert_eq!(mode_color(&p, Mode::Paused), Some(p.warn));
    assert_eq!(mode_color(&p, Mode::Danger), Some(p.danger));
}

#[test]
fn signin_colour_is_distinct_in_both_themes() {
    for dark in [false, true] {
        let p = palette(dark);
        let others = [
            p.accent,
            p.canvas,
            p.panel,
            p.surface,
            p.border,
            p.border_strong,
            p.text,
            p.muted,
            p.ai_bubble,
            p.ai_text,
            p.danger,
            p.ok,
            p.warn,
            p.hover,
            p.pressed,
        ];
        for o in others {
            let d = i32::from(p.signin.r().abs_diff(o.r()))
                + i32::from(p.signin.g().abs_diff(o.g()))
                + i32::from(p.signin.b().abs_diff(o.b()));
            assert!(d >= 120, "dark={dark} signin too close to {o:?}");
        }
        assert!(contrast(p.signin_text, p.signin) >= 3.0, "dark={dark}");
    }
}

#[test]
fn signin_rgb_is_used_nowhere_else() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(dir).expect("src dir") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|e| e != "rs") || path.ends_with("theme.rs") {
            continue;
        }
        if path.ends_with("theme_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read");
        for needle in ["175, 82, 222", "137, 44, 190", "175,82,222", "137,44,190"] {
            assert!(!text.contains(needle), "{} uses {needle}", path.display());
        }
    }
}
