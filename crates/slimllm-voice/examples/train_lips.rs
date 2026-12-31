//! Makes the two files behind the lip sync (docs/LIP_SYNC.md):
//!
//! - `train_lips words <cmudict.dict> <words.gz>` packs the CMU word list;
//! - `train_lips sounds <folder> <words.gz> <sounds.bin>` learns what each sound sounds like,
//!   from every `<name>.wav` in the folder and the words said in it in `<name>.txt`;
//! - `train_lips show <file.wav> <words>` prints the sounds found; words like `@HH AH L OW` are
//!   sounds already.

use std::collections::HashMap;
use std::error::Error;
use std::io::Write;
use std::path::Path;

use slimllm_voice::lips::align::Aligner;
use slimllm_voice::lips::features::{Features, Frame, Level, Typical, WIDTH};
use slimllm_voice::lips::model::{Bell, MIXES, Model, PARTS, STATES};
use slimllm_voice::lips::words::{Words, pack};
use slimllm_voice::lips::{LipReader, SILENCE, sound};

type Answer<T> = Result<T, Box<dyn Error>>;

const ROUNDS: usize = 30;
/// Each way a sound can sound is split in two after these rounds.
const SPLIT: [usize; 2] = [12, 18];

struct Clip {
    frames: Vec<Frame>,
    words: Vec<Vec<u8>>,
}

fn wav(path: &Path) -> Answer<(Vec<f32>, u32)> {
    let mut file = hound::WavReader::open(path)?;
    let spec = file.spec();
    let samples: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => file.samples::<f32>().collect(),
        hound::SampleFormat::Int => file
            .samples::<i32>()
            .map(|s| s.map(|s| s as f32 / (1u32 << (spec.bits_per_sample - 1)) as f32))
            .collect(),
    };
    let every = usize::from(spec.channels.max(1));
    let one = samples?.into_iter().step_by(every).collect();
    Ok((one, spec.sample_rate))
}

fn heard(path: &Path) -> Answer<Vec<Frame>> {
    let (samples, rate) = wav(path)?;
    let mut features = Features::new(rate);
    let mut frames = features.push(&samples);
    frames.extend(features.finish());
    Ok(frames)
}

/// The volume that `part` of the frames stay below.
fn volume(frames: &[Frame], part: f32) -> f32 {
    let mut all: Vec<f32> = frames.iter().map(|f| f[0]).collect();
    all.sort_by(f32::total_cmp);
    all[((all.len() - 1) as f32 * part) as usize]
}

/// What one recording is like on average.
fn typical(frames: &[Frame]) -> Typical {
    let (quiet, loud) = (volume(frames, 0.02), volume(frames, 0.98));
    let mut level = Level::new(&Typical {
        shape: std::array::from_fn(|k| frames[frames.len() / 2][k]),
        quiet,
        loud,
    });
    for frame in frames {
        level.settle(&mut frame.clone());
    }
    level.typical().clone()
}

fn average(all: &[Typical]) -> Typical {
    let mean = |get: &dyn Fn(&Typical) -> f32| all.iter().map(get).sum::<f32>() / all.len() as f32;
    Typical {
        shape: std::array::from_fn(|k| mean(&|t| t.shape[k])),
        quiet: mean(&|t| t.quiet),
        loud: mean(&|t| t.loud),
    }
}

/// A first guess: the sounds spread evenly over what is not silent.
fn even(clip: &Clip) -> Vec<usize> {
    let states: Vec<usize> = clip
        .words
        .iter()
        .flatten()
        .flat_map(|s| (0..PARTS).map(|p| usize::from(*s) * PARTS + p))
        .collect();
    let quiet = volume(&clip.frames, 0.2);
    let count = clip.frames.iter().filter(|f| f[0] > quiet).count();
    let mut at = 0;
    let states = clip.frames.iter().map(|frame| {
        if frame[0] <= quiet {
            return usize::from(SILENCE) * PARTS + 1;
        }
        at += 1;
        states[(at - 1) * states.len() / count]
    });
    states.collect()
}

fn bell(frames: &[&Frame], shares: &[f32], floor: &Frame) -> Option<Bell> {
    let weight: f32 = shares.iter().sum();
    if weight < 4.0 {
        return None;
    }
    let mut mean = [0f64; WIDTH];
    let mut square = [0f64; WIDTH];
    for (frame, share) in frames.iter().zip(shares) {
        for k in 0..WIDTH {
            let x = f64::from(frame[k]);
            mean[k] += f64::from(*share) * x;
            square[k] += f64::from(*share) * x * x;
        }
    }
    let weight64 = f64::from(weight);
    Some(Bell {
        share: weight / frames.len() as f32,
        mean: std::array::from_fn(|k| (mean[k] / weight64) as f32),
        spread: std::array::from_fn(|k| {
            let m = mean[k] / weight64;
            ((square[k] / weight64 - m * m) as f32).max(floor[k])
        }),
    })
}

fn split(bells: Vec<Bell>) -> Vec<Bell> {
    let moved = |b: &Bell, by: f32| Bell {
        share: b.share / 2.0,
        mean: std::array::from_fn(|k| b.mean[k] + by * b.spread[k].sqrt()),
        spread: b.spread,
    };
    bells
        .iter()
        .flat_map(|b| [moved(b, -0.2), moved(b, 0.2)])
        .collect()
}

/// Fits the bells of one state to its frames.
fn refit(bells: &[Bell], frames: &[&Frame], floor: &Frame) -> Vec<Bell> {
    let mut bells = bells.to_vec();
    if frames.len() < 8 * bells.len() {
        return bells;
    }
    for _ in 0..if bells.len() > 1 { 3 } else { 1 } {
        let one = Model::new(Typical::default(), vec![bells.clone()]);
        let mut shares = vec![Vec::with_capacity(frames.len()); bells.len()];
        for frame in frames {
            let fit = one.fit(0, frame);
            for (share, each) in shares.iter_mut().zip(one.each(0, frame)) {
                share.push((each - fit).exp());
            }
        }
        for (old, shares) in bells.iter_mut().zip(&shares) {
            if let Some(new) = bell(frames, shares, floor) {
                *old = new;
            }
        }
    }
    bells
}

fn aligned(clips: &[Clip], model: &Model) -> Vec<Vec<usize>> {
    let size = clips.len().div_ceil(8);
    std::thread::scope(|scope| {
        let work: Vec<_> = clips
            .chunks(size)
            .map(|some| {
                scope.spawn(move || {
                    let states = some.iter().map(|clip| {
                        let mut aligner = Aligner::new(&clip.words);
                        for frame in &clip.frames {
                            aligner.push(model, frame);
                        }
                        aligner.states()
                    });
                    states.collect::<Vec<_>>()
                })
            })
            .collect();
        work.into_iter()
            .flat_map(|one| one.join().unwrap())
            .collect()
    })
}

fn train(folder: &Path, words: &Words) -> Answer<Model> {
    let mut clips = Vec::new();
    let mut voices = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(folder)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(path.with_extension("txt"))?;
        let mut frames = heard(&path)?;
        let voice = typical(&frames);
        for frame in &mut frames {
            for (part, usual) in frame.iter_mut().zip(&voice.shape) {
                *part -= usual;
            }
        }
        voices.push(voice);
        clips.push(Clip {
            frames,
            words: words.sounds(&text),
        });
    }
    let all: Vec<&Frame> = clips.iter().flat_map(|c| &c.frames).collect();
    let nothing = [f32::MIN_POSITIVE; WIDTH];
    let whole = bell(&all, &vec![1.0; all.len()], &nothing).ok_or("no speech")?;
    let floor: Frame = whole.spread.map(|v| v * 0.02);
    println!(
        "{} clips, {:.1} minutes",
        clips.len(),
        all.len() as f32 / 6000.0
    );
    let mut states = vec![vec![whole]; STATES];
    for round in 0..ROUNDS {
        let labels = if round == 0 {
            clips.iter().map(even).collect()
        } else {
            aligned(&clips, &Model::new(Typical::default(), states.clone()))
        };
        let mut found: HashMap<usize, Vec<&Frame>> = HashMap::new();
        for (state, frame) in labels.iter().flatten().zip(&all) {
            found.entry(*state).or_default().push(frame);
        }
        for (state, bells) in states.iter_mut().enumerate() {
            if SPLIT.contains(&round) {
                *bells = split(std::mem::take(bells));
            }
            if let Some(frames) = found.get(&state) {
                *bells = refit(bells, frames, &floor);
            }
        }
    }
    assert!(states.iter().all(|s| s.len() == MIXES));
    Ok(Model::new(average(&voices), states))
}

fn show(path: &Path, text: &str) -> Answer<()> {
    let (samples, rate) = wav(path)?;
    let mut reader = LipReader::new()?;
    if let Some(sounds) = text.strip_prefix('@') {
        let words = sounds.split_whitespace().filter_map(sound);
        let words: Vec<Vec<u8>> = words.map(|s| vec![s]).collect();
        reader.begin_sounds(&words, rate);
    } else {
        reader.begin(text, rate);
    }
    let started = std::time::Instant::now();
    for piece in samples.chunks(rate as usize / 12) {
        reader.push(piece);
    }
    let cues = reader.finish();
    eprintln!("{:?}", started.elapsed());
    for cue in cues {
        println!(
            "{:.3} {:.3} {} {:.2}",
            cue.start, cue.end, cue.sound, cue.loud
        );
    }
    Ok(())
}

fn unpacked(path: &str) -> Answer<Words> {
    let list = std::io::read_to_string(flate2::read::GzDecoder::new(std::fs::File::open(path)?))?;
    Ok(Words::new(list))
}

fn main() -> Answer<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["words", from, to] => {
            let list = pack(&std::fs::read_to_string(from)?);
            let file = std::fs::File::create(to)?;
            let mut packed = flate2::write::GzEncoder::new(file, flate2::Compression::best());
            packed.write_all(list.as_bytes())?;
            packed.finish()?;
        }
        ["sounds", folder, words, to] => {
            let model = train(Path::new(folder), &unpacked(words)?)?;
            std::fs::write(to, model.write())?;
        }
        ["show", file, text] => show(Path::new(file), text)?,
        _ => return Err("train_lips words | sounds | show (see the top of the file)".into()),
    }
    Ok(())
}
