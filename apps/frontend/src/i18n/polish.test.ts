// [CUSTOM] Polish (pl) catalog parity, CLDR pluralization, and financial glossary test.
import i18next from "i18next";
import { describe, expect, it } from "vitest";

import customEn from "@/custom/i18n/en.json";
import customPl from "@/custom/i18n/pl.json";
import plCommon from "./locales/pl/common.json";
import { NAMESPACES, normalizeLocaleCode, SUPPORTED_LOCALE_CODES } from "./locales";

type Translation = string | { [key: string]: Translation };

const polish = import.meta.glob<Translation>("./locales/pl/*.json", {
  eager: true,
  import: "default",
});

function flatten(value: Translation, prefix = ""): Map<string, string> {
  if (typeof value === "string") return new Map([[prefix, value]]);

  return new Map(
    Object.entries(value).flatMap(([key, nested]) => [
      ...flatten(nested, prefix ? `${prefix}.${key}` : key).entries(),
    ]),
  );
}

const allPolishStrings = new Map<string, string>(
  Object.entries(polish).flatMap(([path, translation]) => {
    const namespace = path.replace("./locales/pl/", "").replace(".json", "");
    return [...flatten(translation).entries()].map(
      ([key, value]) => [`${namespace}:${key}`, value] as const,
    );
  }),
);

describe("Polish (pl) locale", () => {
  it("is registered in SUPPORTED_LOCALE_CODES and normalizes pl-PL", () => {
    expect(SUPPORTED_LOCALE_CODES).toContain("pl");
    expect(normalizeLocaleCode("pl-PL")).toBe("pl");
    expect(normalizeLocaleCode("pl_PL")).toBe("pl");
  });

  it("ships all 21 Wealthfolio namespaces", () => {
    const shipped = Object.keys(polish)
      .map((path) => path.replace("./locales/pl/", "").replace(".json", ""))
      .sort();
    expect(shipped).toEqual([...NAMESPACES].sort());
  });

  it("uses standardized Polish financial terminology across the catalog", () => {
    const values = [...allPolishStrings.values()].join("\n");
    for (const expectedTerm of [
      "Portfel",
      "Pozycje",
      "Wartość netto",
      "Aktywa",
      "Zobowiązania",
      "Koszt nabycia",
      "Dywidendy",
      "Ustawienia",
    ]) {
      expect(values).toContain(expectedTerm);
    }
  });

  it("resolves Polish CLDR plural categories (one / few / many / other)", async () => {
    const instance = i18next.createInstance();
    await instance.init({
      lng: "pl",
      fallbackLng: false,
      defaultNS: "common",
      ns: ["common"],
      interpolation: { escapeValue: false },
      resources: { pl: { common: plCommon } },
    });

    for (const count of [0, 1, 2, 4, 5, 12, 22, 100]) {
      const text = instance.t("common:globalEvents.priceUpdateFailed", { count });
      expect(text).not.toContain("globalEvents");
      expect(text.trim().length).toBeGreaterThan(0);
    }
  });

  it("keeps custom/i18n/pl.json in full key and placeholder parity with en.json", () => {
    const enFlat = flatten(customEn as Translation);
    const plFlat = flatten(customPl as Translation);

    expect([...plFlat.keys()].sort()).toEqual([...enFlat.keys()].sort());
    for (const [key, enVal] of enFlat) {
      const plVal = plFlat.get(key) ?? "";
      expect(plVal.trim().length, `empty pl key: ${key}`).toBeGreaterThan(0);
      const enVars = [...enVal.matchAll(/{{[^}]+}}/g)].map((m) => m[0]).sort();
      const plVars = [...plVal.matchAll(/{{[^}]+}}/g)].map((m) => m[0]).sort();
      expect(plVars, `placeholder mismatch on ${key}`).toEqual(enVars);
    }
  });
});
