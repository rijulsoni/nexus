import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Overlay } from "./Overlay";
import { Second } from "./Second";
import "./style.css";
import { startTheme } from "./theme";

// A browser shows the preview, where ?second is the second window.
const label = isTauri() ? getCurrentWindow().label : new URLSearchParams(location.search).has("second") ? "second" : "main";

startTheme();
createRoot(document.getElementById("root")!).render(
  <StrictMode>{label === "overlay" ? <Overlay /> : label === "second" ? <Second /> : <App />}</StrictMode>,
);
