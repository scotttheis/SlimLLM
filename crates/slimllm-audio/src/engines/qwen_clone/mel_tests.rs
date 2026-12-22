use candle_core::{DType, Device};
use safetensors::{Dtype, SafeTensors};

use super::{reflect_pad, speaker_mel};

#[test]
fn reflect_padding_excludes_edge_samples() {
    assert_eq!(
        reflect_pad(&[1.0, 2.0, 3.0, 4.0], 2).unwrap(),
        [3.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0]
    );
    assert_eq!(
        reflect_pad(&[1.0, 2.0, 3.0, 4.0], 3).unwrap(),
        [4.0, 3.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0]
    );
    assert_eq!(reflect_pad(&[1.0], 0).unwrap(), [1.0]);
}

#[test]
fn reflect_padding_rejects_padding_at_least_input_length() {
    assert!(reflect_pad(&[], 1).is_err());
    assert!(reflect_pad(&[1.0, 2.0], 2).is_err());
}

#[test]
fn speaker_mel_rejects_short_or_nonfinite_audio() {
    assert!(speaker_mel(&[]).is_err());
    assert!(speaker_mel(&[0.0; 384]).is_err());
    assert!(speaker_mel(&[f32::NAN; 512]).is_err());
    assert!(speaker_mel(&[f32::INFINITY; 512]).is_err());
}

#[test]
fn speaker_mel_silence_has_log_floor_and_truncates_partial_frames() {
    for (samples, frames) in [(385, 1), (511, 1), (512, 2)] {
        let mel = speaker_mel(&vec![0.0; samples]).unwrap();
        assert_eq!(mel.dims(), [1, frames, 128]);
        assert!(
            mel.flatten_all()
                .unwrap()
                .to_vec1::<f32>()
                .unwrap()
                .iter()
                .all(|value| (*value - (-11.512_925_f32)).abs() < 1e-6)
        );
    }
}

#[test]
fn mel_matches_official() {
    for clip in ["Man01", "Woman11", "Girl04"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/clone")
            .join(format!("{clip}_mel.safetensors"));
        let bytes = std::fs::read(path).unwrap();
        let fixture = SafeTensors::deserialize(&bytes).unwrap();
        let pcm = fixture.tensor("pcm16").unwrap();
        assert_eq!(pcm.dtype(), Dtype::I16);
        let samples: Vec<f32> = pcm
            .data()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let expected = fixture.tensor("mel").unwrap();
        assert_eq!(expected.dtype(), Dtype::F32);
        let actual = speaker_mel(&samples).unwrap();
        assert_eq!(actual.dims(), expected.shape(), "{clip} shape");
        assert_eq!(actual.dtype(), DType::F32);
        assert!(matches!(actual.device(), Device::Cpu));
        let actual = actual.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        let mut max_abs = 0.0_f32;
        for (value, bytes) in actual.iter().zip(expected.data().as_chunks::<4>().0.iter()) {
            let expected = f32::from_le_bytes(*bytes);
            assert!(value.is_finite(), "{clip}: nonfinite mel");
            max_abs = max_abs.max((value - expected).abs());
        }
        println!("{clip}: max absolute mel error = {max_abs:.9}");
        assert!(max_abs < 1e-3, "{clip}: max absolute mel error {max_abs}");
    }
}
