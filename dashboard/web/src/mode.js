// The build mode of the front end, read by the views shared by the two builds.
//
// `readOnly` is true in the Mobile Dashboard (vite.mobile.config.js defines `__READ_ONLY__`)
// and false in the desktop Dashboard, which defines nothing. In read-only mode the shared
// views hide what writes or launches (Edit, Open with, rulings, Add papers) and the PDF panes.

/* global __READ_ONLY__ */
export const readOnly = typeof __READ_ONLY__ !== 'undefined' && __READ_ONLY__ === true;
