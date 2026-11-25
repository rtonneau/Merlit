// Apply the cached theme before first paint (no light flash); theme.js keeps it in sync. A file,
// not an inline script, so the Content-Security-Policy of mobile.html can forbid inline scripts.
(function () {
  try {
    var t = localStorage.getItem('theme');
    var dark = t === 'dark' || (t !== 'light' && window.matchMedia('(prefers-color-scheme: dark)').matches);
    if (dark) document.documentElement.classList.add('dark');
  } catch (e) {}
})();
