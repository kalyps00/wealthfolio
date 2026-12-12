//! Exact `Decimal` valuation engine for Polish retail Treasury bonds
//! (`Obligacje Skarbowe`: EDO, COI, TOS).

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};

use super::models::{
    BondEvent, BondEventKind, BondLot, BondPortfolioOverview, BondPortfolioSummary, BondSyncConfig,
    BondValuation, CpiRate, MissingCpiNotice, TaxWrapper, BELKA_TAX_RATE, NOMINAL_PER_BOND,
};

const HUNDRED: Decimal = Decimal::from_parts(100, 0, 0, false, 0);
const TWELVE_HUNDRED: Decimal = Decimal::from_parts(1200, 0, 0, false, 0);

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Adds `years` to `date`, clamping Feb 29 to Feb 28 in non-leap years.
pub fn add_years(date: NaiveDate, years: u32) -> NaiveDate {
    let target_year = date.year() + years as i32;
    NaiveDate::from_ymd_opt(target_year, date.month(), date.day()).unwrap_or_else(|| {
        // Only possible for Feb 29 in a non-leap year.
        NaiveDate::from_ymd_opt(target_year, 2, 28)
            .expect("Feb 28 is valid in every Gregorian year")
    })
}

/// Subtracts `months` calendar months from `(year, month)`.
pub fn subtract_months(year: i32, month: u32, months: u32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) - months as i32;
    let out_year = total.div_euclid(12);
    let out_month = (total.rem_euclid(12) + 1) as u32;
    (out_year, out_month)
}

/// Official Ministry of Finance rule for EDO / COI:
/// the GUS annual CPI y/y for a period starting in month M is the reading for M - 2
/// (published by GUS around the 15th of M - 1).
pub fn cpi_reference_month(period_start: NaiveDate) -> (i32, u32) {
    subtract_months(period_start.year(), period_start.month(), 2)
}

pub fn build_cpi_map(rates: &[CpiRate]) -> BTreeMap<(i32, u32), Decimal> {
    rates
        .iter()
        .map(|r| ((r.year, r.month), r.cpi_yoy_pct))
        .collect()
}

fn lookup_cpi(cpi_map: &BTreeMap<(i32, u32), Decimal>, year: i32, month: u32) -> (Decimal, bool) {
    if let Some(&rate) = cpi_map.get(&(year, month)) {
        return (rate, false);
    }
    // Fall back to the most recent prior reading (or 0%) and flag as estimated.
    let fallback = cpi_map
        .range(..=(year, month))
        .next_back()
        .map(|(_, &rate)| rate)
        .unwrap_or(Decimal::ZERO);
    (fallback, true)
}

/// Returns a notice if the most recently published GUS monthly CPI reading is missing.
pub fn find_missing_latest_cpi(
    as_of: NaiveDate,
    cpi_map: &BTreeMap<(i32, u32), Decimal>,
) -> Option<MissingCpiNotice> {
    let lookback = if as_of.day() >= 15 { 1 } else { 2 };
    let (year, month) = subtract_months(as_of.year(), as_of.month(), lookback);
    if cpi_map.contains_key(&(year, month)) {
        None
    } else {
        Some(MissingCpiNotice { year, month })
    }
}

fn rate_for_period(
    lot: &BondLot,
    period_index: u32,
    period_start: NaiveDate,
    cpi_map: &BTreeMap<(i32, u32), Decimal>,
) -> (Decimal, Option<String>) {
    if period_index == 1 || !lot.bond_type.is_inflation_indexed() {
        return (lot.first_year_rate_pct, None);
    }
    let (ref_year, ref_month) = cpi_reference_month(period_start);
    let (cpi, estimated) = lookup_cpi(cpi_map, ref_year, ref_month);
    let effective_cpi = cpi.max(Decimal::ZERO);
    let missing_label = if estimated {
        Some(format!("{ref_year:04}-{ref_month:02}"))
    } else {
        None
    };
    (effective_cpi + lot.margin_pct, missing_label)
}

fn compute_cumulative_cpi_factor(
    start: NaiveDate,
    end: NaiveDate,
    cpi_map: &BTreeMap<(i32, u32), Decimal>,
) -> Decimal {
    if end <= start {
        return Decimal::ONE;
    }

    let mut factor = Decimal::ONE;
    let mut cursor_year = start.year();
    let mut cursor_month = start.month();

    // Walk calendar months from start to end, pro-rating the first and last partial months.
    loop {
        let month_start = NaiveDate::from_ymd_opt(cursor_year, cursor_month, 1)
            .expect("first day of month is always valid");
        let (next_year, next_month) = if cursor_month == 12 {
            (cursor_year + 1, 1)
        } else {
            (cursor_year, cursor_month + 1)
        };
        let next_month_start = NaiveDate::from_ymd_opt(next_year, next_month, 1)
            .expect("first day of next month is always valid");

        let seg_start = start.max(month_start);
        let seg_end = end.min(next_month_start);
        if seg_end > seg_start {
            let days_in_month = (next_month_start - month_start).num_days();
            let seg_days = (seg_end - seg_start).num_days();
            let (cpi_yoy, _) = lookup_cpi(cpi_map, cursor_year, cursor_month);
            let month_fraction = Decimal::from(seg_days) / Decimal::from(days_in_month);
            let monthly_increment = (cpi_yoy / TWELVE_HUNDRED) * month_fraction;
            factor *= Decimal::ONE + monthly_increment;
        }

        if next_month_start >= end {
            break;
        }
        cursor_year = next_year;
        cursor_month = next_month;
    }

    factor
}

/// Evaluates a single bond lot as of `as_of` using exact `Decimal` arithmetic.
pub fn evaluate_bond_lot(
    lot: &BondLot,
    as_of: NaiveDate,
    cpi_map: &BTreeMap<(i32, u32), Decimal>,
) -> BondValuation {
    let total_periods = lot.bond_type.term_years();
    let maturity_date = add_years(lot.purchase_date, total_periods);
    let qty = Decimal::from(lot.quantity);
    let nominal_value = round2(NOMINAL_PER_BOND * qty);
    let cost_basis = round2(lot.purchase_price_per_bond * qty);
    let rollover_discount_per_bond =
        (NOMINAL_PER_BOND - lot.purchase_price_per_bond).max(Decimal::ZERO);

    let mut principal_per_bond = NOMINAL_PER_BOND;
    let mut accrued_deferred_per_bond = Decimal::ZERO;
    let mut paid_out_gross_per_bond = Decimal::ZERO;
    let mut paid_out_net_per_bond = Decimal::ZERO;

    let mut current_period_index = 1_u32;
    let mut current_period_start = lot.purchase_date;
    let mut current_period_end = add_years(lot.purchase_date, 1);
    let mut current_rate_pct = lot.first_year_rate_pct;
    let mut missing_cpi_periods = Vec::new();

    if as_of >= lot.purchase_date {
        for period_idx in 1..=total_periods {
            let p_start = add_years(lot.purchase_date, period_idx - 1);
            let p_end = add_years(lot.purchase_date, period_idx);
            let days_in_period = (p_end - p_start).num_days();

            if as_of < p_start {
                break;
            }

            let (rate_pct, missing) = rate_for_period(lot, period_idx, p_start, cpi_map);
            if let Some(label) = missing {
                if !missing_cpi_periods.contains(&label) {
                    missing_cpi_periods.push(label);
                }
            }

            current_period_index = period_idx;
            current_period_start = p_start;
            current_period_end = p_end;
            current_rate_pct = rate_pct;

            if as_of >= p_end {
                let period_interest = round2(principal_per_bond * rate_pct / HUNDRED);
                if lot.bond_type.capitalizes_annually() {
                    principal_per_bond += period_interest;
                    accrued_deferred_per_bond += period_interest;
                } else {
                    let coupon_tax = if lot.tax_wrapper.is_tax_exempt() {
                        Decimal::ZERO
                    } else {
                        round2(period_interest * BELKA_TAX_RATE)
                    };
                    paid_out_gross_per_bond += period_interest;
                    paid_out_net_per_bond += period_interest - coupon_tax;
                }
            } else {
                let elapsed_days = (as_of - p_start).num_days();
                let partial_interest = round2(
                    principal_per_bond * rate_pct * Decimal::from(elapsed_days)
                        / (HUNDRED * Decimal::from(days_in_period)),
                );
                accrued_deferred_per_bond += partial_interest;
                break;
            }
        }
    }

    let is_matured = as_of >= maturity_date;
    let early_fee_per_bond = if is_matured || as_of <= lot.purchase_date {
        Decimal::ZERO
    } else {
        // Early redemption fee is capped at accrued interest so principal never drops below 100 PLN.
        lot.early_redemption_fee_per_bond
            .min(accrued_deferred_per_bond)
            .max(Decimal::ZERO)
    };

    let interest_after_fee_per_bond =
        (accrued_deferred_per_bond - early_fee_per_bond).max(Decimal::ZERO);
    let taxable_base_per_bond = interest_after_fee_per_bond + rollover_discount_per_bond;
    let belka_tax_per_bond = if lot.tax_wrapper.is_tax_exempt() || as_of <= lot.purchase_date {
        Decimal::ZERO
    } else {
        round2(taxable_base_per_bond * BELKA_TAX_RATE)
    };

    let accrued_interest_gross = round2(accrued_deferred_per_bond * qty);
    let paid_out_interest_gross = round2(paid_out_gross_per_bond * qty);
    let paid_out_interest_net = round2(paid_out_net_per_bond * qty);
    let gross_value = round2((NOMINAL_PER_BOND + accrued_deferred_per_bond) * qty);
    let early_redemption_fee = round2(early_fee_per_bond * qty);
    let belka_tax = round2(belka_tax_per_bond * qty);
    let net_early_redemption_value =
        round2((NOMINAL_PER_BOND + interest_after_fee_per_bond - belka_tax_per_bond) * qty);

    let total_net_proceeds = net_early_redemption_value + paid_out_interest_net;
    let total_net_profit = round2(total_net_proceeds - cost_basis);

    let cpi_end = as_of.min(maturity_date);
    let cpi_factor = compute_cumulative_cpi_factor(lot.purchase_date, cpi_end, cpi_map);
    let inflation_adjusted_cost = round2(cost_basis * cpi_factor);
    let real_net_profit = round2(total_net_proceeds - inflation_adjusted_cost);
    let real_return_pct = if inflation_adjusted_cost > Decimal::ZERO {
        round2((real_net_profit / inflation_adjusted_cost) * HUNDRED)
    } else {
        Decimal::ZERO
    };

    BondValuation {
        lot: lot.clone(),
        as_of_date: as_of,
        maturity_date,
        is_matured,
        current_period_index,
        total_periods,
        current_period_start,
        current_period_end,
        current_rate_pct,
        nominal_value,
        cost_basis,
        accrued_interest_gross,
        paid_out_interest_gross,
        paid_out_interest_net,
        gross_value,
        early_redemption_fee,
        belka_tax,
        net_early_redemption_value,
        total_net_profit,
        real_net_profit,
        real_return_pct,
        uses_estimated_cpi: !missing_cpi_periods.is_empty(),
        missing_cpi_periods,
    }
}

/// Generates upcoming capitalization, COI coupon payout, and maturity events after `as_of`.
pub fn build_upcoming_events(
    lots: &[BondLot],
    as_of: NaiveDate,
    cpi_map: &BTreeMap<(i32, u32), Decimal>,
    max_events: usize,
) -> Vec<BondEvent> {
    let mut events = Vec::new();

    for lot in lots {
        let total_periods = lot.bond_type.term_years();
        let qty = Decimal::from(lot.quantity);
        let rollover_discount_per_bond =
            (NOMINAL_PER_BOND - lot.purchase_price_per_bond).max(Decimal::ZERO);

        let mut principal_per_bond = NOMINAL_PER_BOND;
        let mut cumulative_deferred_per_bond = Decimal::ZERO;

        for period_idx in 1..=total_periods {
            let p_start = add_years(lot.purchase_date, period_idx - 1);
            let p_end = add_years(lot.purchase_date, period_idx);
            let (rate_pct, _) = rate_for_period(lot, period_idx, p_start, cpi_map);
            let period_interest = round2(principal_per_bond * rate_pct / HUNDRED);
            let is_final = period_idx == total_periods;

            if lot.bond_type.capitalizes_annually() {
                principal_per_bond += period_interest;
                cumulative_deferred_per_bond += period_interest;

                if p_end > as_of {
                    if is_final {
                        let gross = round2((NOMINAL_PER_BOND + cumulative_deferred_per_bond) * qty);
                        let tax_per_bond = if lot.tax_wrapper.is_tax_exempt() {
                            Decimal::ZERO
                        } else {
                            round2(
                                (cumulative_deferred_per_bond + rollover_discount_per_bond)
                                    * BELKA_TAX_RATE,
                            )
                        };
                        let net = round2(
                            (NOMINAL_PER_BOND + cumulative_deferred_per_bond - tax_per_bond) * qty,
                        );
                        events.push(BondEvent {
                            bond_id: lot.id.clone(),
                            series: lot.series.clone(),
                            bond_type: lot.bond_type,
                            tax_wrapper: lot.tax_wrapper,
                            date: p_end,
                            kind: BondEventKind::Maturity,
                            period_index: period_idx,
                            estimated_gross_amount: gross,
                            estimated_net_amount: net,
                        });
                    } else {
                        let cap_amount = round2(period_interest * qty);
                        events.push(BondEvent {
                            bond_id: lot.id.clone(),
                            series: lot.series.clone(),
                            bond_type: lot.bond_type,
                            tax_wrapper: lot.tax_wrapper,
                            date: p_end,
                            kind: BondEventKind::Capitalization,
                            period_index: period_idx,
                            estimated_gross_amount: cap_amount,
                            estimated_net_amount: cap_amount,
                        });
                    }
                }
            } else {
                // COI: annual coupon payout; final year returns nominal + final coupon.
                let coupon_tax = if lot.tax_wrapper.is_tax_exempt() {
                    Decimal::ZERO
                } else {
                    round2(period_interest * BELKA_TAX_RATE)
                };
                if p_end > as_of {
                    if is_final {
                        let discount_tax = if lot.tax_wrapper.is_tax_exempt() {
                            Decimal::ZERO
                        } else {
                            round2(rollover_discount_per_bond * BELKA_TAX_RATE)
                        };
                        let gross = round2((NOMINAL_PER_BOND + period_interest) * qty);
                        let net = round2(
                            (NOMINAL_PER_BOND + period_interest - coupon_tax - discount_tax) * qty,
                        );
                        events.push(BondEvent {
                            bond_id: lot.id.clone(),
                            series: lot.series.clone(),
                            bond_type: lot.bond_type,
                            tax_wrapper: lot.tax_wrapper,
                            date: p_end,
                            kind: BondEventKind::Maturity,
                            period_index: period_idx,
                            estimated_gross_amount: gross,
                            estimated_net_amount: net,
                        });
                    } else {
                        events.push(BondEvent {
                            bond_id: lot.id.clone(),
                            series: lot.series.clone(),
                            bond_type: lot.bond_type,
                            tax_wrapper: lot.tax_wrapper,
                            date: p_end,
                            kind: BondEventKind::CouponPayout,
                            period_index: period_idx,
                            estimated_gross_amount: round2(period_interest * qty),
                            estimated_net_amount: round2((period_interest - coupon_tax) * qty),
                        });
                    }
                }
            }
        }
    }

    events.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.series.cmp(&b.series)));
    events.truncate(max_events);
    events
}

pub fn summarize_valuations(
    as_of: NaiveDate,
    valuations: &[BondValuation],
) -> BondPortfolioSummary {
    let mut total_bonds_count = 0_i64;
    let mut active_lots_count = 0_usize;
    let mut total_nominal_value = Decimal::ZERO;
    let mut total_cost_basis = Decimal::ZERO;
    let mut total_gross_value = Decimal::ZERO;
    let mut total_early_redemption_fee = Decimal::ZERO;
    let mut total_belka_tax = Decimal::ZERO;
    let mut total_net_early_redemption_value = Decimal::ZERO;
    let mut total_paid_out_interest_net = Decimal::ZERO;
    let mut total_net_profit = Decimal::ZERO;
    let mut total_real_net_profit = Decimal::ZERO;
    let mut weighted_rate_numerator = Decimal::ZERO;
    let mut weighted_rate_denominator = Decimal::ZERO;
    let mut standard_net_value = Decimal::ZERO;
    let mut ike_net_value = Decimal::ZERO;
    let mut ikze_net_value = Decimal::ZERO;

    for v in valuations {
        total_bonds_count += v.lot.quantity;
        if !v.is_matured {
            active_lots_count += 1;
            weighted_rate_numerator += v.current_rate_pct * v.nominal_value;
            weighted_rate_denominator += v.nominal_value;
        }
        total_nominal_value += v.nominal_value;
        total_cost_basis += v.cost_basis;
        total_gross_value += v.gross_value;
        total_early_redemption_fee += v.early_redemption_fee;
        total_belka_tax += v.belka_tax;
        total_net_early_redemption_value += v.net_early_redemption_value;
        total_paid_out_interest_net += v.paid_out_interest_net;
        total_net_profit += v.total_net_profit;
        total_real_net_profit += v.real_net_profit;

        match v.lot.tax_wrapper {
            TaxWrapper::Standard => standard_net_value += v.net_early_redemption_value,
            TaxWrapper::Ike => ike_net_value += v.net_early_redemption_value,
            TaxWrapper::Ikze => ikze_net_value += v.net_early_redemption_value,
        }
    }

    let weighted_avg_rate_pct = if weighted_rate_denominator > Decimal::ZERO {
        round2(weighted_rate_numerator / weighted_rate_denominator)
    } else {
        Decimal::ZERO
    };

    BondPortfolioSummary {
        as_of_date: as_of,
        total_bonds_count,
        active_lots_count,
        total_nominal_value: round2(total_nominal_value),
        total_cost_basis: round2(total_cost_basis),
        total_gross_value: round2(total_gross_value),
        total_early_redemption_fee: round2(total_early_redemption_fee),
        total_belka_tax: round2(total_belka_tax),
        total_net_early_redemption_value: round2(total_net_early_redemption_value),
        total_paid_out_interest_net: round2(total_paid_out_interest_net),
        total_net_profit: round2(total_net_profit),
        total_real_net_profit: round2(total_real_net_profit),
        weighted_avg_rate_pct,
        standard_net_value: round2(standard_net_value),
        ike_net_value: round2(ike_net_value),
        ikze_net_value: round2(ikze_net_value),
    }
}

pub fn build_portfolio_overview(
    lots: &[BondLot],
    cpi_rates: &[CpiRate],
    sync_config: BondSyncConfig,
    as_of: NaiveDate,
) -> BondPortfolioOverview {
    let cpi_map = build_cpi_map(cpi_rates);
    let valuations: Vec<BondValuation> = lots
        .iter()
        .map(|lot| evaluate_bond_lot(lot, as_of, &cpi_map))
        .collect();
    let summary = summarize_valuations(as_of, &valuations);
    let upcoming_events = build_upcoming_events(lots, as_of, &cpi_map, 24);
    let missing_latest_cpi = find_missing_latest_cpi(as_of, &cpi_map);

    BondPortfolioOverview {
        summary,
        valuations,
        upcoming_events,
        missing_latest_cpi,
        sync_config,
    }
}

pub fn simulate_portfolio(
    lots: &[BondLot],
    cpi_rates: &[CpiRate],
    as_of: NaiveDate,
) -> (BondPortfolioSummary, Vec<BondValuation>) {
    let cpi_map = build_cpi_map(cpi_rates);
    let valuations: Vec<BondValuation> = lots
        .iter()
        .map(|lot| evaluate_bond_lot(lot, as_of, &cpi_map))
        .collect();
    let summary = summarize_valuations(as_of, &valuations);
    (summary, valuations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bonds::models::BondType;
    use rust_decimal_macros::dec;

    fn sample_lot(
        bond_type: BondType,
        purchase_date: NaiveDate,
        quantity: i64,
        first_year_rate_pct: Decimal,
        margin_pct: Decimal,
        early_redemption_fee_per_bond: Decimal,
        tax_wrapper: TaxWrapper,
    ) -> BondLot {
        BondLot {
            id: "lot-1".to_string(),
            series: format!("{}0135", bond_type.as_str()),
            bond_type,
            purchase_date,
            quantity,
            purchase_price_per_bond: NOMINAL_PER_BOND,
            first_year_rate_pct,
            margin_pct,
            early_redemption_fee_per_bond,
            tax_wrapper,
            notes: None,
            created_at: "2025-01-01T00:00:00Z".to_string(),
            updated_at: "2025-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn tos_compounds_annually_and_taxes_at_maturity() {
        let lot = sample_lot(
            BondType::Tos,
            NaiveDate::from_ymd_opt(2023, 5, 1).expect("valid date"),
            10,
            dec!(6.00),
            dec!(0.00),
            dec!(1.00),
            TaxWrapper::Standard,
        );
        let cpi_map = BTreeMap::new();
        let maturity = NaiveDate::from_ymd_opt(2026, 5, 1).expect("valid date");

        let val = evaluate_bond_lot(&lot, maturity, &cpi_map);
        // Year 1: 100 * 6% = 6.00 -> 106.00
        // Year 2: 106 * 6% = 6.36 -> 112.36
        // Year 3: 112.36 * 6% = 6.74 -> 119.10 (total interest 19.10 per bond)
        // Belka 19% of 19.10 = 3.63 per bond -> net 115.47 per bond -> 1154.70 for 10 bonds.
        assert!(val.is_matured);
        assert_eq!(val.early_redemption_fee, dec!(0.00));
        assert_eq!(val.accrued_interest_gross, dec!(191.00));
        assert_eq!(val.gross_value, dec!(1191.00));
        assert_eq!(val.belka_tax, dec!(36.30));
        assert_eq!(val.net_early_redemption_value, dec!(1154.70));
    }

    #[test]
    fn early_redemption_fee_never_reduces_principal_below_nominal() {
        let lot = sample_lot(
            BondType::Edo,
            NaiveDate::from_ymd_opt(2025, 5, 1).expect("valid date"),
            10,
            dec!(6.50),
            dec!(2.00),
            dec!(3.00),
            TaxWrapper::Standard,
        );
        let cpi_map = BTreeMap::new();
        // 10 days after purchase: accrued interest is ~0.18 PLN per bond (< 3.00 PLN fee).
        let as_of = NaiveDate::from_ymd_opt(2025, 5, 11).expect("valid date");

        let val = evaluate_bond_lot(&lot, as_of, &cpi_map);
        assert_eq!(val.accrued_interest_gross, dec!(1.80));
        assert_eq!(val.early_redemption_fee, dec!(1.80));
        assert_eq!(val.belka_tax, dec!(0.00));
        assert_eq!(val.net_early_redemption_value, dec!(1000.00));
    }

    #[test]
    fn ike_obligacje_exempt_from_belka_but_keeps_early_redemption_fee() {
        let lot = sample_lot(
            BondType::Edo,
            NaiveDate::from_ymd_opt(2024, 5, 1).expect("valid date"),
            10,
            dec!(6.80),
            dec!(2.00),
            dec!(2.00),
            TaxWrapper::Ike,
        );
        let mut cpi_map = BTreeMap::new();
        // Period 2 starts 2025-05-01 -> uses CPI from 2025-03 = 4.9% -> rate 6.9%.
        cpi_map.insert((2025, 3), dec!(4.9));

        // Exactly 1 year held (end of Period 1 -> 6.80 PLN capitalized per bond).
        let as_of = NaiveDate::from_ymd_opt(2025, 5, 1).expect("valid date");
        let val = evaluate_bond_lot(&lot, as_of, &cpi_map);

        assert!(!val.is_matured);
        assert_eq!(val.accrued_interest_gross, dec!(68.00));
        assert_eq!(val.early_redemption_fee, dec!(20.00));
        assert_eq!(val.belka_tax, dec!(0.00));
        assert_eq!(val.net_early_redemption_value, dec!(1048.00));
        assert_eq!(val.current_rate_pct, dec!(6.9));
        assert!(!val.uses_estimated_cpi);
    }

    #[test]
    fn negative_cpi_deflation_is_floored_at_zero_for_coi() {
        let lot = sample_lot(
            BondType::Coi,
            NaiveDate::from_ymd_opt(2024, 5, 1).expect("valid date"),
            10,
            dec!(6.50),
            dec!(1.50),
            dec!(2.00),
            TaxWrapper::Standard,
        );
        let mut cpi_map = BTreeMap::new();
        // Period 2 starts 2025-05-01 -> CPI for 2025-03 = -2.0% -> floored at 0% + 1.50% margin.
        cpi_map.insert((2025, 3), dec!(-2.0));

        let as_of = NaiveDate::from_ymd_opt(2026, 5, 1).expect("valid date");
        let val = evaluate_bond_lot(&lot, as_of, &cpi_map);

        // Year 1 coupon: 6.50 gross, 1.24 tax -> 5.26 net per bond
        // Year 2 coupon: 1.50 gross, 0.29 tax -> 1.21 net per bond
        // Total paid out: 80.00 gross, 64.70 net; current bond principal remains 1000.00.
        assert_eq!(val.paid_out_interest_gross, dec!(80.00));
        assert_eq!(val.paid_out_interest_net, dec!(64.70));
        assert_eq!(val.gross_value, dec!(1000.00));
        assert_eq!(val.net_early_redemption_value, dec!(1000.00));
        assert_eq!(val.total_net_profit, dec!(64.70));
    }

    #[test]
    fn rollover_discount_99_90_increases_profit_and_is_taxed_for_standard() {
        let mut lot = sample_lot(
            BondType::Tos,
            NaiveDate::from_ymd_opt(2023, 5, 1).expect("valid date"),
            10,
            dec!(6.00),
            dec!(0.00),
            dec!(1.00),
            TaxWrapper::Standard,
        );
        lot.purchase_price_per_bond = dec!(99.90);
        let cpi_map = BTreeMap::new();
        let maturity = NaiveDate::from_ymd_opt(2026, 5, 1).expect("valid date");

        let val = evaluate_bond_lot(&lot, maturity, &cpi_map);
        // Taxable base per bond = 19.10 interest + 0.10 discount = 19.20 -> 19% = 3.65 tax.
        // Net payout = (100 + 19.10 - 3.65) * 10 = 1154.50; cost_basis = 999.00 -> net profit 155.50.
        assert_eq!(val.cost_basis, dec!(999.00));
        assert_eq!(val.belka_tax, dec!(36.50));
        assert_eq!(val.net_early_redemption_value, dec!(1154.50));
        assert_eq!(val.total_net_profit, dec!(155.50));
    }

    #[test]
    fn leap_year_purchase_date_clamps_feb_29_to_feb_28() {
        let purchase = NaiveDate::from_ymd_opt(2024, 2, 29).expect("valid leap date");
        assert_eq!(
            add_years(purchase, 1),
            NaiveDate::from_ymd_opt(2025, 2, 28).expect("valid date")
        );
        assert_eq!(
            add_years(purchase, 4),
            NaiveDate::from_ymd_opt(2028, 2, 29).expect("valid leap date")
        );
    }

    #[test]
    fn missing_latest_cpi_alerts_after_15th_of_month() {
        let mut cpi_map = BTreeMap::new();
        cpi_map.insert((2026, 3), dec!(2.4));

        // On 2026-05-10 (< 15th), expects 2026-03 -> present => None
        let before_15 = NaiveDate::from_ymd_opt(2026, 5, 10).expect("valid date");
        assert_eq!(find_missing_latest_cpi(before_15, &cpi_map), None);

        // On 2026-05-16 (>= 15th), expects 2026-04 -> missing => Some(2026-04)
        let after_15 = NaiveDate::from_ymd_opt(2026, 5, 16).expect("valid date");
        assert_eq!(
            find_missing_latest_cpi(after_15, &cpi_map),
            Some(MissingCpiNotice {
                year: 2026,
                month: 4
            })
        );
    }
}
