use super::*;
use crate::keys_help::SECTIONS;

#[test]
fn lookup_uses_the_context_then_any() {
    assert_eq!(command(X::Chat, K::Enter, false), Some(C::Send));
    assert_eq!(command(X::Models, K::Enter, false), Some(C::Choose));
    assert_eq!(command(X::Models, K::Char('c'), true), Some(C::StopOrQuit));
    assert_eq!(command(X::Chat, K::Char('O'), true), Some(C::OpenModels));
    assert_eq!(command(X::Chat, K::Char('z'), true), None);
    assert_eq!(command(X::Chat, K::Char('x'), false), None);
}

#[test]
fn no_key_is_bound_twice_in_one_context_and_every_section_has_help() {
    for (i, a) in BINDINGS.iter().enumerate() {
        for b in &BINDINGS[i + 1..] {
            assert!(
                !(a.context == b.context && a.key == b.key),
                "{:?} {:?} bound twice",
                a.context,
                a.key
            );
        }
    }
    let text = help_lines().join("\n");
    for (context, title) in SECTIONS {
        assert!(text.contains(title));
        assert!(
            BINDINGS
                .iter()
                .any(|b| b.context == context && !b.help.is_empty())
        );
    }
    assert!(text.contains("Ctrl-O") && text.contains("Choose the model"));
}
