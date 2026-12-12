import { Navigate, Route, Routes } from "react-router-dom";

import { BondsPage } from "./bonds/bonds-page";
import { CustomOverviewPage } from "./pages/custom-overview-page";

export function CustomRoutes() {
  return (
    <Routes>
      <Route index element={<CustomOverviewPage />} />
      <Route path="bonds" element={<BondsPage />} />
      <Route path="*" element={<Navigate to="/custom" replace />} />
    </Routes>
  );
}
