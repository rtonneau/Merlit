// Build-time constants. vite.mobile.config.js defines `__READ_ONLY__`; the desktop build defines nothing,
// so readers must guard with `typeof`.
declare const __READ_ONLY__: boolean | undefined;
