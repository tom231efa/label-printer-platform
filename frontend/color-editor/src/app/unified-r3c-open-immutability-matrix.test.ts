// @vitest-environment happy-dom
import fs from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedEditorStore,
  getAllBarcodeBitmapMetrics,
  registerBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  selectUnifiedCanUndo,
  selectUnifiedIsDirty,
  serializeUnifiedDocument,
} from "../store/index.ts";

interface DeviceContextEntry {
  readonly name: string;
  readonly headDpi: number;
  readonly feedDpi: number;
  readonly capabilities: PrintCapabilities;
  readonly profile: PrintModeProfile;
}

const PT_PROFILE: PrintModeProfile = {
  id: "pt_24",
  label: "PT 24mm",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 256,
  tape_width_mm: 24,
  min_length_dots: 327,
  max_length_dots: 14173,
  media_shape: "continuous",
  upright_bitmap: false,
};

const EPSON_PROFILE: PrintModeProfile = {
  id: "epson_24",
  label: "Epson 24mm",
  head_dpi: 180,
  feed_dpi: 180,
  printable_height_points: 128,
  tape_width_mm: 24,
  min_length_dots: 71,
  max_length_dots: 7086,
  media_shape: "continuous",
  upright_bitmap: false,
};

const QL_PROFILE: PrintModeProfile = {
  id: "ql_62",
  label: "QL 62mm",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  tape_width_mm: 62,
  min_length_dots: 150,
  max_length_dots: 11811,
  media_shape: "continuous",
  upright_bitmap: false,
};

const VC_PROFILE: PrintModeProfile = {
  id: "vc_50",
  label: "VC 50mm",
  head_dpi: 313,
  feed_dpi: 313,
  printable_height_points: 584,
  tape_width_mm: 50,
  min_length_dots: 308,
  max_length_dots: 5232,
  media_shape: "continuous",
  upright_bitmap: false,
};

const DEVICE_CONTEXTS: readonly DeviceContextEntry[] = [
  {
    name: "PT",
    headDpi: 360,
    feedDpi: 360,
    profile: PT_PROFILE,
    capabilities: {
      native: true,
      adapter: "brother_ptouch",
      default_mode_id: "pt_24",
      modes: [PT_PROFILE],
      fields: { margin_mm: { supported: true, min: 1, max: 30 } },
    },
  },
  {
    name: "Epson",
    headDpi: 180,
    feedDpi: 180,
    profile: EPSON_PROFILE,
    capabilities: {
      native: true,
      adapter: "epson_labelworks",
      default_mode_id: "epson_24",
      modes: [EPSON_PROFILE],
      fields: { margin_mm: { supported: false } },
    },
  },
  {
    name: "QL",
    headDpi: 300,
    feedDpi: 300,
    profile: QL_PROFILE,
    capabilities: {
      native: true,
      adapter: "brother_ql",
      default_mode_id: "ql_62",
      modes: [QL_PROFILE],
      fields: { margin_mm: { supported: true, min: 0, max: 30 } },
    },
  },
  {
    name: "VC",
    headDpi: 313,
    feedDpi: 313,
    profile: VC_PROFILE,
    capabilities: {
      native: false,
      adapter: "brother_vc",
      default_mode_id: "vc_50",
      modes: [VC_PROFILE],
      fields: { margin_mm: { supported: false } },
    },
  },
];

function collectFixtureFiles(rootDir: string): string[] {
  const out: string[] = [];
  const walk = (dir: string) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (
        entry.name.endsWith(".json") &&
        !(dir === rootDir && entry.name === "manifest.json")
      ) {
        out.push(full);
      }
    }
  };
  walk(rootDir);
  out.sort();
  return out;
}

function installFontReadinessMock(ready: boolean) {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      if (!ready) {
        Object.defineProperty(canvas, "getContext", {
          configurable: true,
          value: () => null,
        });
      } else {
        let currentFont = "400 16px sans-serif";
        const fakeCtx = {
          get font() {
            return currentFont;
          },
          set font(v: string) {
            currentFont = v;
          },
          textAlign: "left",
          textBaseline: "alphabetic",
          measureText: (text: string) => {
            const px = parseFontPx(currentFont);
            let width = 0;
            for (const ch of text) {
              if (ch === "W" || ch === "M") width += px * 0.95;
              else if (ch === "I" || ch === "l" || ch === "i") width += px * 0.28;
              else width += ch.charCodeAt(0) > 255 ? px : px * 0.62;
            }
            return {
              width,
              actualBoundingBoxAscent: px * 0.8,
              actualBoundingBoxDescent: px * 0.2,
              actualBoundingBoxLeft: 0,
              actualBoundingBoxRight: width,
            } as TextMetrics;
          },
        };
        Object.defineProperty(canvas, "getContext", {
          configurable: true,
          value: () => fakeCtx,
        });
      }
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

const RECORD_A = {
  row: { 批次: "A1", 档号: "D-01", 打印序号: "001", col: "I", v: "I", name: "A" },
  index: 0,
  now: new Date("2026-06-15T09:00:00Z"),
};

const RECORD_B = {
  row: {
    批次: "BATCH-2026-WWWWWWWWWW",
    档号: "ARCHIVE-2026-WWWWWWWWWW",
    打印序号: "99999",
    col: "W".repeat(20),
    v: "W".repeat(20),
    name: "LONG-RECORD-WWWWWWWW",
  },
  index: 7,
  now: new Date("2026-12-31T23:59:59Z"),
};

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("R3c Broad Matrix A: opening all 186 v3 fixtures never mutates design across 4 devices x 2 font states", () => {
  const fixturesDir = path.resolve(__dirname, "../../../../tests/fixtures/unified-editor/v3");
  const manifest = JSON.parse(fs.readFileSync(path.join(fixturesDir, "manifest.json"), "utf8")) as {
    count: number;
    fixtures: Array<{ file: string }>;
  };
  const fixtureFiles = collectFixtureFiles(fixturesDir);
  const fixtures = fixtureFiles.map((file) => {
    const raw = fs.readFileSync(file, "utf8");
    const parsed = JSON.parse(raw) as UnifiedDocument;
    return {
      rel: path.relative(fixturesDir, file).replace(/\\/g, "/"),
      raw,
      expectedJson: serializeUnifiedDocument(parsed),
    };
  });

  it("loads every v3 fixture listed in manifest.json (186 documents)", () => {
    expect(fixtures.length).toBe(manifest.count);
    expect(fixtures.map((f) => f.rel)).toEqual(manifest.fixtures.map((f) => f.file).sort());
  });

  for (const fontReady of [false, true]) {
    for (const device of DEVICE_CONTEXTS) {
      it(`186 fixtures x ${device.name} (${device.headDpi} dpi) x fontReady=${String(fontReady)}: open, browse A->B->A, export verbatim with empty history and pristine state`, () => {
        const restore = installFontReadinessMock(fontReady);
        try {
          const store = createUnifiedEditorStore();
          store.getState().setEditingMediaContext({
            capabilities: device.capabilities,
            profile: device.profile,
          });

          for (const fx of fixtures) {
            clearBarcodeBitmapMetrics();
            const loadRes = store.getState().loadDocument(fx.raw);
            expect(loadRes.ok, `${fx.rel} load failed`).toBe(true);
            expect(store.getState().past.length, `${fx.rel} past empty after load`).toBe(0);
            expect(store.getState().future.length, `${fx.rel} future empty after load`).toBe(0);
            expect(selectUnifiedIsDirty(store.getState()), `${fx.rel} pristine after load`).toBe(
              false,
            );
            expect(selectUnifiedCanUndo(store.getState()), `${fx.rel} canUndo false`).toBe(false);

            const loadedDoc = store.getState().document;
            // Register simulated device-resolution barcode metrics for all standalone barcodes
            for (const obj of loadedDoc.objects) {
              if (obj.type === "barcode" && !obj.table_group) {
                const scale = Math.max(1, obj.scale || 2);
                const wPx = Math.max(29 * scale, Math.round((obj.content.length + 4) * 11 * scale));
                const hPx = Math.max(29 * scale, obj.bar_height || 40);
                registerBarcodeBitmapMetrics(obj.id, {
                  widthPx: wPx,
                  heightPx: hPx,
                  effectiveScale: scale,
                  effectiveHeightPx: obj.bar_height || 40,
                  headDpi: device.headDpi,
                  feedDpi: device.feedDpi,
                });
              }
            }

            // Browse Record A
            store.getState().setTextMeasureContext(RECORD_A);
            const layoutA1 = resolveEffectiveDocumentLayout(store.getState().document, {
              capabilities: device.capabilities,
              profile: device.profile,
              row: RECORD_A.row,
              index: RECORD_A.index,
              now: RECORD_A.now,
              barcodeMetricsById: getAllBarcodeBitmapMetrics(),
              layoutDpi: loadedDoc.canvas.dpi,
            });
            collectDocumentIssues(store.getState().document, {
              capabilities: device.capabilities,
              profile: device.profile,
              dataContext: RECORD_A,
              resolvedLayout: layoutA1,
            });

            // Browse Record B (long record + updated dynamic barcode metrics)
            store.getState().setTextMeasureContext(RECORD_B);
            for (const obj of loadedDoc.objects) {
              if (obj.type === "barcode" && !obj.table_group && obj.content.includes("{{")) {
                registerBarcodeBitmapMetrics(obj.id, {
                  widthPx: 320,
                  heightPx: 44,
                  effectiveScale: Math.max(1, obj.scale || 2),
                  effectiveHeightPx: 36,
                  headDpi: device.headDpi,
                  feedDpi: device.feedDpi,
                });
              }
            }
            const layoutB = resolveEffectiveDocumentLayout(store.getState().document, {
              capabilities: device.capabilities,
              profile: device.profile,
              row: RECORD_B.row,
              index: RECORD_B.index,
              now: RECORD_B.now,
              barcodeMetricsById: getAllBarcodeBitmapMetrics(),
              layoutDpi: loadedDoc.canvas.dpi,
            });
            collectDocumentIssues(store.getState().document, {
              capabilities: device.capabilities,
              profile: device.profile,
              dataContext: RECORD_B,
              resolvedLayout: layoutB,
            });

            // Browse back to Record A (restore A metrics)
            store.getState().setTextMeasureContext(RECORD_A);
            for (const obj of loadedDoc.objects) {
              if (obj.type === "barcode" && !obj.table_group && obj.content.includes("{{")) {
                const scale = Math.max(1, obj.scale || 2);
                const wPx = Math.max(29 * scale, Math.round((obj.content.length + 4) * 11 * scale));
                const hPx = Math.max(29 * scale, obj.bar_height || 40);
                registerBarcodeBitmapMetrics(obj.id, {
                  widthPx: wPx,
                  heightPx: hPx,
                  effectiveScale: scale,
                  effectiveHeightPx: obj.bar_height || 40,
                  headDpi: device.headDpi,
                  feedDpi: device.feedDpi,
                });
              }
            }
            const layoutA2 = resolveEffectiveDocumentLayout(store.getState().document, {
              capabilities: device.capabilities,
              profile: device.profile,
              row: RECORD_A.row,
              index: RECORD_A.index,
              now: RECORD_A.now,
              barcodeMetricsById: getAllBarcodeBitmapMetrics(),
              layoutDpi: loadedDoc.canvas.dpi,
            });

            // Effective layout for Record A must be browse-order-independent
            expect(layoutA2.effectiveDocument, `${fx.rel} A1 vs A2`).toEqual(
              layoutA1.effectiveDocument,
            );

            // Persisted design JSON must be field-for-field identical, history empty, pristine
            const exportedJson = serializeUnifiedDocument(store.getState().document);
            expect(exportedJson, `${fx.rel} exported JSON mutated`).toBe(fx.expectedJson);
            expect(store.getState().past.length, `${fx.rel} past length`).toBe(0);
            expect(store.getState().future.length, `${fx.rel} future length`).toBe(0);
            expect(selectUnifiedIsDirty(store.getState()), `${fx.rel} isDirty`).toBe(false);
          }
        } finally {
          restore();
        }
      });
    }
  }
});
