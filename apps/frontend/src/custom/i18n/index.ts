import i18n from "@/i18n/i18n";
import customEn from "./en.json";
import customPl from "./pl.json";

export const CUSTOM_NAMESPACE = "custom";

/**
 * Registers the isolated `custom` i18next namespace dynamically for both EN
 * and PL so fork-specific views switch seamlessly when the user changes UI
 * language without modifying upstream locale directories.
 */
export function registerCustomTranslations(): void {
  if (!i18n.hasResourceBundle("en", CUSTOM_NAMESPACE)) {
    i18n.addResourceBundle("en", CUSTOM_NAMESPACE, customEn, true, true);
  }
  if (!i18n.hasResourceBundle("pl", CUSTOM_NAMESPACE)) {
    i18n.addResourceBundle("pl", CUSTOM_NAMESPACE, customPl, true, true);
  }
}

registerCustomTranslations();
