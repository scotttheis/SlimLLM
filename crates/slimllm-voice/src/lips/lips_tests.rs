use std::time::Duration;

use super::*;

fn names(sounds: &[u8]) -> String {
    let names: Vec<&str> = sounds.iter().map(|s| SOUNDS[usize::from(*s)]).collect();
    names.join(" ")
}

fn read(text: &str) -> Vec<String> {
    let words = Words::built_in().unwrap();
    words.sounds(text).iter().map(|w| names(w)).collect()
}

#[test]
fn words_become_sounds() {
    assert_eq!(read("Hello, world!"), ["HH AH L OW", "W ER L D"]);
    assert_eq!(read("Bob's"), ["B AA B Z"]);
    assert!(read(" ... ").is_empty());
}

#[test]
fn every_sound_survives_packing() {
    for sound in 0..SILENCE {
        let line = format!("a {}\n", words::letter(sound));
        assert_eq!(Words::new(line).find("a"), Some(vec![sound]));
    }
    let list = words::pack("b B IY1 # letter\nab(2) AH0 B\na AH0\nab AE1 B\na.b. EY1 B IY1\n");
    assert_eq!(list, "a C\nab BG\nb GR\n");
    let list = Words::new(list);
    assert_eq!(names(&list.find("ab").unwrap()), "AE B");
    for missing in ["", "0", "aa", "c"] {
        assert_eq!(list.find(missing), None, "{missing}");
    }
}

#[test]
fn unknown_words_are_guessed() {
    // Capitals inside a word, letters said one by one, and two words written as one.
    assert_eq!(read("SlimLLM"), ["S L IH M", "EH L", "EH L", "EH M"]);
    assert_eq!(read("GPU"), ["JH IY", "P IY", "Y UW"]);
    assert_eq!(read("windowframe"), ["W IH N D OW F R EY M"]);
    assert_eq!(names(&spelling::guess("zorbake")), "Z AO R B EY K");
    assert_eq!(names(&spelling::guess("phinny")), "F IH N IY");
}

#[test]
fn numbers_are_read_out() {
    for (written, said) in [
        ("0", "zero"),
        ("42", "forty two"),
        ("1,205", "one thousand two hundred five"),
        ("1984", "nineteen eighty four"),
        ("1905", "nineteen oh five"),
        ("2026", "two thousand twenty six"),
        ("3.14", "three point one four"),
        ("10:05", "ten oh five"),
        ("7:00", "seven"),
        ("$5", "five dollars"),
        ("50%", "fifty percent"),
        ("21st", "twenty first"),
        ("30th", "thirtieth"),
        ("007", "zero zero seven"),
        ("99999999999999999999999", &["nine"; 23].join(" ")),
        ("a 4.", "a four ."),
        ("1.2.3", "one point two point three"),
    ] {
        let words: Vec<String> = numbers::in_words(written)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        assert_eq!(words.join(" "), said, "{written}");
    }
}

#[test]
fn the_built_in_model_survives_writing() {
    let model = Model::built_in().unwrap();
    let bytes = model.write();
    assert_eq!(Model::read(&bytes).unwrap().write(), bytes);
    assert!(Model::read(&bytes[..bytes.len() - 4]).is_none());
    assert!(Model::read(b"SLP1").is_none());
    assert!(Model::read(b"").is_none());
}

/// Hiss and a hum, by turns: enough to tell a sound from silence.
fn noise(samples: usize) -> Vec<f32> {
    let mut seed = 1u32;
    (0..samples)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65536.0 - 0.5
        })
        .collect()
}

#[test]
fn sounds_are_found_in_order_whatever_the_size_of_the_pieces() {
    let mut speech = vec![0.0; 12_000];
    speech.extend(noise(12_000));
    speech.extend(vec![0.0; 12_000]);
    let mut answers = Vec::new();
    for size in [240, 1920, 36_000] {
        let mut reader = LipReader::new().unwrap();
        reader.begin("Sash.", 24_000);
        let mut length = 0.0;
        for piece in speech.chunks(size) {
            length += piece.len() as f32 / 24_000.0;
            for cue in reader.push(piece) {
                assert!(cue.start < cue.end && cue.end <= length + 0.02, "{cue:?}");
                assert!((0.0..=1.0).contains(&cue.loud), "{cue:?}");
            }
        }
        answers.push(reader.finish());
        assert!(reader.finish().is_empty());
        assert!(reader.push(&[0.0; 240]).is_empty());
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], answers[2]);
    let said: Vec<&str> = answers[0].iter().map(|cue| cue.sound).collect();
    assert_eq!(said, ["S", "AE", "SH"]);
    let ordered = answers[0].windows(2).all(|two| two[0].end <= two[1].start);
    assert!(ordered, "{:?}", answers[0]);
}

#[test]
fn speech_cut_short_or_without_words_is_no_problem() {
    let mut reader = LipReader::new().unwrap();
    for text in ["", "A long sentence that is never finished."] {
        reader.begin(text, 24_000);
        assert!(reader.finish().is_empty() || !text.is_empty());
        reader.begin(text, 24_000);
        reader.push(&[]);
        reader.push(&noise(1200));
        reader.finish();
        reader.new_voice();
    }
}

fn cue(sound: &'static str, start: f32, end: f32) -> Cue {
    Cue {
        sound,
        start,
        end,
        loud: 1.0,
    }
}

#[test]
fn the_track_knows_what_is_heard_now() {
    let mut track = track::Track::default();
    track.begin();
    track.gave(24_000, 24_000);
    track.set(vec![cue("M", 0.0, 0.25), cue("AA", 0.25, 0.75)]);
    // Everything is still waiting: the first sound is now.
    let now = track.around(Duration::from_secs(1));
    assert_eq!(now, [cue("M", 0.0, 0.25), cue("AA", 0.25, 0.75)]);
    // The second sentence comes after the first.
    track.begin();
    track.gave(24_000, 24_000);
    track.set(vec![cue("B", 0.0, 0.5)]);
    let now = track.around(Duration::from_millis(1250));
    assert_eq!(
        now,
        [
            cue("M", -0.75, -0.5),
            cue("AA", -0.5, 0.0),
            cue("B", 0.25, 0.75)
        ]
    );
    // Long gone sounds are forgotten, and nothing is left after a stop.
    assert_eq!(track.around(Duration::ZERO), [cue("B", -1.0, -0.5)]);
    track.clear();
    assert!(track.around(Duration::from_secs(1)).is_empty());
}
