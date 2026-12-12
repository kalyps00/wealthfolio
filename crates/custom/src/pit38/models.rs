use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::CustomError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum AccountWrapper {
    Taxable,
    Ike,
    Ikze,
    Oipe,
    Ppk,
}

impl AccountWrapper {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Taxable => "TAXABLE",
            Self::Ike => "IKE",
            Self::Ikze => "IKZE",
            Self::Oipe => "OIPE",
            Self::Ppk => "PPK",
        }
    }

    pub fn is_excluded_from_pit38(self) -> bool {
        !matches!(self, Self::Taxable)
    }
}

impl FromStr for AccountWrapper {
    type Err = CustomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_uppercase().as_str() {
            "TAXABLE" => Ok(Self::Taxable),
            "IKE" => Ok(Self::Ike),
            "IKZE" => Ok(Self::Ikze),
            "OIPE" => Ok(Self::Oipe),
            "PPK" => Ok(Self::Ppk),
            other => Err(CustomError::Validation(format!(
                "Unsupported account tax wrapper: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountTaxClassification {
    pub account_id: String,
    pub account_name: String,
    pub account_currency: String,
    pub tax_wrapper: AccountWrapper,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertTaxAccountInput {
    pub account_id: String,
    pub tax_wrapper: AccountWrapper,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaxLossCarryforward {
    pub tax_year: i32,
    #[serde(with = "rust_decimal::serde::str")]
    pub original_loss_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub used_amount_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub remaining_pln: Decimal,
    pub notes: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertTaxLossInput {
    pub tax_year: i32,
    #[serde(with = "rust_decimal::serde::str")]
    pub original_loss_pln: Decimal,
    #[serde(default, with = "rust_decimal::serde::str")]
    pub used_amount_pln: Decimal,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhtTreaty {
    pub country_code: String,
    pub country_name: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub treaty_cap_pct: Decimal,
    pub notes: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertWhtTreatyInput {
    pub country_code: String,
    pub country_name: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub treaty_cap_pct: Decimal,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingNbpRateKey {
    pub currency: String,
    pub tx_date: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FifoDisposalAuditRow {
    pub account_id: String,
    pub account_name: String,
    pub symbol: String,
    pub country_code: String,
    pub sell_date: NaiveDate,
    pub buy_date: NaiveDate,
    #[serde(with = "rust_decimal::serde::str")]
    pub quantity: Decimal,
    pub currency: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub sell_nbp_rate: Decimal,
    pub sell_nbp_table: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub buy_nbp_rate: Decimal,
    pub buy_nbp_table: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub revenue_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub cost_basis_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub gain_loss_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DividendTaxAuditRow {
    pub account_id: String,
    pub account_name: String,
    pub symbol: String,
    pub country_code: String,
    pub date: NaiveDate,
    pub currency: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_orig: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub foreign_wht_orig: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub nbp_rate: Decimal,
    pub nbp_table: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub foreign_wht_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub treaty_cap_pct: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub polish_tax_19_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub creditable_wht_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub top_up_tax_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitZgCountryRow {
    pub country_code: String,
    pub country_name: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub capital_revenue_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub capital_cost_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub capital_income_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub foreign_dividend_gross_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub foreign_dividend_wht_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub foreign_dividend_top_up_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pit38FormBoxes {
    pub tax_year: i32,
    /// Poz. 22: Przychód (odpłatne zbycie papierów wartościowych).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_22_revenue_pln: Decimal,
    /// Poz. 23: Koszty uzyskania przychodu.
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_23_cost_pln: Decimal,
    /// Poz. 26: Dochód (when revenue >= cost).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_26_income_pln: Decimal,
    /// Poz. 27: Strata (when cost > revenue).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_27_loss_pln: Decimal,
    /// Poz. 28: Straty z lat ubiegłych (5-year Art. 9 ust. 3 deduction).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_28_prior_loss_deduction_pln: Decimal,
    /// Poz. 30: Podstawa obliczenia podatku (rounded to full PLN).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_30_taxable_base_pln: Decimal,
    /// Poz. 31: Podatek należny 19% od zysków kapitałowych (rounded to full PLN).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_31_capital_gains_tax_pln: Decimal,
    /// Poz. 45: Zryczałtowany podatek 19% od dywidend zagranicznych.
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_45_foreign_div_tax_19_pln: Decimal,
    /// Poz. 46: Podatek zapłacony za granicą (do limitu UPO).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_46_foreign_wht_credit_pln: Decimal,
    /// Poz. 47: Różnica podatku od dywidend zagranicznych do dopłaty w PL (rounded to full PLN).
    #[serde(with = "rust_decimal::serde::str")]
    pub poz_47_foreign_div_top_up_pln: Decimal,
    /// Combined total tax payable in PIT-38 (poz. 31 + poz. 47).
    #[serde(with = "rust_decimal::serde::str")]
    pub total_tax_due_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetirementLimitSummary {
    pub tax_year: i32,
    #[serde(with = "rust_decimal::serde::str")]
    pub ike_limit_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ike_contributed_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ike_remaining_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_standard_limit_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_jdg_limit_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_contributed_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_remaining_standard_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_remaining_jdg_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_refund_12_pct_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_refund_19_pct_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ikze_refund_32_pct_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WealthBucketsSummary {
    #[serde(with = "rust_decimal::serde::str")]
    pub liquid_taxable_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub treasury_bonds_net_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ike_ikze_oipe_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub ppk_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub total_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetLiquidationSummary {
    #[serde(with = "rust_decimal::serde::str")]
    pub gross_portfolio_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub estimated_taxable_belka_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub bonds_early_fee_and_belka_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub net_liquidation_value_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaxLossHarvestCandidate {
    pub account_id: String,
    pub account_name: String,
    pub symbol: String,
    pub currency: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub open_quantity: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub fifo_cost_basis_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub current_market_value_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub unrealized_loss_pln: Decimal,
    #[serde(with = "rust_decimal::serde::str")]
    pub potential_belka_saving_pln: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pit38Report {
    pub tax_year: i32,
    pub boxes: Pit38FormBoxes,
    pub pit_zg: Vec<PitZgCountryRow>,
    pub disposals: Vec<FifoDisposalAuditRow>,
    pub foreign_dividends: Vec<DividendTaxAuditRow>,
    pub excluded_polish_dividends_count: usize,
    pub excluded_retirement_activities_count: usize,
    pub missing_nbp_rates: Vec<MissingNbpRateKey>,
    pub retirement_limits: RetirementLimitSummary,
    pub wealth_buckets: WealthBucketsSummary,
    pub net_liquidation: NetLiquidationSummary,
    pub tlh_candidates: Vec<TaxLossHarvestCandidate>,
}

/// Internal read-only snapshot loaded from Wealthfolio's existing SQLite tables.
#[derive(Debug, Clone)]
pub struct RawAccountRow {
    pub id: String,
    pub name: String,
    pub currency: String,
}

#[derive(Debug, Clone)]
pub struct RawActivityRow {
    pub id: String,
    pub account_id: String,
    pub asset_id: Option<String>,
    pub symbol: String,
    pub activity_type: String,
    pub date: NaiveDate,
    pub quantity: Option<Decimal>,
    pub unit_price: Option<Decimal>,
    pub amount: Option<Decimal>,
    pub fee: Option<Decimal>,
    pub tax: Option<Decimal>,
    pub currency: String,
    pub notes: Option<String>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RawQuoteRow {
    pub asset_id: String,
    pub symbol: String,
    pub close_price: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, Default)]
pub struct WealthfolioTaxSnapshot {
    pub accounts: Vec<RawAccountRow>,
    pub activities: Vec<RawActivityRow>,
    pub latest_quotes: Vec<RawQuoteRow>,
}
