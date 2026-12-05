import './app.css';
import { mount } from 'svelte';
import App from './App.svelte';

// index.html always has #app; the cast keeps mount's own error if it ever did not.
export default mount(App, { target: document.getElementById('app') as HTMLElement });
