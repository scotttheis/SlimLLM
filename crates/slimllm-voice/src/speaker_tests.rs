use std::time::{Duration, Instant};

use super::*;
use crate::error::VoiceError;
use crate::fakes::FakeOut;

/// Records every text it is asked to say; each sentence takes `chunks` chunks of `pause_ms` each.
struct RecordingTts {
    spoken: Arc<Mutex<Vec<String>>>,
    chunks: usize,
    pause_ms: u64,
    known: &'static str,
}

impl Tts for RecordingTts {
    fn sample_rate(&self) -> u32 {
        24_000
    }
    fn synthesize(
        &mut self,
        text: &str,
        voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> crate::error::Result<()> {
        if voice.0 != self.known {
            return Err(VoiceError::UnknownVoice(voice.0.clone()));
        }
        lock(&self.spoken).push(text.to_string());
        for _ in 0..self.chunks {
            if cancel.is_set() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(self.pause_ms));
            sink(&[0.1; 240]);
        }
        Ok(())
    }
}

fn speaker(
    chunks: usize,
    pause_ms: u64,
    max_chars: usize,
) -> (Speaker, Arc<Mutex<Vec<String>>>, Arc<FakeOut>) {
    let spoken = Arc::new(Mutex::new(Vec::new()));
    let out = FakeOut::new();
    let tts = RecordingTts {
        spoken: spoken.clone(),
        chunks,
        pause_ms,
        known: "alba",
    };
    let speaker = Speaker::start(Box::new(tts), out.clone(), VoiceId::new("alba"), max_chars);
    (speaker, spoken, out)
}

fn wait_idle(speaker: &Speaker) {
    let start = Instant::now();
    let mut quiet = 0;
    while quiet < 5 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "speaker never went idle"
        );
        if speaker.shared.pending.load(Ordering::SeqCst) == 0
            && !speaker.shared.working.load(Ordering::SeqCst)
        {
            quiet += 1;
        } else {
            quiet = 0;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn said(spoken: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    lock(spoken).clone()
}

const REPLY: &str =
    "Hello there, this is the first sentence. And here is the second one! Is a third one coming?";

#[test]
fn a_reply_streamed_by_character_is_spoken_like_one_block() {
    let (one, spoken_one, _out) = speaker(1, 0, 4000);
    one.speak_delta(1, SpeechKind::Assistant, REPLY);
    one.end_answer(1);
    wait_idle(&one);

    let (many, spoken_many, _out) = speaker(1, 0, 4000);
    for c in REPLY.chars() {
        many.speak_delta(1, SpeechKind::Assistant, &c.to_string());
    }
    many.end_answer(1);
    wait_idle(&many);

    assert_eq!(said(&spoken_one), said(&spoken_many));
    assert_eq!(said(&spoken_one).len(), 3, "{:?}", said(&spoken_one));
}

#[test]
fn abbreviations_and_decimals_do_not_split_what_is_spoken() {
    let (speaker, spoken, _out) = speaker(1, 0, 4000);
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        "It costs 3.5 dollars, e.g. about a coffee and a cake.",
    );
    speaker.end_answer(1);
    wait_idle(&speaker);
    assert_eq!(
        said(&spoken),
        vec!["It costs 3.5 dollars, e.g. about a coffee and a cake."]
    );
}

#[test]
fn code_is_skipped_with_one_code_omitted() {
    let (speaker, spoken, _out) = speaker(1, 0, 4000);
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        "Here is how you do it:\n```rust\nlet secret = compute();\n```\nThat is all for now, thank you.",
    );
    speaker.end_answer(1);
    wait_idle(&speaker);
    let all = said(&spoken).join(" ");
    assert_eq!(all.matches("Code omitted").count(), 1, "{all}");
    assert!(!all.contains("secret"), "{all}");
    assert!(all.contains("That is all for now"));
}

#[test]
fn tool_text_resources_and_prompts_are_never_queued() {
    let (speaker, spoken, out) = speaker(1, 0, 4000);
    for kind in [
        SpeechKind::ToolCall,
        SpeechKind::ToolResult,
        SpeechKind::Resource,
        SpeechKind::ServerPrompt,
    ] {
        speaker.speak_delta(1, kind, "This text must not be spoken by anybody at all.");
        speaker.end_answer(1);
    }
    wait_idle(&speaker);
    assert!(said(&spoken).is_empty());
    assert!(out.played().is_empty());
}

#[test]
fn stop_silences_the_output_and_drops_the_rest_of_the_answer() {
    let (speaker, spoken, out) = speaker(50, 5, 4000);
    speaker.speak_delta(1, SpeechKind::Assistant, REPLY);
    let start = Instant::now();
    while out.played().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "nothing was played"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    speaker.stop();
    assert!(out.played().is_empty());
    assert!(!out.is_playing());
    // The rest of the same answer, even the end of it, is dropped.
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        " More text of the same stopped answer here.",
    );
    speaker.end_answer(1);
    wait_idle(&speaker);
    assert!(out.played().is_empty(), "something played after stop");
    assert!(!out.is_playing());
    assert!(said(&spoken).len() <= 1, "{:?}", said(&spoken));
    // The next answer speaks normally.
    speaker.speak_delta(
        2,
        SpeechKind::Assistant,
        "A brand new answer starts right here.",
    );
    speaker.end_answer(2);
    wait_idle(&speaker);
    assert!(
        said(&spoken)
            .iter()
            .any(|s| s.starts_with("A brand new answer"))
    );
}

#[test]
fn late_chunks_of_an_older_request_are_dropped() {
    let (speaker, spoken, _out) = speaker(1, 0, 4000);
    speaker.speak_delta(
        2,
        SpeechKind::Assistant,
        "The newer answer arrives first here.",
    );
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        "The older answer arrives late and is dropped.",
    );
    speaker.end_answer(1);
    speaker.end_answer(2);
    wait_idle(&speaker);
    assert_eq!(said(&spoken), vec!["The newer answer arrives first here."]);
}

#[test]
fn one_answer_is_capped_at_the_character_limit() {
    let (speaker, spoken, _out) = speaker(1, 0, 4000);
    let sentence = "This sentence is exactly the same every single time. ";
    for _ in 0..200 {
        speaker.speak_delta(1, SpeechKind::Assistant, sentence);
    }
    speaker.end_answer(1);
    wait_idle(&speaker);
    let total: usize = said(&spoken).iter().map(|s| s.chars().count()).sum();
    assert!(total <= 4000, "spoke {total} characters");
    assert!(total > 3000, "spoke only {total} characters");
}

#[test]
fn an_unknown_voice_is_reported_and_the_speaker_keeps_working() {
    let (speaker, spoken, _out) = speaker(1, 0, 4000);
    speaker.set_voice(VoiceId::new("nobody"));
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        "This will fail because the voice is unknown.",
    );
    speaker.end_answer(1);
    wait_idle(&speaker);
    assert!(speaker.take_error().is_some_and(|e| e.contains("nobody")));
    speaker.set_voice(VoiceId::new("alba"));
    speaker.speak_delta(
        2,
        SpeechKind::Assistant,
        "Now the voice is fine and it works.",
    );
    speaker.end_answer(2);
    wait_idle(&speaker);
    assert_eq!(said(&spoken), vec!["Now the voice is fine and it works."]);
}

#[test]
fn dropping_the_speaker_joins_the_worker_even_mid_sentence() {
    let (speaker, _spoken, _out) = speaker(500, 5, 4000);
    speaker.speak_delta(1, SpeechKind::Assistant, REPLY);
    std::thread::sleep(Duration::from_millis(30));
    let start = Instant::now();
    drop(speaker);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn speech_waits_while_the_output_is_full() {
    let (speaker, _, out) = speaker(3, 1, 4000);
    out.set_queued(Duration::from_secs(20));
    speaker.speak_delta(
        1,
        SpeechKind::Assistant,
        "This sentence is long enough to speak.",
    );
    speaker.end_answer(1);
    std::thread::sleep(Duration::from_millis(150));
    // The first chunk starts the playing; the rest wait for room.
    assert_eq!(out.played().len(), 1);
    out.set_queued(Duration::ZERO);
    wait_idle(&speaker);
    assert_eq!(out.played().len(), 3);
}

#[test]
fn a_pause_ends_with_stop_or_with_a_newer_answer() {
    let (speaker, _, out) = speaker(1, 1, 4000);
    speaker.speak_delta(1, SpeechKind::Assistant, "The first answer is being read.");
    speaker.set_paused(true);
    assert!(out.is_paused());
    speaker.stop();
    assert!(!out.is_paused());
    speaker.set_paused(true);
    speaker.speak_delta(2, SpeechKind::Assistant, "A newer answer arrives.");
    assert!(!out.is_paused());
}

#[test]
fn the_lips_follow_what_is_heard_and_rest_when_it_is_paused_or_stopped() {
    let (speaker, _, out) = speaker(100, 0, 1000);
    assert!(speaker.lips().is_empty());
    // One second of sound is made, and none of it is heard yet.
    out.set_queued(Duration::from_secs(1));
    speaker.speak_delta(1, SpeechKind::Assistant, "Hello there, my friend.");
    speaker.end_answer(1);
    wait_idle(&speaker);
    let first = speaker.lips();
    assert_eq!(first.first().unwrap().sound, "HH");
    assert!(first.iter().all(|cue| cue.start > -1e-3), "{first:?}");
    out.set_queued(Duration::from_millis(900));
    let later = speaker.lips()[0].start - first[0].start;
    assert!((later + 0.1).abs() < 1e-3, "{later}");
    speaker.set_paused(true);
    assert!(speaker.lips().is_empty());
    speaker.set_paused(false);
    assert!(!speaker.lips().is_empty());
    speaker.stop();
    assert!(speaker.lips().is_empty());
}

#[test]
fn speech_waits_for_an_output_and_the_mouth_rests_meanwhile() {
    let (speaker, _, out) = speaker(3, 0, 1000);
    out.set_broken(true);
    speaker.speak_delta(1, SpeechKind::Assistant, "Hello there, my friend.");
    speaker.end_answer(1);
    let start = Instant::now();
    while speaker.take_error().is_none() {
        assert!(start.elapsed() < Duration::from_secs(5), "never told");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(speaker.is_busy());
    assert!(speaker.lips().is_empty());
    out.set_broken(false);
    wait_idle(&speaker);
    assert_eq!(out.played(), [(240, 24_000); 3], "nothing was lost");

    // Stop ends the wait.
    out.set_broken(true);
    speaker.speak_delta(2, SpeechKind::Assistant, "Another one for you.");
    speaker.end_answer(2);
    while speaker.take_error().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    speaker.stop();
    wait_idle(&speaker);
    assert!(out.played().is_empty());
}
