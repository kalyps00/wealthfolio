//! Polish retail Treasury bonds (Obligacje Skarbowe: EDO, COI, TOS) domain
//! models, exact `Decimal` valuation engine, GUS CPI storage, and SQLite CRUD.

pub mod cpi_seed;
pub mod engine;
pub mod gus;
pub mod models;
pub mod repo;

pub use engine::{
    build_portfolio_overview, evaluate_bond_lot, find_missing_latest_cpi, simulate_portfolio,
};
pub use gus::{
    apply_gus_cpi_entries, fetch_gus_cpi_entries, parse_gus_cpi_csv, GusCpiEntry, GusCpiSyncResult,
};
pub use models::{
    BondEvent, BondEventKind, BondLot, BondPortfolioOverview, BondPortfolioSummary, BondSyncConfig,
    BondSyncValuationMode, BondType, BondValuation, CpiRate, CreateBondInput, MissingCpiNotice,
    TaxWrapper, UpdateBondInput, UpdateBondSyncConfigInput, UpsertCpiRateInput,
};
pub use repo::{
    create_bond, delete_bond, delete_cpi_rate, get_bond_sync_config, list_bonds, list_cpi_rates,
    record_bond_sync_result, update_bond, update_bond_sync_config, upsert_cpi_rate,
};
