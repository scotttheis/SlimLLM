//! The `voice` commands that use the speakers or the microphone.

use super::*;

pub(super) fn devices(ctx: &Ctx) -> anyhow::Result<()> {
    let config = &ctx.config.voice;
    let pick = |chosen: &str| {
        if chosen.is_empty() {
            "default".to_string()
        } else {
            chosen.to_string()
        }
    };
    println!(
        "Microphones (config picks: {}):",
        pick(&config.input_device)
    );
    let inputs = slimllm_voice::sound::input_device_names();
    for name in &inputs {
        println!("  {name}");
    }
    if inputs.is_empty() {
        println!("  (none found)");
    }
    println!("Speakers (config picks: {}):", pick(&config.output_device));
    let outputs = slimllm_voice::sound::output_device_names();
    for name in &outputs {
        println!("  {name}");
    }
    if outputs.is_empty() {
        println!("  (none found)");
    }
    Ok(())
}

pub(super) fn test_tone(ctx: &Ctx) -> anyhow::Result<()> {
    use slimllm_voice::sound::{AudioOut, CpalOut};
    let speakers =
        CpalOut::new(&ctx.config.voice.output_device).context("cannot open the speakers")?;
    let rate = 24_000u32;
    let tone: Vec<f32> = (0..rate)
        .map(|n| {
            let fade = (n.min(rate - n) as f32 / 2_400.0).min(1.0);
            (2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin() * 0.3 * fade
        })
        .collect();
    speakers.play(&tone, rate)?;
    println!("playing a 440 Hz tone for one second...");
    while speakers.is_playing() {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("done");
    Ok(())
}

pub(super) fn record(ctx: &Ctx, seconds: u32, wav: &Path, force: bool) -> anyhow::Result<()> {
    use slimllm_voice::audio_in::MicIn;
    use slimllm_voice::traits::{AudioIn, FRAME_SAMPLES, INPUT_RATE};
    if !(1..=600).contains(&seconds) {
        bail!("seconds must be between 1 and 600");
    }
    if !wav.is_absolute() {
        bail!("the .wav path must be a full path");
    }
    if wav.exists() && !force {
        bail!("{} exists; add --force to replace it", wav.display());
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<[f32; FRAME_SAMPLES]>(256);
    let mut mic = MicIn::new(&ctx.config.voice.input_device);
    mic.start(tx).context("cannot open the microphone")?;
    println!("recording {seconds} s...");
    let wanted = seconds as usize * INPUT_RATE as usize;
    let mut samples: Vec<f32> = Vec::with_capacity(wanted);
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(u64::from(seconds) + 5);
    while samples.len() < wanted {
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(frame) => samples.extend_from_slice(&frame),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                if std::time::Instant::now() < deadline => {}
            Err(_) => break,
        }
    }
    let lost = mic.is_lost();
    let dropped = mic.dropped_frames();
    mic.stop();
    if lost {
        eprintln!("the microphone stopped working during the recording");
    }
    if samples.is_empty() {
        bail!("no audio arrived (is the microphone allowed in Windows privacy settings?)");
    }
    samples.truncate(wanted);
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    slimllm_voice::sound::wav::write_wav(wav, INPUT_RATE, &samples)?;
    println!(
        "wrote {} ({:.1} s, peak level {:.2}, {dropped} frames dropped)",
        wav.display(),
        samples.len() as f32 / INPUT_RATE as f32,
        peak
    );
    Ok(())
}

pub(super) fn listen(
    ctx: &Ctx,
    models_dir: &Path,
    places: &slimllm_core::models::places::Places,
) -> anyhow::Result<()> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};

    use slimllm_voice::audio_in::MicIn;
    use slimllm_voice::file_in::FileMic;
    use slimllm_voice::manifest::model_folder;
    use slimllm_voice::segmenter::{SegmentEvent, Segmenter, SegmenterSettings};
    use slimllm_voice::stt::{MoonshineStt, enough_words};
    use slimllm_voice::traits::{AudioIn, Cancel, FRAME_SAMPLES, Stt};
    use slimllm_voice::vad::SileroVad;

    let config = &ctx.config.voice;
    println!("Loading the listening models...");
    let mut vad = SileroVad::load_from(&model_folder("silero-vad", models_dir, places))
        .context("cannot load the voice activity model")?;
    let mut stt = MoonshineStt::load_from(&model_folder("moonshine-base-en", models_dir, places))
        .context("cannot load the listening model")?;
    let mut segmenter = Segmenter::new(SegmenterSettings::from_config(config));
    let mut input: Box<dyn AudioIn> = match config.input_file() {
        Some(file) => Box::new(FileMic::open(Path::new(file), true)?),
        None => Box::new(MicIn::new(&config.input_device)),
    };
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                let _ = runtime.block_on(tokio::signal::ctrl_c());
            }
            stop.store(true, Ordering::SeqCst);
        });
    }
    let (tx, rx) = sync_channel::<[f32; FRAME_SAMPLES]>(256);
    input.start(tx).context("cannot start the microphone")?;
    println!("Listening (Ctrl-C to stop)...");
    let say = |event: Option<SegmentEvent>, stt: &mut MoonshineStt| match event {
        Some(SegmentEvent::Started) => println!("  hearing..."),
        Some(SegmentEvent::TooShort) => println!("  (too short, ignored)"),
        Some(SegmentEvent::Finished(pcm)) => match stt.transcribe(&pcm, &Cancel::new()) {
            Ok(text) if enough_words(&text) => println!("> {text}"),
            Ok(text) => println!("  (ignored: {text:?})"),
            Err(error) => eprintln!("  listening failed: {error}"),
        },
        None => {}
    };
    while !stop.load(Ordering::SeqCst) {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(frame) => say(segmenter.feed(&frame, &mut vad), &mut stt),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                say(segmenter.flush(), &mut stt);
                break;
            }
        }
    }
    input.stop();
    println!("Stopped.");
    Ok(())
}
