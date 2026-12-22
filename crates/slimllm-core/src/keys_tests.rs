use std::fs;

use super::{
    KeyInfo, KeyListing, authenticate_key, create_key, generate_key, list_keys, revoke_key, today,
};
use crate::engine::args::count_api_keys;

fn info(name: &str, date: &str) -> KeyInfo {
    KeyInfo {
        name: name.into(),
        date: date.into(),
    }
}

#[test]
fn keys_are_prefixed_hex_and_random() {
    let key = generate_key();
    assert_eq!(key.len(), 3 + 64);
    assert!(key.starts_with("sl-"));
    assert!(key[3..].chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(key, generate_key());
}

#[test]
fn today_is_an_iso_date() {
    let date = today();
    assert_eq!(date.len(), 10, "{date}");
    assert_eq!(&date[4..5], "-");
    assert_eq!(&date[7..8], "-");
}

#[test]
fn create_list_revoke_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("data dir").join("api_keys.txt");
    assert_eq!(list_keys(&path).unwrap(), KeyListing::default());

    let game = create_key(&path, "game-pc", "2026-11-09").unwrap();
    let laptop = create_key(&path, "laptop", "2026-11-10").unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        format!("# game-pc 2026-11-09\n{game}\n# laptop 2026-11-10\n{laptop}\n")
    );
    assert_eq!(count_api_keys(&text), 2, "the engine sees two keys");
    assert_eq!(
        list_keys(&path).unwrap().named,
        [info("game-pc", "2026-11-09"), info("laptop", "2026-11-10")]
    );

    assert_eq!(revoke_key(&path, "game-pc").unwrap(), 1);
    let text = fs::read_to_string(&path).unwrap();
    assert!(!text.contains(&game) && text.contains(&laptop), "{text}");
    assert_eq!(
        list_keys(&path).unwrap().named,
        [info("laptop", "2026-11-10")]
    );
}

#[test]
fn authentication_returns_named_identity_and_revocation_takes_effect_immediately() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    let game = create_key(&path, "game-pc", "2026-11-18").unwrap();
    let laptop = create_key(&path, "laptop", "2026-11-18").unwrap();

    let auth = authenticate_key(&path, &game).unwrap().unwrap();
    assert_eq!(auth.name.as_deref(), Some("game-pc"));
    assert_eq!(auth.fingerprint.len(), 64);
    assert!(!auth.fingerprint.contains(&game));
    assert!(authenticate_key(&path, "wrong").unwrap().is_none());

    revoke_key(&path, "game-pc").unwrap();
    assert!(authenticate_key(&path, &game).unwrap().is_none());
    assert_eq!(
        authenticate_key(&path, &laptop)
            .unwrap()
            .unwrap()
            .name
            .as_deref(),
        Some("laptop")
    );
}

#[test]
fn hand_written_keys_authenticate_without_a_name() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    fs::write(&path, "# a free-form comment\nmanual-key\n").unwrap();
    let auth = authenticate_key(&path, "manual-key").unwrap().unwrap();
    assert_eq!(auth.name, None);
}

#[test]
fn duplicate_and_invalid_names_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    create_key(&path, "a", "d").unwrap();
    let error = create_key(&path, "a", "d").unwrap_err().to_string();
    assert!(error.contains("already exists"), "{error}");
    for bad in ["", "two words", "new\nline", "#x", &"x".repeat(65)] {
        assert!(create_key(&path, bad, "d").is_err(), "{bad:?} accepted");
    }
    assert_eq!(list_keys(&path).unwrap().named.len(), 1);
}

#[test]
fn unknown_name_is_an_error_and_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    create_key(&path, "a", "d").unwrap();
    let before = fs::read_to_string(&path).unwrap();
    let error = revoke_key(&path, "b").unwrap_err().to_string();
    assert!(error.contains("no key named 'b'"), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn hand_written_lines_are_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    // CRLF and no final newline, as a Windows editor might leave it.
    fs::write(
        &path,
        "# my own notes about keys\r\nhandmade-key\r\n# trailing comment",
    )
    .unwrap();

    create_key(&path, "new", "2026-11-09").unwrap();
    let listing = list_keys(&path).unwrap();
    assert_eq!(listing.named, [info("new", "2026-11-09")]);
    assert_eq!(listing.unnamed, 1);

    revoke_key(&path, "new").unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# my own notes about keys\nhandmade-key\n# trailing comment\n"
    );
    assert_eq!(list_keys(&path).unwrap().unnamed, 1);
}

#[cfg(unix)]
#[test]
fn key_file_is_private_on_unix() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("api_keys.txt");
    fs::write(&path, "").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    create_key(&path, "a", "d").unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    create_key(&path, "b", "d").unwrap();
    revoke_key(&path, "a").unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}
