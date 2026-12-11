import i18n from "@/i18n/i18n";
import customEn from "./en.json";

export const CUSTOM_NAMESPACE = "custom";

/**
 * Registers the isolated `custom` i18next namespace dynamically so fork-specific
 * views work with `useTranslation("custom")` without modifying upstream locale
 * directories or failing upstream key-parity checks.
 */
export function registerCustomTranslations(): void {
  if (!i18n.hasResourceBundle("en", CUSTOM_NAMESPACE)) {
    i18n.addResourceBundle("en", CUSTOM_NAMESPACE, customEn, true, true);
  }
}

registerCustomTranslations();
