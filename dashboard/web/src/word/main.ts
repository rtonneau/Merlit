// The pane in Word: a page of its own (word.html), served by the Word service (crates/word).
import '../app.css';
import { mount } from 'svelte';
import Pane from './Pane.svelte';
import { applyTheme } from '../theme.js';

applyTheme('system');

// Word waits for this call; without office.js (no internet at the first load) the pane still shows.
const office = (window as { Office?: { onReady: () => unknown } }).Office;
void office?.onReady();

export default mount(Pane, { target: document.getElementById('app') as HTMLElement });
