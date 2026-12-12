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
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import {
  deleteTaxLoss,
  fetchStooqQuote,
  getPit38Report,
  getStooqOverview,
  listTaxAccounts,
  listTaxLosses,
  listWhtTreaties,
  syncNbpRates,
  updateStooqEnabled,
  updateTaxAccount,
  upsertTaxLoss,
  upsertWhtTreaty,
  type AccountWrapper,
  type Pit38Report,
} from "../adapters/pit38";
import { formatPln } from "../bonds/format";
import { CUSTOM_NAMESPACE } from "../i18n";

function exportPit38Csv(report: Pit38Report) {
  const lines: string[] = [
    "Section,Field,Value",
    `PIT-38,Tax Year,${report.taxYear}`,
    `PIT-38,Poz. 22 Revenue (PLN),${report.boxes.poz22RevenuePln}`,
    `PIT-38,Poz. 23 Costs (PLN),${report.boxes.poz23CostPln}`,
    `PIT-38,Poz. 26 Income (PLN),${report.boxes.poz26IncomePln}`,
    `PIT-38,Poz. 27 Loss (PLN),${report.boxes.poz27LossPln}`,
    `PIT-38,Poz. 28 Prior Loss Deduction (PLN),${report.boxes.poz28PriorLossDeductionPln}`,
    `PIT-38,Poz. 30 Taxable Base (PLN),${report.boxes.poz30TaxableBasePln}`,
    `PIT-38,Poz. 31 Capital Gains Tax 19% (PLN),${report.boxes.poz31CapitalGainsTaxPln}`,
    `PIT-38,Poz. 45 Foreign Div Tax 19% (PLN),${report.boxes.poz45ForeignDivTax19Pln}`,
    `PIT-38,Poz. 46 Foreign WHT Credit (PLN),${report.boxes.poz46ForeignWhtCreditPln}`,
    `PIT-38,Poz. 47 Foreign Div Top-Up (PLN),${report.boxes.poz47ForeignDivTopUpPln}`,
    `PIT-38,Total Tax Payable (PLN),${report.boxes.totalTaxDuePln}`,
    "",
    "FIFO Disposals,Account,Symbol,Country,Buy Date,Sell Date,Qty,Buy NBP,Sell NBP,Revenue PLN,Cost PLN,Gain/Loss PLN",
    ...report.disposals.map(
      (d) =>
        `FIFO,"${d.accountName}",${d.symbol},${d.countryCode},${d.buyDate},${d.sellDate},${d.quantity},${d.buyNbpRate} (${d.buyNbpTable}),${d.sellNbpRate} (${d.sellNbpTable}),${d.revenuePln},${d.costBasisPln},${d.gainLossPln}`,
    ),
    "",
    "Foreign Dividends,Account,Symbol,Country,Date,Gross PLN,Foreign WHT PLN,Treaty Cap %,PL 19% PLN,Credit PLN,Top-Up PLN,NBP Table",
    ...report.foreignDividends.map(
      (d) =>
        `DIV,"${d.accountName}",${d.symbol},${d.countryCode},${d.date},${d.grossPln},${d.foreignWhtPln},${d.treatyCapPct},${d.polishTax19Pln},${d.creditableWhtPln},${d.topUpTaxPln},${d.nbpTable}`,
    ),
  ];

  const blob = new Blob([lines.join("\n")], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = `pit38-${report.taxYear}.csv`;
  link.click();
  URL.revokeObjectURL(url);
}

export function Pit38Page() {
  const { t } = useTranslation(CUSTOM_NAMESPACE);
  const queryClient = useQueryClient();
  const currentYear = new Date().getUTCFullYear();

  const [taxYear, setTaxYear] = useState(currentYear);
  const [pit8cRevenue, setPit8cRevenue] = useState("");
  const [pit8cCost, setPit8cCost] = useState("");
  const [lossYear, setLossYear] = useState(String(currentYear - 1));
  const [lossAmount, setLossAmount] = useState("");
  const [lossUsed, setLossUsed] = useState("0.00");
  const [treatyCode, setTreatyCode] = useState("");
  const [treatyName, setTreatyName] = useState("");
  const [treatyCap, setTreatyCap] = useState("15.00");
  const [stooqSymbol, setStooqSymbol] = useState("CDR.WA");

  const reportQuery = useQuery({
    queryKey: ["custom", "pit38", taxYear],
    queryFn: () => getPit38Report(taxYear),
  });

  const accountsQuery = useQuery({
    queryKey: ["custom", "pit38", "accounts"],
    queryFn: listTaxAccounts,
  });

  const lossesQuery = useQuery({
    queryKey: ["custom", "pit38", "losses"],
    queryFn: listTaxLosses,
  });

  const treatiesQuery = useQuery({
    queryKey: ["custom", "pit38", "treaties"],
    queryFn: listWhtTreaties,
  });

  const stooqQuery = useQuery({
    queryKey: ["custom", "stooq"],
    queryFn: getStooqOverview,
  });

  const invalidateAll = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["custom", "pit38"] }),
      queryClient.invalidateQueries({ queryKey: ["custom", "stooq"] }),
    ]);
  };

  const syncNbpMutation = useMutation({
    mutationFn: () => syncNbpRates(taxYear),
    onSuccess: invalidateAll,
  });

  const updateAccountMutation = useMutation({
    mutationFn: updateTaxAccount,
    onSuccess: invalidateAll,
  });

  const upsertLossMutation = useMutation({
    mutationFn: upsertTaxLoss,
    onSuccess: async () => {
      setLossAmount("");
      setLossUsed("0.00");
      await invalidateAll();
    },
  });

  const deleteLossMutation = useMutation({
    mutationFn: deleteTaxLoss,
    onSuccess: invalidateAll,
  });

  const upsertTreatyMutation = useMutation({
    mutationFn: upsertWhtTreaty,
    onSuccess: async () => {
      setTreatyCode("");
      setTreatyName("");
      await invalidateAll();
    },
  });

  const stooqToggleMutation = useMutation({
    mutationFn: updateStooqEnabled,
    onSuccess: invalidateAll,
  });

  const stooqFetchMutation = useMutation({
    mutationFn: fetchStooqQuote,
    onSuccess: invalidateAll,
  });

  const handleSaveLoss = (event: FormEvent) => {
    event.preventDefault();
    const y = Number.parseInt(lossYear, 10);
    if (!Number.isInteger(y) || !lossAmount.trim()) return;
    upsertLossMutation.mutate({
      taxYear: y,
      originalLossPln: lossAmount.trim(),
      usedAmountPln: lossUsed.trim() || "0.00",
    });
  };

  const handleSaveTreaty = (event: FormEvent) => {
    event.preventDefault();
    if (!treatyCode.trim() || !treatyName.trim()) return;
    upsertTreatyMutation.mutate({
      countryCode: treatyCode.trim().toUpperCase(),
      countryName: treatyName.trim(),
      treatyCapPct: treatyCap.trim() || "15.00",
    });
  };

  const report = reportQuery.data;
  const pit8cRevNum = Number.parseFloat(pit8cRevenue);
  const pit8cCostNum = Number.parseFloat(pit8cCost);
  const revDelta =
    report && Number.isFinite(pit8cRevNum)
      ? Number(report.boxes.poz22RevenuePln) - pit8cRevNum
      : null;
  const costDelta =
    report && Number.isFinite(pit8cCostNum)
      ? Number(report.boxes.poz23CostPln) - pit8cCostNum
      : null;

  const yearOptions = [
    currentYear - 3,
    currentYear - 2,
    currentYear - 1,
    currentYear,
    currentYear + 1,
  ];

  return (
    <Page>
      <PageHeader
        heading={t("pit38.title")}
        text={t("pit38.subtitle")}
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label={t("pit38.year_label")}
              value={taxYear}
              onChange={(e) => setTaxYear(Number(e.target.value))}
              className="border-input bg-background h-9 rounded-md border px-3 font-mono text-sm"
            >
              {yearOptions.map((y) => (
                <option key={y} value={y}>
                  {y}
                </option>
              ))}
            </select>
            <Button
              variant="outline"
              size="sm"
              onClick={() => syncNbpMutation.mutate()}
              disabled={syncNbpMutation.isPending}
            >
              <Icons.RefreshCw
                className={`me-2 size-4 ${syncNbpMutation.isPending ? "animate-spin" : ""}`}
              />
              {t("pit38.sync_nbp")}
            </Button>
            {report && (
              <Button variant="secondary" size="sm" onClick={() => exportPit38Csv(report)}>
                <Icons.Download className="me-2 size-4" />
                {t("pit38.export_csv")}
              </Button>
            )}
          </div>
        }
      />

      <PageContent className="space-y-6">
        {reportQuery.isError && (
          <Alert variant="destructive">
            <Icons.AlertCircle className="size-4" />
            <AlertTitle>{t("pit38.error_title")}</AlertTitle>
            <AlertDescription>{reportQuery.error.message}</AlertDescription>
          </Alert>
        )}

        {report && report.missingNbpRates.length > 0 && (
          <Alert>
            <Icons.AlertTriangle className="size-4" />
            <AlertTitle>{t("pit38.missing_nbp_title")}</AlertTitle>
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>{t("pit38.missing_nbp_body", { count: report.missingNbpRates.length })}</span>
              <Button
                size="sm"
                variant="outline"
                onClick={() => syncNbpMutation.mutate()}
                disabled={syncNbpMutation.isPending}
              >
                {t("pit38.sync_nbp")}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        {report && (
          <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("pit38.kpi.total_tax")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPln(report.boxes.totalTaxDuePln)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  Poz. 31 (19%):{" "}
                  <span className="font-mono">
                    {formatPln(report.boxes.poz31CapitalGainsTaxPln)}
                  </span>
                </div>
                <div>
                  Poz. 47 (Div):{" "}
                  <span className="font-mono">
                    {formatPln(report.boxes.poz47ForeignDivTopUpPln)}
                  </span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("pit38.kpi.capital_income")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {Number(report.boxes.poz27LossPln) > 0
                    ? `-${formatPln(report.boxes.poz27LossPln)}`
                    : formatPln(report.boxes.poz26IncomePln)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  Poz. 22 / 23:{" "}
                  <span className="font-mono">
                    {formatPln(report.boxes.poz22RevenuePln)} /{" "}
                    {formatPln(report.boxes.poz23CostPln)}
                  </span>
                </div>
                <div>
                  Poz. 28 (5y loss):{" "}
                  <span className="font-mono">
                    -{formatPln(report.boxes.poz28PriorLossDeductionPln)}
                  </span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("pit38.kpi.net_liquidation")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {formatPln(report.netLiquidation.netLiquidationValuePln)}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  {t("pit38.kpi.gross_total")}:{" "}
                  <span className="font-mono">
                    {formatPln(report.netLiquidation.grossPortfolioPln)}
                  </span>
                </div>
                <div>
                  {t("pit38.kpi.est_belka")}:{" "}
                  <span className="font-mono">
                    -{formatPln(report.netLiquidation.estimatedTaxableBelkaPln)}
                  </span>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="pb-2">
                <CardDescription>{t("pit38.kpi.excluded")}</CardDescription>
                <CardTitle className="font-mono text-2xl">
                  {report.excludedRetirementActivitiesCount + report.excludedPolishDividendsCount}
                </CardTitle>
              </CardHeader>
              <CardContent className="text-muted-foreground space-y-1 text-xs">
                <div>
                  IKE/IKZE/PPK:{" "}
                  <span className="font-mono">{report.excludedRetirementActivitiesCount}</span>
                </div>
                <div>
                  PL 19% div/int:{" "}
                  <span className="font-mono">{report.excludedPolishDividendsCount}</span>
                </div>
              </CardContent>
            </Card>
          </div>
        )}

        <Tabs defaultValue="summary" className="space-y-4">
          <TabsList className="flex flex-wrap">
            <TabsTrigger value="summary">{t("pit38.tabs.summary")}</TabsTrigger>
            <TabsTrigger value="dividends">{t("pit38.tabs.dividends")}</TabsTrigger>
            <TabsTrigger value="fifo">{t("pit38.tabs.fifo")}</TabsTrigger>
            <TabsTrigger value="losses">{t("pit38.tabs.losses")}</TabsTrigger>
            <TabsTrigger value="wrappers">{t("pit38.tabs.wrappers")}</TabsTrigger>
            <TabsTrigger value="tlh">{t("pit38.tabs.tlh")}</TabsTrigger>
          </TabsList>

          {/* 1. PIT-38 Form Boxes + PIT/ZG + PIT-8C Cross-Check */}
          <TabsContent value="summary" className="space-y-6">
            {report && (
              <>
                <Card>
                  <CardHeader>
                    <CardTitle>{t("pit38.boxes.title", { year: report.taxYear })}</CardTitle>
                    <CardDescription>{t("pit38.boxes.description")}</CardDescription>
                  </CardHeader>
                  <CardContent>
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{t("pit38.boxes.box")}</TableHead>
                          <TableHead>{t("pit38.boxes.label")}</TableHead>
                          <TableHead className="text-end">{t("pit38.boxes.value")}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {[
                          ["Poz. 22", t("pit38.boxes.poz22"), report.boxes.poz22RevenuePln],
                          ["Poz. 23", t("pit38.boxes.poz23"), report.boxes.poz23CostPln],
                          ["Poz. 26", t("pit38.boxes.poz26"), report.boxes.poz26IncomePln],
                          ["Poz. 27", t("pit38.boxes.poz27"), report.boxes.poz27LossPln],
                          [
                            "Poz. 28",
                            t("pit38.boxes.poz28"),
                            report.boxes.poz28PriorLossDeductionPln,
                          ],
                          ["Poz. 30", t("pit38.boxes.poz30"), report.boxes.poz30TaxableBasePln],
                          ["Poz. 31", t("pit38.boxes.poz31"), report.boxes.poz31CapitalGainsTaxPln],
                          ["Poz. 45", t("pit38.boxes.poz45"), report.boxes.poz45ForeignDivTax19Pln],
                          [
                            "Poz. 46",
                            t("pit38.boxes.poz46"),
                            report.boxes.poz46ForeignWhtCreditPln,
                          ],
                          ["Poz. 47", t("pit38.boxes.poz47"), report.boxes.poz47ForeignDivTopUpPln],
                        ].map(([box, label, val]) => (
                          <TableRow key={box}>
                            <TableCell className="font-mono font-semibold">{box}</TableCell>
                            <TableCell>{label}</TableCell>
                            <TableCell className="text-end font-mono font-semibold">
                              {formatPln(val)}
                            </TableCell>
                          </TableRow>
                        ))}
                      </TableBody>
                    </Table>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{t("pit38.pitzg.title")}</CardTitle>
                    <CardDescription>{t("pit38.pitzg.description")}</CardDescription>
                  </CardHeader>
                  <CardContent>
                    {report.pitZg.length === 0 ? (
                      <p className="text-muted-foreground py-4 text-center text-sm">
                        {t("pit38.pitzg.empty")}
                      </p>
                    ) : (
                      <Table>
                        <TableHeader>
                          <TableRow>
                            <TableHead>{t("pit38.pitzg.country")}</TableHead>
                            <TableHead className="text-end">{t("pit38.pitzg.rev")}</TableHead>
                            <TableHead className="text-end">{t("pit38.pitzg.cost")}</TableHead>
                            <TableHead className="text-end">{t("pit38.pitzg.income")}</TableHead>
                            <TableHead className="text-end">{t("pit38.pitzg.div_gross")}</TableHead>
                            <TableHead className="text-end">{t("pit38.pitzg.div_topup")}</TableHead>
                          </TableRow>
                        </TableHeader>
                        <TableBody>
                          {report.pitZg.map((row) => (
                            <TableRow key={row.countryCode}>
                              <TableCell className="font-medium">
                                <Badge variant="outline" className="me-2">
                                  {row.countryCode}
                                </Badge>
                                {row.countryName}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(row.capitalRevenuePln)}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(row.capitalCostPln)}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(row.capitalIncomePln)}
                              </TableCell>
                              <TableCell className="text-end font-mono">
                                {formatPln(row.foreignDividendGrossPln)}
                              </TableCell>
                              <TableCell className="text-end font-mono font-semibold">
                                {formatPln(row.foreignDividendTopUpPln)}
                              </TableCell>
                            </TableRow>
                          ))}
                        </TableBody>
                      </Table>
                    )}
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{t("pit38.pit8c.title")}</CardTitle>
                    <CardDescription>{t("pit38.pit8c.description")}</CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-4">
                    <div className="grid gap-4 sm:grid-cols-2">
                      <div className="space-y-1.5">
                        <Label htmlFor="pit8c-rev">{t("pit38.pit8c.rev_input")}</Label>
                        <Input
                          id="pit8c-rev"
                          type="number"
                          step="0.01"
                          value={pit8cRevenue}
                          onChange={(e) => setPit8cRevenue(e.target.value)}
                          placeholder="0.00"
                        />
                        {revDelta !== null && (
                          <p className="font-mono text-xs">
                            Δ:{" "}
                            <span
                              className={
                                Math.abs(revDelta) <= 0.05 ? "text-success" : "text-destructive"
                              }
                            >
                              {formatPln(revDelta)}
                            </span>
                          </p>
                        )}
                      </div>
                      <div className="space-y-1.5">
                        <Label htmlFor="pit8c-cost">{t("pit38.pit8c.cost_input")}</Label>
                        <Input
                          id="pit8c-cost"
                          type="number"
                          step="0.01"
                          value={pit8cCost}
                          onChange={(e) => setPit8cCost(e.target.value)}
                          placeholder="0.00"
                        />
                        {costDelta !== null && (
                          <p className="font-mono text-xs">
                            Δ:{" "}
                            <span
                              className={
                                Math.abs(costDelta) <= 0.05 ? "text-success" : "text-destructive"
                              }
                            >
                              {formatPln(costDelta)}
                            </span>
                          </p>
                        )}
                      </div>
                    </div>
                  </CardContent>
                </Card>
              </>
            )}
          </TabsContent>

          {/* 2. Foreign Dividends & UPO Treaties */}
          <TabsContent value="dividends" className="space-y-6">
            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.dividends.title")}</CardTitle>
                <CardDescription>{t("pit38.dividends.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                {(report?.foreignDividends ?? []).length === 0 ? (
                  <p className="text-muted-foreground py-6 text-center text-sm">
                    {t("pit38.dividends.empty")}
                  </p>
                ) : (
                  <div className="overflow-x-auto">
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{t("pit38.dividends.date")}</TableHead>
                          <TableHead>{t("pit38.dividends.symbol")}</TableHead>
                          <TableHead>NBP D-1</TableHead>
                          <TableHead className="text-end">
                            {t("pit38.dividends.gross_pln")}
                          </TableHead>
                          <TableHead className="text-end">{t("pit38.dividends.wht_pln")}</TableHead>
                          <TableHead className="text-end">UPO</TableHead>
                          <TableHead className="text-end">{t("pit38.dividends.top_up")}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {(report?.foreignDividends ?? []).map((div, idx) => (
                          <TableRow key={`${div.symbol}-${div.date}-${idx}`}>
                            <TableCell className="font-mono text-xs">{div.date}</TableCell>
                            <TableCell className="font-mono font-medium">
                              {div.symbol}{" "}
                              <Badge variant="outline" className="ms-1">
                                {div.countryCode}
                              </Badge>
                            </TableCell>
                            <TableCell className="text-muted-foreground font-mono text-xs">
                              {div.nbpRate} ({div.nbpTable})
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(div.grossPln)}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(div.foreignWhtPln)}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {div.treatyCapPct}%
                            </TableCell>
                            <TableCell className="text-end font-mono font-semibold">
                              {formatPln(div.topUpTaxPln)}
                            </TableCell>
                          </TableRow>
                        ))}
                      </TableBody>
                    </Table>
                  </div>
                )}
              </CardContent>
            </Card>

            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.treaties.title")}</CardTitle>
                <CardDescription>{t("pit38.treaties.description")}</CardDescription>
              </CardHeader>
              <CardContent className="space-y-4">
                <form
                  onSubmit={handleSaveTreaty}
                  className="grid gap-3 sm:grid-cols-4 sm:items-end"
                >
                  <div className="space-y-1">
                    <Label htmlFor="treaty-code">{t("pit38.treaties.code")}</Label>
                    <Input
                      id="treaty-code"
                      maxLength={2}
                      value={treatyCode}
                      onChange={(e) => setTreatyCode(e.target.value.toUpperCase())}
                      placeholder="US"
                      required
                    />
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor="treaty-name">{t("pit38.treaties.name")}</Label>
                    <Input
                      id="treaty-name"
                      value={treatyName}
                      onChange={(e) => setTreatyName(e.target.value)}
                      placeholder="United States"
                      required
                    />
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor="treaty-cap">{t("pit38.treaties.cap")}</Label>
                    <Input
                      id="treaty-cap"
                      type="number"
                      step="0.01"
                      min="0"
                      max="19"
                      value={treatyCap}
                      onChange={(e) => setTreatyCap(e.target.value)}
                      required
                    />
                  </div>
                  <Button type="submit" disabled={upsertTreatyMutation.isPending}>
                    {t("bonds.cpi.save")}
                  </Button>
                </form>

                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t("pit38.treaties.code")}</TableHead>
                      <TableHead>{t("pit38.treaties.name")}</TableHead>
                      <TableHead className="text-end">{t("pit38.treaties.cap")}</TableHead>
                      <TableHead>{t("bonds.form.notes")}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(treatiesQuery.data ?? []).map((tr) => (
                      <TableRow key={tr.countryCode}>
                        <TableCell className="font-mono font-semibold">{tr.countryCode}</TableCell>
                        <TableCell>{tr.countryName}</TableCell>
                        <TableCell className="text-end font-mono">{tr.treatyCapPct}%</TableCell>
                        <TableCell className="text-muted-foreground text-xs">
                          {tr.notes || "—"}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </CardContent>
            </Card>
          </TabsContent>

          {/* 3. FIFO Audit Table */}
          <TabsContent value="fifo">
            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.fifo.title")}</CardTitle>
                <CardDescription>{t("pit38.fifo.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                {(report?.disposals ?? []).length === 0 ? (
                  <p className="text-muted-foreground py-6 text-center text-sm">
                    {t("pit38.fifo.empty")}
                  </p>
                ) : (
                  <div className="overflow-x-auto">
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{t("pit38.dividends.symbol")}</TableHead>
                          <TableHead>{t("pit38.fifo.buy_sell")}</TableHead>
                          <TableHead className="text-end">{t("pit38.fifo.qty")}</TableHead>
                          <TableHead>{t("pit38.fifo.nbp_tables")}</TableHead>
                          <TableHead className="text-end">{t("pit38.pitzg.rev")}</TableHead>
                          <TableHead className="text-end">{t("pit38.pitzg.cost")}</TableHead>
                          <TableHead className="text-end">{t("pit38.pitzg.income")}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {(report?.disposals ?? []).map((row, idx) => (
                          <TableRow key={`${row.symbol}-${row.sellDate}-${idx}`}>
                            <TableCell className="font-mono font-medium">
                              {row.symbol}
                              <div className="text-muted-foreground text-xs">{row.accountName}</div>
                            </TableCell>
                            <TableCell className="font-mono text-xs">
                              {row.buyDate} → {row.sellDate}
                            </TableCell>
                            <TableCell className="text-end font-mono">{row.quantity}</TableCell>
                            <TableCell className="text-muted-foreground font-mono text-xs">
                              <div>
                                B: {row.buyNbpRate} ({row.buyNbpTable})
                              </div>
                              <div>
                                S: {row.sellNbpRate} ({row.sellNbpTable})
                              </div>
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(row.revenuePln)}
                            </TableCell>
                            <TableCell className="text-end font-mono">
                              {formatPln(row.costBasisPln)}
                            </TableCell>
                            <TableCell className="text-end font-mono font-semibold">
                              {formatPln(row.gainLossPln)}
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

          {/* 4. 5-Year Capital Loss Carryforward */}
          <TabsContent value="losses">
            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.losses.title")}</CardTitle>
                <CardDescription>{t("pit38.losses.description")}</CardDescription>
              </CardHeader>
              <CardContent className="space-y-4">
                <form onSubmit={handleSaveLoss} className="grid gap-3 sm:grid-cols-4 sm:items-end">
                  <div className="space-y-1">
                    <Label htmlFor="loss-year">{t("pit38.losses.year")}</Label>
                    <Input
                      id="loss-year"
                      type="number"
                      min={2000}
                      max={2100}
                      value={lossYear}
                      onChange={(e) => setLossYear(e.target.value)}
                      required
                    />
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor="loss-orig">{t("pit38.losses.original")}</Label>
                    <Input
                      id="loss-orig"
                      type="number"
                      step="0.01"
                      min="0"
                      value={lossAmount}
                      onChange={(e) => setLossAmount(e.target.value)}
                      placeholder="1500.00"
                      required
                    />
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor="loss-used">{t("pit38.losses.used")}</Label>
                    <Input
                      id="loss-used"
                      type="number"
                      step="0.01"
                      min="0"
                      value={lossUsed}
                      onChange={(e) => setLossUsed(e.target.value)}
                    />
                  </div>
                  <Button type="submit" disabled={upsertLossMutation.isPending}>
                    {t("bonds.cpi.save")}
                  </Button>
                </form>

                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t("pit38.losses.year")}</TableHead>
                      <TableHead className="text-end">{t("pit38.losses.original")}</TableHead>
                      <TableHead className="text-end">{t("pit38.losses.used")}</TableHead>
                      <TableHead className="text-end">{t("pit38.losses.remaining")}</TableHead>
                      <TableHead className="text-end">{t("bonds.table.actions")}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(lossesQuery.data ?? []).map((row) => (
                      <TableRow key={row.taxYear}>
                        <TableCell className="font-mono font-semibold">{row.taxYear}</TableCell>
                        <TableCell className="text-end font-mono">
                          {formatPln(row.originalLossPln)}
                        </TableCell>
                        <TableCell className="text-end font-mono">
                          {formatPln(row.usedAmountPln)}
                        </TableCell>
                        <TableCell className="text-end font-mono font-semibold">
                          {formatPln(row.remainingPln)}
                        </TableCell>
                        <TableCell className="text-end">
                          <Button
                            variant="ghost"
                            size="sm"
                            onClick={() => deleteLossMutation.mutate(row.taxYear)}
                          >
                            <Icons.Trash className="size-4" />
                          </Button>
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </CardContent>
            </Card>
          </TabsContent>

          {/* 5. IKE / IKZE / PPK Wrappers, Limits, Wealth Buckets & Stooq GPW */}
          <TabsContent value="wrappers" className="space-y-6">
            {report && (
              <div className="grid gap-4 md:grid-cols-2">
                <Card>
                  <CardHeader>
                    <CardTitle>{t("pit38.retirement.title", { year: report.taxYear })}</CardTitle>
                    <CardDescription>{t("pit38.retirement.description")}</CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-3 text-sm">
                    <div className="flex justify-between">
                      <span>IKE ({formatPln(report.retirementLimits.ikeLimitPln)})</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.retirementLimits.ikeContributedPln)} /{" "}
                        {t("pit38.retirement.remaining")}{" "}
                        {formatPln(report.retirementLimits.ikeRemainingPln)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span>
                        IKZE Etat ({formatPln(report.retirementLimits.ikzeStandardLimitPln)})
                      </span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.retirementLimits.ikzeContributedPln)} /{" "}
                        {formatPln(report.retirementLimits.ikzeRemainingStandardPln)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span>IKZE JDG ({formatPln(report.retirementLimits.ikzeJdgLimitPln)})</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.retirementLimits.ikzeRemainingJdgPln)}
                      </span>
                    </div>
                    <div className="border-t pt-2 text-xs">
                      <div className="text-muted-foreground mb-1">
                        {t("pit38.retirement.ikze_refund")}
                      </div>
                      <div className="flex flex-wrap gap-2 font-mono">
                        <Badge variant="outline">
                          12%: {formatPln(report.retirementLimits.ikzeRefund12PctPln)}
                        </Badge>
                        <Badge variant="outline">
                          19%: {formatPln(report.retirementLimits.ikzeRefund19PctPln)}
                        </Badge>
                        <Badge variant="default">
                          32%: {formatPln(report.retirementLimits.ikzeRefund32PctPln)}
                        </Badge>
                      </div>
                    </div>
                  </CardContent>
                </Card>

                <Card>
                  <CardHeader>
                    <CardTitle>{t("pit38.buckets.title")}</CardTitle>
                    <CardDescription>{t("pit38.buckets.description")}</CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-2 text-sm">
                    <div className="flex justify-between">
                      <span>{t("pit38.buckets.liquid")}</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.wealthBuckets.liquidTaxablePln)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span>{t("pit38.buckets.bonds")}</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.wealthBuckets.treasuryBondsNetPln)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span>{t("pit38.buckets.ike_ikze")}</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.wealthBuckets.ikeIkzeOipePln)}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span>{t("pit38.buckets.ppk")}</span>
                      <span className="font-mono font-semibold">
                        {formatPln(report.wealthBuckets.ppkPln)}
                      </span>
                    </div>
                    <div className="flex justify-between border-t pt-2 font-semibold">
                      <span>{t("pit38.buckets.total")}</span>
                      <span className="font-mono">{formatPln(report.wealthBuckets.totalPln)}</span>
                    </div>
                  </CardContent>
                </Card>
              </div>
            )}

            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.accounts.title")}</CardTitle>
                <CardDescription>{t("pit38.accounts.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>{t("pit38.accounts.name")}</TableHead>
                      <TableHead>{t("pit38.accounts.currency")}</TableHead>
                      <TableHead>{t("pit38.accounts.wrapper")}</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {(accountsQuery.data ?? []).map((acc) => (
                      <TableRow key={acc.accountId}>
                        <TableCell className="font-medium">{acc.accountName}</TableCell>
                        <TableCell className="font-mono">{acc.accountCurrency}</TableCell>
                        <TableCell>
                          <select
                            value={acc.taxWrapper}
                            onChange={(e) =>
                              updateAccountMutation.mutate({
                                accountId: acc.accountId,
                                taxWrapper: e.target.value as AccountWrapper,
                              })
                            }
                            className="border-input bg-background h-9 rounded-md border px-2 text-sm"
                          >
                            <option value="TAXABLE">TAXABLE (PIT-38)</option>
                            <option value="IKE">IKE (0% PIT-38)</option>
                            <option value="IKZE">IKZE (0% PIT-38 + Deduction)</option>
                            <option value="OIPE">OIPE (0% PIT-38)</option>
                            <option value="PPK">PPK (Retirement Pillar)</option>
                          </select>
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </CardContent>
            </Card>

            {stooqQuery.data && (
              <Card>
                <CardHeader>
                  <CardTitle>{t("pit38.stooq.title")}</CardTitle>
                  <CardDescription>{t("pit38.stooq.description")}</CardDescription>
                </CardHeader>
                <CardContent className="space-y-4">
                  <div className="flex items-center gap-3">
                    <Switch
                      id="stooq-enabled"
                      checked={stooqQuery.data.config.enabled}
                      onCheckedChange={(checked) => stooqToggleMutation.mutate(checked)}
                    />
                    <Label htmlFor="stooq-enabled">{t("pit38.stooq.enable_label")}</Label>
                  </div>

                  {stooqQuery.data.config.enabled && (
                    <div className="flex flex-wrap items-end gap-2">
                      <div className="space-y-1">
                        <Label htmlFor="stooq-symbol">{t("pit38.stooq.symbol_label")}</Label>
                        <Input
                          id="stooq-symbol"
                          value={stooqSymbol}
                          onChange={(e) => setStooqSymbol(e.target.value.toUpperCase())}
                          placeholder="CDR.WA"
                          className="w-44 font-mono"
                        />
                      </div>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => stooqFetchMutation.mutate(stooqSymbol)}
                        disabled={stooqFetchMutation.isPending}
                      >
                        {t("pit38.stooq.fetch_button")}
                      </Button>
                    </div>
                  )}

                  {stooqQuery.data.quotes.length > 0 && (
                    <div className="flex flex-wrap gap-2 font-mono text-xs">
                      {stooqQuery.data.quotes.map((q) => (
                        <Badge key={q.symbol} variant="outline">
                          {q.symbol}: {q.closePrice} {q.currency} ({q.quoteDate})
                        </Badge>
                      ))}
                    </div>
                  )}
                </CardContent>
              </Card>
            )}
          </TabsContent>

          {/* 6. Q4 Tax-Loss Harvesting */}
          <TabsContent value="tlh">
            <Card>
              <CardHeader>
                <CardTitle>{t("pit38.tlh.title")}</CardTitle>
                <CardDescription>{t("pit38.tlh.description")}</CardDescription>
              </CardHeader>
              <CardContent>
                {(report?.tlhCandidates ?? []).length === 0 ? (
                  <p className="text-muted-foreground py-6 text-center text-sm">
                    {t("pit38.tlh.empty")}
                  </p>
                ) : (
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>{t("pit38.dividends.symbol")}</TableHead>
                        <TableHead className="text-end">{t("pit38.fifo.qty")}</TableHead>
                        <TableHead className="text-end">{t("pit38.tlh.cost_pln")}</TableHead>
                        <TableHead className="text-end">{t("pit38.tlh.mv_pln")}</TableHead>
                        <TableHead className="text-end">{t("pit38.tlh.loss_pln")}</TableHead>
                        <TableHead className="text-end">{t("pit38.tlh.saving_pln")}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {(report?.tlhCandidates ?? []).map((c) => (
                        <TableRow key={`${c.accountId}-${c.symbol}`}>
                          <TableCell className="font-mono font-medium">
                            {c.symbol}
                            <div className="text-muted-foreground text-xs">{c.accountName}</div>
                          </TableCell>
                          <TableCell className="text-end font-mono">{c.openQuantity}</TableCell>
                          <TableCell className="text-end font-mono">
                            {formatPln(c.fifoCostBasisPln)}
                          </TableCell>
                          <TableCell className="text-end font-mono">
                            {formatPln(c.currentMarketValuePln)}
                          </TableCell>
                          <TableCell className="text-destructive text-end font-mono font-semibold">
                            -{formatPln(c.unrealizedLossPln)}
                          </TableCell>
                          <TableCell className="text-success text-end font-mono font-semibold">
                            {formatPln(c.potentialBelkaSavingPln)}
                          </TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                )}
              </CardContent>
            </Card>
          </TabsContent>
        </Tabs>
      </PageContent>
    </Page>
  );
}
