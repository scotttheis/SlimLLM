use super::*;

#[test]
fn short_text_is_one_chunk_and_long_text_overlaps() {
    assert_eq!(
        chunk_text("  Hello there.  "),
        vec![(0, "Hello there.".to_owned())]
    );
    assert!(chunk_text("   \n  ").is_empty());
    let paragraph = "The lighthouse keeper fed the cat every morning. ".repeat(80);
    let chunks = chunk_text(&paragraph);
    assert!(chunks.len() > 2, "{} chunks", chunks.len());
    for pair in chunks.windows(2) {
        let (first, second) = (&pair[0], &pair[1]);
        assert!(
            second.0 < first.0 + first.1.chars().count(),
            "neighbours overlap"
        );
        assert!(first.1.chars().count() <= CHUNK_CHARS);
    }
    let last = chunks.last().unwrap();
    assert!(
        paragraph.trim_end().ends_with(last.1.as_str()),
        "the end is covered"
    );
}

#[test]
fn chunks_prefer_paragraph_breaks() {
    let text = format!("{}\n\n{}", "a".repeat(900), "b".repeat(900));
    let chunks = chunk_text(&text);
    assert_eq!(chunks[0].1, "a".repeat(900));
}

#[test]
fn names_are_file_name_safe() {
    for good in ["notes", "my-notes_2026.v1"] {
        assert!(check_name(good).is_ok());
    }
    for bad in ["", ".hidden", "a/b", "..", "has space", &"x".repeat(65)] {
        assert!(check_name(bad).is_err(), "{bad}");
    }
}

fn index(chunks: Vec<(&str, Vec<f32>)>) -> Index {
    Index {
        format_version: FORMAT_VERSION,
        name: "t".into(),
        model: "m".into(),
        folder: PathBuf::from("/notes"),
        files: chunks.len(),
        skipped: Vec::new(),
        chunks: chunks
            .into_iter()
            .map(|(file, vector)| Chunk {
                file: file.into(),
                start: 0,
                text: file.into(),
                vector,
            })
            .collect(),
    }
}

#[test]
fn search_ranks_by_similarity() {
    let idx = index(vec![
        ("north.md", vec![1.0, 0.0]),
        ("east.md", vec![0.0, 1.0]),
        ("northeast.md", vec![0.7, 0.7]),
    ]);
    let hits = search(&idx, &[1.0, 0.1], 2);
    assert_eq!(
        hits.iter().map(|h| h.file.as_str()).collect::<Vec<_>>(),
        ["north.md", "northeast.md"]
    );
    assert!(hits[0].score > hits[1].score);
}

#[test]
fn indexes_are_saved_listed_loaded_and_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let mut idx = index(vec![("a.md", vec![1.0])]);
    idx.name = "notes".into();
    save(tmp.path(), &idx).unwrap();
    assert_eq!(load(tmp.path(), "notes").unwrap(), idx);
    assert_eq!(
        list(tmp.path()),
        vec![("notes".into(), "m".into(), PathBuf::from("/notes"), 1)]
    );
    assert!(delete(tmp.path(), "notes").unwrap());
    assert!(!delete(tmp.path(), "notes").unwrap());
    assert!(load(tmp.path(), "notes").is_err());
}

#[test]
fn only_visible_text_files_of_reasonable_size_are_collected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("a.md"), "note").unwrap();
    std::fs::write(root.join("sub/b.TXT"), "note").unwrap();
    std::fs::write(root.join("photo.jpg"), [0u8; 10]).unwrap();
    std::fs::write(root.join(".git/c.md"), "hidden").unwrap();
    std::fs::write(
        root.join("huge.txt"),
        vec![b'x'; (MAX_FILE_BYTES + 1) as usize],
    )
    .unwrap();
    let (files, skipped) = collect_files(root).unwrap();
    let names: Vec<String> = files.iter().map(|p| relative(root, p)).collect();
    assert_eq!(names, ["a.md", "sub/b.TXT"]);
    assert_eq!(skipped, ["huge.txt (larger than 2 MB)"]);
    assert!(collect_files(&root.join("missing")).is_err());
}

/// A link from inside the folder back to the folder itself (Windows: a junction, which needs
/// no special rights; Unix: a symlink). `false` when this PC cannot make one.
fn link_to(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|out| out.status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

// Found in 15.2: the walk followed the link forever, until the path grew too long and the
// whole index failed with an OS error.
#[test]
fn a_link_back_to_the_folder_is_walked_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("a.md"), "note").unwrap();
    if !link_to(&root, &root.join("sub").join("loop")) {
        eprintln!("skipped: cannot create a folder link here");
        return;
    }
    let (files, _) = collect_files(&root).unwrap();
    let names: Vec<String> = files.iter().map(|p| relative(&root, p)).collect();
    assert_eq!(names, ["a.md"]);
}

#[test]
fn the_engine_answer_is_read_in_index_order() {
    let body = serde_json::json!({"data": [
        {"index": 1, "embedding": [0.0, 1.0]},
        {"index": 0, "embedding": [1.0, 0.0]}
    ]});
    let vectors = crate::embeddings::parse(&body, 2).unwrap();
    assert_eq!(vectors, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    assert!(crate::embeddings::parse(&body, 3).is_err());
    assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
    assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
}
