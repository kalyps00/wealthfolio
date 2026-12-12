//! Isolated domain logic and `custom_*` persistence for the private Polish
//! Wealthfolio fork (Treasury bonds, PIT-38 tax engine, NBP D-1 FX cache,
//! Stooq GPW fallback, and XTB / Bank Pekao importers).

pub mod bonds;
pub mod db;
pub mod error;
pub mod importers;
pub mod nbp;
pub mod pit38;
pub mod stooq;

pub use db::{check_health, init_schema, CustomHealthStatus, CUSTOM_SCHEMA_VERSION};
pub use error::{CustomError, CustomResult};
