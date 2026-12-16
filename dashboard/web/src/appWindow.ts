// The App window (`merlit app`, crates/app) and the page talk through three functions and some messages:
// - before it closes, the window calls `merlitUnsaved()`, and the page answers with `{unsaved}`, the
//   reason something typed is not saved or null (crates/app/src/close.rs);
// - a work to show, asked for in the Word pane, reaches it as `merlitOpen(target)`, after the page sent its
//   `{state}`; the window has looked it up in the library (crates/cli/src/open.rs);
// - a menu item the page handles reaches it as `merlitCommand(id)` (src/menuCommands.ts);
// - the page tells the window what the menu shows, `{state}` (crates/app/src/menu.rs);
// - on Windows the page sends the shortcuts the window does not see as `{command}` (below).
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
  merlitOpen?: (target: unknown) => void;
  merlitShortcuts?: Shortcuts;
}

/** A shortcut of the menu: `key` with Ctrl when `ctrl`, else alone. The window's table (crates/app/src/menu.rs). */
export interface Shortcut {
  id: string;
  ctrl: boolean;
  key: string;
}

/** What the window gives the page at load. `forward` is false when the window's menu takes every key (macOS). */
export interface Shortcuts {
  forward: boolean;
  list: Shortcut[];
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

/** A work to show: a paper by its folder, or a Listed reference by its key. */
export type Target = { paper: string } | { reference: string };

function targetOf(value: unknown): Target | null {
  const { paper, reference } = (value ?? {}) as Record<string, unknown>;
  if (typeof paper === 'string' && paper) return { paper };
  return typeof reference === 'string' && reference ? { reference } : null;
}

/** Show the works the App window is asked to open on; anything else is ignored. Returns the function that stops it. */
export function receiveOpen(
  open: (target: Target) => void,
  host: AppWindowHost = window as unknown as AppWindowHost,
): () => void {
  if (!host.ipc) return () => {};
  host.merlitOpen = (value) => {
    const target = targetOf(value);
    if (target) open(target);
  };
  return () => {
    delete host.merlitOpen;
  };
}

/** Tell the App window what the menu shows. */
export function sendState(state: MenuState, host: AppWindowHost = window as unknown as AppWindowHost): void {
  host.ipc?.postMessage(JSON.stringify({ state }));
}

/** The part of a key event the shortcuts read. */
export interface KeyEventLike {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
  isComposing?: boolean;
  preventDefault(): void;
}

/** Where the key events come from (the document). */
export interface KeyTarget {
  addEventListener(type: 'keydown', listener: (event: KeyEventLike) => void, capture: boolean): void;
  removeEventListener(type: 'keydown', listener: (event: KeyEventLike) => void, capture: boolean): void;
}

/** The key of a shortcut that a key event is: what it types, else its place. */
function keyOf(e: KeyEventLike): string {
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  if (key === '=') return '+'; // Ctrl+= is Ctrl+plus on a US keyboard, and a Belgian one has the = unshifted
  if (/^[a-z0-9,+-]$|^F\d+$/.test(key)) return key;
  // A French or Belgian digit row types `&`, `é`, `"` ... and the digit with Shift: the place says which.
  // The key is read first: on a French keyboard the key of the 6 types the minus. Not the numeric pad:
  // with Num Lock off its 0 is Insert (Ctrl+Insert copies), and with it on it types its digit.
  return /^Digit(\d)$/.exec(e.code)?.[1] ?? key;
}

/** The shortcut a key stroke is, or null. Ctrl+Alt is AltGr, which types characters: it is none. */
export function shortcutOf(e: KeyEventLike, list: readonly Shortcut[]): Shortcut | null {
  if (e.isComposing || e.altKey || e.metaKey) return null;
  const key = keyOf(e);
  // Shift is free with Ctrl (the digits and the plus need it on some layouts), not without (Shift+F5).
  return list.find((s) => s.key === key && s.ctrl === e.ctrlKey && (e.ctrlKey || !e.shiftKey)) ?? null;
}

/**
 * Send the shortcuts to the App window, as `{command}`, when it asks for it (Windows: WebView2 has
 * the keyboard, so the window sees only the keys it gets itself). A held key sends once; it is
 * kept from the page all the same. Returns the function that stops it.
 */
export function forwardShortcuts(
  host: AppWindowHost = window as unknown as AppWindowHost,
  target: KeyTarget = document,
): () => void {
  const { ipc, merlitShortcuts: shortcuts } = host;
  if (!ipc || !shortcuts?.forward) return () => {};
  const onKey = (e: KeyEventLike) => {
    const shortcut = shortcutOf(e, shortcuts.list);
    if (!shortcut) return;
    e.preventDefault();
    if (!e.repeat) ipc.postMessage(JSON.stringify({ command: shortcut.id }));
  };
  target.addEventListener('keydown', onKey, true);
  return () => {
    target.removeEventListener('keydown', onKey, true);
  };
}
