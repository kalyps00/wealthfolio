// [CUSTOM] Feature-gated AI module
#[cfg(feature = "ai")]
pub mod ai_environment;
pub mod api;
pub mod auth;
pub mod config;
pub mod database_restore;
mod domain_events;
pub mod error;
pub mod events;
pub mod features;
mod main_lib;
// [CUSTOM] Feature-gated MCP and OIDC modules
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod models;
#[cfg(feature = "oidc")]
pub mod oidc;
pub mod scheduler;
mod secrets;
pub mod static_files;

#[cfg(feature = "ai")]
pub use ai_environment::ServerAiEnvironment;
pub use main_lib::{
    build_state, init_tracing, run_database_maintenance, run_profile_database_maintenance, AppState,
};

pub mod profiles;
