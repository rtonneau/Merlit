// Build-time constants. vite.mobile.config.ts defines `__READ_ONLY__`; the desktop build defines nothing,
// so readers must guard with `typeof`.
declare const __READ_ONLY__: boolean | undefined;

// Defined by the service worker build of vite.mobile.config.ts (its `define`); undefined in a plain Node or dev run.
declare const __SHELL_FILES__: string[] | undefined;
declare const __SHELL_VERSION__: string | undefined;
