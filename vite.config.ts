import { defineConfig } from "vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // The CSP has no `data:` for fonts, so none may be inlined into the CSS.
  build: {
    assetsInlineLimit: 0,
    // The diagram libraries are loaded on first use, from inside the
    // application. viz.js (1.4 MB) and elk (1.5 MB) are each a single module,
    // so no chunking can bring them under the default 500 kB.
    chunkSizeWarningLimit: 1600,
  },
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
