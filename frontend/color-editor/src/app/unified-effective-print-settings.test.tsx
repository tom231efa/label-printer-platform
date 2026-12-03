// @vitest-environment happy-dom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  buildInitialDraftSettings,
  resolveActiveProfile,
  resolveEffectivePrintSettings,
  serializeSettingsForBackend,
  type UnifiedPrintCapabilities,
} from "../features/print-dialog/index.ts";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_IPP,
  PRINTER_PT,
  PRINTER_QL_BICOLOR,
  PRINTER_VC500W,
} from "../features/print-dialog/unified-print-test-fixtures.ts";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { useUnifiedPrintState } from "./use-unified-print-state.ts";

afterEach(cleanup);

function makeMirroredDoc(
  colorMode: UnifiedColorMode,
  canvasOverrides?: Partial<UnifiedDocument["canvas"]>,
): UnifiedDocument {
  return { ...makeDoc(colorMode, canvasOverrides), mirror_output: true };
}

describe("resolveEffectivePrintSettings (Blocker 3 single source of truth)", () => {
  it("resolves mirror strictly once across PT, Epson, QL (mono & bicolor), FBPL, VC-500W, IPP, and unsupported-mirror media", () => {
    const cases = [
      {
        label: "Epson LW-Z5000 landscape",
        doc: makeMirroredDoc("monochrome", { orientation: "landscape" }),
        printer: PRINTER_EPSON,
        caps: CAPS_EPSON,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: false,
      },
      {
        label: "Epson LW-Z5000 portrait",
        doc: makeMirroredDoc("monochrome", {
          width_mm: 24,
          height_mm: 50,
          orientation: "portrait",
        }),
        printer: PRINTER_EPSON,
        caps: CAPS_EPSON,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: true,
      },
      {
        label: "Brother PT landscape",
        doc: makeMirroredDoc("monochrome", { orientation: "landscape" }),
        printer: PRINTER_PT,
        caps: CAPS_PT,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: false,
      },
      {
        label: "Brother PT portrait",
        doc: makeMirroredDoc("monochrome", {
          width_mm: 24,
          height_mm: 50,
          orientation: "portrait",
        }),
        printer: PRINTER_PT,
        caps: CAPS_PT,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: true,
      },
      {
        label: "Brother QL bicolor landscape",
        doc: makeMirroredDoc("bicolor_black_red", {
          width_mm: 50,
          height_mm: 62,
          orientation: "landscape",
        }),
        printer: PRINTER_QL_BICOLOR,
        caps: CAPS_QL_BICOLOR,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: false,
      },
      {
        label: "Brother QL bicolor portrait",
        doc: makeMirroredDoc("bicolor_black_red", {
          width_mm: 62,
          height_mm: 50,
          orientation: "portrait",
        }),
        printer: PRINTER_QL_BICOLOR,
        caps: CAPS_QL_BICOLOR,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: true,
      },
      {
        label: "Brother FBPL upright portrait",
        doc: makeMirroredDoc("monochrome", {
          width_mm: 50,
          height_mm: 80,
          orientation: "portrait",
        }),
        printer: PRINTER_FBPL,
        caps: CAPS_FBPL,
        expectBackend: true,
        expectBitmap: false,
        expectCompensate: false,
      },
      {
        label: "Brother VC-500W full color portrait",
        doc: makeMirroredDoc("full_color", {
          width_mm: 50,
          height_mm: 80,
          orientation: "portrait",
        }),
        printer: PRINTER_VC500W,
        caps: CAPS_VC500W,
        expectBackend: false,
        expectBitmap: true,
        expectCompensate: false,
      },
      {
        label: "IPP generic landscape",
        doc: makeMirroredDoc("monochrome", { orientation: "landscape" }),
        printer: PRINTER_IPP,
        caps: null,
        expectBackend: false,
        expectBitmap: true,
        expectCompensate: false,
      },
      {
        label: "PT FLe (mirror unsupported by backend)",
        doc: makeMirroredDoc("monochrome", {
          width_mm: 21,
          height_mm: 45,
          orientation: "portrait",
        }),
        printer: PRINTER_PT,
        caps: {
          ...CAPS_PT,
          fields: { ...CAPS_PT.fields, mirror: { supported: false } },
        } as UnifiedPrintCapabilities,
        expectBackend: false,
        expectBitmap: true,
        expectCompensate: false,
      },
    ];

    for (const c of cases) {
      const draft = buildInitialDraftSettings(c.printer, c.caps, c.doc);
      const profile = resolveActiveProfile(c.caps, draft);
      const eff = resolveEffectivePrintSettings({
        doc: c.doc,
        draft,
        printer: c.printer,
        capabilities: c.caps,
        profile,
      });
      expect(eff.mirror, c.label).toBe(true);
      expect(eff.backendMirror, c.label).toBe(c.expectBackend);
      expect(eff.bitmapMirror, c.label).toBe(c.expectBitmap);
      expect(eff.backendMirror !== eff.bitmapMirror, `${c.label}: mirror exactly once`).toBe(true);
      expect(eff.compensatePortraitRotationForBackendMirror, c.label).toBe(c.expectCompensate);

      if (c.caps) {
        const serialized = serializeSettingsForBackend(draft, c.printer, c.caps, c.doc);
        if (c.caps.adapter === "brother_vc500w") {
          expect(serialized.mirror, c.label).toBeUndefined();
        } else {
          expect(serialized.mirror, c.label).toBe(c.expectBackend);
        }
      }

      // Local-only rendering (e.g. local mismatch preview / compare pair) always mirrors in bitmap
      const localEff = resolveEffectivePrintSettings({
        doc: c.doc,
        draft,
        printer: c.printer,
        capabilities: c.caps,
        profile,
        forceBitmapMirror: true,
      });
      expect(localEff.backendMirror, `${c.label} local`).toBe(false);
      expect(localEff.bitmapMirror, `${c.label} local`).toBe(true);
    }
  });

  it("bidirectionally binds doc.mirror_output and printDraft.mirror without losing page mirror across printer switches", () => {
    const store = createUnifiedEditorStore(
      makeDoc("monochrome", { width_mm: 50, height_mm: 24, orientation: "landscape" }),
    );
    const epsonPrinter = PRINTER_EPSON as unknown as PrinterSummary;
    const epsonCaps = CAPS_EPSON as unknown as PrinterPrintCapabilities;
    const vcPrinter = PRINTER_VC500W as unknown as PrinterSummary;
    const vcCaps = CAPS_VC500W as unknown as PrinterPrintCapabilities;

    const { result, rerender } = renderHook(
      ({ doc, printer, capabilities }) =>
        useUnifiedPrintState({
          store,
          doc,
          selectedPrinter: printer,
          capabilities,
        }),
      {
        initialProps: {
          doc: store.getState().document,
          printer: epsonPrinter,
          capabilities: epsonCaps,
        },
      },
    );

    expect(result.current.printDraft.mirror).toBe(false);

    // 1. Toggle mirror ON in Page Inspector (store.setMirrorOutput) -> printDraft.mirror follows immediately
    act(() => {
      store.getState().setMirrorOutput(true);
    });
    rerender({
      doc: store.getState().document,
      printer: epsonPrinter,
      capabilities: epsonCaps,
    });
    expect(result.current.printDraft.mirror).toBe(true);

    // 2. Switch to VC-500W (no backend mirror field) -> doc.mirror_output must stay true!
    rerender({
      doc: store.getState().document,
      printer: vcPrinter,
      capabilities: vcCaps,
    });
    expect(store.getState().document.mirror_output).toBe(true);

    // 3. Switch back to Epson -> printDraft.mirror recovers true from doc.mirror_output
    rerender({
      doc: store.getState().document,
      printer: epsonPrinter,
      capabilities: epsonCaps,
    });
    expect(result.current.printDraft.mirror).toBe(true);

    // 4. Toggle mirror OFF from Print Dialog / Quick Panel -> doc.mirror_output follows immediately
    act(() => {
      result.current.patchPrintDraft({ mirror: false }, "mirror");
    });
    rerender({
      doc: store.getState().document,
      printer: epsonPrinter,
      capabilities: epsonCaps,
    });
    expect(store.getState().document.mirror_output).toBe(false);
    expect(result.current.printDraft.mirror).toBe(false);
  });

  it("keeps mirror_output=true when serializing backend preview/submit settings even when toggled from Page Inspector first", () => {
    const doc = makeMirroredDoc("monochrome", {
      width_mm: 50,
      height_mm: 24,
      orientation: "landscape",
    });
    const draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, doc);
    expect(draft.mirror).toBe(true);
    const payload = serializeSettingsForBackend(draft, PRINTER_EPSON, CAPS_EPSON, doc);
    expect(payload.mirror).toBe(true);

    // Turning mirror OFF propagates to backend payload as false
    const offDoc = { ...doc, mirror_output: false };
    const offDraft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, offDoc);
    expect(offDraft.mirror).toBe(false);
    const offPayload = serializeSettingsForBackend(offDraft, PRINTER_EPSON, CAPS_EPSON, offDoc);
    expect(offPayload.mirror).toBe(false);
  });
});
