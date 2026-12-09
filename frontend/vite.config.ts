import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

// <base> is fixed at build time (FR-1.8.1): ROX_BASE_PATH=/pma for production, / for a root build.
const raw = process.env.ROX_BASE_PATH ?? '/pma';
const base = raw === '/' ? '/' : `/${raw.replace(/^\/+|\/+$/g, '')}/`;

/** Writes build-info.json so the backend can refuse to start under a different base path (FR-1.8.3). */
function buildInfo(): Plugin {
  return {
    name: 'roxpro-build-info',
    generateBundle() {
      this.emitFile({ type: 'asset', fileName: 'build-info.json', source: JSON.stringify({ basePath: raw === '/' ? '/' : base.replace(/\/$/, '') }) });
    },
  };
}

export default defineConfig({
  base,
  plugins: [react(), buildInfo()],
  // one Markdown form for the editor, the server and the API (FR-2.3.10): the helper's parser and renderer
  resolve: { alias: { '@rox/markdown': fileURLToPath(new URL('../helper/src/markdown.ts', import.meta.url)) } },
  build: { outDir: 'dist', assetsDir: 'assets' },
  server: {
    port: 5173,
    // dev server talks to a backend on :8080 under the same base
    proxy: { [`${base}api`]: { target: 'http://localhost:8080', ws: true, configure: (proxy) => proxy.on('proxyReqWs', (req) => req.setHeader('origin', 'http://localhost:8080')) }, [`${base}auth`]: 'http://localhost:8080', [`${base}oauth2`]: 'http://localhost:8080', [`${base}login`]: 'http://localhost:8080' },
  },
  test: { globals: true, environment: 'jsdom', setupFiles: ['./src/test-setup.ts'], css: { modules: { classNameStrategy: 'non-scoped' } } },
});
