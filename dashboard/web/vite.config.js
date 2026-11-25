import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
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
