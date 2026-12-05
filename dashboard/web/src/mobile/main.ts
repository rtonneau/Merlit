// Entry of the Mobile Dashboard (mobile.html, built by vite.mobile.config.ts).
import '../app.css';
import { mount } from 'svelte';
import MobileApp from './MobileApp.svelte';

// mobile.html always has #app; the cast keeps mount's own error if it ever did not.
export default mount(MobileApp, { target: document.getElementById('app') as HTMLElement });
