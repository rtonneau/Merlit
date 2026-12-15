// Theme: "system" | "light" | "dark" (the `theme` machine setting; absent = system).
// The effective choice is cached in localStorage so the inline script in index.html can apply
// it before first paint. "system" follows prefers-color-scheme live.
const query = window.matchMedia('(prefers-color-scheme: dark)');
let mode: 'system' | 'light' | 'dark' = 'system';

function render(): void {
  const dark = mode === 'dark' || (mode !== 'light' && query.matches);
  document.documentElement.classList.toggle('dark', dark);
}

query.addEventListener('change', render);

const watchers = new Set<(theme: string) => void>();

export function applyTheme(theme: string | null | undefined): void {
  mode = theme === 'light' || theme === 'dark' ? theme : 'system';
  try {
    localStorage.setItem('theme', mode);
  } catch {
    // Storage can be blocked (private mode, quota): the theme still applies for this page.
  }
  render();
  for (const fn of watchers) fn(mode);
}

/** Calls `fn` with the theme now and at every `applyTheme`. Returns the function that stops it. */
export function watchTheme(fn: (theme: string) => void): () => void {
  watchers.add(fn);
  fn(mode);
  return () => watchers.delete(fn);
}
