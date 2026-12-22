use candle_core::{DType, Device, Tensor};

use super::{CachedClip, cache_key, file_for, read_cached, weights_stamp, write_cached};

fn clip() -> CachedClip {
    let t = |n: usize, shape: &[usize]| {
        let data: Vec<f32> = (0..n).map(|i| i as f32 * 0.5 - 3.0).collect();
        Tensor::from_vec(data, shape, &Device::Cpu).unwrap()
    };
    CachedClip {
        speaker_latents: t(64, &[1, 8, 8]),
        emovec: t(8, &[1, 8]),
        style: t(4, &[1, 4]),
        ref_mel: t(12, &[1, 3, 4]),
        prompt_condition: t(12, &[1, 4, 3]),
    }
}

fn values(tensor: &Tensor) -> Vec<f32> {
    tensor.flatten_all().unwrap().to_vec1::<f32>().unwrap()
}

#[test]
fn a_clip_survives_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let key = cache_key("stamp", b"clip");
    let original = clip();
    write_cached(dir.path(), &key, &original);
    let back = read_cached(dir.path(), &key, &Device::Cpu).unwrap();
    assert_eq!(back.ref_mel.dims(), original.ref_mel.dims());
    assert_eq!(back.speaker_latents.dtype(), DType::F32);
    assert_eq!(
        values(&back.speaker_latents),
        values(&original.speaker_latents)
    );
    assert_eq!(
        values(&back.prompt_condition),
        values(&original.prompt_condition)
    );
    assert!(!dir.path().join(format!("{key}.tmp")).exists());
}

#[test]
fn another_format_version_is_recomputed() {
    let dir = tempfile::tempdir().unwrap();
    let key = cache_key("stamp", b"clip");
    write_cached(dir.path(), &key, &clip());
    let path = file_for(dir.path(), &key);
    let bytes = std::fs::read(&path).unwrap();
    // Same length, so the header offsets stay valid.
    let mut edited = bytes.clone();
    let start = bytes
        .windows(20)
        .position(|w| w == b"\"format_version\":\"1\"")
        .unwrap();
    edited[start + 18] = b'2';
    std::fs::write(&path, edited).unwrap();
    assert!(read_cached(dir.path(), &key, &Device::Cpu).is_none());
}

#[test]
fn a_damaged_or_missing_file_is_recomputed() {
    let dir = tempfile::tempdir().unwrap();
    let key = cache_key("stamp", b"clip");
    assert!(read_cached(dir.path(), &key, &Device::Cpu).is_none());
    write_cached(dir.path(), &key, &clip());
    let path = file_for(dir.path(), &key);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(read_cached(dir.path(), &key, &Device::Cpu).is_none());
    std::fs::write(&path, b"not a safetensors file").unwrap();
    assert!(read_cached(dir.path(), &key, &Device::Cpu).is_none());
}

#[test]
fn a_changed_clip_or_weights_stamp_gives_another_key() {
    let dir = tempfile::tempdir().unwrap();
    let key = cache_key("stamp", b"clip");
    write_cached(dir.path(), &key, &clip());
    assert_ne!(key, cache_key("stamp", b"other clip"));
    assert_ne!(key, cache_key("other stamp", b"clip"));
    assert!(read_cached(dir.path(), &cache_key("stamp", b"other clip"), &Device::Cpu).is_none());
    assert!(read_cached(dir.path(), &cache_key("other stamp", b"clip"), &Device::Cpu).is_none());
}

#[test]
fn the_stamp_follows_file_size() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("w.safetensors");
    std::fs::write(&file, b"abc").unwrap();
    let before = weights_stamp(std::slice::from_ref(&file));
    std::fs::write(&file, b"abcdef").unwrap();
    assert_ne!(before, weights_stamp(std::slice::from_ref(&file)));
    assert!(weights_stamp(&[dir.path().join("none")]).contains("missing"));
}
