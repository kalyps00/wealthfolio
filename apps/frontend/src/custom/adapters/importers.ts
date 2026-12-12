import { profileFetch } from "@/features/profiles/session";

import { CustomApiError, customRequest } from "./client";

export type ImportSource = "XTB" | "PEKAO";
export type ImportSourceSelection = "AUTO" | ImportSource;
export type ImportRowStatus = "READY" | "DUPLICATE" | "WARNING";
export type TaxEventClassification =
  | "CAPITAL_GAINS_PIT38"
  | "FOREIGN_DIVIDEND_PIT38"
  | "FOREIGN_WHT_PIT38"
  | "POLISH_DIVIDEND_FLAT_TAX_EXCLUDED"
  | "FREE_FUNDS_INTEREST_FLAT_TAX_EXCLUDED"
  | "CASH_FLOW_NON_TAXABLE"
  | "CFD_WARNING_EXCLUDED";

export interface ParsedImportRow {
  lineNumber: number;
  fingerprint: string;
  externalId?: string | null;
  date: string;
  activityType: string;
  symbol: string;
  rawSymbol?: string | null;
  quantity?: string | null;
  unitPrice?: string | null;
  amount: string;
  fee?: string | null;
  tax?: string | null;
  currency: string;
  comment?: string | null;
  isExternal: boolean;
  rawType: string;
  taxClassification: TaxEventClassification;
  countryCode?: string | null;
  status: ImportRowStatus;
  selected: boolean;
  warnings: string[];
}

export interface ImportPreviewResponse {
  source: ImportSource;
  filename: string;
  detectedCurrency: string;
  totalRows: number;
  readyCount: number;
  duplicateCount: number;
  warningCount: number;
  rows: ParsedImportRow[];
}

export interface ImportBatchRecord {
  id: string;
  source: ImportSource;
  filename: string;
  accountId: string;
  currency: string;
  totalRows: number;
  importedCount: number;
  duplicateCount: number;
  warningCount: number;
  createdAt: string;
}

export interface CommitImportInput {
  accountId: string;
  source: ImportSource;
  filename: string;
  currency: string;
  totalRows: number;
  duplicateCount: number;
  warningCount: number;
  rows: ParsedImportRow[];
}

export interface CommitImportResponse {
  batch: ImportBatchRecord;
  importedActivitiesCount: number;
  skippedDuplicatesCount: number;
}

export async function previewStatementImport(params: {
  file: File;
  accountId: string;
  source: ImportSourceSelection;
  currency?: string;
}): Promise<ImportPreviewResponse> {
  const form = new FormData();
  form.append("file", params.file);
  form.append("accountId", params.accountId);
  if (params.source !== "AUTO") {
    form.append("source", params.source);
  }
  if (params.currency && params.currency.trim()) {
    form.append("currency", params.currency.trim().toUpperCase());
  }

  const response = await profileFetch("/api/v1/custom/importers/preview", {
    method: "POST",
    body: form,
  });

  if (!response.ok) {
    const message = await response.text().catch(() => response.statusText);
    throw new CustomApiError(response.status, message || `HTTP ${response.status}`);
  }

  return (await response.json()) as ImportPreviewResponse;
}

export function commitStatementImport(input: CommitImportInput): Promise<CommitImportResponse> {
  return customRequest<CommitImportResponse>("/importers/commit", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function listImportBatches(): Promise<ImportBatchRecord[]> {
  return customRequest<ImportBatchRecord[]>("/importers/batches");
}
