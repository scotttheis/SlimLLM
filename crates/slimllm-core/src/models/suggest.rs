//! The "suggested for your card" rule for every model kind.

use super::{Entry, Kind};

/// Marks each kind's models to suggest: the largest `min_vram_mib` that fits, plus the next
/// smaller memory tier. Models with equal estimates stay together. Unknown or too little memory
/// suggests the smallest tier only. Entries without an estimate are not used to rank models.
pub fn suggest(entries: &mut [Entry], vram_mib: Option<u64>) {
    for kind in [Kind::Chat, Kind::Audio, Kind::Voice, Kind::Image] {
        suggest_kind(entries, kind, vram_mib);
    }
}

fn suggest_kind(entries: &mut [Entry], kind: Kind, vram_mib: Option<u64>) {
    let candidates = entries
        .iter()
        .filter(|entry| entry.kind == kind)
        .filter_map(|entry| entry.min_vram_mib);
    let Some(smallest) = candidates.clone().min() else {
        for entry in entries.iter_mut().filter(|entry| entry.kind == kind) {
            entry.suggested = false;
        }
        return;
    };
    let largest = vram_mib
        .and_then(|available| {
            candidates
                .clone()
                .filter(|minimum| *minimum <= available)
                .max()
        })
        .unwrap_or(smallest);
    let next_smaller = candidates.filter(|minimum| *minimum < largest).max();

    for entry in entries.iter_mut().filter(|entry| entry.kind == kind) {
        entry.suggested = entry
            .min_vram_mib
            .is_some_and(|minimum| minimum == largest || Some(minimum) == next_smaller);
    }
}

#[cfg(test)]
#[path = "suggest_tests.rs"]
mod tests;
