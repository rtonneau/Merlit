import { defineConfig } from 'vite';
import { svelte, vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

// The Svelte options live here, not in a svelte.config file: vite-plugin-svelte loads a
// svelte.config.ts with a plain import(), which Node 22.14 cannot do without a flag.
// svelte-check reads them from this file too.
export default defineConfig({
  plugins: [tailwindcss(), svelte({ preprocess: vitePreprocess() })],
  // Two pages: the Dashboard, and the pane in Word, which the Word service serves (crates/word).
  build: { rolldownOptions: { input: ['index.html', 'word.html'] } },
  server: {
    proxy: {
      // The server accepts only its own Host and Origin (127.0.0.1:7878): the proxy sends those.
      '/api': {
        target: 'http://127.0.0.1:7878',
        changeOrigin: true,
        configure: (proxy) => {
          proxy.on('proxyReq', (req) => {
            if (req.getHeader('origin')) req.setHeader('origin', 'http://127.0.0.1:7878');
          });
        },
      },
    },
  },
});
