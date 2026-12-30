import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter, RouterProvider } from "react-router-dom";

import { appRoutes } from "@/App";
import "@/styles/index.css";
import "@/styles/desktop.css";

const container = document.getElementById("root");
if (!container) throw new Error("#root");

const router = createBrowserRouter(appRoutes);
createRoot(container).render(
  <StrictMode>
    <RouterProvider router={router} />
  </StrictMode>,
);
