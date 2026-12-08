import { initTheme } from "@fogon/ui-tokens/theme";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App.tsx";
import "./styles.css";

// With no stored pick the root has no data-theme and the system preference decides.
initTheme(document.documentElement, window.localStorage);

const container = document.getElementById("root");
if (container === null) {
  throw new Error("index.html has no #root element");
}
createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
