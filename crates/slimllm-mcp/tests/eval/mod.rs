//! Shared Phase 14 eval code (the project plan Phase 14). Each eval test file uses `mod eval;`;
//! not every file uses every helper, hence the `dead_code` allowance.
#![allow(dead_code)]

pub mod calls;
pub mod cases;
pub mod checks;
pub mod real;
pub mod schema;
pub mod server;
