import { getAccounts } from "@/adapters";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Checkbox,
  Icons,
  Input,
  Label,
  Page,
  PageContent,
  PageHeader,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@wealthfolio/ui";
import { useRef, useState, type DragEvent } from "react";
import { useTranslation } from "react-i18next";

import {
  commitStatementImport,
  listImportBatches,
  previewStatementImport,
  type ImportPreviewResponse,
  type ImportSourceSelection,
  type ParsedImportRow,
  type TaxEventClassification,
} from "../adapters/importers";
import { CUSTOM_NAMESPACE } from "../i18n";

function taxBadge(
  classification: TaxEventClassification,
  t: (key: string) => string,
): { label: string; variant: "default" | "secondary" | "destructive" | "outline" } {
  switch (classification) {
    case "CAPITAL_GAINS_PIT38":
      return { label: t("importer.tax.pit38_gains"), variant: "default" };
    case "FOREIGN_DIVIDEND_PIT38":
      return { label: t("importer.tax.pit38_div"), variant: "default" };
    case "FOREIGN_WHT_PIT38":
      return { label: t("importer.tax.pit38_wht"), variant: "default" };
    case "POLISH_DIVIDEND_FLAT_TAX_EXCLUDED":
      return { label: t("importer.tax.pl_flat_excluded"), variant: "secondary" };
    case "FREE_FUNDS_INTEREST_FLAT_TAX_EXCLUDED":
      return { label: t("importer.tax.interest_excluded"), variant: "secondary" };
    case "CFD_WARNING_EXCLUDED":
      return { label: t("importer.tax.cfd_warning"), variant: "destructive" };
    case "CASH_FLOW_NON_TAXABLE":
      return { label: t("importer.tax.cash_flow"), variant: "outline" };
  }
}

export function ImporterPage() {
  const { t } = useTranslation(CUSTOM_NAMESPACE);
  const queryClient = useQueryClient();
  const fileInputRef = useRef<HTMLInputElement>(null);

  const [selectedAccountId, setSelectedAccountId] = useState("");
  const [source, setSource] = useState<ImportSourceSelection>("AUTO");
  const [currencyOverride, setCurrencyOverride] = useState("");
  const [isDragging, setIsDragging] = useState(false);
  const [preview, setPreview] = useState<ImportPreviewResponse | null>(null);
  const [rows, setRows] = useState<ParsedImportRow[]>([]);
  const [lastCommitSummary, setLastCommitSummary] = useState<string | null>(null);

  const accountsQuery = useQuery({
    queryKey: ["accounts"],
    queryFn: () => getAccounts(false),
  });

  const batchesQuery = useQuery({
    queryKey: ["custom", "importers", "batches"],
    queryFn: listImportBatches,
  });

  const accounts = accountsQuery.data ?? [];
  const effectiveAccountId = selectedAccountId || accounts[0]?.id || "";
  const effectiveAccount = accounts.find((a) => a.id === effectiveAccountId);

  const previewMutation = useMutation({
    mutationFn: (file: File) =>
      previewStatementImport({
        file,
        accountId: effectiveAccountId,
        source,
        currency: currencyOverride.trim() || effectiveAccount?.currency || "PLN",
      }),
    onSuccess: (data) => {
      setPreview(data);
      setRows(data.rows);
      setLastCommitSummary(null);
    },
  });

  const commitMutation = useMutation({
    mutationFn: () => {
      if (!preview) {
        throw new Error("No preview loaded");
      }
      return commitStatementImport({
        accountId: effectiveAccountId,
        source: preview.source,
        filename: preview.filename,
        currency: preview.detectedCurrency,
        totalRows: preview.totalRows,
        duplicateCount: preview.duplicateCount,
        warningCount: preview.warningCount,
        rows,
      });
    },
    onSuccess: async (res) => {
      setLastCommitSummary(
        t("importer.commit_success", {
          imported: res.importedActivitiesCount,
          duplicates: res.skippedDuplicatesCount,
          filename: res.batch.filename,
        }),
      );
      setPreview(null);
      setRows([]);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["custom", "importers", "batches"] }),
        queryClient.invalidateQueries({ queryKey: ["activities"] }),
      ]);
    },
  });

  const handleFilePicked = (file: File | undefined) => {
    if (!file || !effectiveAccountId) return;
    previewMutation.mutate(file);
  };

  const handleDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setIsDragging(false);
    const file = event.dataTransfer.files?.[0];
    handleFilePicked(file);
  };

  const toggleRowSelection = (fingerprint: string, checked: boolean) => {
    setRows((current) =>
      current.map((row) =>
        row.fingerprint === fingerprint && row.status !== "DUPLICATE"
          ? { ...row, selected: checked }
          : row,
      ),
    );
  };

  const selectedCount = rows.filter((r) => r.selected && r.status !== "DUPLICATE").length;

  return (
    <Page>
      <PageHeader heading={t("importer.title")} text={t("importer.subtitle")} />

      <PageContent className="space-y-6">
        {lastCommitSummary && (
          <Alert>
            <Icons.CheckCircle className="size-4" />
            <AlertTitle>{t("importer.commit_done_title")}</AlertTitle>
            <AlertDescription>{lastCommitSummary}</AlertDescription>
          </Alert>
        )}

        {(previewMutation.isError || commitMutation.isError) && (
          <Alert variant="destructive">
            <Icons.AlertCircle className="size-4" />
            <AlertTitle>{t("importer.error_title")}</AlertTitle>
            <AlertDescription>
              {previewMutation.error?.message ?? commitMutation.error?.message}
            </AlertDescription>
          </Alert>
        )}

        <Card>
          <CardHeader>
            <CardTitle>{t("importer.upload_title")}</CardTitle>
            <CardDescription>{t("importer.upload_description")}</CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="grid gap-4 sm:grid-cols-3">
              <div className="space-y-1.5">
                <Label htmlFor="import-account">{t("importer.account_label")}</Label>
                <select
                  id="import-account"
                  value={effectiveAccountId}
                  onChange={(e) => setSelectedAccountId(e.target.value)}
                  className="border-input bg-background flex h-10 w-full rounded-md border px-3 py-2 text-sm"
                >
                  {accounts.length === 0 && <option value="">{t("importer.no_accounts")}</option>}
                  {accounts.map((acc) => (
                    <option key={acc.id} value={acc.id}>
                      {acc.name} ({acc.currency})
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="import-source">{t("importer.source_label")}</Label>
                <select
                  id="import-source"
                  value={source}
                  onChange={(e) => setSource(e.target.value as ImportSourceSelection)}
                  className="border-input bg-background flex h-10 w-full rounded-md border px-3 py-2 text-sm"
                >
                  <option value="AUTO">{t("importer.source_auto")}</option>
                  <option value="XTB">XTB (XLSX / CSV)</option>
                  <option value="PEKAO">Bank Pekao (Pekao24 CSV / XLSX)</option>
                </select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="import-currency">{t("importer.currency_label")}</Label>
                <Input
                  id="import-currency"
                  value={currencyOverride}
                  onChange={(e) => setCurrencyOverride(e.target.value.toUpperCase())}
                  placeholder={effectiveAccount?.currency || "PLN"}
                  maxLength={3}
                />
              </div>
            </div>

            <div
              onDragOver={(e) => {
                e.preventDefault();
                setIsDragging(true);
              }}
              onDragLeave={() => setIsDragging(false)}
              onDrop={handleDrop}
              onClick={() => fileInputRef.current?.click()}
              className={`cursor-pointer rounded-lg border-2 border-dashed p-8 text-center transition-colors ${
                isDragging
                  ? "border-primary bg-accent/40"
                  : "border-border hover:border-primary/60 hover:bg-muted/30"
              }`}
            >
              <input
                ref={fileInputRef}
                type="file"
                accept=".xlsx,.csv,.txt"
                className="hidden"
                onChange={(e) => {
                  handleFilePicked(e.target.files?.[0]);
                  e.target.value = "";
                }}
              />
              <div className="flex flex-col items-center gap-2">
                <Icons.Download className="text-muted-foreground size-8" />
                <p className="text-sm font-medium">
                  {previewMutation.isPending
                    ? t("importer.parsing")
                    : t("importer.dropzone_prompt")}
                </p>
                <p className="text-muted-foreground text-xs">{t("importer.dropzone_hint")}</p>
              </div>
            </div>
          </CardContent>
        </Card>

        {preview && (
          <Card>
            <CardHeader className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
              <div>
                <CardTitle>
                  {t("importer.preview_title")}:{" "}
                  <span className="font-mono">{preview.filename}</span>
                </CardTitle>
                <CardDescription>
                  {preview.source} · {preview.detectedCurrency} · {preview.totalRows}{" "}
                  {t("importer.rows_parsed")}
                </CardDescription>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Badge variant="default">
                  {t("importer.badge_ready")}: {preview.readyCount}
                </Badge>
                <Badge variant="secondary">
                  {t("importer.badge_duplicates")}: {preview.duplicateCount}
                </Badge>
                {preview.warningCount > 0 && (
                  <Badge variant="destructive">
                    {t("importer.badge_warnings")}: {preview.warningCount}
                  </Badge>
                )}
                <Button
                  size="sm"
                  onClick={() => commitMutation.mutate()}
                  disabled={selectedCount === 0 || commitMutation.isPending}
                >
                  {t("importer.commit_button", { count: selectedCount })}
                </Button>
              </div>
            </CardHeader>
            <CardContent>
              <div className="max-h-[32rem] overflow-auto rounded-md border">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead className="w-10" />
                      <TableHead>{t("importer.table.date")}</TableHead>
                      <TableHead>{t("importer.table.type")}</TableHead>
                      <TableHead>{t("importer.table.symbol")}</TableHead>
                      <TableHead className="text-end">{t("importer.table.qty_price")}</TableHead>
                      <TableHead className="text-end">{t("importer.table.amount")}</TableHead>
                      <TableHead>{t("importer.table.tax_class")}</TableHead>
                      <TableHead>{t("importer.table.status")}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {rows.map((row) => {
                      const badge = taxBadge(row.taxClassification, t);
                      return (
                        <TableRow
                          key={row.fingerprint}
                          className={row.status === "DUPLICATE" ? "opacity-55" : undefined}
                        >
                          <TableCell>
                            <Checkbox
                              checked={row.selected}
                              disabled={row.status === "DUPLICATE"}
                              onCheckedChange={(checked) =>
                                toggleRowSelection(row.fingerprint, checked === true)
                              }
                            />
                          </TableCell>
                          <TableCell className="font-mono text-xs">
                            {row.date.slice(0, 10)}
                          </TableCell>
                          <TableCell>
                            <Badge variant="outline">{row.activityType}</Badge>
                          </TableCell>
                          <TableCell className="font-mono text-xs font-medium">
                            {row.symbol || "—"}
                            {row.countryCode && (
                              <span className="text-muted-foreground ms-1">
                                ({row.countryCode})
                              </span>
                            )}
                          </TableCell>
                          <TableCell className="text-end font-mono text-xs">
                            {row.quantity && row.unitPrice
                              ? `${row.quantity} × ${row.unitPrice}`
                              : "—"}
                          </TableCell>
                          <TableCell className="text-end font-mono text-xs font-medium">
                            {row.amount} {row.currency}
                          </TableCell>
                          <TableCell>
                            <Badge variant={badge.variant}>{badge.label}</Badge>
                          </TableCell>
                          <TableCell className="max-w-xs text-xs">
                            {row.status === "DUPLICATE" && (
                              <Badge variant="secondary">{t("importer.row_duplicate")}</Badge>
                            )}
                            {row.status === "READY" && (
                              <span className="text-muted-foreground line-clamp-1">
                                {row.comment || row.rawType}
                              </span>
                            )}
                            {row.status === "WARNING" && (
                              <div className="space-y-1">
                                <Badge variant="destructive">{t("importer.row_warning")}</Badge>
                                {row.warnings.map((w, idx) => (
                                  <p key={idx} className="text-destructive text-xs">
                                    {w}
                                  </p>
                                ))}
                              </div>
                            )}
                          </TableCell>
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </div>
            </CardContent>
          </Card>
        )}

        <Card>
          <CardHeader>
            <CardTitle>{t("importer.history_title")}</CardTitle>
            <CardDescription>{t("importer.history_description")}</CardDescription>
          </CardHeader>
          <CardContent>
            {(batchesQuery.data ?? []).length === 0 ? (
              <p className="text-muted-foreground py-6 text-center text-sm">
                {t("importer.history_empty")}
              </p>
            ) : (
              <div className="overflow-x-auto">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t("importer.table.date")}</TableHead>
                      <TableHead>{t("importer.source_label")}</TableHead>
                      <TableHead>{t("importer.history_file")}</TableHead>
                      <TableHead className="text-end">{t("importer.history_imported")}</TableHead>
                      <TableHead className="text-end">{t("importer.badge_duplicates")}</TableHead>
                      <TableHead className="text-end">{t("importer.badge_warnings")}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(batchesQuery.data ?? []).map((b) => (
                      <TableRow key={b.id}>
                        <TableCell className="font-mono text-xs">
                          {b.createdAt.slice(0, 19).replace("T", " ")}
                        </TableCell>
                        <TableCell>
                          <Badge variant="outline">{b.source}</Badge>
                        </TableCell>
                        <TableCell className="font-mono text-xs">{b.filename}</TableCell>
                        <TableCell className="text-end font-mono font-semibold">
                          {b.importedCount}
                        </TableCell>
                        <TableCell className="text-muted-foreground text-end font-mono">
                          {b.duplicateCount}
                        </TableCell>
                        <TableCell className="text-muted-foreground text-end font-mono">
                          {b.warningCount}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </div>
            )}
          </CardContent>
        </Card>
      </PageContent>
    </Page>
  );
}
