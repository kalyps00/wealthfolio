import { customRequest } from "./client";

export type BondType = "EDO" | "COI" | "TOS";
export type TaxWrapper = "STANDARD" | "IKE" | "IKZE";
export type BondSyncValuationMode = "NET_EARLY_REDEMPTION" | "GROSS";
export type BondEventKind = "CAPITALIZATION" | "COUPON_PAYOUT" | "MATURITY";

export interface BondLot {
  id: string;
  series: string;
  bondType: BondType;
  purchaseDate: string;
  quantity: number;
  purchasePricePerBond: string;
  firstYearRatePct: string;
  marginPct: string;
  earlyRedemptionFeePerBond: string;
  taxWrapper: TaxWrapper;
  notes?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface UpsertBondInput {
  series: string;
  bondType: BondType;
  purchaseDate: string;
  quantity: number;
  purchasePricePerBond: string;
  firstYearRatePct: string;
  marginPct: string;
  earlyRedemptionFeePerBond: string;
  taxWrapper: TaxWrapper;
  notes?: string | null;
}

export interface BondValuation {
  lot: BondLot;
  asOfDate: string;
  maturityDate: string;
  isMatured: boolean;
  currentPeriodIndex: number;
  totalPeriods: number;
  currentPeriodStart: string;
  currentPeriodEnd: string;
  currentRatePct: string;
  nominalValue: string;
  costBasis: string;
  accruedInterestGross: string;
  paidOutInterestGross: string;
  paidOutInterestNet: string;
  grossValue: string;
  earlyRedemptionFee: string;
  belkaTax: string;
  netEarlyRedemptionValue: string;
  totalNetProfit: string;
  realNetProfit: string;
  realReturnPct: string;
  usesEstimatedCpi: boolean;
  missingCpiPeriods: string[];
}

export interface BondEvent {
  bondId: string;
  series: string;
  bondType: BondType;
  taxWrapper: TaxWrapper;
  date: string;
  kind: BondEventKind;
  periodIndex: number;
  estimatedGrossAmount: string;
  estimatedNetAmount: string;
}

export interface MissingCpiNotice {
  year: number;
  month: number;
}

export interface BondSyncConfig {
  enabled: boolean;
  valuationMode: BondSyncValuationMode;
  assetId?: string | null;
  assetName: string;
  lastSyncedAt?: string | null;
  lastSyncedValue?: string | null;
}

export interface UpdateBondSyncConfigInput {
  enabled: boolean;
  valuationMode: BondSyncValuationMode;
  assetName?: string;
}

export interface BondPortfolioSummary {
  asOfDate: string;
  totalBondsCount: number;
  activeLotsCount: number;
  totalNominalValue: string;
  totalCostBasis: string;
  totalGrossValue: string;
  totalEarlyRedemptionFee: string;
  totalBelkaTax: string;
  totalNetEarlyRedemptionValue: string;
  totalPaidOutInterestNet: string;
  totalNetProfit: string;
  totalRealNetProfit: string;
  weightedAvgRatePct: string;
  standardNetValue: string;
  ikeNetValue: string;
  ikzeNetValue: string;
}

export interface BondPortfolioOverview {
  summary: BondPortfolioSummary;
  valuations: BondValuation[];
  upcomingEvents: BondEvent[];
  missingLatestCpi?: MissingCpiNotice | null;
  syncConfig: BondSyncConfig;
}

export interface BondSimulationResponse {
  summary: BondPortfolioSummary;
  valuations: BondValuation[];
}

export interface CpiRate {
  year: number;
  month: number;
  cpiYoyPct: string;
  source: string;
  updatedAt: string;
}

export interface UpsertCpiRateInput {
  year: number;
  month: number;
  cpiYoyPct: string;
  source: string;
}

export interface GusCpiSyncResult {
  sourceUrl: string;
  parsedCount: number;
  insertedCount: number;
  updatedCount: number;
  skippedManualCount: number;
  latestPeriod?: string | null;
}

export function getBondsOverview(asOf?: string): Promise<BondPortfolioOverview> {
  const query = asOf ? `?asOf=${encodeURIComponent(asOf)}` : "";
  return customRequest<BondPortfolioOverview>(`/bonds${query}`);
}

export function createBondLot(input: UpsertBondInput): Promise<BondPortfolioOverview> {
  return customRequest<BondPortfolioOverview>("/bonds", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function updateBondLot(id: string, input: UpsertBondInput): Promise<BondPortfolioOverview> {
  return customRequest<BondPortfolioOverview>(`/bonds/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export function deleteBondLot(id: string): Promise<BondPortfolioOverview> {
  return customRequest<BondPortfolioOverview>(`/bonds/${encodeURIComponent(id)}`, {
    method: "DELETE",
  });
}

export function simulateBonds(asOf: string): Promise<BondSimulationResponse> {
  return customRequest<BondSimulationResponse>(`/bonds/simulate?asOf=${encodeURIComponent(asOf)}`);
}

export function listCpiRates(): Promise<CpiRate[]> {
  return customRequest<CpiRate[]>("/cpi");
}

export function upsertCpiRate(input: UpsertCpiRateInput): Promise<CpiRate> {
  return customRequest<CpiRate>("/cpi", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function deleteCpiRate(year: number, month: number): Promise<void> {
  await customRequest<unknown>(`/cpi/${year}/${month}`, {
    method: "DELETE",
  });
}

export function updateBondSyncConfig(input: UpdateBondSyncConfigInput): Promise<BondSyncConfig> {
  return customRequest<BondSyncConfig>("/bonds/sync", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export function runBondSync(): Promise<BondSyncConfig> {
  return customRequest<BondSyncConfig>("/bonds/sync/run", {
    method: "POST",
  });
}

export function fetchGusCpiRates(options?: {
  csvUrl?: string;
  overwrite?: boolean;
  minYear?: number;
}): Promise<GusCpiSyncResult> {
  return customRequest<GusCpiSyncResult>("/cpi/fetch-gus", {
    method: "POST",
    body: JSON.stringify(options ?? {}),
  });
}
