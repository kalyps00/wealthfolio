import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
} from "@wealthfolio/ui";
import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";

import type { BondLot, BondType, TaxWrapper, UpsertBondInput } from "../adapters/bonds";
import { CUSTOM_NAMESPACE } from "../i18n";
import { formatPln, todayIsoDate } from "./format";

interface BondFormDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  editingLot?: BondLot | null;
  isSubmitting: boolean;
  onSubmit: (input: UpsertBondInput) => void;
}

const DEFAULT_FEES: Record<BondType, string> = {
  EDO: "3.00",
  COI: "2.00",
  TOS: "1.00",
};

const DEFAULT_MARGINS: Record<BondType, string> = {
  EDO: "2.00",
  COI: "1.50",
  TOS: "0.00",
};

const DEFAULT_FIRST_YEAR_RATES: Record<BondType, string> = {
  EDO: "6.55",
  COI: "6.30",
  TOS: "5.95",
};

export function BondFormDialog({
  open,
  onOpenChange,
  editingLot,
  isSubmitting,
  onSubmit,
}: BondFormDialogProps) {
  const { t } = useTranslation(CUSTOM_NAMESPACE);

  const [bondType, setBondType] = useState<BondType>(editingLot?.bondType ?? "EDO");
  const [series, setSeries] = useState(editingLot?.series ?? "EDO");
  const [purchaseDate, setPurchaseDate] = useState(editingLot?.purchaseDate ?? todayIsoDate());
  const [quantity, setQuantity] = useState(String(editingLot?.quantity ?? 10));
  const [purchasePricePerBond, setPurchasePricePerBond] = useState(
    editingLot?.purchasePricePerBond ?? "100.00",
  );
  const [firstYearRatePct, setFirstYearRatePct] = useState(
    editingLot?.firstYearRatePct ?? DEFAULT_FIRST_YEAR_RATES.EDO,
  );
  const [marginPct, setMarginPct] = useState(editingLot?.marginPct ?? DEFAULT_MARGINS.EDO);
  const [earlyRedemptionFeePerBond, setEarlyRedemptionFeePerBond] = useState(
    editingLot?.earlyRedemptionFeePerBond ?? DEFAULT_FEES.EDO,
  );
  const [taxWrapper, setTaxWrapper] = useState<TaxWrapper>(editingLot?.taxWrapper ?? "STANDARD");
  const [notes, setNotes] = useState(editingLot?.notes ?? "");
  const [validationError, setValidationError] = useState<string | null>(null);

  const parsedQty = Number.parseInt(quantity, 10);
  const parsedPrice = Number.parseFloat(purchasePricePerBond);
  const previewNominal = Number.isFinite(parsedQty) && parsedQty > 0 ? parsedQty * 100 : 0;
  const previewCost =
    Number.isFinite(parsedQty) && parsedQty > 0 && Number.isFinite(parsedPrice)
      ? parsedQty * parsedPrice
      : 0;

  const handleTypeChange = (nextType: BondType) => {
    setBondType(nextType);
    if (!editingLot) {
      setEarlyRedemptionFeePerBond(DEFAULT_FEES[nextType]);
      setMarginPct(DEFAULT_MARGINS[nextType]);
      setFirstYearRatePct(DEFAULT_FIRST_YEAR_RATES[nextType]);
      if (["EDO", "COI", "TOS"].includes(series.trim().toUpperCase())) {
        setSeries(nextType);
      }
    } else if (nextType === "TOS") {
      setMarginPct("0.00");
    }
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const qty = Number.parseInt(quantity, 10);
    if (!series.trim()) {
      setValidationError(t("bonds.form.error_series"));
      return;
    }
    if (!Number.isInteger(qty) || qty <= 0) {
      setValidationError(t("bonds.form.error_quantity"));
      return;
    }

    setValidationError(null);
    onSubmit({
      series: series.trim().toUpperCase(),
      bondType,
      purchaseDate,
      quantity: qty,
      purchasePricePerBond: purchasePricePerBond.trim() || "100.00",
      firstYearRatePct: firstYearRatePct.trim(),
      marginPct: bondType === "TOS" ? "0.00" : marginPct.trim() || "0.00",
      earlyRedemptionFeePerBond: earlyRedemptionFeePerBond.trim() || DEFAULT_FEES[bondType],
      taxWrapper,
      notes: notes.trim() || null,
    });
  };

  const isRolloverPrice = purchasePricePerBond.trim() === "99.90";

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>
            {editingLot ? t("bonds.form.edit_title") : t("bonds.form.add_title")}
          </DialogTitle>
          <DialogDescription>{t("bonds.form.description")}</DialogDescription>
        </DialogHeader>

        <form onSubmit={handleSubmit} className="space-y-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="bond-type">{t("bonds.form.type")}</Label>
              <select
                id="bond-type"
                value={bondType}
                onChange={(e) => handleTypeChange(e.target.value as BondType)}
                className="border-input bg-background flex h-10 w-full rounded-md border px-3 py-2 text-sm"
              >
                <option value="EDO">EDO (10Y CPI + capitalization)</option>
                <option value="COI">COI (4Y CPI + annual payout)</option>
                <option value="TOS">TOS (3Y fixed + capitalization)</option>
              </select>
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bond-series">{t("bonds.form.series")}</Label>
              <Input
                id="bond-series"
                value={series}
                onChange={(e) => setSeries(e.target.value)}
                placeholder="EDO0536"
                required
              />
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="bond-date">{t("bonds.form.purchase_date")}</Label>
              <Input
                id="bond-date"
                type="date"
                value={purchaseDate}
                onChange={(e) => setPurchaseDate(e.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bond-qty">{t("bonds.form.quantity")}</Label>
              <Input
                id="bond-qty"
                type="number"
                min={1}
                step={1}
                value={quantity}
                onChange={(e) => setQuantity(e.target.value)}
                required
              />
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <Label htmlFor="bond-price">{t("bonds.form.purchase_price")}</Label>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="h-6 px-2 text-xs"
                  onClick={() => setPurchasePricePerBond(isRolloverPrice ? "100.00" : "99.90")}
                >
                  {isRolloverPrice
                    ? t("bonds.form.use_standard_100")
                    : t("bonds.form.use_rollover_9990")}
                </Button>
              </div>
              <Input
                id="bond-price"
                type="number"
                step="0.01"
                min="1"
                value={purchasePricePerBond}
                onChange={(e) => setPurchasePricePerBond(e.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bond-wrapper">{t("bonds.form.tax_wrapper")}</Label>
              <select
                id="bond-wrapper"
                value={taxWrapper}
                onChange={(e) => setTaxWrapper(e.target.value as TaxWrapper)}
                className="border-input bg-background flex h-10 w-full rounded-md border px-3 py-2 text-sm"
              >
                <option value="STANDARD">Standard (19% Belka tax)</option>
                <option value="IKE">IKE-Obligacje (0% Belka tax)</option>
                <option value="IKZE">IKZE-Obligacje (0% Belka tax)</option>
              </select>
            </div>
          </div>

          <div className="grid gap-3 sm:grid-cols-3">
            <div className="space-y-1.5">
              <Label htmlFor="bond-y1">{t("bonds.form.first_year_rate")}</Label>
              <Input
                id="bond-y1"
                type="number"
                step="0.01"
                min="0"
                value={firstYearRatePct}
                onChange={(e) => setFirstYearRatePct(e.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bond-margin">{t("bonds.form.margin")}</Label>
              <Input
                id="bond-margin"
                type="number"
                step="0.01"
                min="0"
                value={bondType === "TOS" ? "0.00" : marginPct}
                onChange={(e) => setMarginPct(e.target.value)}
                disabled={bondType === "TOS"}
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="bond-fee">{t("bonds.form.redemption_fee")}</Label>
              <Input
                id="bond-fee"
                type="number"
                step="0.01"
                min="0"
                value={earlyRedemptionFeePerBond}
                onChange={(e) => setEarlyRedemptionFeePerBond(e.target.value)}
                required
              />
            </div>
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="bond-notes">{t("bonds.form.notes")}</Label>
            <Input
              id="bond-notes"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder={t("bonds.form.notes_placeholder")}
            />
          </div>

          <div className="bg-muted/50 flex flex-wrap items-center justify-between gap-2 rounded-md px-3 py-2 text-xs">
            <span>
              {t("bonds.form.nominal_preview")}:{" "}
              <strong className="font-mono">{formatPln(previewNominal)}</strong>
            </span>
            <span>
              {t("bonds.form.cost_preview")}:{" "}
              <strong className="font-mono">{formatPln(previewCost)}</strong>
            </span>
          </div>

          {validationError && <p className="text-destructive text-sm">{validationError}</p>}

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              {t("bonds.form.cancel")}
            </Button>
            <Button type="submit" disabled={isSubmitting}>
              {editingLot ? t("bonds.form.save") : t("bonds.form.add")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
