use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use safetensors::{Dtype, SafeTensors};

use super::{IndexTts2Engine, SAMPLE_RATE};
use crate::engines::indextts::Paths;
use crate::error::AudioError;
use crate::traits::{Cancel, Device, SpeakRequest, SpeechEngine, VoiceRef};

const LINE: &str = "The old lighthouse keeper climbed the stairs slowly, counting every step. When he reached the top, the sea was calm and the first stars were coming out.";
const CLIPS: [&str; 3] = ["Man01", "Woman11", "Girl04"];

#[test]
#[ignore = "needs the IndexTTS-2 model files, real-clip goldens and CUDA"]
fn indextts_speaks_a_full_line_with_three_reference_clips() {
    let paths = Paths::from_env();
    let input_dir = PathBuf::from(r"C:\SlimLLM-test\build\17.16\input");
    let output_dir = env_path(
        "SLIMLLM_INDEXTTS_OUTPUT_DIR",
        r"C:\SlimLLM-test\indextts-1716",
    );
    let log_path = env_path(
        "SLIMLLM_INDEXTTS_SPEED_LOG",
        r"C:\SlimLLM-test\build\logs\17.16-speed.log",
    );
    fs::create_dir_all(&input_dir).expect("create IndexTTS test input folder");
    fs::create_dir_all(&output_dir).expect("create IndexTTS test output folder");
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).expect("create IndexTTS metrics folder");
    }
    let input_wavs = CLIPS
        .iter()
        .map(|name| {
            let path = input_dir.join(format!("{name}.wav"));
            write_float_wav(&paths.golden_clip(name), "audio_22k", &path);
            path
        })
        .collect::<Vec<_>>();

    let mut engine =
        IndexTts2Engine::load(&paths.model_dir, &paths.converted_dir, Device::Gpu, None)
            .expect("load IndexTTS-2 engine");
    let cancel = Cancel::new();
    for (index, (name, wav)) in CLIPS.iter().zip(&input_wavs).enumerate() {
        let voice = VoiceRef::Clip {
            wav: wav.clone(),
            transcript: None,
        };
        let request = SpeakRequest {
            text: LINE,
            voice: &voice,
            speed: 1.0,
            style: None,
            seed: Some(17_160 + index as u64),
        };
        let mut samples = Vec::new();
        let started = Instant::now();
        engine
            .synthesize(&request, &cancel, &mut |chunk| {
                samples.extend_from_slice(chunk)
            })
            .unwrap_or_else(|error| panic!("IndexTTS-2 failed on {name}: {error}"));
        engine
            .device
            .synchronize()
            .expect("synchronize IndexTTS CUDA work");
        assert!(!samples.is_empty(), "{name} produced no audio");
        let elapsed = started.elapsed().as_secs_f64();
        let audio_seconds = samples.len() as f64 / f64::from(SAMPLE_RATE);
        let rtf = elapsed / audio_seconds;
        let vram_mib = used_gpu_memory_mib().expect("query nvidia-smi GPU memory");
        let output = output_dir.join(format!("{name}.wav"));
        slimllm_sound::wav::write_wav(&output, SAMPLE_RATE, &samples)
            .unwrap_or_else(|error| panic!("write {}: {error}", output.display()));
        let line = format!(
            "{name}: elapsed={elapsed:.3}s audio={audio_seconds:.3}s RTF={rtf:.3} VRAM={vram_mib}MiB output={}\n",
            output.display()
        );
        print!("{line}");
        append_metrics(&log_path, &line);
    }
}

fn write_float_wav(safetensors_path: &Path, tensor_name: &str, wav_path: &Path) {
    let bytes = fs::read(safetensors_path).expect("read IndexTTS clip golden");
    let tensors = SafeTensors::deserialize(&bytes).expect("decode IndexTTS clip golden");
    let view = tensors.tensor(tensor_name).expect("find audio_22k golden");
    assert_eq!(view.dtype(), Dtype::F32);
    assert_eq!(view.shape().len(), 1);
    let samples = view
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect::<Vec<_>>();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(wav_path, spec).expect("create clip test WAV");
    for sample in samples {
        writer
            .write_sample(sample)
            .expect("write clip test WAV sample");
    }
    writer.finalize().expect("finish clip test WAV");
}

fn used_gpu_memory_mib() -> Option<u64> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()?
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

fn append_metrics(path: &Path, line: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("open IndexTTS speed log");
    file.write_all(line.as_bytes())
        .expect("append IndexTTS speed log");
}

fn env_path(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}

#[test]
#[ignore = "needs the IndexTTS-2 model files in the models folder, a clip in Voices and CUDA"]
fn the_factory_lists_loads_and_speaks_with_indextts2() {
    use crate::engines::RealFactory;
    use crate::traits::EngineFactory;
    use slimllm_core::audio_config::AudioConfig;

    let data = tempfile::tempdir().expect("temp data folder");
    let cfg = AudioConfig {
        models_dir: Some(PathBuf::from(r"C:\Models\Audio")),
        ..AudioConfig::default()
    };
    let factory = RealFactory::new(data.path());
    let entry = factory
        .installed(&cfg)
        .into_iter()
        .find(|entry| entry.id == "indextts2")
        .expect("indextts2 is listed as installed");
    assert_eq!(entry.engine, "indextts2");
    let mut engine = factory
        .load(&entry, Device::Gpu)
        .expect("factory loads indextts2");
    assert!(engine.info().can_clone);
    let wav = fs::read_dir(r"C:\Voices")
        .expect("Voices folder")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "wav"))
        .expect("a wav in Voices");
    let voice = VoiceRef::Clip {
        wav,
        transcript: None,
    };
    let request = SpeakRequest {
        text: "The old lighthouse keeper climbed the stairs.",
        voice: &voice,
        speed: 1.0,
        style: None,
        seed: Some(17_170),
    };
    let mut samples = 0;
    engine
        .synthesize(&request, &Cancel::new(), &mut |chunk| {
            samples += chunk.len()
        })
        .expect("speak one sentence");
    assert!(samples > SAMPLE_RATE as usize, "got {samples} samples");
}

#[test]
#[ignore = "needs the IndexTTS-2 model files, real-clip goldens and CUDA"]
fn the_second_run_of_a_clip_reads_the_cache_and_writes_no_second_file() {
    let paths = Paths::from_env();
    let work = PathBuf::from(r"C:\SlimLLM-test\build\17.17\cache-test");
    let cache_dir = work.join("cache");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).expect("create cache test folder");
    let wav = work.join("Man01.wav");
    write_float_wav(&paths.golden_clip("Man01"), "audio_22k", &wav);

    let mut engine = IndexTts2Engine::load(
        &paths.model_dir,
        &paths.converted_dir,
        Device::Gpu,
        Some(cache_dir.clone()),
    )
    .expect("load IndexTTS-2 engine");
    let cancel = Cancel::new();
    let voice = VoiceRef::Clip {
        wav,
        transcript: None,
    };
    let request = SpeakRequest {
        text: "The old lighthouse keeper climbed the stairs.",
        voice: &voice,
        speed: 1.0,
        style: None,
        seed: Some(17_170),
    };
    let timed = |engine: &mut IndexTts2Engine| {
        let mut samples = Vec::new();
        let started = Instant::now();
        engine
            .synthesize(&request, &cancel, &mut |chunk| {
                samples.extend_from_slice(chunk)
            })
            .expect("speak");
        (started.elapsed().as_secs_f64(), samples)
    };
    let (first, first_audio) = timed(&mut engine);
    assert_eq!(fs::read_dir(&cache_dir).expect("cache folder").count(), 1);
    engine.memory.clear();
    let (second, second_audio) = timed(&mut engine);
    assert_eq!(fs::read_dir(&cache_dir).expect("cache folder").count(), 1);
    println!("first run {first:.2}s, second run (disk cache) {second:.2}s");
    assert_eq!(first_audio.len(), second_audio.len());
}

#[test]
#[ignore = "needs the IndexTTS-2 model files, real-clip goldens and CUDA"]
fn a_cancel_stops_inside_the_gpt_and_cfm_loops_and_the_engine_still_speaks() {
    let paths = Paths::from_env();
    let work = tempfile::tempdir().expect("temp folder");
    let wav = work.path().join("Man01.wav");
    write_float_wav(&paths.golden_clip("Man01"), "audio_22k", &wav);
    let mut engine =
        IndexTts2Engine::load(&paths.model_dir, &paths.converted_dir, Device::Gpu, None)
            .expect("load IndexTTS-2 engine");
    engine.clip_conditioning(&wav).expect("read the clip");
    let voice = VoiceRef::Clip {
        wav,
        transcript: None,
    };
    let mut request = SpeakRequest {
        text: LINE,
        voice: &voice,
        speed: 1.0,
        style: None,
        seed: Some(17_180),
    };
    // Early ones land in the GPT loop, later ones in the CFM loop or the vocoder.
    for delay_ms in [500_u64, 4_000, 8_000, 10_000, 12_000] {
        let cancel = Cancel::new();
        let remote = cancel.clone();
        let delay = std::time::Duration::from_millis(delay_ms);
        let started = Instant::now();
        let timer = std::thread::spawn(move || {
            std::thread::sleep(delay);
            remote.cancel();
        });
        let outcome = engine.synthesize(&request, &cancel, &mut |_| {});
        let late = started.elapsed().as_secs_f64() - delay.as_secs_f64();
        timer.join().expect("cancel timer");
        println!("cancel after {delay_ms} ms: {outcome:?}, returned {late:.2}s later");
        if late > 0.0 {
            assert!(matches!(outcome, Err(AudioError::Cancelled)), "{outcome:?}");
        }
        assert!(late < 3.0, "stopped {late:.2}s after the cancel");
    }
    request.text = "The old lighthouse keeper climbed the stairs.";
    let mut samples = 0;
    engine
        .synthesize(&request, &Cancel::new(), &mut |chunk| {
            samples += chunk.len()
        })
        .expect("speak after a cancel");
    assert!(samples > SAMPLE_RATE as usize, "got {samples} samples");
}
