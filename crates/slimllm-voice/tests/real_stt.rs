//! Real-model acceptance for task 8.26. Ignored by default (needs the Moonshine files and the
//! user's clips with reference texts). Run with
//! `SLIMLLM_VOICE_MODELS=C:/Models/Voice SLIMLLM_VOICE_CLIPS=<folder of ref_<name>.16k.wav>
//!  SLIMLLM_VOICE_REFERENCES=<folder of <name>.reference.txt> cargo test --release -p slimllm-voice --test real_stt -- --ignored`.

use std::path::PathBuf;

use slimllm_sound::wav::read_wav;
use slimllm_voice::stt::MoonshineStt;
use slimllm_voice::traits::{Cancel, Stt};
use slimllm_voice::wer::word_error_rate;

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")))
}

/// The spike's average on these five clips was 1.6 %; the task allows two points more.
const SPIKE_AVERAGE: f32 = 0.016;

#[test]
#[ignore = "needs the Moonshine model, clips and reference texts"]
fn word_error_rate_on_the_five_clips_stays_near_the_spike() {
    let mut stt = MoonshineStt::load(&env_path("SLIMLLM_VOICE_MODELS")).unwrap();
    let (clips, references) = (
        env_path("SLIMLLM_VOICE_CLIPS"),
        env_path("SLIMLLM_VOICE_REFERENCES"),
    );
    let mut total = 0.0;
    let names = [
        "FemaleWoman01",
        "FemaleWoman02",
        "MaleBoy3",
        "MaleMan01",
        "MaleMan03",
    ];
    for name in names {
        let (pcm, rate) = read_wav(&clips.join(format!("ref_{name}.16k.wav"))).unwrap();
        assert_eq!(rate, 16_000);
        let reference =
            std::fs::read_to_string(references.join(format!("{name}.reference.txt"))).unwrap();
        let heard = stt.transcribe(&pcm, &Cancel::new()).unwrap();
        let wer = word_error_rate(&reference, &heard);
        eprintln!("{name}: WER {:.1} % | {heard}", wer * 100.0);
        total += wer;
    }
    let average = total / names.len() as f32;
    eprintln!("average WER {:.1} %", average * 100.0);
    assert!(average <= SPIKE_AVERAGE + 0.02, "average {average}");
}

#[test]
#[ignore = "needs the Moonshine model"]
fn cancel_returns_nothing_and_silence_gives_little() {
    let mut stt = MoonshineStt::load(&env_path("SLIMLLM_VOICE_MODELS")).unwrap();
    let cancel = Cancel::new();
    cancel.set();
    assert_eq!(stt.transcribe(&[0.1; 16_000], &cancel).unwrap(), "");
    assert_eq!(stt.transcribe(&[], &Cancel::new()).unwrap(), "");
}
