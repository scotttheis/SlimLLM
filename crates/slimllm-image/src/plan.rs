//! Memory planner (the image design notes `## Memory plan`). Pure numbers, no probing.

use crate::error::{ImageError, Result};
use serde::{Deserialize, Serialize};

/// Room kept above the budget for the engine's overshoot and a little for other programs.
pub const OVERSHOOT_MIB: u32 = 1536;
/// Budgets are always rounded down to a multiple of this.
pub const ROUND_MIB: u32 = 256;
/// Smallest budget that still works; below this the card is too full.
pub const MIN_BUDGET_MIB: u32 = 3072;
/// Free graphics memory needed to keep the whole model on the card.
pub const RESIDENT_FREE_MIB: u32 = 23000;
/// Free RAM needed for the whole-model-on-card strategy.
pub const RESIDENT_RAM_MIB: u32 = 14000;
/// Free RAM needed to keep every part in memory (staged).
pub const STAGED_RAM_MIB: u32 = 24000;
/// Free RAM needed when the text part is read from disk.
pub const DISK_RAM_MIB: u32 = 12000;
/// A resident engine is kept while this much graphics memory is free (own use included).
pub const KEEP_RESIDENT_MIB: u32 = 22000;
/// Staged budgets below this are given up when clearly more room appears.
pub const GIVE_UP_BELOW_MIB: u32 = 6144;
/// How much more budget must be possible before a small budget is given up.
pub const GIVE_UP_GAIN_MIB: u32 = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    pub vram_total_mib: u32,
    pub vram_free_mib: u32,
    pub ram_free_mib: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    Resident,
    Staged,
    StagedFromDisk,
}

/// `budget_mib` is 0 for `Resident`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub strategy: Strategy,
    pub budget_mib: u32,
}

fn round_down(mib: u32) -> u32 {
    mib - mib % ROUND_MIB
}

/// Budget possible with `free` MiB free, or None when under the minimum.
fn budget_for(free: u32) -> Option<u32> {
    let budget = round_down(free.saturating_sub(OVERSHOOT_MIB));
    (budget >= MIN_BUDGET_MIB).then_some(budget)
}

/// Staged strategy by the RAM rules, or None when RAM is too low.
fn staged_by_ram(ram: u32) -> Option<Strategy> {
    if ram >= STAGED_RAM_MIB {
        Some(Strategy::Staged)
    } else if ram >= DISK_RAM_MIB {
        Some(Strategy::StagedFromDisk)
    } else {
        None
    }
}

/// Pick a plan. Only valid with our engine stopped.
pub fn plan(memory: &Memory) -> Result<Plan> {
    let free = memory.vram_free_mib;
    let ram = memory.ram_free_mib;
    let budget = budget_for(free).ok_or(ImageError::TooLittleVram { free_mib: free })?;
    if free >= RESIDENT_FREE_MIB && ram >= RESIDENT_RAM_MIB {
        return Ok(Plan {
            strategy: Strategy::Resident,
            budget_mib: 0,
        });
    }
    let strategy = staged_by_ram(ram).ok_or(ImageError::TooLittleRam { free_mib: ram })?;
    Ok(Plan {
        strategy,
        budget_mib: budget,
    })
}

/// Apple Silicon has one memory pool. Use staged weights for the compact bundle; a
/// separate minimum for system RAM would count the same memory twice.
pub(crate) fn plan_shared(memory: &Memory) -> Result<Plan> {
    let free = memory.vram_free_mib.min(memory.ram_free_mib);
    let budget = budget_for(free).ok_or(ImageError::TooLittleVram { free_mib: free })?;
    Ok(Plan {
        strategy: Strategy::Staged,
        budget_mib: budget,
    })
}

/// Should the running engine stay? `own_vram_mib` is what the engine itself holds.
pub fn keep(running: &Plan, vram_free_mib: u32, own_vram_mib: u32) -> bool {
    let free = vram_free_mib.saturating_add(own_vram_mib);
    if running.strategy == Strategy::Resident {
        return free >= KEEP_RESIDENT_MIB;
    }
    let possible = round_down(free.saturating_sub(OVERSHOOT_MIB));
    if running.budget_mib > possible {
        return false;
    }
    !(running.budget_mib < GIVE_UP_BELOW_MIB && possible >= running.budget_mib + GIVE_UP_GAIN_MIB)
}

/// A smaller plan after running out of memory, or None when nothing smaller works.
pub fn smaller(plan: &Plan, memory: &Memory) -> Option<Plan> {
    let (strategy, budget) = if plan.strategy == Strategy::Resident {
        (
            staged_by_ram(memory.ram_free_mib)?,
            budget_for(memory.vram_free_mib)?,
        )
    } else {
        let budget = round_down(plan.budget_mib * 3 / 4);
        if budget < MIN_BUDGET_MIB {
            return None;
        }
        (plan.strategy, budget)
    };
    Some(Plan {
        strategy,
        budget_mib: budget,
    })
}

impl Plan {
    /// Engine command-line flags for this plan.
    pub fn flags(&self) -> Vec<String> {
        if self.strategy == Strategy::Resident {
            return Vec::new();
        }
        let mut flags = vec![
            "--offload-to-cpu".to_string(),
            "--max-vram".to_string(),
            format!("{:.2}", f64::from(self.budget_mib) / 1024.0),
        ];
        if self.strategy == Strategy::StagedFromDisk {
            flags.push("--params-backend".to_string());
            flags.push("te=disk".to_string());
        }
        flags
    }

    /// Plain-words description for the person.
    pub fn describe(&self) -> String {
        let gb = f64::from(self.budget_mib) / 1024.0;
        match self.strategy {
            Strategy::Resident => "whole model on the graphics card".to_string(),
            Strategy::Staged => {
                format!("{gb:.1} GB graphics budget, parts kept in memory")
            }
            Strategy::StagedFromDisk => {
                format!("{gb:.1} GB graphics budget, text part read from disk")
            }
        }
    }
}
