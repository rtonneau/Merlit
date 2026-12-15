# The Dashboard gets a native window around the same web front end

_ADR 0021, recorded 2026-12-15 (session 2026-12-15__replace-dashboard)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The user wants Merlit as a standalone app, started from an icon and outside the browser. `merlit app` therefore runs the existing Dashboard server in its own process and shows the existing Svelte front end in a native window (the system webview: WebView2 on Windows, WebKit on macOS), rather than porting the screens to egui or Slint. A port would rewrite every screen and replace the rendering of papers (Markdown tables, figures, KaTeX math, synced with the PDF), which Slint's rich text does not cover and egui would need unproven math crates for, while the web stack itself was not the complaint. The price is that Node stays in the build and the app needs the system webview; `merlit dashboard` keeps serving the same front end to a browser.
