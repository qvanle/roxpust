import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

// The build uses relative URLs and the server writes <base href> into each page, so one build serves any base path.
// The dev server has no such server in front of it: it serves under ROX_BASE_PATH (default /) and adds <base> itself.
const raw = process.env.ROX_BASE_PATH ?? '/';
const base = raw.replace(/^\/+|\/+$/g, '') ? `/${raw.replace(/^\/+|\/+$/g, '')}/` : '/';

/** Writes build-info.json, so the server can tell a frontend build is there. */
function buildInfo(): Plugin {
  return {
    name: 'roxpust-build-info',
    generateBundle() {
      this.emitFile({ type: 'asset', fileName: 'build-info.json', source: JSON.stringify({ relative: true }) });
    },
  };
}

/** The dev server's stand-in for the <base href> the real server writes. */
function devBase(): Plugin {
  return {
    name: 'roxpust-dev-base',
    apply: 'serve',
    transformIndexHtml: (html) => html.replace('<head>', `<head><base href="${base}">`),
  };
}

export default defineConfig(({ command }) => ({
  base: command === 'serve' ? base : './',
  plugins: [react(), buildInfo(), devBase()],
  // one Markdown form for the editor, the server and the API: the helper's parser and renderer
  resolve: { alias: { '@rox/markdown': fileURLToPath(new URL('../helper/src/markdown.ts', import.meta.url)) } },
  build: { outDir: 'dist', assetsDir: 'assets' },
  server: {
    port: 5173,
    // dev server talks to a backend on :8080 under the same base
    proxy: { [`${base}api`]: { target: 'http://localhost:8080', ws: true, configure: (proxy) => proxy.on('proxyReqWs', (req) => req.setHeader('origin', 'http://localhost:8080')) }, [`${base}auth`]: 'http://localhost:8080', [`${base}oauth2`]: 'http://localhost:8080', [`${base}login`]: 'http://localhost:8080' },
  },
  test: { globals: true, environment: 'jsdom', setupFiles: ['./src/test-setup.ts'], css: { modules: { classNameStrategy: 'non-scoped' } } },
}));
