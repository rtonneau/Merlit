// Entry of the Mobile Dashboard (mobile.html, built by vite.mobile.config.js).
import '../app.css';
import { mount } from 'svelte';
import MobileApp from './MobileApp.svelte';

export default mount(MobileApp, { target: document.getElementById('app') });
