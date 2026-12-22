use std::io::BufReader;

use super::*;

/// Reads the archive back the way the engine library does: candle's pickle reader plus zip.
fn read_back(archive: &[u8]) -> (Vec<usize>, Vec<f32>) {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).unwrap();
    let mut stack = candle_core::pickle::Stack::empty();
    let pkl = zip.by_name("archive/data.pkl").unwrap();
    stack.read_loop(&mut BufReader::new(pkl)).unwrap();
    let object = stack.finalize().unwrap();
    let name = candle_core::pickle::Object::Unicode(String::new());
    let info = object
        .into_tensor_info(name, Path::new("archive/data"))
        .unwrap()
        .expect("a tensor");
    assert_eq!(info.dtype, candle_core::DType::F32);
    let shape = info.layout.shape().dims().to_vec();
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name(&info.path).unwrap(), &mut data).unwrap();
    let values = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    (shape, values)
}

#[test]
fn a_voice_pack_survives_the_round_trip() {
    let values: Vec<f32> = (0..6 * 256).map(|n| n as f32 * 0.001 - 0.7).collect();
    let archive = tensor_archive(&[6, 1, 256], &values).unwrap();
    let (shape, back) = read_back(&archive);
    assert_eq!(shape, vec![6, 1, 256]);
    assert_eq!(back, values);
}

#[test]
fn a_flat_tensor_works_too() {
    let archive = tensor_archive(&[4], &[1.0, 2.0, 3.0, 4.0]).unwrap();
    assert_eq!(read_back(&archive), (vec![4], vec![1.0, 2.0, 3.0, 4.0]));
}

#[test]
fn a_pack_file_is_read_through_safetensors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.safetensors");
    let tensor =
        candle_core::Tensor::from_vec(vec![0.5f32; 512], (2, 1, 256), &Device::Cpu).unwrap();
    candle_core::safetensors::save(
        &std::collections::HashMap::from([("root".to_owned(), tensor)]),
        &path,
    )
    .unwrap();
    let (shape, values) = read_back(&pack_to_pt(&path).unwrap());
    assert_eq!(shape, vec![2, 1, 256]);
    assert!(values.iter().all(|v| *v == 0.5));
}

#[test]
fn pickle_packs_are_refused_before_reading() {
    let error = pack_to_pt(Path::new("voice.pt")).unwrap_err();
    assert!(matches!(error, AudioError::PickleRefused { .. }), "{error}");
}
