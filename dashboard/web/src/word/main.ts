// The pane in Word: a page of its own (word.html), served by the Word service (crates/word).
import '../app.css';
import { mount } from 'svelte';
import Pane from './Pane.svelte';
import { openDocument } from './wordAdapter.js';
import { applyTheme } from '../theme.js';

applyTheme('system');

export default mount(Pane, { target: document.getElementById('app') as HTMLElement, props: { opening: openDocument() } });
