use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ExportFormat;
use crate::book::{Book, BookLine, BookSettings, LineStatus};
use crate::error::AudioError;
use crate::traits::Cancel;

use super::{
    ExportOutcome, ExportProgress, StreamError, export_book, export_book_with_command, plan_export,
    stream_plan,
};

const FAKE_ENCODER_OUTPUT: &str = "SLIMLLM_EXPORT_TEST_OUTPUT";

/// Plans and streams a book into memory; returns the samples, the skipped count and progress.
fn stream_to_memory(book: &Book, book_dir: &Path) -> (Vec<f32>, usize, Vec<ExportProgress>) {
    let plan = plan_export(book, book_dir, &Cancel::new()).unwrap();
    let mut bytes = Vec::new();
    let mut written = 0;
    let mut steps = Vec::new();
    let finished = stream_plan(
        &plan,
        &mut bytes,
        &Cancel::new(),
        &mut |step| steps.push(step),
        &mut written,
    )
    .unwrap();
    assert!(finished);
    let samples: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect();
    assert_eq!(samples.len(), written);
    (samples, plan.lines_skipped, steps)
}

#[test]
fn mixed_rates_and_channels_join_to_the_exact_resampled_length() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (16_000, 1, 1_600, LineStatus::Done, false, false),
            (24_000, 2, 2_400, LineStatus::Done, true, true),
            (44_100, 1, 4_410, LineStatus::Done, false, false),
        ],
        25,
    );

    let plan = plan_export(&book, &book_dir, &Cancel::new()).unwrap();
    assert_eq!(plan.sample_rate, 44_100);
    assert_eq!(plan.pause_samples, 1_103);
    let (samples, skipped, steps) = stream_to_memory(&book, &book_dir);

    assert_eq!(skipped, 0);
    assert_eq!(samples.len(), 3 * 4_410 + 2 * 1_103);
    // Line 2 is anti-phase stereo, so its mono mix is silent; the pauses are silent too.
    let line_two = 4_410 + 1_103..2 * 4_410 + 1_103;
    assert!(samples[line_two].iter().all(|sample| sample.abs() < 1e-7));
    assert!(samples[..4_410].iter().any(|sample| sample.abs() > 0.1));
    assert!(
        samples[2 * (4_410 + 1_103)..]
            .iter()
            .any(|sample| sample.abs() > 0.1)
    );
    assert_eq!(
        steps.iter().map(|step| step.lines_done).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(
        steps
            .windows(2)
            .all(|pair| pair[0].fraction <= pair[1].fraction)
    );
    assert_eq!(steps.last().unwrap().fraction, 1.0);
}

#[test]
fn line_pauses_are_summed_between_lines_without_end_silence() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (1_000, 1, 2, LineStatus::Done, false, false),
            (1_000, 1, 2, LineStatus::Done, false, false),
            (1_000, 1, 2, LineStatus::Done, false, false),
        ],
        5,
    );
    for (index, value) in [0.25_f32, 0.5, 0.75].into_iter().enumerate() {
        write_float_wav(
            &book_dir.join(format!("audio/line-{}.wav", index + 1)),
            1_000,
            &[value, value],
        );
    }

    let (samples, _, _) = stream_to_memory(&book, &book_dir);

    assert_eq!(
        samples,
        [
            0.25, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.75, 0.75,
        ]
    );
    assert_eq!(samples.len(), 6 + 2 * 5);
}

#[test]
fn only_done_lines_are_planned_and_the_others_are_counted_as_skipped() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (24_000, 1, 100, LineStatus::Done, false, false),
            (24_000, 1, 100, LineStatus::Stale, false, false),
            (24_000, 1, 100, LineStatus::Failed, false, false),
            (24_000, 1, 100, LineStatus::None, false, false),
            (24_000, 1, 100, LineStatus::Done, false, false),
        ],
        0,
    );

    let plan = plan_export(&book, &book_dir, &Cancel::new()).unwrap();

    assert_eq!(
        plan.lines
            .iter()
            .map(|line| line.line_number)
            .collect::<Vec<_>>(),
        [1, 5]
    );
    assert_eq!(plan.lines_skipped, 3);
    assert_eq!(stream_to_memory(&book, &book_dir).0.len(), 200);
}

#[test]
fn a_done_line_with_a_missing_wav_names_its_line_number() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[(24_000, 1, 100, LineStatus::Done, false, false)],
        0,
    );
    fs::remove_file(book_dir.join("audio/line-1.wav")).unwrap();

    let error = plan_export(&book, &book_dir, &Cancel::new()).unwrap_err();

    assert!(error.to_string().contains("line 1"), "{error}");
}

#[test]
fn a_bad_wav_header_on_a_late_line_is_reported_before_ffmpeg_starts() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (24_000, 1, 100, LineStatus::Done, false, false),
            (24_000, 1, 100, LineStatus::Done, false, false),
            (24_000, 1, 100, LineStatus::Done, false, false),
        ],
        0,
    );
    fs::write(book_dir.join("audio/line-3.wav"), b"not a wav file").unwrap();
    let started = Arc::new(AtomicBool::new(false));
    let started_for_command = Arc::clone(&started);

    let error = export_book_with_command(
        &book,
        &book_dir,
        &root.path().join("never.mp3"),
        ExportFormat::Mp3,
        &Cancel::new(),
        |_| {},
        move |_, _, _, _| {
            started_for_command.store(true, Ordering::SeqCst);
            Command::new("slimllm-must-not-start")
        },
    )
    .unwrap_err();

    assert!(error.to_string().contains("line 3"), "{error}");
    assert!(!started.load(Ordering::SeqCst));
}

#[test]
fn a_bad_sample_found_while_streaming_stops_the_encoder_and_names_the_line() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (24_000, 1, 100, LineStatus::Done, false, false),
            (24_000, 1, 100, LineStatus::Done, false, false),
        ],
        0,
    );
    // A valid header with a sample that is not a number: only decoding finds it.
    write_float_wav(&book_dir.join("audio/line-2.wav"), 24_000, &[0.1, f32::NAN]);
    let output = root.path().join("bad-sample.mp3");
    let partial_path = Arc::new(Mutex::new(None::<PathBuf>));
    let partial_for_command = Arc::clone(&partial_path);

    let error = export_book_with_command(
        &book,
        &book_dir,
        &output,
        ExportFormat::Mp3,
        &Cancel::new(),
        |_| {},
        move |partial, _rate, _format, _title| {
            *partial_for_command.lock().unwrap() = Some(partial.to_path_buf());
            fake_encoder(partial)
        },
    )
    .unwrap_err();

    assert!(
        matches!(error, AudioError::ExportLine { line_number: 2, .. }),
        "{error}"
    );
    assert!(!output.exists());
    let partial = partial_path.lock().unwrap().clone().unwrap();
    assert!(!partial.exists());
}

#[test]
fn a_broken_pipe_is_reported_as_a_pipe_error_not_a_line_error() {
    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[(24_000, 1, 100, LineStatus::Done, false, false)],
        0,
    );
    let plan = plan_export(&book, &book_dir, &Cancel::new()).unwrap();

    let result = stream_plan(&plan, &mut Broken, &Cancel::new(), &mut |_| {}, &mut 0);

    assert!(matches!(result, Err(StreamError::Pipe(_))));
}

#[test]
fn no_finished_lines_returns_a_plain_error() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[
            (24_000, 1, 100, LineStatus::Stale, false, false),
            (24_000, 1, 100, LineStatus::Failed, false, false),
        ],
        0,
    );

    let error = export_book(
        &book,
        &book_dir,
        &root.path().join("empty.mp3"),
        ExportFormat::Mp3,
        "ffmpeg-must-not-run",
        &Cancel::new(),
        |_| {},
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "No finished lines are available to export."
    );
}

#[test]
fn cancellation_kills_the_child_and_removes_its_partial_output() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[(24_000, 1, 2, LineStatus::Done, false, false)],
        0,
    );
    let output = root.path().join("cancelled.mp3");
    let cancel = Cancel::new();
    let partial_path = Arc::new(Mutex::new(None::<PathBuf>));
    let partial_for_command = Arc::clone(&partial_path);

    let outcome = export_book_with_command(
        &book,
        &book_dir,
        &output,
        ExportFormat::Mp3,
        &cancel,
        |progress| {
            assert!((0.0..=1.0).contains(&progress.fraction));
            cancel.cancel();
        },
        move |partial, _rate, _format, _title| {
            *partial_for_command.lock().unwrap() = Some(partial.to_path_buf());
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "export::tests::fake_encoder_child",
                    "--nocapture",
                ])
                .env(FAKE_ENCODER_OUTPUT, partial);
            command
        },
    )
    .unwrap();

    assert!(matches!(outcome, ExportOutcome::Cancelled));
    assert!(!output.exists());
    let partial = partial_path.lock().unwrap().clone().unwrap();
    assert!(!partial.exists());
}

#[test]
fn a_missing_ffmpeg_has_a_clear_error_and_leaves_no_output() {
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let book = book_with_wavs(
        &book_dir,
        &[(24_000, 1, 100, LineStatus::Done, false, false)],
        0,
    );
    let output = root.path().join("missing-ffmpeg.mp3");

    let error = export_book(
        &book,
        &book_dir,
        &output,
        ExportFormat::Mp3,
        "slimllm-no-such-ffmpeg-9-11",
        &Cancel::new(),
        |_| {},
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "FFmpeg was not found. Set [audio] ffmpeg in the config to its full path, or put ffmpeg on PATH."
    );
    assert!(!output.exists());
    assert!(fs::read_dir(root.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("partial")
    }));
}

#[test]
#[ignore = "requires FFmpeg"]
fn real_ffmpeg_exports_mp3_and_m4b_that_decode_cleanly() {
    let ffmpeg = if Path::new(r"C:\ffmpeg\bin\ffmpeg.exe").is_file() {
        r"C:\ffmpeg\bin\ffmpeg.exe".to_owned()
    } else {
        "ffmpeg".to_owned()
    };
    let root = tempfile::tempdir().unwrap();
    let book_dir = root.path().join("book");
    let lines: Vec<(u32, u16, usize, LineStatus, bool, bool)> = (0..20)
        .map(|index| {
            let sample_rate = match index % 3 {
                0 => 16_000,
                1 => 24_000,
                _ => 44_100,
            };
            let channels = if index % 2 == 0 { 1 } else { 2 };
            let frames = (sample_rate / 10) as usize;
            let float32 = index % 4 == 1;
            let anti_phase = channels == 2 && float32;
            (
                sample_rate,
                channels,
                frames,
                LineStatus::Done,
                anti_phase,
                float32,
            )
        })
        .collect();
    let book = book_with_wavs(&book_dir, &lines, 10);

    for (format, extension) in [(ExportFormat::Mp3, "mp3"), (ExportFormat::M4b, "m4b")] {
        let output = root.path().join(format!("output.{extension}"));
        let outcome = export_book(
            &book,
            &book_dir,
            &output,
            format,
            &ffmpeg,
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        let report = match outcome {
            ExportOutcome::Completed(report) => report,
            ExportOutcome::Cancelled => panic!("the FFmpeg export was cancelled"),
        };
        assert_eq!(report.lines_exported, 20);
        assert_eq!(report.lines_skipped, 0);
        assert_eq!(report.sample_rate, 44_100);
        assert!(output.is_file());
        assert!(fs::metadata(&output).unwrap().len() > 0);

        let mut decode = Command::new(&ffmpeg);
        decode
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&output)
            .args(["-f", "null", "-"]);
        let decoded = decode.output().unwrap();
        assert!(
            decoded.status.success(),
            "FFmpeg could not decode {}: {}",
            output.display(),
            String::from_utf8_lossy(&decoded.stderr)
        );
    }
}

#[test]
fn fake_encoder_child() {
    let Some(output) = std::env::var_os(FAKE_ENCODER_OUTPUT) else {
        return;
    };
    let mut file = File::create(output).unwrap();
    let mut stdin = std::io::stdin().lock();
    let mut first_sample = [0; 4];
    stdin.read_exact(&mut first_sample).unwrap();
    file.write_all(&first_sample).unwrap();
    std::thread::sleep(Duration::from_secs(30));
}

fn book_with_wavs(
    folder: &Path,
    lines: &[(u32, u16, usize, LineStatus, bool, bool)],
    pause_line_ms: u32,
) -> Book {
    fs::create_dir_all(folder.join("audio")).unwrap();
    let lines: Vec<BookLine> = lines
        .iter()
        .enumerate()
        .map(
            |(index, (rate, channels, frames, status, anti_phase, float32))| {
                let id = format!("line-{}", index + 1);
                write_sine_wav(
                    &folder.join("audio").join(format!("{id}.wav")),
                    *rate,
                    *channels,
                    *frames,
                    *anti_phase,
                    *float32,
                );
                let mut line = BookLine::new(&id, format!("Line {}.", index + 1), None);
                line.status = *status;
                line.audio = Some(format!("audio/{id}.wav"));
                line.audio_engine = Some(format!("test-engine-{rate}"));
                line
            },
        )
        .collect();
    Book::new(
        "Sample book",
        "Sample source.",
        BookSettings {
            pause_line_ms,
            ..BookSettings::default()
        },
        lines,
    )
    .unwrap()
}

fn write_sine_wav(
    path: &Path,
    sample_rate: u32,
    channels: u16,
    frames: usize,
    anti_phase: bool,
    float32: bool,
) {
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: if float32 { 32 } else { 16 },
        sample_format: if float32 {
            hound::SampleFormat::Float
        } else {
            hound::SampleFormat::Int
        },
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for frame in 0..frames {
        let phase = std::f32::consts::TAU * 440.0 * frame as f32 / sample_rate as f32;
        let sample = phase.sin() * 0.5;
        for channel in 0..channels {
            let value = if anti_phase && channel == 1 {
                -sample
            } else {
                sample
            };
            if float32 {
                writer.write_sample(value).unwrap();
            } else {
                writer
                    .write_sample((value * f32::from(i16::MAX)).round() as i16)
                    .unwrap();
            }
        }
    }
    writer.finalize().unwrap();
}

/// The test binary itself, run as an encoder that reads one sample and then waits.
fn fake_encoder(partial: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "export::tests::fake_encoder_child",
            "--nocapture",
        ])
        .env(FAKE_ENCODER_OUTPUT, partial);
    command
}

fn write_float_wav(path: &Path, sample_rate: u32, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}
