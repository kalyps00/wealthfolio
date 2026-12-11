import type { NavLink } from "@/pages/layouts/navigation/app-navigation";
import { Icons } from "@wealthfolio/ui/components/ui/icons";

export function buildCustomNavItems(t: (key: string) => string): NavLink[] {
  return [
    {
      icon: <Icons.Briefcase className="size-6" />,
      title: t("custom:nav.hub"),
      href: "/custom",
      keywords: ["poland", "bonds", "obligacje", "pit-38", "pit38", "xtb", "pekao", "ike", "ikze"],
      label: t("custom:nav.hub_label"),
    },
  ];
}
