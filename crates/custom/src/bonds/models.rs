use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::error::CustomError;

/// Nominal face value of a single Polish retail Treasury bond (`100.00 PLN`).
pub const NOMINAL_PER_BOND: Decimal = Decimal::from_parts(10_000, 0, 0, false, 2);

/// Standard Polish capital gains (Belka) tax rate (`19%`).
pub const BELKA_TAX_RATE: Decimal = Decimal::from_parts(19, 0, 0, false, 2);

/// Supported Polish retail Treasury bond types (extensible for ROR/DOR/ROS/ROD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum BondType {
    /// 10-year inflation-indexed, annual capitalization, deferred Belka tax.
    Edo,
    /// 4-year inflation-indexed, annual coupon payout, annual Belka tax.
    Coi,
    /// 3-year fixed rate, annual capitalization, deferred Belka tax.
    Tos,
}

impl BondType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edo => "EDO",
            Self::Coi => "COI",
            Self::Tos => "TOS",
        }
    }

    pub fn term_years(self) -> u32 {
        match self {
            Self::Edo => 10,
            Self::Coi => 4,
            Self::Tos => 3,
        }
    }

    pub fn capitalizes_annually(self) -> bool {
        match self {
            Self::Edo | Self::Tos => true,
            Self::Coi => false,
        }
    }

    pub fn is_inflation_indexed(self) -> bool {
        match self {
            Self::Edo | Self::Coi => true,
            Self::Tos => false,
        }
    }

    pub fn default_early_redemption_fee(self) -> Decimal {
        match self {
            Self::Edo => Decimal::new(300, 2),
            Self::Coi => Decimal::new(200, 2),
            Self::Tos => Decimal::new(100, 2),
        }
    }
}

impl fmt::Display for BondType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BondType {
    type Err = CustomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_uppercase().as_str() {
            "EDO" => Ok(Self::Edo),
            "COI" => Ok(Self::Coi),
            "TOS" => Ok(Self::Tos),
            other => Err(CustomError::Validation(format!(
                "Unsupported bond type: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TaxWrapper {
    Standard,
    Ike,
    Ikze,
}

impl TaxWrapper {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "STANDARD",
            Self::Ike => "IKE",
            Self::Ikze => "IKZE",
        }
    }

    pub fn is_tax_exempt(self) -> bool {
        matches!(self, Self::Ike | Self::Ikze)
    }
}

impl FromStr for TaxWrapper {
    type Err = CustomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_uppercase().as_str() {
            "STANDARD" => Ok(Self::Standard),
            "IKE" => Ok(Self::Ike),
            "IKZE" => Ok(Self::Ikze),
            other => Err(CustomError::Validation(format!(
                "Unsupported tax wrapper: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BondSyncValuationMode {
    NetEarlyRedemption,
    Gross,
}

impl BondSyncValuationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NetEarlyRedemption => "NET_EARLY_REDEMPTION",
            Self::Gross => "GROSS",
        }
    }
}

impl FromStr for BondSyncValuationMode {
    type Err = CustomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_uppercase().as_str() {
            "NET_EARLY_REDEMPTION" => Ok(Self::NetEarlyRedemption),
            "GROSS" => Ok(Self::Gross),
            other => Err(CustomError::Validation(format!(
                "Unsupported sync valuation mode: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondLot {
    pub id: String,
    pub series: String,
    pub bond_type: BondType,
    pub purchase_date: NaiveDate,
    pub quantity: i64,
    #[serde(with = "rust_decimal::serde::str")]
    pub purchase_price_per_bond: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub first_year_rate_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub margin_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub early_redemption_fee_per_bond: Decimal,
    pub tax_wrapper: TaxWrapper,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBondInput {
    pub series: String,
    pub bond_type: BondType,
    pub purchase_date: NaiveDate,
    pub quantity: i64,
    #[serde(default = "default_purchase_price", with = "rust_decimal::serde::str")]
    pub purchase_price_per_bond: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub first_year_rate_pct: Decimal,
    #[serde(default, with = "rust_decimal::serde::str")]
    pub margin_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub early_redemption_fee_per_bond: Decimal,
    #[serde(default = "default_tax_wrapper")]
    pub tax_wrapper: TaxWrapper,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBondInput {
    pub series: String,
    pub bond_type: BondType,
    pub purchase_date: NaiveDate,
    pub quantity: i64,
    #[serde(default = "default_purchase_price", with = "rust_decimal::serde::str")]
    pub purchase_price_per_bond: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub first_year_rate_pct: Decimal,
    #[serde(default, with = "rust_decimal::serde::str")]
    pub margin_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub early_redemption_fee_per_bond: Decimal,
    #[serde(default = "default_tax_wrapper")]
    pub tax_wrapper: TaxWrapper,
    pub notes: Option<String>,
}

fn default_purchase_price() -> Decimal {
    NOMINAL_PER_BOND
}

fn default_tax_wrapper() -> TaxWrapper {
    TaxWrapper::Standard
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpiRate {
    pub year: i32,
    pub month: u32,
    #[serde(with = "rust_decimal::serde::str")]
    pub cpi_yoy_pct: Decimal,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertCpiRateInput {
    pub year: i32,
    pub month: u32,
    #[serde(with = "rust_decimal::serde::str")]
    pub cpi_yoy_pct: Decimal,
    #[serde(default = "default_cpi_source")]
    pub source: String,
}

fn default_cpi_source() -> String {
    "GUS".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondSyncConfig {
    pub enabled: bool,
    pub valuation_mode: BondSyncValuationMode,
    pub asset_id: Option<String>,
    pub asset_name: String,
    pub last_synced_at: Option<String>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub last_synced_value: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBondSyncConfigInput {
    pub enabled: bool,
    pub valuation_mode: BondSyncValuationMode,
    pub asset_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondValuation {
    pub lot: BondLot,
    pub as_of_date: NaiveDate,
    pub maturity_date: NaiveDate,
    pub is_matured: bool,
    pub current_period_index: u32,
    pub total_periods: u32,
    pub current_period_start: NaiveDate,
    pub current_period_end: NaiveDate,
    #[serde(with = "rust_decimal::serde::str")]
    pub current_rate_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub nominal_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub cost_basis: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub accrued_interest_gross: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub paid_out_interest_gross: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub paid_out_interest_net: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub early_redemption_fee: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub belka_tax: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub net_early_redemption_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_net_profit: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub real_net_profit: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub real_return_pct: Decimal,
    pub uses_estimated_cpi: bool,
    pub missing_cpi_periods: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BondEventKind {
    Capitalization,
    CouponPayout,
    Maturity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondEvent {
    pub bond_id: String,
    pub series: String,
    pub bond_type: BondType,
    pub tax_wrapper: TaxWrapper,
    pub date: NaiveDate,
    pub kind: BondEventKind,
    pub period_index: u32,
    #[serde(with = "rust_decimal::serde::str")]
    pub estimated_gross_amount: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub estimated_net_amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingCpiNotice {
    pub year: i32,
    pub month: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondPortfolioSummary {
    pub as_of_date: NaiveDate,
    pub total_bonds_count: i64,
    pub active_lots_count: usize,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_nominal_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_cost_basis: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_gross_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_early_redemption_fee: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_belka_tax: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_net_early_redemption_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_paid_out_interest_net: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_net_profit: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_real_net_profit: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub weighted_avg_rate_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub standard_net_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ike_net_value: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_net_value: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BondPortfolioOverview {
    pub summary: BondPortfolioSummary,
    pub valuations: Vec<BondValuation>,
    pub upcoming_events: Vec<BondEvent>,
    pub missing_latest_cpi: Option<MissingCpiNotice>,
    pub sync_config: BondSyncConfig,
}
