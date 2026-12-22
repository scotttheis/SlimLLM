use super::*;
use crate::book::BookSettings;
use crate::session::Session;

fn book(done: &[&str]) -> Book {
    let session = Session::from_text(
        "Along",
        "One. Two. Three. Four.",
        BookSettings::default(),
        None,
    )
    .expect("session");
    let mut book = session.book().clone();
    for id in done {
        finish(&mut book, id);
    }
    book
}

fn finish(book: &mut Book, id: &str) {
    let line = book.lines.iter_mut().find(|line| line.id == id);
    line.expect("line").status = LineStatus::Done;
}

fn failed(id: &str) -> WorkerEvent {
    WorkerEvent::LineFailed {
        id: id.into(),
        error: "no".into(),
    }
}

#[test]
fn lines_play_in_book_order_and_wait_for_the_one_being_generated() {
    let mut book = book(&["1", "4"]);
    let mut along = PlayAlong::new(&book, &Job::GenerateAll).expect("follows");
    along.restart();
    assert_eq!(along.ready(&book), ["1"], "line 4 waits for 2 and 3");
    assert!(along.ready(&book).is_empty());
    finish(&mut book, "2");
    assert_eq!(along.ready(&book), ["2"]);
    along.note(&failed("3"));
    assert_eq!(along.ready(&book), ["4"], "a failed line is passed over");
}

#[test]
fn a_selected_job_plays_only_its_own_lines_and_the_end_releases_the_rest() {
    let mut book = book(&["1"]);
    let job = Job::GenerateSelected(vec!["4".into(), "2".into(), "3".into()]);
    let mut along = PlayAlong::new(&book, &job).expect("follows");
    along.restart();
    assert!(along.ready(&book).is_empty());
    finish(&mut book, "4");
    assert!(along.ready(&book).is_empty());
    assert_eq!(along.rest(&book), ["4"], "stopped before 2 and 3 were made");
}

#[test]
fn regenerate_all_never_plays_the_old_sound() {
    let book = book(&["1", "2", "3", "4"]);
    let mut along = PlayAlong::new(&book, &Job::RegenerateAll).expect("follows");
    along.restart();
    assert!(along.ready(&book).is_empty());
    along.note(&WorkerEvent::LineSkipped("1".into()));
    assert_eq!(along.ready(&book), ["1"]);
}

#[test]
fn one_line_and_live_jobs_are_not_followed() {
    let book = book(&[]);
    assert!(PlayAlong::new(&book, &Job::Regen("1".into())).is_none());
    assert!(PlayAlong::new(&book, &Job::LiveStream { from: "1".into() }).is_none());
}
