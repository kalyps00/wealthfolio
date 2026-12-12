//! Pure-Rust `Decimal` PIT-38 tax engine:
//! - PLN FIFO cost basis with NBP D-1 exchange rates (per account + instrument)
//! - Exclusion of IKE / IKZE / OIPE / PPK wrappers and Polish flat-tax dividends/interest
//! - 5-year capital loss carryforward (Art. 9 ust. 3 ustawy o PIT)
//! - Foreign dividend withholding tax (WHT) with UPO treaty caps and PIT/ZG breakdown
//! - Polish statutory IKE / IKZE limits & IKZE tax refund estimator
//! - Wealth buckets (Liquid / Treasury Bonds / IKE+IKZE / PPK), Net Liquidation Value,
//!   and Q4 Tax-Loss Harvesting (TLH) candidates in PLN.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use chrono::{Datelike, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::Value;

use crate::nbp::NbpRate;
use crate::stooq::StooqQuote;

use super::models::{
    AccountTaxClassification, AccountWrapper, DividendTaxAuditRow, FifoDisposalAuditRow,
    MissingNbpRateKey, NetLiquidationSummary, Pit38FormBoxes, Pit38Report, PitZgCountryRow,
    RawActivityRow, RetirementLimitSummary, TaxLossCarryforward, TaxLossHarvestCandidate,
    WealthBucketsSummary, WealthfolioTaxSnapshot, WhtTreaty,
};

const BELKA_RATE: Decimal = Decimal::from_parts(19, 0, 0, false, 2);
const HUNDRED: Decimal = Decimal::from_parts(100, 0, 0, false, 0);
const HALF: Decimal = Decimal::from_parts(5, 0, 0, false, 1);
const ONE_TIME_LOSS_CAP_PLN: Decimal = Decimal::from_parts(5_000_000, 0, 0, false, 0);

fn round2(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn round0(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
}

/// Official Polish statutory annual deposit limits for IKE and IKZE (in PLN).
pub fn statutory_retirement_limits(tax_year: i32) -> (Decimal, Decimal, Decimal) {
    // Returns (IKE limit, IKZE standard/etat limit, IKZE JDG limit)
    match tax_year {
        2024 => (
            Decimal::new(2_347_200, 2),
            Decimal::new(938_880, 2),
            Decimal::new(1_408_320, 2),
        ),
        2025 => (
            Decimal::new(2_601_900, 2),
            Decimal::new(1_040_760, 2),
            Decimal::new(1_561_140, 2),
        ),
        // 2026 official MPiPS announcement: IKE 28 260 PLN, IKZE 11 304 / 16 956 PLN.
        _ => (
            Decimal::new(2_826_000, 2),
            Decimal::new(1_130_400, 2),
            Decimal::new(1_695_600, 2),
        ),
    }
}

#[derive(Debug, Clone)]
struct OpenFifoLot {
    buy_date: NaiveDate,
    quantity_remaining: Decimal,
    unit_cost_pln: Decimal,
    currency: String,
    buy_nbp_rate: Decimal,
    buy_nbp_table: String,
    country_code: String,
}

#[derive(Debug, Default)]
struct CustomTaxMeta {
    tax_classification: Option<String>,
    country_code: Option<String>,
}

fn parse_custom_tax_meta(raw: Option<&str>) -> CustomTaxMeta {
    let Some(text) = raw else {
        return CustomTaxMeta::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return CustomTaxMeta::default();
    };
    let ct = val.get("customTax").unwrap_or(&val);
    CustomTaxMeta {
        tax_classification: ct
            .get("taxClassification")
            .and_then(|v| v.as_str())
            .map(ToString::to_string),
        country_code: ct
            .get("countryCode")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_uppercase()),
    }
}

fn infer_country_code(symbol: &str, meta: &CustomTaxMeta) -> String {
    if let Some(ref code) = meta.country_code {
        if code.len() == 2 {
            return code.clone();
        }
    }
    let upper = symbol.trim().to_uppercase();
    if upper.ends_with(".WA") || upper.ends_with(".PL") {
        "PL".to_string()
    } else if upper.ends_with(".DE") {
        "DE".to_string()
    } else if upper.ends_with(".L") || upper.ends_with(".UK") {
        "GB".to_string()
    } else if upper.ends_with(".AS") {
        "NL".to_string()
    } else if upper.ends_with(".PA") {
        "FR".to_string()
    } else if upper.ends_with(".SW") {
        "CH".to_string()
    } else {
        "US".to_string()
    }
}

fn is_cfd_excluded(meta: &CustomTaxMeta) -> bool {
    meta.tax_classification.as_deref() == Some("CFD_WARNING_EXCLUDED")
}

fn is_polish_flat_tax_excluded(meta: &CustomTaxMeta, country_code: &str) -> bool {
    matches!(
        meta.tax_classification.as_deref(),
        Some("POLISH_DIVIDEND_FLAT_TAX_EXCLUDED" | "FREE_FUNDS_INTEREST_FLAT_TAX_EXCLUDED")
    ) || country_code == "PL"
}

fn lookup_rate<F>(
    currency: &str,
    tx_date: NaiveDate,
    resolver: &F,
    missing: &mut HashSet<MissingNbpRateKey>,
) -> NbpRate
where
    F: Fn(&str, NaiveDate) -> Option<NbpRate>,
{
    let code = currency.trim().to_uppercase();
    if code == "PLN" {
        return NbpRate {
            currency: "PLN".to_string(),
            effective_date: tx_date,
            mid_rate: Decimal::ONE,
            table_no: "PLN".to_string(),
        };
    }
    if let Some(rate) = resolver(&code, tx_date) {
        return rate;
    }
    missing.insert(MissingNbpRateKey {
        currency: code.clone(),
        tx_date,
    });
    NbpRate {
        currency: code,
        effective_date: tx_date,
        mid_rate: Decimal::ONE,
        table_no: "MISSING".to_string(),
    }
}

/// Computes the complete PIT-38, PIT/ZG, loss carryforward, IKE/IKZE/PPK,
/// Net Liquidation Value, and Q4 Tax-Loss Harvesting report.
#[allow(clippy::too_many_arguments)]
pub fn calculate_pit38_report<F, L>(
    tax_year: i32,
    snapshot: &WealthfolioTaxSnapshot,
    classifications: &[AccountTaxClassification],
    prior_losses: &[TaxLossCarryforward],
    wht_treaties: &[WhtTreaty],
    stooq_quotes: &[StooqQuote],
    bonds_net_pln: Decimal,
    bonds_gross_pln: Decimal,
    resolve_d1_rate: F,
    resolve_latest_rate: L,
) -> Pit38Report
where
    F: Fn(&str, NaiveDate) -> Option<NbpRate>,
    L: Fn(&str) -> Option<NbpRate>,
{
    let mut wrapper_by_account: HashMap<String, AccountWrapper> = HashMap::new();
    let mut name_by_account: HashMap<String, String> = HashMap::new();
    for acc in &snapshot.accounts {
        name_by_account.insert(acc.id.clone(), acc.name.clone());
        wrapper_by_account.insert(acc.id.clone(), AccountWrapper::Taxable);
    }
    for cls in classifications {
        wrapper_by_account.insert(cls.account_id.clone(), cls.tax_wrapper);
        name_by_account
            .entry(cls.account_id.clone())
            .or_insert_with(|| cls.account_name.clone());
    }

    let treaty_map: HashMap<String, &WhtTreaty> = wht_treaties
        .iter()
        .map(|t| (t.country_code.to_uppercase(), t))
        .collect();

    let mut missing_rates: HashSet<MissingNbpRateKey> = HashSet::new();
    let mut excluded_polish_dividends_count = 0_usize;
    let mut excluded_retirement_activities_count = 0_usize;

    // FIFO queues keyed by (account_id, asset_key).
    let mut fifo_queues: HashMap<(String, String), VecDeque<OpenFifoLot>> = HashMap::new();
    // Open holdings for retirement/PPK wealth buckets too: (account_id, asset_key) -> (qty, currency, symbol).
    let mut wrapper_open_qty: HashMap<(String, String), (Decimal, String, String)> = HashMap::new();
    let mut cash_balance_by_account_ccy: HashMap<(String, String), Decimal> = HashMap::new();

    let mut disposals: Vec<FifoDisposalAuditRow> = Vec::new();

    // Collect foreign WHT rows in `tax_year` keyed by (account_id, symbol, date, currency) to pair with dividends.
    let mut wht_by_key: HashMap<(String, String, NaiveDate, String), Decimal> = HashMap::new();
    let mut raw_foreign_dividends: Vec<&RawActivityRow> = Vec::new();

    // IKE / IKZE contributions in `tax_year` (converted to PLN).
    let mut ike_contributed_pln = Decimal::ZERO;
    let mut ikze_contributed_pln = Decimal::ZERO;

    for act in &snapshot.activities {
        let wrapper = wrapper_by_account
            .get(&act.account_id)
            .copied()
            .unwrap_or(AccountWrapper::Taxable);
        let meta = parse_custom_tax_meta(act.metadata_json.as_deref());
        let country_code = infer_country_code(&act.symbol, &meta);
        let asset_key = act
            .asset_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| act.symbol.to_uppercase());

        // Track approximate account cash balance for wealth buckets.
        let cash_entry = cash_balance_by_account_ccy
            .entry((act.account_id.clone(), act.currency.clone()))
            .or_insert(Decimal::ZERO);
        let amt = act.amount.unwrap_or(Decimal::ZERO).abs();
        let fee = act.fee.unwrap_or(Decimal::ZERO).abs();
        let tax = act.tax.unwrap_or(Decimal::ZERO).abs();
        match act.activity_type.as_str() {
            "DEPOSIT" | "TRANSFER_IN" | "DIVIDEND" | "INTEREST" | "SELL" | "CREDIT" => {
                *cash_entry += amt - fee - tax;
            }
            "WITHDRAWAL" | "TRANSFER_OUT" | "BUY" | "FEE" | "TAX" => {
                *cash_entry -= amt + fee + tax;
            }
            _ => {}
        }

        // Track IKE / IKZE statutory contributions in `tax_year`.
        if act.date.year() == tax_year
            && matches!(act.activity_type.as_str(), "DEPOSIT" | "TRANSFER_IN")
            && matches!(wrapper, AccountWrapper::Ike | AccountWrapper::Ikze)
        {
            let rate = lookup_rate(
                &act.currency,
                act.date,
                &resolve_d1_rate,
                &mut missing_rates,
            );
            let pln = round2(amt * rate.mid_rate);
            match wrapper {
                AccountWrapper::Ike => ike_contributed_pln += pln,
                AccountWrapper::Ikze => ikze_contributed_pln += pln,
                _ => {}
            }
        }

        // Track open quantities for non-taxable buckets (IKE / IKZE / OIPE / PPK).
        if wrapper.is_excluded_from_pit38() {
            if matches!(act.activity_type.as_str(), "BUY" | "SELL" | "DIVIDEND")
                && act.date.year() == tax_year
            {
                excluded_retirement_activities_count += 1;
            }
            if !asset_key.is_empty() {
                let entry = wrapper_open_qty
                    .entry((act.account_id.clone(), asset_key))
                    .or_insert_with(|| (Decimal::ZERO, act.currency.clone(), act.symbol.clone()));
                let q = act.quantity.unwrap_or(Decimal::ZERO).abs();
                match act.activity_type.as_str() {
                    "BUY" | "TRANSFER_IN" => entry.0 += q,
                    "SELL" | "TRANSFER_OUT" => entry.0 = (entry.0 - q).max(Decimal::ZERO),
                    "SPLIT" if q > Decimal::ZERO => entry.0 *= q,
                    _ => {}
                }
            }
            continue;
        }

        // Skip activities after the end of `tax_year` for tax-year FIFO calculations.
        if act.date.year() > tax_year {
            continue;
        }

        // Guard against CFD rows polluting equity FIFO.
        if is_cfd_excluded(&meta) {
            continue;
        }

        match act.activity_type.as_str() {
            "BUY" => {
                let qty = act.quantity.unwrap_or(Decimal::ZERO).abs();
                if qty <= Decimal::ZERO || asset_key.is_empty() {
                    continue;
                }
                let nbp = lookup_rate(
                    &act.currency,
                    act.date,
                    &resolve_d1_rate,
                    &mut missing_rates,
                );
                let gross_orig = act.unit_price.map(|p| p.abs() * qty).unwrap_or(amt);
                let total_cost_pln = (gross_orig + fee) * nbp.mid_rate;
                let unit_cost_pln = total_cost_pln / qty;

                fifo_queues
                    .entry((act.account_id.clone(), asset_key))
                    .or_default()
                    .push_back(OpenFifoLot {
                        buy_date: act.date,
                        quantity_remaining: qty,
                        unit_cost_pln,
                        currency: act.currency.clone(),
                        buy_nbp_rate: nbp.mid_rate,
                        buy_nbp_table: nbp.table_no,
                        country_code,
                    });
            }
            "SPLIT" => {
                let ratio = act.quantity.unwrap_or(Decimal::ZERO).abs();
                if ratio > Decimal::ZERO {
                    if let Some(queue) = fifo_queues.get_mut(&(act.account_id.clone(), asset_key)) {
                        for lot in queue.iter_mut() {
                            lot.quantity_remaining *= ratio;
                            lot.unit_cost_pln /= ratio;
                        }
                    }
                }
            }
            "SELL" => {
                let sell_qty_total = act.quantity.unwrap_or(Decimal::ZERO).abs();
                if sell_qty_total <= Decimal::ZERO || asset_key.is_empty() {
                    continue;
                }
                let sell_nbp = lookup_rate(
                    &act.currency,
                    act.date,
                    &resolve_d1_rate,
                    &mut missing_rates,
                );
                let gross_proceeds_orig = act
                    .unit_price
                    .map(|p| p.abs() * sell_qty_total)
                    .unwrap_or(amt);
                let unit_proceeds_pln = (gross_proceeds_orig * sell_nbp.mid_rate) / sell_qty_total;
                let sell_fee_pln_per_unit = (fee * sell_nbp.mid_rate) / sell_qty_total;

                let queue = fifo_queues
                    .entry((act.account_id.clone(), asset_key))
                    .or_default();
                let mut remaining_to_sell = sell_qty_total;
                let account_name = name_by_account
                    .get(&act.account_id)
                    .cloned()
                    .unwrap_or_else(|| act.account_id.clone());

                while remaining_to_sell > Decimal::ZERO {
                    let Some(front) = queue.front_mut() else {
                        // Unmatched sell (e.g. missing historical buy): record zero cost basis in tax_year.
                        if act.date.year() == tax_year {
                            let rev = round2(unit_proceeds_pln * remaining_to_sell);
                            let cost = round2(sell_fee_pln_per_unit * remaining_to_sell);
                            disposals.push(FifoDisposalAuditRow {
                                account_id: act.account_id.clone(),
                                account_name: account_name.clone(),
                                symbol: act.symbol.clone(),
                                country_code: country_code.clone(),
                                sell_date: act.date,
                                buy_date: act.date,
                                quantity: remaining_to_sell,
                                currency: act.currency.clone(),
                                sell_nbp_rate: sell_nbp.mid_rate,
                                sell_nbp_table: sell_nbp.table_no.clone(),
                                buy_nbp_rate: Decimal::ONE,
                                buy_nbp_table: "UNMATCHED".to_string(),
                                revenue_pln: rev,
                                cost_basis_pln: cost,
                                gain_loss_pln: round2(rev - cost),
                            });
                        }
                        break;
                    };

                    let matched_qty = remaining_to_sell.min(front.quantity_remaining);
                    if act.date.year() == tax_year {
                        let revenue_pln = round2(unit_proceeds_pln * matched_qty);
                        let cost_basis_pln =
                            round2((front.unit_cost_pln + sell_fee_pln_per_unit) * matched_qty);
                        disposals.push(FifoDisposalAuditRow {
                            account_id: act.account_id.clone(),
                            account_name: account_name.clone(),
                            symbol: act.symbol.clone(),
                            country_code: front.country_code.clone(),
                            sell_date: act.date,
                            buy_date: front.buy_date,
                            quantity: matched_qty,
                            currency: act.currency.clone(),
                            sell_nbp_rate: sell_nbp.mid_rate,
                            sell_nbp_table: sell_nbp.table_no.clone(),
                            buy_nbp_rate: front.buy_nbp_rate,
                            buy_nbp_table: front.buy_nbp_table.clone(),
                            revenue_pln,
                            cost_basis_pln,
                            gain_loss_pln: round2(revenue_pln - cost_basis_pln),
                        });
                    }

                    front.quantity_remaining -= matched_qty;
                    remaining_to_sell -= matched_qty;
                    if front.quantity_remaining <= Decimal::ZERO {
                        queue.pop_front();
                    }
                }
            }
            "DIVIDEND" if act.date.year() == tax_year => {
                if is_polish_flat_tax_excluded(&meta, &country_code) {
                    excluded_polish_dividends_count += 1;
                } else {
                    raw_foreign_dividends.push(act);
                }
            }
            "TAX"
                if act.date.year() == tax_year
                    && !is_polish_flat_tax_excluded(&meta, &country_code)
                    && !act.symbol.is_empty() =>
            {
                let wht_val = act.tax.unwrap_or(amt).abs();
                *wht_by_key
                    .entry((
                        act.account_id.clone(),
                        act.symbol.to_uppercase(),
                        act.date,
                        act.currency.clone(),
                    ))
                    .or_insert(Decimal::ZERO) += wht_val;
            }
            _ => {}
        }
    }

    // Build foreign dividend audit rows with UPO treaty caps.
    let mut foreign_dividends: Vec<DividendTaxAuditRow> = Vec::new();
    for div in raw_foreign_dividends {
        let meta = parse_custom_tax_meta(div.metadata_json.as_deref());
        let country_code = infer_country_code(&div.symbol, &meta);
        let nbp = lookup_rate(
            &div.currency,
            div.date,
            &resolve_d1_rate,
            &mut missing_rates,
        );
        let gross_orig = div.amount.unwrap_or(Decimal::ZERO).abs();
        let paired_wht = wht_by_key
            .remove(&(
                div.account_id.clone(),
                div.symbol.to_uppercase(),
                div.date,
                div.currency.clone(),
            ))
            .unwrap_or(Decimal::ZERO);
        let foreign_wht_orig = div.tax.unwrap_or(Decimal::ZERO).abs() + paired_wht;

        let gross_pln = round2(gross_orig * nbp.mid_rate);
        let foreign_wht_pln = round2(foreign_wht_orig * nbp.mid_rate);
        let treaty_cap_pct = treaty_map
            .get(&country_code)
            .map(|t| t.treaty_cap_pct)
            .unwrap_or(Decimal::new(15, 0));

        let polish_tax_19_pln = round2(gross_pln * BELKA_RATE);
        let treaty_max_credit_pln = round2(gross_pln * treaty_cap_pct / HUNDRED);
        let creditable_wht_pln = foreign_wht_pln
            .min(treaty_max_credit_pln)
            .min(polish_tax_19_pln);
        let top_up_tax_pln = (polish_tax_19_pln - creditable_wht_pln).max(Decimal::ZERO);

        foreign_dividends.push(DividendTaxAuditRow {
            account_id: div.account_id.clone(),
            account_name: name_by_account
                .get(&div.account_id)
                .cloned()
                .unwrap_or_else(|| div.account_id.clone()),
            symbol: div.symbol.clone(),
            country_code,
            date: div.date,
            currency: div.currency.clone(),
            gross_orig,
            foreign_wht_orig,
            nbp_rate: nbp.mid_rate,
            nbp_table: nbp.table_no,
            gross_pln,
            foreign_wht_pln,
            treaty_cap_pct,
            polish_tax_19_pln,
            creditable_wht_pln,
            top_up_tax_pln,
        });
    }

    // Aggregate PIT-38 boxes.
    let poz_22_revenue_pln = round2(disposals.iter().map(|d| d.revenue_pln).sum());
    let poz_23_cost_pln = round2(disposals.iter().map(|d| d.cost_basis_pln).sum());
    let net_capital = poz_22_revenue_pln - poz_23_cost_pln;
    let poz_26_income_pln = if net_capital >= Decimal::ZERO {
        round2(net_capital)
    } else {
        Decimal::ZERO
    };
    let poz_27_loss_pln = if net_capital < Decimal::ZERO {
        round2(-net_capital)
    } else {
        Decimal::ZERO
    };

    // 5-year capital loss carryforward (Art. 9 ust. 3 ustawy o PIT).
    let poz_28_prior_loss_deduction_pln =
        compute_loss_carryforward_deduction(tax_year, poz_26_income_pln, prior_losses);

    let poz_30_taxable_base_pln =
        round0((poz_26_income_pln - poz_28_prior_loss_deduction_pln).max(Decimal::ZERO));
    let poz_31_capital_gains_tax_pln = round0(poz_30_taxable_base_pln * BELKA_RATE);

    let poz_45_foreign_div_tax_19_pln =
        round2(foreign_dividends.iter().map(|d| d.polish_tax_19_pln).sum());
    let poz_46_foreign_wht_credit_pln =
        round2(foreign_dividends.iter().map(|d| d.creditable_wht_pln).sum());
    let poz_47_foreign_div_top_up_pln =
        round0((poz_45_foreign_div_tax_19_pln - poz_46_foreign_wht_credit_pln).max(Decimal::ZERO));
    let total_tax_due_pln = poz_31_capital_gains_tax_pln + poz_47_foreign_div_top_up_pln;

    let boxes = Pit38FormBoxes {
        tax_year,
        poz_22_revenue_pln,
        poz_23_cost_pln,
        poz_26_income_pln,
        poz_27_loss_pln,
        poz_28_prior_loss_deduction_pln,
        poz_30_taxable_base_pln,
        poz_31_capital_gains_tax_pln,
        poz_45_foreign_div_tax_19_pln,
        poz_46_foreign_wht_credit_pln,
        poz_47_foreign_div_top_up_pln,
        total_tax_due_pln,
    };

    // PIT/ZG breakdown by country.
    let mut zg_map: BTreeMap<String, PitZgCountryRow> = BTreeMap::new();
    for d in &disposals {
        let country_name = treaty_map
            .get(&d.country_code)
            .map(|t| t.country_name.clone())
            .unwrap_or_else(|| d.country_code.clone());
        let entry = zg_map
            .entry(d.country_code.clone())
            .or_insert_with(|| PitZgCountryRow {
                country_code: d.country_code.clone(),
                country_name,
                capital_revenue_pln: Decimal::ZERO,
                capital_cost_pln: Decimal::ZERO,
                capital_income_pln: Decimal::ZERO,
                foreign_dividend_gross_pln: Decimal::ZERO,
                foreign_dividend_wht_pln: Decimal::ZERO,
                foreign_dividend_top_up_pln: Decimal::ZERO,
            });
        entry.capital_revenue_pln += d.revenue_pln;
        entry.capital_cost_pln += d.cost_basis_pln;
        entry.capital_income_pln += d.gain_loss_pln;
    }
    for div in &foreign_dividends {
        let country_name = treaty_map
            .get(&div.country_code)
            .map(|t| t.country_name.clone())
            .unwrap_or_else(|| div.country_code.clone());
        let entry = zg_map
            .entry(div.country_code.clone())
            .or_insert_with(|| PitZgCountryRow {
                country_code: div.country_code.clone(),
                country_name,
                capital_revenue_pln: Decimal::ZERO,
                capital_cost_pln: Decimal::ZERO,
                capital_income_pln: Decimal::ZERO,
                foreign_dividend_gross_pln: Decimal::ZERO,
                foreign_dividend_wht_pln: Decimal::ZERO,
                foreign_dividend_top_up_pln: Decimal::ZERO,
            });
        entry.foreign_dividend_gross_pln += div.gross_pln;
        entry.foreign_dividend_wht_pln += div.creditable_wht_pln;
        entry.foreign_dividend_top_up_pln += div.top_up_tax_pln;
    }
    let pit_zg: Vec<PitZgCountryRow> = zg_map.into_values().collect();

    // Retirement limits & IKZE refund estimator.
    let (ike_limit_pln, ikze_standard_limit_pln, ikze_jdg_limit_pln) =
        statutory_retirement_limits(tax_year);
    let ikze_deductible_base = ikze_contributed_pln.min(ikze_jdg_limit_pln);
    let retirement_limits = RetirementLimitSummary {
        tax_year,
        ike_limit_pln,
        ike_contributed_pln: round2(ike_contributed_pln),
        ike_remaining_pln: round2((ike_limit_pln - ike_contributed_pln).max(Decimal::ZERO)),
        ikze_standard_limit_pln,
        ikze_jdg_limit_pln,
        ikze_contributed_pln: round2(ikze_contributed_pln),
        ikze_remaining_standard_pln: round2(
            (ikze_standard_limit_pln - ikze_contributed_pln).max(Decimal::ZERO),
        ),
        ikze_remaining_jdg_pln: round2(
            (ikze_jdg_limit_pln - ikze_contributed_pln).max(Decimal::ZERO),
        ),
        ikze_refund_12_pct_pln: round2(ikze_deductible_base * Decimal::new(12, 2)),
        ikze_refund_19_pct_pln: round2(ikze_deductible_base * Decimal::new(19, 2)),
        ikze_refund_32_pct_pln: round2(ikze_deductible_base * Decimal::new(32, 2)),
    };

    // Quote lookup combining Wealthfolio quotes + optional Stooq GPW fallback cache.
    let mut quote_by_asset_or_symbol: HashMap<String, (Decimal, String)> = HashMap::new();
    for q in &snapshot.latest_quotes {
        quote_by_asset_or_symbol.insert(q.asset_id.clone(), (q.close_price, q.currency.clone()));
        if !q.symbol.is_empty() {
            quote_by_asset_or_symbol
                .insert(q.symbol.to_uppercase(), (q.close_price, q.currency.clone()));
        }
    }
    for sq in stooq_quotes {
        quote_by_asset_or_symbol
            .entry(sq.symbol.to_uppercase())
            .or_insert((sq.close_price, sq.currency.clone()));
    }

    // Open taxable positions -> Q4 Tax-Loss Harvesting + Net Liquidation Value + Liquid bucket.
    let mut liquid_taxable_pln = Decimal::ZERO;
    let mut estimated_taxable_belka_pln = Decimal::ZERO;
    let mut tlh_candidates: Vec<TaxLossHarvestCandidate> = Vec::new();

    for ((account_id, asset_key), queue) in &fifo_queues {
        let open_qty: Decimal = queue.iter().map(|l| l.quantity_remaining).sum();
        if open_qty <= Decimal::ZERO {
            continue;
        }
        let fifo_cost_basis_pln: Decimal = round2(
            queue
                .iter()
                .map(|l| l.quantity_remaining * l.unit_cost_pln)
                .sum(),
        );
        let currency = queue
            .front()
            .map(|l| l.currency.clone())
            .unwrap_or_else(|| "PLN".to_string());

        let (market_value_pln, symbol) = match quote_by_asset_or_symbol
            .get(asset_key)
            .or_else(|| quote_by_asset_or_symbol.get(&asset_key.to_uppercase()))
        {
            Some((price, q_ccy)) => {
                let fx = resolve_latest_rate(q_ccy)
                    .map(|r| r.mid_rate)
                    .unwrap_or(Decimal::ONE);
                (round2(open_qty * *price * fx), asset_key.clone())
            }
            None => (fifo_cost_basis_pln, asset_key.clone()),
        };

        liquid_taxable_pln += market_value_pln;
        let unrealized = market_value_pln - fifo_cost_basis_pln;
        if unrealized > Decimal::ZERO {
            estimated_taxable_belka_pln += round2(unrealized * BELKA_RATE);
        } else if unrealized < Decimal::ZERO {
            let loss = round2(-unrealized);
            tlh_candidates.push(TaxLossHarvestCandidate {
                account_id: account_id.clone(),
                account_name: name_by_account
                    .get(account_id)
                    .cloned()
                    .unwrap_or_else(|| account_id.clone()),
                symbol,
                currency,
                open_quantity: open_qty,
                fifo_cost_basis_pln,
                current_market_value_pln: market_value_pln,
                unrealized_loss_pln: loss,
                potential_belka_saving_pln: round2(loss * BELKA_RATE),
            });
        }
    }
    tlh_candidates.sort_by_key(|a| std::cmp::Reverse(a.unrealized_loss_pln));

    // Retirement / PPK buckets.
    let mut ike_ikze_oipe_pln = Decimal::ZERO;
    let mut ppk_pln = Decimal::ZERO;
    for ((account_id, asset_key), (qty, _ccy, sym)) in &wrapper_open_qty {
        if *qty <= Decimal::ZERO {
            continue;
        }
        let wrapper = wrapper_by_account
            .get(account_id)
            .copied()
            .unwrap_or(AccountWrapper::Taxable);
        let value_pln = match quote_by_asset_or_symbol
            .get(asset_key)
            .or_else(|| quote_by_asset_or_symbol.get(&sym.to_uppercase()))
        {
            Some((price, q_ccy)) => {
                let fx = resolve_latest_rate(q_ccy)
                    .map(|r| r.mid_rate)
                    .unwrap_or(Decimal::ONE);
                round2(*qty * *price * fx)
            }
            None => Decimal::ZERO,
        };
        match wrapper {
            AccountWrapper::Ppk => ppk_pln += value_pln,
            AccountWrapper::Ike | AccountWrapper::Ikze | AccountWrapper::Oipe => {
                ike_ikze_oipe_pln += value_pln;
            }
            AccountWrapper::Taxable => {}
        }
    }

    // Add positive cash balances to their respective buckets.
    for ((account_id, ccy), bal) in &cash_balance_by_account_ccy {
        if *bal <= Decimal::ZERO {
            continue;
        }
        let fx = resolve_latest_rate(ccy)
            .map(|r| r.mid_rate)
            .unwrap_or(Decimal::ONE);
        let pln = round2(*bal * fx);
        match wrapper_by_account
            .get(account_id)
            .copied()
            .unwrap_or(AccountWrapper::Taxable)
        {
            AccountWrapper::Taxable => liquid_taxable_pln += pln,
            AccountWrapper::Ppk => ppk_pln += pln,
            AccountWrapper::Ike | AccountWrapper::Ikze | AccountWrapper::Oipe => {
                ike_ikze_oipe_pln += pln;
            }
        }
    }

    let total_buckets_pln =
        round2(liquid_taxable_pln + bonds_net_pln + ike_ikze_oipe_pln + ppk_pln);
    let wealth_buckets = WealthBucketsSummary {
        liquid_taxable_pln: round2(liquid_taxable_pln),
        treasury_bonds_net_pln: round2(bonds_net_pln),
        ike_ikze_oipe_pln: round2(ike_ikze_oipe_pln),
        ppk_pln: round2(ppk_pln),
        total_pln: total_buckets_pln,
    };

    let bonds_early_fee_and_belka_pln =
        round2((bonds_gross_pln - bonds_net_pln).max(Decimal::ZERO));
    let gross_portfolio_pln =
        round2(liquid_taxable_pln + bonds_gross_pln + ike_ikze_oipe_pln + ppk_pln);
    let net_liquidation_value_pln = round2(
        (gross_portfolio_pln - estimated_taxable_belka_pln - bonds_early_fee_and_belka_pln)
            .max(Decimal::ZERO),
    );
    let net_liquidation = NetLiquidationSummary {
        gross_portfolio_pln,
        estimated_taxable_belka_pln: round2(estimated_taxable_belka_pln),
        bonds_early_fee_and_belka_pln,
        net_liquidation_value_pln,
    };

    let mut missing_list: Vec<MissingNbpRateKey> = missing_rates.into_iter().collect();
    missing_list.sort_by(|a, b| {
        a.tx_date
            .cmp(&b.tx_date)
            .then_with(|| a.currency.cmp(&b.currency))
    });

    Pit38Report {
        tax_year,
        boxes,
        pit_zg,
        disposals,
        foreign_dividends,
        excluded_polish_dividends_count,
        excluded_retirement_activities_count,
        missing_nbp_rates: missing_list,
        retirement_limits,
        wealth_buckets,
        net_liquidation,
        tlh_candidates,
    }
}

/// Computes maximum deductible capital loss carryforward in `tax_year`
/// under Polish PIT Act Art. 9 ust. 3:
/// - Losses from `(tax_year - 5)..=(tax_year - 1)` are eligible.
/// - Each year's loss can be deducted up to 50% of original loss per year,
///   OR up to 5,000,000 PLN in a single year (capped at remaining unused loss).
fn compute_loss_carryforward_deduction(
    tax_year: i32,
    positive_income_pln: Decimal,
    prior_losses: &[TaxLossCarryforward],
) -> Decimal {
    if positive_income_pln <= Decimal::ZERO {
        return Decimal::ZERO;
    }

    let mut eligible: Vec<&TaxLossCarryforward> = prior_losses
        .iter()
        .filter(|l| {
            l.tax_year >= tax_year - 5 && l.tax_year < tax_year && l.remaining_pln > Decimal::ZERO
        })
        .collect();
    // Consume oldest expiring losses first.
    eligible.sort_by_key(|l| l.tax_year);

    let mut remaining_income = positive_income_pln;
    let mut total_deduction = Decimal::ZERO;

    for loss in eligible {
        if remaining_income <= Decimal::ZERO {
            break;
        }
        // Under Art. 9 ust. 3 pkt 2, a taxpayer may deduct up to 5M PLN in one year
        // (or 50% of original loss if larger than 5M PLN).
        let annual_cap = (loss.original_loss_pln * HALF)
            .max(ONE_TIME_LOSS_CAP_PLN)
            .min(loss.remaining_pln);
        let applied = annual_cap.min(remaining_income);
        total_deduction += applied;
        remaining_income -= applied;
    }

    round2(total_deduction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pit38::models::{RawAccountRow, RawQuoteRow};
    use rust_decimal_macros::dec;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
    }

    #[test]
    fn pit38_fifo_multi_year_usd_excludes_ike_applies_loss_carryforward_and_upo_wht() {
        let snapshot = WealthfolioTaxSnapshot {
            accounts: vec![
                RawAccountRow {
                    id: "acc-tax".to_string(),
                    name: "XTB USD".to_string(),
                    currency: "USD".to_string(),
                },
                RawAccountRow {
                    id: "acc-ike".to_string(),
                    name: "XTB IKE".to_string(),
                    currency: "PLN".to_string(),
                },
            ],
            activities: vec![
                // 2024 BUY 10 AAPL @ 100 USD (fee 5 USD) at NBP 4.00 -> cost = 1005 * 4 = 4020 PLN (402 PLN/share)
                RawActivityRow {
                    id: "a1".to_string(),
                    account_id: "acc-tax".to_string(),
                    asset_id: Some("AAPL".to_string()),
                    symbol: "AAPL".to_string(),
                    activity_type: "BUY".to_string(),
                    date: d(2024, 3, 10),
                    quantity: Some(dec!(10)),
                    unit_price: Some(dec!(100)),
                    amount: Some(dec!(1000)),
                    fee: Some(dec!(5)),
                    tax: None,
                    currency: "USD".to_string(),
                    notes: None,
                    metadata_json: None,
                },
                // 2025 SELL 4 AAPL @ 150 USD (fee 2 USD) at NBP 4.20:
                // revenue = 600 * 4.20 = 2520 PLN
                // cost = 4 * 402 + 2 * 4.20 = 1608 + 8.40 = 1616.40 PLN
                // gain = 903.60 PLN
                RawActivityRow {
                    id: "a2".to_string(),
                    account_id: "acc-tax".to_string(),
                    asset_id: Some("AAPL".to_string()),
                    symbol: "AAPL".to_string(),
                    activity_type: "SELL".to_string(),
                    date: d(2025, 6, 15),
                    quantity: Some(dec!(4)),
                    unit_price: Some(dec!(150)),
                    amount: Some(dec!(600)),
                    fee: Some(dec!(2)),
                    tax: None,
                    currency: "USD".to_string(),
                    notes: None,
                    metadata_json: None,
                },
                // 2025 US Dividend: 100 USD gross, 15 USD WHT at NBP 4.00 -> 400 PLN gross, 60 PLN WHT
                // Polish 19% = 76 PLN, credit 60 PLN (15% cap) -> 16 PLN top-up.
                RawActivityRow {
                    id: "a3".to_string(),
                    account_id: "acc-tax".to_string(),
                    asset_id: Some("AAPL".to_string()),
                    symbol: "AAPL".to_string(),
                    activity_type: "DIVIDEND".to_string(),
                    date: d(2025, 8, 10),
                    quantity: None,
                    unit_price: None,
                    amount: Some(dec!(100)),
                    fee: None,
                    tax: Some(dec!(15)),
                    currency: "USD".to_string(),
                    notes: None,
                    metadata_json: None,
                },
                // 2025 Polish dividend (PKO.WA) -> MUST be excluded from PIT-38!
                RawActivityRow {
                    id: "a4".to_string(),
                    account_id: "acc-tax".to_string(),
                    asset_id: Some("PKO.WA".to_string()),
                    symbol: "PKO.WA".to_string(),
                    activity_type: "DIVIDEND".to_string(),
                    date: d(2025, 8, 20),
                    quantity: None,
                    unit_price: None,
                    amount: Some(dec!(500)),
                    fee: None,
                    tax: Some(dec!(95)),
                    currency: "PLN".to_string(),
                    notes: None,
                    metadata_json: None,
                },
                // 2025 IKE sell with huge gain -> MUST be excluded from PIT-38!
                RawActivityRow {
                    id: "a5".to_string(),
                    account_id: "acc-ike".to_string(),
                    asset_id: Some("VWCE.DE".to_string()),
                    symbol: "VWCE.DE".to_string(),
                    activity_type: "DEPOSIT".to_string(),
                    date: d(2025, 2, 1),
                    quantity: None,
                    unit_price: None,
                    amount: Some(dec!(10000)),
                    fee: None,
                    tax: None,
                    currency: "PLN".to_string(),
                    notes: None,
                    metadata_json: None,
                },
                RawActivityRow {
                    id: "a6".to_string(),
                    account_id: "acc-ike".to_string(),
                    asset_id: Some("VWCE.DE".to_string()),
                    symbol: "VWCE.DE".to_string(),
                    activity_type: "SELL".to_string(),
                    date: d(2025, 9, 1),
                    quantity: Some(dec!(10)),
                    unit_price: Some(dec!(500)),
                    amount: Some(dec!(5000)),
                    fee: None,
                    tax: None,
                    currency: "PLN".to_string(),
                    notes: None,
                    metadata_json: None,
                },
            ],
            // Remaining 6 AAPL open at cost 6 * 402 = 2412 PLN.
            // Quote drops to 80 USD at current NBP 3.80 -> MV = 6 * 80 * 3.80 = 1824 PLN -> unrealized loss 588 PLN (TLH candidate!).
            latest_quotes: vec![RawQuoteRow {
                asset_id: "AAPL".to_string(),
                symbol: "AAPL".to_string(),
                close_price: dec!(80),
                currency: "USD".to_string(),
            }],
        };

        let classifications = vec![
            AccountTaxClassification {
                account_id: "acc-tax".to_string(),
                account_name: "XTB USD".to_string(),
                account_currency: "USD".to_string(),
                tax_wrapper: AccountWrapper::Taxable,
                notes: None,
            },
            AccountTaxClassification {
                account_id: "acc-ike".to_string(),
                account_name: "XTB IKE".to_string(),
                account_currency: "PLN".to_string(),
                tax_wrapper: AccountWrapper::Ike,
                notes: None,
            },
        ];

        // Prior 2023 loss of 300 PLN -> reduces 2025 taxable income from 903.60 to 603.60 (rounded 604 PLN -> 19% = 115 PLN).
        let prior_losses = vec![TaxLossCarryforward {
            tax_year: 2023,
            original_loss_pln: dec!(300.00),
            used_amount_pln: dec!(0.00),
            remaining_pln: dec!(300.00),
            notes: None,
            updated_at: "2025-01-01T00:00:00Z".to_string(),
        }];

        let treaties = vec![WhtTreaty {
            country_code: "US".to_string(),
            country_name: "United States".to_string(),
            treaty_cap_pct: dec!(15.00),
            notes: None,
            updated_at: "2025-01-01T00:00:00Z".to_string(),
        }];

        let report = calculate_pit38_report(
            2025,
            &snapshot,
            &classifications,
            &prior_losses,
            &treaties,
            &[],
            dec!(5000.00),
            dec!(5120.00),
            |ccy, tx_date| {
                if ccy == "USD" {
                    let rate = if tx_date == d(2025, 6, 15) {
                        dec!(4.20)
                    } else {
                        dec!(4.00)
                    };
                    Some(NbpRate {
                        currency: "USD".to_string(),
                        effective_date: tx_date,
                        mid_rate: rate,
                        table_no: "TEST/A/NBP".to_string(),
                    })
                } else {
                    None
                }
            },
            |ccy| {
                if ccy == "USD" {
                    Some(NbpRate {
                        currency: "USD".to_string(),
                        effective_date: d(2025, 12, 1),
                        mid_rate: dec!(3.80),
                        table_no: "LATEST/A/NBP".to_string(),
                    })
                } else {
                    None
                }
            },
        );

        assert_eq!(report.boxes.poz_22_revenue_pln, dec!(2520.00));
        assert_eq!(report.boxes.poz_23_cost_pln, dec!(1616.40));
        assert_eq!(report.boxes.poz_26_income_pln, dec!(903.60));
        assert_eq!(report.boxes.poz_28_prior_loss_deduction_pln, dec!(300.00));
        assert_eq!(report.boxes.poz_30_taxable_base_pln, dec!(604));
        assert_eq!(report.boxes.poz_31_capital_gains_tax_pln, dec!(115));

        assert_eq!(report.boxes.poz_45_foreign_div_tax_19_pln, dec!(76.00));
        assert_eq!(report.boxes.poz_46_foreign_wht_credit_pln, dec!(60.00));
        assert_eq!(report.boxes.poz_47_foreign_div_top_up_pln, dec!(16));
        assert_eq!(report.boxes.total_tax_due_pln, dec!(131));

        assert_eq!(report.excluded_polish_dividends_count, 1);
        assert_eq!(report.excluded_retirement_activities_count, 1);
        assert_eq!(report.retirement_limits.ike_contributed_pln, dec!(10000.00));

        // Q4 TLH candidate detected with FX-adjusted unrealized PLN loss of 588.00 PLN!
        assert_eq!(report.tlh_candidates.len(), 1);
        assert_eq!(report.tlh_candidates[0].unrealized_loss_pln, dec!(588.00));
        assert_eq!(
            report.tlh_candidates[0].potential_belka_saving_pln,
            dec!(111.72)
        );
    }
}
