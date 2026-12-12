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
  Icons,
  Input,
  Label,
  Page,
  PageContent,
  PageHeader,
  Switch,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "@wealthfolio/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import {
  createBondLot,
  deleteBondLot,
  getBondsOverview,
  runBondSync,
  simulateBonds,
  updateBondLot,
  updateBondSyncConfig,
  type BondEventKind,
  type BondLot,
  type BondSyncValuationMode,
  type UpsertBondInput,
} from "../adapters/bonds";
import { CUSTOM_NAMESPACE } from "../i18n";
import { BondFormDialog } from "./bond-form-dialog";
import { CpiPanel } from "./cpi-panel";
import { addMonthsIso, formatPct, formatPln, formatYearMonth, todayIsoDate } from "./format";

export function BondsPage() {
  const { t } = useTranslation(CUSTOM_NAMESPACE);
  const queryClient = useQueryClient();

  const [activeTab, setActiveTab] = useState("portfolio");
  const [dialogOpen, setDialogOpen] = useState(false);
  const [editingLot, setEditingLot] = useState<BondLot | null>(null);
  const [simulateDate, setSimulateDate] = useState(() => addMonthsIso(todayIsoDate(), 12));
  const [syncNameDraft, setSyncNameDraft] = useState<string | null>(null);

  const overviewQuery = useQuery({
    queryKey: ["custom", "bonds", "overview"],
    queryFn: () => getBondsOverview(),
  });

  const simulationQuery = useQuery({
    queryKey: ["custom", "bonds", "simulate", simulateDate],
    queryFn: () => simulateBonds(simulateDate),
    enabled: activeTab === "simulator" && Boolean(simulateDate),
  });

  const invalidateBonds = async () => {
    await queryClient.invalidateQueries({ queryKey: ["custom", "bonds"] });
  };

  const createMutation = useMutation({
    mutationFn: createBondLot,
    onSuccess: async () => {
      setDialogOpen(false);
      await invalidateBonds();
    },
  });

  const updateMutation = useMutation({
    mutationFn: ({ id, input }: { id: string; input: UpsertBondInput }) => updateBondLot(id, input),
    onSuccess: async () => {
      setDialogOpen(false);
      setEditingLot(null);
      await invalidateBonds();
    },
  });

  const deleteMutation = useMutation({
    mutationFn: deleteBondLot,
    onSuccess: invalidateBonds,
  });

  const syncConfigMutation = useMutation({
    mutationFn: updateBondSyncConfig,
    onSuccess: invalidateBonds,
  });

  const runSyncMutation = useMutation({
    mutationFn: runBondSync,
    onSuccess: invalidateBonds,
  });

  const openAddDialog = () => {
    setEditingLot(null);
    setDialogOpen(true);
  };

  const openEditDialog = (lot: BondLot) => {
    setEditingLot(lot);
    setDialogOpen(true);
  };

  const handleSaveBond = (input: UpsertBondInput) => {
    if (editingLot) {
      updateMutation.mutate({ id: editingLot.id, input });
    } else {
      createMutation.mutate(input);
    }
  };

  const eventLabel = (kind: BondEventKind) => {
    switch (kind) {
      case "CAPITALIZATION":
        return t("bonds.calendar.event_capitalization");
      case "COUPON_PAYOUT":
        return t("bonds.calendar.event_coupon");
      case "MATURITY":
        return t("bonds.calendar.event_maturity");
    }
  };

  const overview = overviewQuery.data;
  const summary = overview?.summary;
  const syncConfig = overview?.syncConfig;
  const effectiveAssetName =
    syncNameDraft ?? syncConfig?.assetName ?? "Polish Treasury Bonds (EDO/COI/TOS)";

  return (
    <Page>
      <PageHeader
        heading={t("bonds.title")}
        text={t("bonds.subtitle")}
        actions={
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              onClick={() => void overviewQuery.refetch()}
              disabled={overviewQuery.isFetching}
            >
              <Icons.RefreshCw
                className={`me-2 size-4 ${overviewQuery.isFetching ? "animate-spin" : ""}`}
              />
              {t("bonds.refresh")}
            </Button>
            <Button size="sm" onClick={openAddDialog}>
              <Icons.Plus className="me-2 size-4" />
              {t("bonds.add_lot")}
            </Button>
          </div>
        }
      />

      <PageContent className="space-y-6">
        {overviewQuery.isError && (
          <Alert variant="destructive">
            <Icons.AlertCircle className="size-4" />
            <AlertTitle>{t("bonds.error_title")}</AlertTitle>
            <AlertDescription>{overviewQuery.error.message}</AlertDescription>
          </Alert>
        )}

        {overview?.missingLatestCpi && (
          <Alert>
            <Icons.AlertTriangle className="size-4" />
            <AlertTitle>{t("bonds.cpi.missing_banner_title")}</AlertTitle>
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>
                {t("bonds.cpi.missing_banner_body", {
                  period: formatYearMonth(
                    overview.missingLatestCpi.year,
                    overview.missingLatestCpi.month,
                  ),
                })}
              </span>
              <Button variant="outline" size="sm" onClick={() => setActiveTab("cpi")}>
                {t("bonds.cpi.open_cpi_tab")}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        {summary && (
          <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("bonds.kpi.net_today")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPln(summary.totalNetEarlyRedemptionValue)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  {t("bonds.kpi.gross_value")}:{" "}
                  <span className="font-mono">{formatPln(summary.totalGrossValue)}</span>
                </div>
                <div>
                  {t("bonds.kpi.fee_and_tax")}:{" "}
                  <span className="font-mono">
                    -{formatPln(summary.totalEarlyRedemptionFee)} / -
                    {formatPln(summary.totalBelkaTax)}
                  </span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("bonds.kpi.net_profit")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPln(summary.totalNetProfit)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  {t("bonds.kpi.real_profit_cpi")}:{" "}
                  <span className="font-mono">{formatPln(summary.totalRealNetProfit)}</span>
                </div>
                <div>
                  {t("bonds.kpi.coi_payouts_net")}:{" "}
                  <span className="font-mono">{formatPln(summary.totalPaidOutInterestNet)}</span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("bonds.kpi.nominal_and_cost")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPln(summary.totalNominalValue)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  {t("bonds.kpi.cost_basis")}:{" "}
                  <span className="font-mono">{formatPln(summary.totalCostBasis)}</span>
                </div>
                <div>
                  {t("bonds.kpi.wrappers_split")}: Std{" "}
                  <span className="font-mono">{formatPln(summary.standardNetValue)}</span> · IKE{" "}
                  <span className="font-mono">{formatPln(summary.ikeNetValue)}</span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("bonds.kpi.weighted_rate")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPct(summary.weightedAvgRatePct)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  {t("bonds.kpi.lots_and_qty", {
                    lots: summary.activeLotsCount,
                    bonds: summary.totalBondsCount,
                  })}
                </div>
                <div>
                  {t("bonds.kpi.sync_status")}:{" "}
                  <Badge variant={syncConfig?.enabled ? "default" : "secondary"}>
                    {syncConfig?.enabled ? t("bonds.sync.enabled") : t("bonds.sync.disabled")}
                  </Badge>
                </div>
              </CardContent>
            </Card>
          </div>
        )}

        <Tabs value={activeTab} onValueChange={setActiveTab} className="space-y-4">
          <TabsList>
            <TabsTrigger value="portfolio">{t("bonds.tabs.portfolio")}</TabsTrigger>
            <TabsTrigger value="simulator">{t("bonds.tabs.simulator")}</TabsTrigger>
            <TabsTrigger value="calendar">{t("bonds.tabs.calendar")}</TabsTrigger>
            <TabsTrigger value="cpi">{t("bonds.tabs.cpi_and_sync")}</TabsTrigger>
          </TabsList>

          <TabsContent value="portfolio" className="space-y-4">
            <Card>
              <CardHeader>
                <CardTitle>{t("bonds.table.title")}</CardTitle>
                <CardDescription>{t("bonds.table.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                {overview && overview.valuations.length === 0 ? (
                  <div className="flex flex-col items-center justify-center gap-3 py-10 text-center">
                    <p className="text-muted-foreground text-sm">{t("bonds.empty")}</p>
                    <Button size="sm" onClick={openAddDialog}>
                      <Icons.Plus className="me-2 size-4" />
                      {t("bonds.add_lot")}
                    </Button>
                  </div>
                ) : (
                  <div className="overflow-x-auto">
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{t("bonds.table.series")}</TableHead>
                          <TableHead>{t("bonds.table.period")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.rate")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.nominal")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.gross")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.fee_tax")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.net_today")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.real_return")}</TableHead>
                          <TableHead className="text-end">{t("bonds.table.actions")}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {(overview?.valuations ?? []).map((val) => (
                          <TableRow key={val.lot.id}>
                            <TableCell>
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="font-mono font-semibold">{val.lot.series}</span>
                                <Badge variant="outline">{val.lot.bondType}</Badge>
                                {val.lot.taxWrapper !== "STANDARD" && (
                                  <Badge variant="default">{val.lot.taxWrapper}</Badge>
                                )}
                                {val.lot.purchasePricePerBond !== "100.00" &&
                                  val.lot.purchasePricePerBond !== "100" && (
                                    <Badge variant="secondary">
                                      {val.lot.purchasePricePerBond} PLN
                                    </Badge>
                                  )}
                              </div>
                              <div className="text-muted-foreground text-xs">
                                {val.lot.purchaseDate} → {val.maturityDate} ({val.lot.quantity}×)
                              </div>
                            </TableCell>
                            <TableCell className="font-mono text-xs">
                              {val.isMatured ? (
                                <Badge variant="secondary">{t("bonds.table.matured")}</Badge>
                              ) : (
                                `Y${val.currentPeriodIndex}/${val.totalPeriods}`
                              )}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              <div>{formatPct(val.currentRatePct)}</div>
                              {val.usesEstimatedCpi && (
                                <div className="text-xs text-amber-500">
                                  {t("bonds.table.estimated_cpi")}
                                </div>
                              )}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(val.nominalValue)}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(val.grossValue)}
                            </TableCell>
                            <TableCell className="text-muted-foreground text-end font-mono text-xs">
                              <div>-{formatPln(val.earlyRedemptionFee)}</div>
                              <div>-{formatPln(val.belkaTax)}</div>
                            </TableCell>
                            <TableCell className="text-end font-mono font-semibold">
                              {formatPln(val.netEarlyRedemptionValue)}
                            </TableCell>
                            <TableCell className="text-end font-mono text-xs">
                              <div>{formatPln(val.realNetProfit)}</div>
                              <div className="text-muted-foreground">
                                {formatPct(val.realReturnPct)}
                              </div>
                            </TableCell>
                            <TableCell className="text-end">
                              <div className="flex justify-end gap-1">
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => openEditDialog(val.lot)}
                                  aria-label={`Edit ${val.lot.series}`}
                                >
                                  <Icons.Pencil className="size-4" />
                                </Button>
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  onClick={() => deleteMutation.mutate(val.lot.id)}
                                  disabled={deleteMutation.isPending}
                                  aria-label={`Delete ${val.lot.series}`}
                                >
                                  <Icons.Trash className="size-4" />
                                </Button>
                              </div>
                            </TableCell>
                          </TableRow>
                        ))}
                      </TableBody>
                    </Table>
                  </div>
                )}
              </CardContent>
            </Card>
          </TabsContent>

          <TabsContent value="simulator" className="space-y-4">
            <Card>
              <CardHeader>
                <CardTitle>{t("bonds.simulator.title")}</CardTitle>
                <CardDescription>{t("bonds.simulator.description")}</CardDescription>
              </CardHeader>
              <CardContent className="space-y-4">
                <div className="flex flex-wrap items-end gap-3">
                  <div className="space-y-1">
                    <Label htmlFor="sim-date">{t("bonds.simulator.target_date")}</Label>
                    <Input
                      id="sim-date"
                      type="date"
                      value={simulateDate}
                      onChange={(e) => setSimulateDate(e.target.value)}
                      className="w-48"
                    />
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setSimulateDate(todayIsoDate())}
                    >
                      {t("bonds.simulator.preset_today")}
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setSimulateDate(addMonthsIso(todayIsoDate(), 6))}
                    >
                      +6M
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setSimulateDate(addMonthsIso(todayIsoDate(), 12))}
                    >
                      +1Y
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setSimulateDate(addMonthsIso(todayIsoDate(), 36))}
                    >
                      +3Y
                    </Button>
                  </div>
                </div>

                {simulationQuery.data && (
                  <div className="space-y-4">
                    <div className="grid gap-3 sm:grid-cols-4">
                      <div className="rounded-md border p-3">
                        <div className="text-muted-foreground text-xs">
                          {t("bonds.kpi.gross_value")}
                        </div>
                        <div className="font-mono text-lg font-semibold">
                          {formatPln(simulationQuery.data.summary.totalGrossValue)}
                        </div>
                      </div>
                      <div className="rounded-md border p-3">
                        <div className="text-muted-foreground text-xs">
                          {t("bonds.simulator.fee_total")}
                        </div>
                        <div className="font-mono text-lg font-semibold">
                          -{formatPln(simulationQuery.data.summary.totalEarlyRedemptionFee)}
                        </div>
                      </div>
                      <div className="rounded-md border p-3">
                        <div className="text-muted-foreground text-xs">
                          {t("bonds.simulator.tax_total")}
                        </div>
                        <div className="font-mono text-lg font-semibold">
                          -{formatPln(simulationQuery.data.summary.totalBelkaTax)}
                        </div>
                      </div>
                      <div className="rounded-md border p-3">
                        <div className="text-muted-foreground text-xs">
                          {t("bonds.simulator.net_payout")}
                        </div>
                        <div className="font-mono text-lg font-semibold">
                          {formatPln(simulationQuery.data.summary.totalNetEarlyRedemptionValue)}
                        </div>
                      </div>
                    </div>

                    <div className="overflow-x-auto rounded-md border">
                      <Table>
                        <TableHeader>
                          <TableRow>
                            <TableHead>{t("bonds.table.series")}</TableHead>
                            <TableHead className="text-end">{t("bonds.table.gross")}</TableHead>
                            <TableHead className="text-end">{t("bonds.table.fee_tax")}</TableHead>
                            <TableHead className="text-end">
                              {t("bonds.simulator.net_payout")}
                            </TableHead>
                            <TableHead className="text-end">{t("bonds.kpi.net_profit")}</TableHead>
                          </TableRow>
                        </TableHeader>
                        <TableBody>
                          {simulationQuery.data.valuations.map((val) => (
                            <TableRow key={val.lot.id}>
                              <TableCell className="font-mono font-medium">
                                {val.lot.series}{" "}
                                {val.isMatured && (
                                  <Badge variant="secondary" className="ms-1">
                                    {t("bonds.table.matured")}
                                  </Badge>
                                )}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(val.grossValue)}
                              </TableCell>
                              <TableCell className="text-muted-foreground text-end font-mono text-xs">
                                -{formatPln(val.earlyRedemptionFee)} / -{formatPln(val.belkaTax)}
                              </TableCell>
                              <TableCell className="text-end font-mono font-semibold">
                                {formatPln(val.netEarlyRedemptionValue)}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(val.totalNetProfit)}
                              </TableCell>
                            </TableRow>
                          ))}
                        </TableBody>
                      </Table>
                    </div>
                  </div>
                )}
              </CardContent>
            </Card>
          </TabsContent>

          <TabsContent value="calendar" className="space-y-4">
            <Card>
              <CardHeader>
                <CardTitle>{t("bonds.calendar.title")}</CardTitle>
                <CardDescription>{t("bonds.calendar.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                {overview && overview.upcomingEvents.length === 0 ? (
                  <p className="text-muted-foreground py-6 text-center text-sm">
                    {t("bonds.calendar.empty")}
                  </p>
                ) : (
                  <div className="overflow-x-auto">
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{t("bonds.calendar.date")}</TableHead>
                          <TableHead>{t("bonds.table.series")}</TableHead>
                          <TableHead>{t("bonds.calendar.event")}</TableHead>
                          <TableHead className="text-end">
                            {t("bonds.calendar.est_gross")}
                          </TableHead>
                          <TableHead className="text-end">{t("bonds.calendar.est_net")}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {(overview?.upcomingEvents ?? []).map((ev, idx) => (
                          <TableRow key={`${ev.bondId}-${ev.date}-${ev.kind}-${idx}`}>
                            <TableCell className="font-mono font-medium">{ev.date}</TableCell>
                            <TableCell>
                              <span className="font-mono">{ev.series}</span>{" "}
                              <Badge variant="outline" className="ms-1">
                                {ev.bondType}
                              </Badge>
                              {ev.taxWrapper !== "STANDARD" && (
                                <Badge variant="default" className="ms-1">
                                  {ev.taxWrapper}
                                </Badge>
                              )}
                            </TableCell>
                            <TableCell>
                              <Badge variant={ev.kind === "MATURITY" ? "default" : "secondary"}>
                                {eventLabel(ev.kind)} (Y{ev.periodIndex})
                              </Badge>
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(ev.estimatedGrossAmount)}
                            </TableCell>
                            <TableCell className="text-end font-mono font-semibold">
                              {formatPln(ev.estimatedNetAmount)}
                            </TableCell>
                          </TableRow>
                        ))}
                      </TableBody>
                    </Table>
                  </div>
                )}
              </CardContent>
            </Card>
          </TabsContent>

          <TabsContent value="cpi" className="space-y-6">
            {syncConfig && (
              <Card>
                <CardHeader>
                  <CardTitle>{t("bonds.sync.title")}</CardTitle>
                  <CardDescription>{t("bonds.sync.description")}</CardDescription>
                </CardHeader>
                <CardContent className="space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-4">
                    <div className="flex items-center gap-3">
                      <Switch
                        id="bonds-sync-enabled"
                        checked={syncConfig.enabled}
                        onCheckedChange={(checked) =>
                          syncConfigMutation.mutate({
                            enabled: checked,
                            valuationMode: syncConfig.valuationMode,
                            assetName: effectiveAssetName,
                          })
                        }
                      />
                      <Label htmlFor="bonds-sync-enabled">{t("bonds.sync.enable_label")}</Label>
                    </div>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => runSyncMutation.mutate()}
                      disabled={runSyncMutation.isPending}
                    >
                      <Icons.RefreshCw
                        className={`me-2 size-4 ${runSyncMutation.isPending ? "animate-spin" : ""}`}
                      />
                      {t("bonds.sync.sync_now")}
                    </Button>
                  </div>

                  <div className="grid gap-3 sm:grid-cols-2">
                    <div className="space-y-1.5">
                      <Label htmlFor="bonds-sync-mode">{t("bonds.sync.mode_label")}</Label>
                      <select
                        id="bonds-sync-mode"
                        value={syncConfig.valuationMode}
                        onChange={(e) =>
                          syncConfigMutation.mutate({
                            enabled: syncConfig.enabled,
                            valuationMode: e.target.value as BondSyncValuationMode,
                            assetName: effectiveAssetName,
                          })
                        }
                        className="border-input bg-background flex h-10 w-full rounded-md border px-3 py-2 text-sm"
                      >
                        <option value="NET_EARLY_REDEMPTION">{t("bonds.sync.mode_net")}</option>
                        <option value="GROSS">{t("bonds.sync.mode_gross")}</option>
                      </select>
                    </div>

                    <div className="space-y-1.5">
                      <Label htmlFor="bonds-sync-name">{t("bonds.sync.asset_name_label")}</Label>
                      <div className="flex gap-2">
                        <Input
                          id="bonds-sync-name"
                          value={effectiveAssetName}
                          onChange={(e) => setSyncNameDraft(e.target.value)}
                        />
                        <Button
                          variant="secondary"
                          onClick={() =>
                            syncConfigMutation.mutate({
                              enabled: syncConfig.enabled,
                              valuationMode: syncConfig.valuationMode,
                              assetName: effectiveAssetName,
                            })
                          }
                          disabled={syncConfigMutation.isPending}
                        >
                          {t("bonds.cpi.save")}
                        </Button>
                      </div>
                    </div>
                  </div>

                  {syncConfig.lastSyncedAt && (
                    <p className="text-muted-foreground text-xs">
                      {t("bonds.sync.last_synced", {
                        value: syncConfig.lastSyncedValue
                          ? formatPln(syncConfig.lastSyncedValue)
                          : "-",
                        date: syncConfig.lastSyncedAt,
                      })}
                    </p>
                  )}
                </CardContent>
              </Card>
            )}

            <CpiPanel suggestedMissing={overview?.missingLatestCpi} />
          </TabsContent>
        </Tabs>

        <BondFormDialog
          key={editingLot?.id ?? (dialogOpen ? "new-open" : "new-closed")}
          open={dialogOpen}
          onOpenChange={(open) => {
            setDialogOpen(open);
            if (!open) setEditingLot(null);
          }}
          editingLot={editingLot}
          isSubmitting={createMutation.isPending || updateMutation.isPending}
          onSubmit={handleSaveBond}
        />
      </PageContent>
    </Page>
  );
}
