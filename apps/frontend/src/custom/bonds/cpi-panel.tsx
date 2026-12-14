import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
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
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@wealthfolio/ui";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import {
  deleteCpiRate,
  fetchGusCpiRates,
  listCpiRates,
  upsertCpiRate,
  type MissingCpiNotice,
} from "../adapters/bonds";
import { CUSTOM_NAMESPACE } from "../i18n";
import { formatPct, formatYearMonth } from "./format";

interface CpiPanelProps {
  suggestedMissing?: MissingCpiNotice | null;
}

export function CpiPanel({ suggestedMissing }: CpiPanelProps) {
  const { t } = useTranslation(CUSTOM_NAMESPACE);
  const queryClient = useQueryClient();

  const [year, setYear] = useState(String(suggestedMissing?.year ?? new Date().getUTCFullYear()));
  const [month, setMonth] = useState(
    String(suggestedMissing?.month ?? new Date().getUTCMonth() + 1),
  );
  const [cpiYoyPct, setCpiYoyPct] = useState("");
  const [source, setSource] = useState("GUS");

  const cpiQuery = useQuery({
    queryKey: ["custom", "cpi"],
    queryFn: listCpiRates,
  });

  const invalidate = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["custom", "cpi"] }),
      queryClient.invalidateQueries({ queryKey: ["custom", "bonds"] }),
    ]);
  };

  const upsertMutation = useMutation({
    mutationFn: upsertCpiRate,
    onSuccess: async () => {
      setCpiYoyPct("");
      await invalidate();
    },
  });

  const deleteMutation = useMutation({
    mutationFn: ({ y, m }: { y: number; m: number }) => deleteCpiRate(y, m),
    onSuccess: invalidate,
  });

  const fetchGusMutation = useMutation({
    mutationFn: () => fetchGusCpiRates({ overwrite: false }),
    onSuccess: invalidate,
  });

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const parsedYear = Number.parseInt(year, 10);
    const parsedMonth = Number.parseInt(month, 10);
    if (!Number.isInteger(parsedYear) || !Number.isInteger(parsedMonth) || !cpiYoyPct.trim()) {
      return;
    }
    upsertMutation.mutate({
      year: parsedYear,
      month: parsedMonth,
      cpiYoyPct: cpiYoyPct.trim(),
      source: source.trim() || "GUS",
    });
  };

  return (
    <Card>
      <CardHeader className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
        <div>
          <CardTitle>{t("bonds.cpi.title")}</CardTitle>
          <CardDescription>{t("bonds.cpi.description")}</CardDescription>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => fetchGusMutation.mutate()}
          disabled={fetchGusMutation.isPending}
        >
          <Icons.Refresh className="me-2 size-4" />
          {fetchGusMutation.isPending ? t("bonds.cpi.fetching_gus") : t("bonds.cpi.fetch_gus")}
        </Button>
      </CardHeader>
      <CardContent className="space-y-4">
        <form onSubmit={handleSubmit} className="grid gap-3 sm:grid-cols-5 sm:items-end">
          <div className="space-y-1">
            <Label htmlFor="cpi-year">{t("bonds.cpi.year")}</Label>
            <Input
              id="cpi-year"
              type="number"
              min={2000}
              max={2100}
              value={year}
              onChange={(e) => setYear(e.target.value)}
              required
            />
          </div>
          <div className="space-y-1">
            <Label htmlFor="cpi-month">{t("bonds.cpi.month")}</Label>
            <Input
              id="cpi-month"
              type="number"
              min={1}
              max={12}
              value={month}
              onChange={(e) => setMonth(e.target.value)}
              required
            />
          </div>
          <div className="space-y-1">
            <Label htmlFor="cpi-rate">{t("bonds.cpi.rate_yoy")}</Label>
            <Input
              id="cpi-rate"
              type="number"
              step="0.1"
              value={cpiYoyPct}
              onChange={(e) => setCpiYoyPct(e.target.value)}
              placeholder="2.6"
              required
            />
          </div>
          <div className="space-y-1">
            <Label htmlFor="cpi-source">{t("bonds.cpi.source")}</Label>
            <Input
              id="cpi-source"
              value={source}
              onChange={(e) => setSource(e.target.value)}
              placeholder="GUS"
            />
          </div>
          <Button type="submit" disabled={upsertMutation.isPending}>
            {t("bonds.cpi.save")}
          </Button>
        </form>

        {upsertMutation.isError && (
          <p className="text-destructive text-sm">{upsertMutation.error.message}</p>
        )}
        {fetchGusMutation.isError && (
          <p className="text-destructive text-sm">{fetchGusMutation.error.message}</p>
        )}
        {fetchGusMutation.isSuccess && (
          <p className="text-muted-foreground text-sm">
            {t("bonds.cpi.fetch_gus_success", {
              inserted: fetchGusMutation.data.insertedCount,
              updated: fetchGusMutation.data.updatedCount,
              skipped: fetchGusMutation.data.skippedManualCount,
              latest: fetchGusMutation.data.latestPeriod ?? "—",
            })}
          </p>
        )}

        <div className="max-h-80 overflow-y-auto rounded-md border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{t("bonds.cpi.period")}</TableHead>
                <TableHead className="text-end">{t("bonds.cpi.rate_yoy")}</TableHead>
                <TableHead>{t("bonds.cpi.source")}</TableHead>
                <TableHead className="text-end">{t("bonds.table.actions")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {(cpiQuery.data ?? []).map((row) => (
                <TableRow key={`${row.year}-${row.month}`}>
                  <TableCell className="font-mono font-medium">
                    {formatYearMonth(row.year, row.month)}
                  </TableCell>
                  <TableCell className="text-end font-mono">{formatPct(row.cpiYoyPct)}</TableCell>
                  <TableCell>
                    <Badge variant="outline">{row.source}</Badge>
                  </TableCell>
                  <TableCell className="text-end">
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => deleteMutation.mutate({ y: row.year, m: row.month })}
                      disabled={deleteMutation.isPending}
                      aria-label={`Delete ${formatYearMonth(row.year, row.month)}`}
                    >
                      <Icons.Trash className="size-4" />
                    </Button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      </CardContent>
    </Card>
  );
}
