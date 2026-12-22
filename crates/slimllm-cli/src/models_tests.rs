use super::*;
use clap::Parser as _;
use slimllm_core::paths::AppPaths;
use slimllm_core::setup::parts;

#[derive(Debug, clap::Parser)]
struct Wrap {
    #[command(flatten)]
    args: ModelsArgs,
}

fn parse(args: &[&str]) -> Result<ModelsArgs, clap::Error> {
    let mut all = vec!["models"];
    all.extend_from_slice(args);
    Wrap::try_parse_from(all).map(|w| w.args)
}

#[test]
fn models_without_a_subcommand_keeps_the_router_list_and_json() {
    let plain = parse(&[]).unwrap();
    assert!(plain.command.is_none());
    assert!(!plain.json);
    assert!(parse(&["--json"]).unwrap().json);
}

#[test]
fn models_list_takes_a_kind_and_json() {
    let args = parse(&["list", "--kind", "audio", "--json"]).unwrap();
    match args.command {
        Some(ModelsCommand::List { kind, json }) => {
            assert!(matches!(kind, Some(KindArg::Audio)));
            assert!(json);
        }
        other => panic!("not list: {other:?}"),
    }
    assert!(parse(&["list", "--kind", "image"]).is_err());
}

#[test]
fn models_json_flag_cannot_be_mixed_with_a_subcommand() {
    assert!(parse(&["--json", "list"]).is_err());
}

#[test]
fn models_get_takes_an_id_and_scan_takes_a_folder() {
    match parse(&["get", "small"]).unwrap().command {
        Some(ModelsCommand::Get { id }) => assert_eq!(id, "small"),
        other => panic!("not get: {other:?}"),
    }
    match parse(&["scan", "--folder", "D:/gguf"]).unwrap().command {
        Some(ModelsCommand::Scan { folder }) => {
            assert_eq!(folder, Some(PathBuf::from("D:/gguf")));
        }
        other => panic!("not scan: {other:?}"),
    }
}

fn entry(id: &str, availability: Availability) -> Entry {
    Entry {
        id: id.into(),
        kind: Kind::Chat,
        name: format!("{id}-name"),
        about: String::new(),
        files: Vec::new(),
        licence: "MIT".into(),
        gated: false,
        min_vram_mib: None,
        suggested: false,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability,
    }
}

#[test]
fn status_words_are_plain() {
    let mut e = entry("a", Availability::Ready);
    assert_eq!(status_words(&e), "ready");
    e.place = Some(Place {
        path: PathBuf::from("x.gguf"),
        found_in: Some("LM Studio".into()),
    });
    assert_eq!(status_words(&e), "ready, from LM Studio");

    let downloading = entry(
        "b",
        Availability::Downloading {
            done: 43,
            total: 100,
        },
    );
    assert_eq!(status_words(&downloading), "downloading 43%");
    let unknown = entry("c", Availability::Downloading { done: 0, total: 0 });
    assert_eq!(status_words(&unknown), "downloading 0%");
    assert_eq!(
        status_words(&entry("d", Availability::Download { bytes_left: 5 })),
        "not here yet"
    );
    assert_eq!(
        status_words(&entry("f", Availability::NeedsSignIn)),
        "needs Hugging Face sign-in"
    );
    assert_eq!(
        status_words(&entry("g", Availability::Unavailable("no network".into()))),
        "unavailable: no network"
    );
}

#[test]
fn table_shows_name_id_kind_size_status_and_suggestion() {
    let mut suggested = entry(
        "small",
        Availability::Download {
            bytes_left: 2_000_000_000,
        },
    );
    suggested.files = vec![slimllm_core::models::FileSpec {
        path: "m.gguf".into(),
        bytes: 2_000_000_000,
        sha256: String::new(),
        url: String::new(),
    }];
    suggested.suggested = true;
    let text = table(&[suggested, entry("other", Availability::Ready)]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("small-name"));
    assert!(lines[0].contains("small"));
    assert!(lines[0].contains("chat"));
    assert!(lines[0].contains("2.0 GB"));
    assert!(lines[0].contains("not here yet"));
    assert!(lines[0].ends_with("suggested"));
    assert!(lines[1].contains("ready"));
    assert!(lines[1].contains("-  ready"), "no size shows a dash");
    assert!(!lines[1].contains("suggested"));
}

#[test]
fn empty_table_says_no_models() {
    assert_eq!(table(&[]), "No models.\n");
}

#[test]
fn percent_is_zero_for_an_unknown_total() {
    assert_eq!(percent(5, 0), 0);
    assert_eq!(percent(50, 200), 25);
}

#[test]
fn list_over_a_hub_with_fake_folders_shows_a_starter_as_ready_when_its_file_is_there() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let models = root.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let paths = AppPaths::from_roots(root.join("cfg"), root.join("data"), Some(models.clone()));
    let hub = Hub::new(
        slimllm_core::config::Config::default(),
        paths,
        Some(root.join("cfg").join("config.toml")),
    );
    let starter = &parts().models[0];
    std::fs::File::create(models.join(&starter.file))
        .unwrap()
        .set_len(starter.bytes)
        .unwrap();

    let entries = hub.list(Some(Kind::Chat));
    let found = entries
        .iter()
        .find(|e| e.id == starter.id)
        .expect("the starter is listed");
    assert_eq!(found.availability, Availability::Ready);
    assert!(table(&entries).contains("ready"));
}
