import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { App } from "./App";
import { Menu } from "./Menu";
import { useReduceTransparency } from "./backend";
import "./theme.css";

const isMenu = getCurrentWindow().label === "menu";
if (isMenu) document.documentElement.classList.add("menu-window");

function Root() {
  useReduceTransparency();
  return isMenu ? <Menu /> : <App />;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);
