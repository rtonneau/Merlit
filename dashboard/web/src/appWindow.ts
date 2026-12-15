// The App window (`merlit app`, crates/app) and the page talk through two functions and one message:
// - before it closes, the window calls `merlitUnsaved()`, and the page answers with `{unsaved}`, the
//   reason something typed is not saved or null (crates/app/src/close.rs);
// - a menu item the page handles reaches it as `merlitCommand(id)` (src/menuCommands.ts);
// - the page tells the window what the menu shows, `{state}` (crates/app/src/menu.rs).
// A browser has no such IPC: nothing is set there.

/** What the menu shows of the page. */
export interface MenuState {
  theme: string;
  paused: boolean;
}

/** The page's `window`, with what the App window adds to it and calls. */
export interface AppWindowHost {
  ipc?: { postMessage(message: string): void };
  merlitUnsaved?: () => void;
  merlitCommand?: (id: string) => void;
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

/** Run the menu commands the App window sends. Returns the function that stops it. */
export function receiveCommands(
  run: (id: string) => void,
  host: AppWindowHost = window as unknown as AppWindowHost,
): () => void {
  if (!host.ipc) return () => {};
  host.merlitCommand = run;
  return () => {
    delete host.merlitCommand;
  };
}

/** Tell the App window what the menu shows. */
export function sendState(state: MenuState, host: AppWindowHost = window as unknown as AppWindowHost): void {
  host.ipc?.postMessage(JSON.stringify({ state }));
}
