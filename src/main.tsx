import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";

// No browser context menu (Reload, Inspect…) in the app window; text fields keep theirs for copy/paste.
document.addEventListener("contextmenu", (e) => {
  const el = e.target as HTMLElement | null;
  if (!el?.closest("input, textarea, [contenteditable='true']")) e.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
