//! The "suggested for your card" rule for Chat models.

use super::{Entry, Kind};

/// Marks the Chat entries to suggest: the largest whose `min_vram_mib` fits `vram_mib`, plus
/// the next smaller one. Unknown or too little memory → the smallest only. Other kinds arrive
/// with `suggested` already set by their catalog and are left alone.
pub fn suggest(entries: &mut [Entry], vram_mib: Option<u64>) {
    let mut chat: Vec<(u64, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == Kind::Chat)
        .filter_map(|(i, e)| e.min_vram_mib.map(|v| (v, i)))
        .collect();
    chat.sort_unstable();
    let fit = vram_mib.and_then(|vram| chat.iter().rposition(|(min, _)| *min <= vram));
    let picked: Vec<usize> = match fit {
        Some(pos) => chat[pos.saturating_sub(1)..=pos]
            .iter()
            .map(|c| c.1)
            .collect(),
        None => chat.first().map(|c| c.1).into_iter().collect(),
    };
    for (i, e) in entries.iter_mut().enumerate() {
        if e.kind == Kind::Chat {
            e.suggested = picked.contains(&i);
        }
    }
}

#[cfg(test)]
#[path = "suggest_tests.rs"]
mod tests;
