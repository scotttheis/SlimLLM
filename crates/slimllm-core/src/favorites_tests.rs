use super::{FavoriteKind, Favorites};

#[test]
fn favorites_go_to_the_top_newest_first_and_survive_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let mut favs = Favorites::default();
    assert!(favs.toggle(FavoriteKind::Chat, "b"));
    assert!(favs.toggle(FavoriteKind::Chat, "d"));
    assert!(!favs.set(FavoriteKind::Chat, "d", true));
    assert!(favs.toggle(FavoriteKind::Audio, "x"));

    let mut models = vec!["a", "b", "c", "d", "e"];
    favs.sort(FavoriteKind::Chat, &mut models, |m| m);
    assert_eq!(models, ["d", "b", "a", "c", "e"]);

    favs.save(tmp.path()).unwrap();
    let mut loaded = Favorites::load(tmp.path());
    assert_eq!(loaded, favs);
    assert!(loaded.is_favorite(FavoriteKind::Audio, "x"));
    assert!(!loaded.is_favorite(FavoriteKind::Chat, "x"));

    assert!(!loaded.toggle(FavoriteKind::Chat, "d"));
    let mut models = vec!["a", "b", "c", "d", "e"];
    loaded.sort(FavoriteKind::Chat, &mut models, |m| m);
    assert_eq!(models, ["b", "a", "c", "d", "e"]);
}

#[test]
fn a_missing_or_broken_file_means_no_favorites() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(Favorites::load(tmp.path()), Favorites::default());
    std::fs::write(tmp.path().join(super::FAVORITES_FILE), "not json").unwrap();
    assert_eq!(Favorites::load(tmp.path()), Favorites::default());
}
