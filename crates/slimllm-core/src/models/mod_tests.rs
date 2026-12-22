use super::*;

fn spec(path: &str, bytes: u64) -> FileSpec {
    FileSpec {
        path: path.into(),
        bytes,
        sha256: String::new(),
        url: String::new(),
    }
}

pub(crate) fn entry(id: &str, kind: Kind, min_vram_mib: Option<u64>) -> Entry {
    Entry {
        id: id.into(),
        kind,
        name: id.into(),
        about: String::new(),
        files: Vec::new(),
        licence: String::new(),
        gated: false,
        min_vram_mib,
        suggested: false,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability: Availability::Ready,
    }
}

#[test]
fn bytes_left_counts_missing_files_and_part_files() {
    let tmp = tempfile::tempdir().unwrap();
    let mut e = entry("m", Kind::Chat, None);
    e.files = vec![
        spec("a.gguf", 100),
        spec("b.gguf", 200),
        spec("c.gguf", 300),
    ];
    assert_eq!(e.bytes_total(), 600);
    std::fs::write(tmp.path().join("a.gguf"), vec![0u8; 100]).unwrap();
    std::fs::write(tmp.path().join("b.gguf.part"), vec![0u8; 50]).unwrap();
    assert_eq!(e.bytes_left(tmp.path()), 150 + 300);
}

#[test]
fn wrong_size_file_is_not_done() {
    let tmp = tempfile::tempdir().unwrap();
    let mut e = entry("m", Kind::Chat, None);
    e.files = vec![spec("a.gguf", 100)];
    std::fs::write(tmp.path().join("a.gguf"), vec![0u8; 10]).unwrap();
    assert_eq!(e.bytes_left(tmp.path()), 100);
}

#[test]
fn serializes_snake_case() {
    let v = serde_json::to_value(Availability::Download { bytes_left: 5 }).unwrap();
    assert_eq!(v["download"]["bytes_left"], 5);
    assert_eq!(serde_json::to_value(Kind::Chat).unwrap(), "chat");
}
