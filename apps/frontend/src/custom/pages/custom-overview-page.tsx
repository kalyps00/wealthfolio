import { useQuery } from "@tanstack/react-query";
import {
  Badge,
  Button,
  buttonVariants,
  Icons,
  Page,
  PageContent,
  PageHeader,
} from "@wealthfolio/ui";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@wealthfolio/ui/components/ui/card";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { getCustomHealth } from "../adapters/client";
import { CUSTOM_NAMESPACE } from "../i18n";

export function CustomOverviewPage() {
  const { t } = useTranslation(CUSTOM_NAMESPACE);

  const healthQuery = useQuery({
    queryKey: ["custom", "health"],
    queryFn: getCustomHealth,
    retry: false,
  });

  const statusBadge = () => {
    if (healthQuery.isPending) {
      return <Badge variant="secondary">{t("overview.status_loading")}</Badge>;
    }
    if (healthQuery.isError) {
      return <Badge variant="destructive">{t("overview.status_error")}</Badge>;
    }
    if (healthQuery.data.status === "ok") {
      return <Badge variant="default">{t("overview.status_ok")}</Badge>;
    }
    return <Badge variant="secondary">{t("overview.status_uninitialized")}</Badge>;
  };

  return (
    <Page>
      <PageHeader
        heading={t("overview.title")}
        text={t("overview.subtitle")}
        actions={
          <Button
            variant="outline"
            size="sm"
            onClick={() => void healthQuery.refetch()}
            disabled={healthQuery.isFetching}
          >
            <Icons.RefreshCw
              className={`me-2 size-4 ${healthQuery.isFetching ? "animate-spin" : ""}`}
            />
            {t("overview.refresh")}
          </Button>
        }
      />

      <PageContent className="space-y-6">
        <Card>
          <CardHeader className="flex flex-row items-center justify-between gap-4">
            <div>
              <CardTitle>{t("overview.backend_status_title")}</CardTitle>
              <CardDescription>{t("overview.backend_status_description")}</CardDescription>
            </div>
            {statusBadge()}
          </CardHeader>
          <CardContent className="space-y-2 text-sm">
            {healthQuery.isError && <p className="text-destructive">{healthQuery.error.message}</p>}
            {healthQuery.data && (
              <div className="grid gap-2 sm:grid-cols-2">
                <div>
                  <span className="text-muted-foreground">{t("overview.schema_version")}: </span>
                  <span className="font-mono font-medium">{healthQuery.data.schemaVersion}</span>
                </div>
                <div>
                  <span className="text-muted-foreground">{t("overview.tables_label")}: </span>
                  <span className="font-mono">
                    {healthQuery.data.tables.length > 0
                      ? healthQuery.data.tables.join(", ")
                      : t("overview.no_tables")}
                  </span>
                </div>
              </div>
            )}
          </CardContent>
        </Card>

        <section className="space-y-3">
          <h2 className="text-lg font-semibold">{t("overview.modules_title")}</h2>
          <div className="grid gap-4 md:grid-cols-3">
            <Card className="flex flex-col justify-between">
              <CardHeader>
                <div className="flex items-center justify-between gap-2">
                  <CardTitle className="text-base">{t("overview.module_bonds_title")}</CardTitle>
                  <Badge variant="default">{t("overview.badge_active")}</Badge>
                </div>
                <CardDescription>{t("overview.module_bonds_description")}</CardDescription>
              </CardHeader>
              <CardFooter>
                <Link
                  to="/custom/bonds"
                  className={buttonVariants({
                    variant: "secondary",
                    size: "sm",
                    className: "w-full",
                  })}
                >
                  {t("overview.open_module")}
                  <Icons.ArrowRight className="ms-2 size-4 rtl:rotate-180" />
                </Link>
              </CardFooter>
            </Card>
            <Card className="flex flex-col justify-between">
              <CardHeader>
                <div className="flex items-center justify-between gap-2">
                  <CardTitle className="text-base">{t("overview.module_importer_title")}</CardTitle>
                  <Badge variant="default">{t("overview.badge_active")}</Badge>
                </div>
                <CardDescription>{t("overview.module_importer_description")}</CardDescription>
              </CardHeader>
              <CardFooter>
                <Link
                  to="/custom/import"
                  className={buttonVariants({
                    variant: "secondary",
                    size: "sm",
                    className: "w-full",
                  })}
                >
                  {t("overview.open_module")}
                  <Icons.ArrowRight className="ms-2 size-4 rtl:rotate-180" />
                </Link>
              </CardFooter>
            </Card>
            <Card className="flex flex-col justify-between">
              <CardHeader>
                <div className="flex items-center justify-between gap-2">
                  <CardTitle className="text-base">{t("overview.module_pit38_title")}</CardTitle>
                  <Badge variant="default">{t("overview.badge_active")}</Badge>
                </div>
                <CardDescription>{t("overview.module_pit38_description")}</CardDescription>
              </CardHeader>
              <CardFooter>
                <Link
                  to="/custom/pit38"
                  className={buttonVariants({
                    variant: "secondary",
                    size: "sm",
                    className: "w-full",
                  })}
                >
                  {t("overview.open_module")}
                  <Icons.ArrowRight className="ms-2 size-4 rtl:rotate-180" />
                </Link>
              </CardFooter>
            </Card>
          </div>
        </section>
      </PageContent>
    </Page>
  );
}
