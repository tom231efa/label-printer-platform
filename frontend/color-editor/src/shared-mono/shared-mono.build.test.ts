import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { build } from "vite";
import { describe, expect, it } from "vitest";

const COLOR_EDITOR_ROOT = path.resolve(import.meta.dirname, "../..");
const CONFIG_FILE = path.join(COLOR_EDITOR_ROOT, "vite.config.ts");

const VIRTUAL_ENTRY_ID = "\0shared-mono-build-verify";

const VIRTUAL_ENTRY_SOURCE = `
import * as sharedMono from "./src/shared-mono/index.ts";
import { splitMargins, mmToUnit } from "@mono/editor-page.js";
import { layoutText } from "@mono/editor-text-layout.js";
import { polygonVertices } from "@mono/editor-shapes.js";
import { computeAxisBands } from "@mono/editor-table-grid.js";
import { expandSequence } from "@mono/editor-sequence.js";
import { formatDateTime } from "@mono/editor-datetime.js";
import { quantizeBarcodeMetrics } from "@mono/editor-barcode.js";
import { cableLayout } from "@mono/editor-layouts-cable.js";
import { buildPrintPlan } from "@mono/editor-output-range.js";
import { fbplBitmapDimensions } from "@mono/print-settings-brother.js";
import symbolsArrows from "@mono/symbols-arrows.json";
import templatesArchive from "@mono/templates-archive.json";

export const verifyBundle = {
  sharedMono,
  direct: {
    splitMargins,
    mmToUnit,
    layoutText,
    polygonVertices,
    computeAxisBands,
    expandSequence,
    formatDateTime,
    quantizeBarcodeMetrics,
    cableLayout,
    buildPrintPlan,
    fbplBitmapDimensions,
  },
  assets: {
    symbolsCount: symbolsArrows.symbols.length,
    templatesCount: templatesArchive.templates.length,
  },
};
`;

describe("shared-mono Vite production build", () => {
  it("bundles all shared-mono bridges and direct @mono imports with zero errors", async () => {
    const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "shared-mono-vite-build-"));
    try {
      await build({
        configFile: CONFIG_FILE,
        root: COLOR_EDITOR_ROOT,
        logLevel: "silent",
        plugins: [
          {
            name: "shared-mono-virtual-entry",
            resolveId(id) {
              if (id === VIRTUAL_ENTRY_ID) return VIRTUAL_ENTRY_ID;
              return null;
            },
            load(id) {
              if (id === VIRTUAL_ENTRY_ID) return VIRTUAL_ENTRY_SOURCE;
              return null;
            },
          },
        ],
        build: {
          outDir,
          emptyOutDir: true,
          manifest: "manifest.json",
          rolldownOptions: {
            input: {
              verify: VIRTUAL_ENTRY_ID,
            },
          },
        },
      });

      const manifestPath = path.join(outDir, "manifest.json");
      expect(fs.existsSync(manifestPath)).toBe(true);
      const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8")) as Record<
        string,
        { file: string }
      >;
      const entryRecord = Object.values(manifest).find((entry) => entry.file === "verify.js");
      expect(entryRecord).toBeDefined();

      const bundleFile = path.join(outDir, "verify.js");
      expect(fs.existsSync(bundleFile)).toBe(true);
      const bundleCode = fs.readFileSync(bundleFile, "utf8");
      expect(bundleCode.length).toBeGreaterThan(1000);
      expect(bundleCode).toContain("verifyBundle");
    } finally {
      fs.rmSync(outDir, { recursive: true, force: true });
    }
  }, 30_000);
});
