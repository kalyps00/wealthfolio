import { Navigate, Route, Routes } from "react-router-dom";

import { BondsPage } from "./bonds/bonds-page";
import { ImporterPage } from "./importers/importer-page";
import { CustomOverviewPage } from "./pages/custom-overview-page";
import { Pit38Page } from "./pit38/pit38-page";

export function CustomRoutes() {
  return (
    <Routes>
      <Route index element={<CustomOverviewPage />} />
      <Route path="bonds" element={<BondsPage />} />
      <Route path="import" element={<ImporterPage />} />
      <Route path="pit38" element={<Pit38Page />} />
      <Route path="*" element={<Navigate to="/custom" replace />} />
    </Routes>
  );
}
