use crate::error::ImageError;
use crate::plan::*;

fn mem(total_gb: u32, free_mib: u32, ram_mib: u32) -> Memory {
    Memory {
        vram_total_mib: total_gb * 1024,
        vram_free_mib: free_mib,
        ram_free_mib: ram_mib,
    }
}

fn p(strategy: Strategy, budget_mib: u32) -> Plan {
    Plan {
        strategy,
        budget_mib,
    }
}

const RAM_OK: u32 = 30000;

#[test]
fn expected_choices() {
    let rows = [
        (mem(24, 24064, RAM_OK), p(Strategy::Resident, 0)),
        (mem(24, 20480, RAM_OK), p(Strategy::Staged, 18944)),
        (mem(16, 15360, RAM_OK), p(Strategy::Staged, 13824)),
        (mem(12, 11264, RAM_OK), p(Strategy::Staged, 9728)),
        (mem(8, 7270, RAM_OK), p(Strategy::Staged, 5632)),
        (mem(16, 6144, RAM_OK), p(Strategy::Staged, 4608)),
        (mem(24, 20480, 16384), p(Strategy::StagedFromDisk, 18944)),
        (mem(16, 15360, 16384), p(Strategy::StagedFromDisk, 13824)),
        (mem(8, 7270, 16384), p(Strategy::StagedFromDisk, 5632)),
    ];
    for (m, want) in rows {
        assert_eq!(plan(&m).unwrap(), want, "{m:?}");
    }
}

#[test]
fn resident_needs_ram_too() {
    // Nearly empty card, but only 13000 free RAM: staged from disk.
    let got = plan(&mem(24, 24064, 13000)).unwrap();
    assert_eq!(got.strategy, Strategy::StagedFromDisk);
}

#[test]
fn refusals() {
    assert!(matches!(
        plan(&mem(8, 4096, RAM_OK)),
        Err(ImageError::TooLittleVram { free_mib: 4096 })
    ));
    assert!(matches!(
        plan(&mem(24, 20480, 8192)),
        Err(ImageError::TooLittleRam { free_mib: 8192 })
    ));
    // Vram is checked first.
    assert!(matches!(
        plan(&mem(8, 4096, 100)),
        Err(ImageError::TooLittleVram { .. })
    ));
}

#[test]
fn keep_resident() {
    let r = p(Strategy::Resident, 0);
    assert!(keep(&r, 0, 22000));
    assert!(keep(&r, 2000, 20000));
    assert!(!keep(&r, 0, 21999));
}

#[test]
fn keep_staged() {
    let small = p(Strategy::Staged, 4608);
    // Same room as when chosen (6144 total): kept.
    assert!(keep(&small, 1000, 5144));
    // 1024 more possible: given up.
    assert!(!keep(&small, 1000, 6168));
    // Less than 1024 more: kept.
    assert!(keep(&small, 1000, 6167));
    // Room shrank below the budget: dropped.
    assert!(!keep(&small, 1000, 5000));
    // Budget 8192 is never given up for more room, only for less.
    let big = p(Strategy::Staged, 8192);
    assert!(keep(&big, 20000, 4000));
    assert!(keep(&big, 1000, 8728));
    assert!(!keep(&big, 1000, 8727));
}

#[test]
fn smaller_chain() {
    let m = mem(24, 24064, RAM_OK);
    let r = smaller(&p(Strategy::Resident, 0), &m).unwrap();
    assert_eq!(r, p(Strategy::Staged, 22528));
    let d = smaller(&p(Strategy::Resident, 0), &mem(24, 24064, 16384)).unwrap();
    assert_eq!(d.strategy, Strategy::StagedFromDisk);
    assert!(smaller(&p(Strategy::Resident, 0), &mem(24, 24064, 8000)).is_none());
    assert!(smaller(&p(Strategy::Resident, 0), &mem(8, 4000, RAM_OK)).is_none());

    let mut cur = p(Strategy::Staged, 19200);
    let mut seen = Vec::new();
    while let Some(next) = smaller(&cur, &m) {
        assert!(next.budget_mib < cur.budget_mib);
        assert_eq!(next.budget_mib % 256, 0);
        seen.push(next.budget_mib);
        cur = next;
    }
    assert_eq!(seen, vec![14336, 10752, 7936, 5888, 4352, 3072]);
    assert!(smaller(&p(Strategy::Staged, 3072), &m).is_none());
}

#[test]
fn smaller_keeps_disk_strategy() {
    let m = mem(16, 15360, 16384);
    let got = smaller(&p(Strategy::StagedFromDisk, 8192), &m).unwrap();
    assert_eq!(got, p(Strategy::StagedFromDisk, 6144));
}

#[test]
fn flags_and_describe() {
    assert!(p(Strategy::Resident, 0).flags().is_empty());
    assert_eq!(
        p(Strategy::Staged, 6144).flags(),
        ["--offload-to-cpu", "--max-vram", "6.00"]
    );
    assert_eq!(
        p(Strategy::StagedFromDisk, 4864).flags(),
        [
            "--offload-to-cpu",
            "--max-vram",
            "4.75",
            "--params-backend",
            "te=disk"
        ]
    );
    assert_eq!(
        p(Strategy::Resident, 0).describe(),
        "whole model on the graphics card"
    );
    assert_eq!(
        p(Strategy::Staged, 6144).describe(),
        "6.0 GB graphics budget, parts kept in memory"
    );
    assert!(
        p(Strategy::StagedFromDisk, 6144)
            .describe()
            .contains("from disk")
    );
}
