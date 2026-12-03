import { resolve } from "node:path";
import react from "@vitejs/plugin-react";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

const backendTarget = process.env.LP_BACKEND_ORIGIN ?? "http://127.0.0.1:8080";
const srcRoot = `${resolve(import.meta.dirname, "src")}/`;
const webRoot = resolve(import.meta.dirname, "../../web");
const webRootPrefix = `${webRoot}/`;
const monoRuntimeJsonLoaders = new Set([
  resolve(webRoot, "editor-builtin-templates.js"),
  resolve(webRoot, "editor-symbols.js"),
]);
const monoRuntimeJsonUrlPattern =
  /new URL\((`\.\/(?:templates|symbols)-\$\{[^}]+\}\.json`,\s*import\.meta\.url)\)/g;

/**
 * Keeps monochrome JSON packs (web/templates-*.json, web/symbols-*.json) fetched
 * at runtime from backend static routes instead of being emitted or inlined by
 * Vite's asset-import-meta-url transform when @mono modules are imported.
 */
function ignoreMonoRuntimeJsonUrls(): Plugin {
  return {
    name: "ignore-mono-runtime-json-urls",
    enforce: "pre",
    transform(code, id) {
      const cleanId = resolve(id.split("?", 1)[0] ?? id);
      if (!monoRuntimeJsonLoaders.has(cleanId)) return null;
      const rewritten = code.replace(monoRuntimeJsonUrlPattern, "new URL(/* @vite-ignore */ $1)");
      return rewritten === code ? null : { code: rewritten, map: null };
    },
  };
}

export default defineConfig({
  base: "./",
  plugins: [ignoreMonoRuntimeJsonUrls(), react()],
  resolve: {
    alias: {
      "@mono": webRoot,
    },
  },
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
    fs: {
      allow: [import.meta.dirname, webRoot],
    },
    proxy: {
      "/api": backendTarget,
      "/healthz": backendTarget,
      "/assets": backendTarget,
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    manifest: "manifest.json",
    sourcemap: false,
    cssCodeSplit: false,
    target: "es2022",
    rolldownOptions: {
      input: {
        entry: resolve(import.meta.dirname, "src/entry.ts"),
      },
      preserveEntrySignatures: "strict",
      treeshake: {
        moduleSideEffects(id) {
          const clean = id.split("?", 1)[0] ?? id;
          if (clean.endsWith(".module.css")) return false;
          if (clean.endsWith(".css")) return true;
          if (clean.startsWith(srcRoot) || clean.startsWith(webRootPrefix)) return false;
          return true;
        },
      },
      output: {
        format: "es",
        entryFileNames: "[name].js",
        chunkFileNames: "chunks/[name]-[hash].js",
        assetFileNames(assetInfo) {
          const names = assetInfo.names ?? [];
          if (names.some((name) => name.endsWith(".css"))) {
            return "entry.css";
          }
          return "assets/[name]-[hash][extname]";
        },
        codeSplitting: {
          groups: [
            {
              name: "vendor-react",
              test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/,
              priority: 40,
            },
            {
              name: "vendor-konva",
              test: /node_modules[\\/](konva|react-konva)[\\/]/,
              priority: 30,
            },
            {
              name: "vendor-state",
              test: /node_modules[\\/](zustand|immer|colord)[\\/]/,
              priority: 20,
            },
            {
              name: "shared-i18n",
              test: /frontend[\\/]color-editor[\\/]src[\\/]i18n[\\/]/,
              priority: 15,
            },
            {
              name: "shared-core",
              test: /frontend[\\/]color-editor[\\/]src[\\/](ui|model)[\\/]|frontend[\\/]color-editor[\\/]src[\\/]store[\\/]unified-/,
              priority: 12,
            },
            {
              name: "shared-canvas",
              test: /frontend[\\/]color-editor[\\/]src[\\/]canvas[\\/](?:(?:coordinates|asset-registry|image-cache|image-processing|trim-paths|draw-primitives|snapping)\.ts|guides[\\/]|mono-bridge[\\/](?:mono-projection|mono-draw-text|mono-draw-shapes-tables|mono-draw-media|unified-node-types)\.ts)/,
              priority: 10,
            },
          ],
        },
      },
    },
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
