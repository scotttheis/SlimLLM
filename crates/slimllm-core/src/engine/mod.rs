//! Starting and supervising llama-server in router mode.

pub mod args;
pub mod control;
pub mod handoff;
pub mod lease;
pub mod log;
pub mod models;
pub mod process;
pub mod state;
pub mod supervisor;

pub use args::{
    LaunchSpec, api_keys, build_launch, first_api_key, is_loopback_host, prepare_launch,
    render_presets,
};
pub use models::{
    ModelEntry, NestedModel, RouterClient, chat_models, find_model_file, find_model_file_where,
    nested_models, scan_models_dir,
};
pub use supervisor::{EngineStatus, EngineSupervisor, SupervisorOptions, local_base_url};
