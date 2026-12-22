import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Overlay } from "./Overlay";
import "./style.css";

const overlay = isTauri() && getCurrentWindow().label === "overlay";

createRoot(document.getElementById("root")!).render(
  <StrictMode>{overlay ? <Overlay /> : <App />}</StrictMode>,
);
