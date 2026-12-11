import { Navigate, Route, Routes } from "react-router-dom";

import { CustomOverviewPage } from "./pages/custom-overview-page";

export function CustomRoutes() {
  return (
    <Routes>
      <Route index element={<CustomOverviewPage />} />
      <Route path="*" element={<Navigate to="/custom" replace />} />
    </Routes>
  );
}
