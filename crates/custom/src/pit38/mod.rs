//! Polish PIT-38 tax engine: PLN FIFO cost basis (NBP D-1), PIT/ZG country
//! breakdown, 5-year capital loss carryforward, UPO treaty foreign dividend WHT,
//! IKE/IKZE/PPK limits & wealth buckets, Net Liquidation Value, and Q4 TLH.

pub mod engine;
pub mod models;
pub mod repo;

pub use engine::{calculate_pit38_report, statutory_retirement_limits};
pub use models::{
    AccountTaxClassification, AccountWrapper, DividendTaxAuditRow, FifoDisposalAuditRow,
    MissingNbpRateKey, NetLiquidationSummary, Pit38FormBoxes, Pit38Report, PitZgCountryRow,
    RetirementLimitSummary, TaxLossCarryforward, TaxLossHarvestCandidate, UpsertTaxAccountInput,
    UpsertTaxLossInput, UpsertWhtTreatyInput, WealthBucketsSummary, WhtTreaty,
};
pub use repo::{
    delete_tax_loss, list_tax_accounts, list_tax_losses, list_wht_treaties,
    load_wealthfolio_tax_snapshot, seed_default_wht_treaties, upsert_tax_account, upsert_tax_loss,
    upsert_wht_treaty,
};
