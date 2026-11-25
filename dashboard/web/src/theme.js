// Theme: "system" | "light" | "dark" (the `theme` machine setting; absent = system).
// The effective choice is cached in localStorage so the inline script in index.html can apply
// it before first paint. "system" follows prefers-color-scheme live.
const query = window.matchMedia('(prefers-color-scheme: dark)');
let mode = 'system';

function render() {
  const dark = mode === 'dark' || (mode !== 'light' && query.matches);
  document.documentElement.classList.toggle('dark', dark);
}

query.addEventListener('change', render);

export function applyTheme(theme) {
  mode = theme === 'light' || theme === 'dark' ? theme : 'system';
  try {
    localStorage.setItem('theme', mode);
  } catch {}
  render();
}
