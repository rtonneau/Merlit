// The App window (`merlit app`, crates/app) asks the page, before it closes, whether something typed
// is not saved: it calls `merlitUnsaved()`, and the page answers through the webview's IPC
// (crates/app/src/close.rs). A browser has no such IPC: nothing is set there.

/** The page's `window`, with what the App window adds to it and calls. */
export interface AppWindowHost {
  ipc?: { postMessage(message: string): void };
  merlitUnsaved?: () => void;
}

/** Answer the App window with `unsaved` (a reason or null). Returns the function that stops it. */
export function answerClose(
  unsaved: () => string | null,
  host: AppWindowHost = window as unknown as AppWindowHost,
): () => void {
  const ipc = host.ipc;
  if (!ipc) return () => {};
  host.merlitUnsaved = () => {
    ipc.postMessage(JSON.stringify({ unsaved: unsaved() }));
  };
  return () => {
    delete host.merlitUnsaved;
  };
}
