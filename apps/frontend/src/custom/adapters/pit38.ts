import { customRequest } from "./client";

export type AccountWrapper = "TAXABLE" | "IKE" | "IKZE" | "OIPE" | "PPK";

export interface AccountTaxClassification {
  accountId: string;
  accountName: string;
  accountCurrency: string;
  taxWrapper: AccountWrapper;
  notes?: string | null;
}

export interface TaxLossCarryforward {
  taxYear: number;
  originalLossPln: string;
  usedAmountPln: string;
  remainingPln: string;
  notes?: string | null;
  updatedAt: string;
}

export interface WhtTreaty {
  countryCode: string;
  countryName: string;
  treatyCapPct: string;
  notes?: string | null;
  updatedAt: string;
}

export interface MissingNbpRateKey {
  currency: string;
  txDate: string;
}

export interface FifoDisposalAuditRow {
  accountId: string;
  accountName: string;
  symbol: string;
  countryCode: string;
  sellDate: string;
  buyDate: string;
  quantity: string;
  currency: string;
  sellNbpRate: string;
  sellNbpTable: string;
  buyNbpRate: string;
  buyNbpTable: string;
  revenuePln: string;
  costBasisPln: string;
  gainLossPln: string;
}

export interface DividendTaxAuditRow {
  accountId: string;
  accountName: string;
  symbol: string;
  countryCode: string;
  date: string;
  currency: string;
  grossOrig: string;
  foreignWhtOrig: string;
  nbpRate: string;
  nbpTable: string;
  grossPln: string;
  foreignWhtPln: string;
  treatyCapPct: string;
  polishTax19Pln: string;
  creditableWhtPln: string;
  topUpTaxPln: string;
}

export interface PitZgCountryRow {
  countryCode: string;
  countryName: string;
  capitalRevenuePln: string;
  capitalCostPln: string;
  capitalIncomePln: string;
  foreignDividendGrossPln: string;
  foreignDividendWhtPln: string;
  foreignDividendTopUpPln: string;
}

export interface Pit38FormBoxes {
  taxYear: number;
  poz22RevenuePln: string;
  poz23CostPln: string;
  poz26IncomePln: string;
  poz27LossPln: string;
  poz28PriorLossDeductionPln: string;
  poz30TaxableBasePln: string;
  poz31CapitalGainsTaxPln: string;
  poz45ForeignDivTax19Pln: string;
  poz46ForeignWhtCreditPln: string;
  poz47ForeignDivTopUpPln: string;
  totalTaxDuePln: string;
}

export interface RetirementLimitSummary {
  taxYear: number;
  ikeLimitPln: string;
  ikeContributedPln: string;
  ikeRemainingPln: string;
  ikzeStandardLimitPln: string;
  ikzeJdgLimitPln: string;
  ikzeContributedPln: string;
  ikzeRemainingStandardPln: string;
  ikzeRemainingJdgPln: string;
  ikzeRefund12PctPln: string;
  ikzeRefund19PctPln: string;
  ikzeRefund32PctPln: string;
}

export interface WealthBucketsSummary {
  liquidTaxablePln: string;
  treasuryBondsNetPln: string;
  ikeIkzeOipePln: string;
  ppkPln: string;
  totalPln: string;
}

export interface NetLiquidationSummary {
  grossPortfolioPln: string;
  estimatedTaxableBelkaPln: string;
  bondsEarlyFeeAndBelkaPln: string;
  netLiquidationValuePln: string;
}

export interface TaxLossHarvestCandidate {
  accountId: string;
  accountName: string;
  symbol: string;
  currency: string;
  openQuantity: string;
  fifoCostBasisPln: string;
  currentMarketValuePln: string;
  unrealizedLossPln: string;
  potentialBelkaSavingPln: string;
}

export interface Pit38Report {
  taxYear: number;
  boxes: Pit38FormBoxes;
  pitZg: PitZgCountryRow[];
  disposals: FifoDisposalAuditRow[];
  foreignDividends: DividendTaxAuditRow[];
  excludedPolishDividendsCount: number;
  excludedRetirementActivitiesCount: number;
  missingNbpRates: MissingNbpRateKey[];
  retirementLimits: RetirementLimitSummary;
  wealthBuckets: WealthBucketsSummary;
  netLiquidation: NetLiquidationSummary;
  tlhCandidates: TaxLossHarvestCandidate[];
}

export interface NbpSyncResponse {
  fetchedCount: number;
  failedCount: number;
  errors: string[];
  report: Pit38Report;
}

export interface StooqQuote {
  symbol: string;
  stooqSymbol: string;
  quoteDate: string;
  closePrice: string;
  currency: string;
  fetchedAt: string;
}

export interface StooqOverviewResponse {
  config: { enabled: boolean; updatedAt: string };
  quotes: StooqQuote[];
}

export function getPit38Report(year: number): Promise<Pit38Report> {
  return customRequest<Pit38Report>(`/pit38?year=${year}`);
}

export function syncNbpRates(year: number): Promise<NbpSyncResponse> {
  return customRequest<NbpSyncResponse>(`/pit38/nbp/sync?year=${year}`, {
    method: "POST",
  });
}

export function listTaxAccounts(): Promise<AccountTaxClassification[]> {
  return customRequest<AccountTaxClassification[]>("/pit38/accounts");
}

export function updateTaxAccount(input: {
  accountId: string;
  taxWrapper: AccountWrapper;
  notes?: string;
}): Promise<AccountTaxClassification[]> {
  return customRequest<AccountTaxClassification[]>("/pit38/accounts", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export function listTaxLosses(): Promise<TaxLossCarryforward[]> {
  return customRequest<TaxLossCarryforward[]>("/pit38/losses");
}

export function upsertTaxLoss(input: {
  taxYear: number;
  originalLossPln: string;
  usedAmountPln: string;
  notes?: string;
}): Promise<TaxLossCarryforward> {
  return customRequest<TaxLossCarryforward>("/pit38/losses", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function deleteTaxLoss(year: number): Promise<void> {
  await customRequest<unknown>(`/pit38/losses/${year}`, { method: "DELETE" });
}

export function listWhtTreaties(): Promise<WhtTreaty[]> {
  return customRequest<WhtTreaty[]>("/pit38/treaties");
}

export function upsertWhtTreaty(input: {
  countryCode: string;
  countryName: string;
  treatyCapPct: string;
  notes?: string;
}): Promise<WhtTreaty> {
  return customRequest<WhtTreaty>("/pit38/treaties", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export function getStooqOverview(): Promise<StooqOverviewResponse> {
  return customRequest<StooqOverviewResponse>("/stooq");
}

export function updateStooqEnabled(
  enabled: boolean,
): Promise<{ enabled: boolean; updatedAt: string }> {
  return customRequest<{ enabled: boolean; updatedAt: string }>("/stooq", {
    method: "PUT",
    body: JSON.stringify({ enabled }),
  });
}

export function fetchStooqQuote(symbol: string): Promise<StooqQuote> {
  return customRequest<StooqQuote>("/stooq/fetch", {
    method: "POST",
    body: JSON.stringify({ symbol }),
  });
}
