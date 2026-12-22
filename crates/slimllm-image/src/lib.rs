//! The Images tool's engine side (Phase 19, the image design notes): shared types, the
//! memory plan and the engine interface. Never depends on the GUI.

// Lets `tests/common/real.rs`, which is also compiled inside this crate, name it the same way.
#[cfg(test)]
extern crate self as slimllm_image;

pub mod api;
pub mod bundle;
pub mod client;
pub mod error;
pub mod fakes;
pub mod fakes_probe;
pub mod hub;
pub mod improve;
pub mod memory;
pub mod own_models;
pub mod picture;
pub mod plan;
pub mod probe;
pub mod progress;
mod rrdb;
pub mod sd_engine;
pub mod seed;
pub mod server;
pub mod server_args;
mod shape;
pub mod size;
pub mod wire;

#[cfg(test)]
#[path = "error_tests.rs"]
mod error_tests;

pub use api::{
    BoxFut, Cancel, ImageEngine, Phase, Picture, Progress, RefPicture, Request, Size, Variant,
};
pub use bundle::{Catalog, Generation, ImageBundle, find_bundle};
pub use error::{ImageError, Result};
pub use improve::{IMPROVE_MIN_TOTAL_MIB, ImproveCatalog, locate_improve};
pub use plan::{Memory, Plan, Strategy};
pub use probe::MemoryProbe;

#[cfg(test)]
#[path = "fakes_tests.rs"]
mod fakes_tests;

#[cfg(test)]
#[path = "size_tests.rs"]
mod size_tests;

#[cfg(test)]
#[path = "seed_tests.rs"]
mod seed_tests;

#[cfg(test)]
#[path = "picture_tests.rs"]
mod picture_tests;

#[cfg(test)]
#[path = "plan_tests.rs"]
mod plan_tests;

#[cfg(test)]
#[path = "server_args_tests.rs"]
mod server_args_tests;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod wire_tests_support;

#[cfg(test)]
#[path = "server_tests.rs"]
mod server_tests;

pub mod store_types;
pub mod upscale;
mod worker_upscale;

#[cfg(test)]
#[path = "store_types_tests.rs"]
mod store_types_tests;

pub mod store;

mod replace;
pub mod store_export;

pub mod folder;

pub mod output;

#[cfg(test)]
#[path = "store_export_tests.rs"]
mod store_export_tests;

pub mod ops_types;

pub mod worker_job;

#[cfg(test)]
#[path = "worker_job_tests.rs"]
mod worker_job_tests;

pub mod worker;

mod worker_begin;

pub mod worker_improve;

#[cfg(test)]
#[path = "worker_improve_tests.rs"]
mod worker_improve_tests;

pub mod worker_io;

pub mod worker_types;

mod worker_load;
#[cfg(test)]
mod worker_load_tests;
mod worker_recovery;
#[cfg(test)]
mod worker_variant_tests;

#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;

#[cfg(test)]
#[path = "worker_idle_tests.rs"]
mod worker_idle_tests;

#[cfg(test)]
#[path = "worker_recovery_tests.rs"]
mod worker_recovery_tests;

pub mod ops;

pub mod ops_real;

#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod ops_tests;

pub use ops::{Images, Ready};
#[cfg(test)]
#[path = "worker_status_tests.rs"]
mod worker_status_tests;
