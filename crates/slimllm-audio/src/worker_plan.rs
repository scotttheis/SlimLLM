//! Snapshot job membership, book settings, line text and narrator settings.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::book::{BookLine, BookSettings, LineStatus};
use crate::session::Session;
use crate::worker::{Job, LineId, NarratorSnapshot, NarratorSource};

#[derive(Clone)]
pub(super) struct PlannedLine {
    pub id: LineId,
    pub text: String,
    pub assigned_narrator: Option<String>,
    pub narrator: Option<Result<NarratorSnapshot, String>>,
    pub target_path: Option<PathBuf>,
}

pub(super) struct WorkPlan {
    pub lines: Vec<PlannedLine>,
    pub settings: BookSettings,
    pub engine_id: String,
    pub sample_rate: u32,
    pub live: bool,
}

pub(super) enum PlanFailure {
    Session(String),
    Invalid(String),
}

pub(super) fn snapshot_job(
    session: &Arc<Mutex<Session>>,
    narrators: &dyn NarratorSource,
    job: Job,
    engine_id: String,
    sample_rate: u32,
) -> Result<WorkPlan, PlanFailure> {
    let live = matches!(&job, Job::LiveStream { .. });
    let (settings, mut lines) = {
        let guard = session.lock().map_err(|_| {
            PlanFailure::Session("The book could not be read because its lock is poisoned.".into())
        })?;
        let book = guard.book();
        let selected: HashSet<String> = match &job {
            Job::GenerateSelected(ids) => ids.iter().cloned().collect(),
            _ => HashSet::new(),
        };
        let chosen: Vec<BookLine> = match &job {
            Job::GenerateAll => book
                .lines
                .iter()
                .filter(|line| line.status != LineStatus::Done)
                .cloned()
                .collect(),
            Job::GenerateSelected(_) => book
                .lines
                .iter()
                .filter(|line| selected.contains(&line.id) && line.status != LineStatus::Done)
                .cloned()
                .collect(),
            Job::Regen(id) => book
                .lines
                .iter()
                .find(|line| line.id == *id)
                .cloned()
                .into_iter()
                .collect(),
            Job::RegenerateAll => book.lines.clone(),
            Job::LiveStream { from } => {
                let start = book
                    .lines
                    .iter()
                    .position(|line| line.id == *from)
                    .ok_or_else(|| {
                        PlanFailure::Invalid("The requested starting line was not found.".into())
                    })?;
                match book.lines.get(start..) {
                    Some(lines) => lines.to_vec(),
                    None => Vec::new(),
                }
            }
        };
        let mut planned = Vec::with_capacity(chosen.len());
        for line in chosen {
            let target_path = if live {
                None
            } else {
                Some(guard.audio_path(&line.id).map_err(|error| {
                    PlanFailure::Session(format!(
                        "Could not locate audio for line {}: {error}",
                        line.id
                    ))
                })?)
            };
            planned.push(PlannedLine {
                id: line.id,
                text: line.text,
                assigned_narrator: line.narrator,
                narrator: None,
                target_path,
            });
        }
        (book.settings.clone(), planned)
    };

    let default = narrators.default_narrator();
    let mut snapshot_cache = HashMap::<String, Option<NarratorSnapshot>>::new();
    for line in &mut lines {
        if line.text.trim().is_empty() {
            continue;
        }
        let name = line.assigned_narrator.clone().or_else(|| default.clone());
        let Some(name) = name else {
            line.narrator = Some(Err("No narrator is set for this line.".into()));
            continue;
        };
        if let Some(required_engine) = narrators.required_engine(&name)
            && required_engine != engine_id
        {
            line.narrator = Some(Err(format!("Narrator '{name}' needs {required_engine}.")));
            continue;
        }
        let snapshot = snapshot_cache
            .entry(name.clone())
            .or_insert_with(|| narrators.snapshot(&name))
            .clone();
        line.narrator = Some(match snapshot {
            Some(snapshot) => Ok(snapshot),
            None => Err(format!("Narrator '{name}' could not be found.")),
        });
    }

    Ok(WorkPlan {
        lines,
        settings,
        engine_id,
        sample_rate,
        live,
    })
}

pub(super) fn select_resume_lines(
    session: &Arc<Mutex<Session>>,
    lines: &[PlannedLine],
) -> Result<(Vec<PlannedLine>, Vec<LineId>), String> {
    let guard = session
        .lock()
        .map_err(|_| "The book could not be read because its lock is poisoned.".to_owned())?;
    let mut pending = Vec::new();
    let mut already_done = Vec::new();
    for line in lines {
        match guard
            .book()
            .lines
            .iter()
            .find(|current| current.id == line.id)
        {
            Some(current) if current.status == LineStatus::Done => {
                already_done.push(line.id.clone());
            }
            Some(_) | None => pending.push(line.clone()),
        }
    }
    Ok((pending, already_done))
}

pub(super) fn still_matches(session: &Session, line: &PlannedLine) -> bool {
    session
        .book()
        .lines
        .iter()
        .find(|current| current.id == line.id)
        .is_some_and(|current| {
            current.text == line.text && current.narrator == line.assigned_narrator
        })
}
