// @vitest-environment happy-dom
import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  buildInitialDraftSettings,
  serializeSettingsForBackend,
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
  PRINTER_PT,
  PRINTER_QL_BICOLOR,
  PRINTER_VC500W,
} from "../features/print-dialog/unified-print-test-fixtures.ts";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { UnifiedPrintQuickPanel } from "./UnifiedPrintQuickPanel.tsx";
import { useUnifiedPrintState } from "./use-unified-print-state.ts";

afterEach(cleanup);

describe("R4 B1: print draft & quick settings derive from current document", () => {
  it("reproduces B1 review case: VC-500W opening half-cut normal-mode template updates draft, quick panel, and backend payload", () => {
    const docA = makeDoc("full_color");
    const store = createUnifiedEditorStore(docA);
    const vcPrinter = PRINTER_VC500W as unknown as PrinterSummary;
    const vcCaps = CAPS_VC500W as unknown as PrinterPrintCapabilities;

    const { result, rerender } = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store,
          doc,
          selectedPrinter: vcPrinter,
          capabilities: vcCaps,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: store.getState().document, sessionNonce: 0 } },
    );

    expect(result.current.printDraft.mode).toBe("vivid");
    expect(result.current.printDraft.half_cut).toBe(false);
    expect(result.current.printDraft.brightness).toBe(0);
    expect(result.current.printDraft.color_balance).toEqual([0, 0, 0]);

    // Open saved template with normal ("color") mode, half-cut, brightness +2, color_balance [-1, 2, 3]
    const docB = {
      ...makeDoc("full_color"),
      print_prefs: {
        mode: "color" as const,
        cut_mode: "half" as const,
        brightness: 2,
        color_balance: [-1, 2, 3] as [number, number, number],
      },
    };
    act(() => {
      const res = store.getState().loadDocument(docB);
      expect(res.ok).toBe(true);
    });
    rerender({ doc: store.getState().document, sessionNonce: 1 });

    expect(result.current.printDraft.mode).toBe("standard");
    expect(result.current.printDraft.half_cut).toBe(true);
    expect(result.current.printDraft.brightness).toBe(2);
    expect(result.current.printDraft.color_balance).toEqual([-1, 2, 3]);

    const payload = serializeSettingsForBackend(
      result.current.printDraft,
      PRINTER_VC500W,
      CAPS_VC500W,
      store.getState().document,
    );
    expect(payload).toEqual({
      mode: "standard",
      cut_mode: "each_label",
      half_cut: true,
      collate: true,
      brightness: 2,
      color_balance: [-1, 2, 3],
    });

    // Quick settings panel must reflect the loaded document values
    render(
      <UnifiedPrintQuickPanel
        doc={store.getState().document}
        printer={PRINTER_VC500W}
        capabilities={CAPS_VC500W}
        draft={result.current.printDraft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );
    expect(screen.getByTestId("unified-print-mode-color").getAttribute("aria-pressed")).toBe(
      "true",
    );
    expect(screen.getByTestId("unified-print-mode-vivid").getAttribute("aria-pressed")).toBe(
      "false",
    );
    expect(screen.getByTestId("unified-print-cut-half").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByTestId("unified-print-cut-full").getAttribute("aria-pressed")).toBe("false");
  });

  it("never lets stale savedSettings override document-saved VC, bicolor, or mirror settings in buildInitialDraftSettings", () => {
    const vcDoc = {
      ...makeDoc("full_color"),
      print_prefs: {
        mode: "color" as const,
        cut_mode: "half" as const,
        brightness: 2,
        color_balance: [-1, 2, 3] as [number, number, number],
      },
    };
    const vcDraft = buildInitialDraftSettings(PRINTER_VC500W, CAPS_VC500W, vcDoc, {
      mode: "vivid",
      half_cut: false,
      brightness: -3,
      color_balance: [3, 3, 3],
    });
    expect(vcDraft.mode).toBe("standard");
    expect(vcDraft.half_cut).toBe(true);
    expect(vcDraft.brightness).toBe(2);
    expect(vcDraft.color_balance).toEqual([-1, 2, 3]);

    const biNoCutDoc = {
      ...makeDoc("bicolor_black_red"),
      mirror_output: true,
      print_prefs: {
        mode: "vivid" as const,
        cut_mode: "none" as const,
        brightness: 0,
        color_balance: [0, 0, 0] as [number, number, number],
      },
    };
    const biDraft = buildInitialDraftSettings(PRINTER_QL_BICOLOR, CAPS_QL_BICOLOR, biNoCutDoc, {
      cut_mode: "each_label",
      mirror: false,
      bicolor_dither: true,
    });
    expect(biDraft.cut_mode).toBe("none");
    expect(biDraft.mirror).toBe(true);
    // Device-only non-document field still preserved from savedSettings when appropriate
    expect(biDraft.bicolor_dither).toBe(true);

    const ptDoc = { ...makeDoc("monochrome"), mirror_output: false };
    const ptDraft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, ptDoc, {
      mirror: true,
    });
    expect(ptDraft.mirror).toBe(false);
  });

  it("updates printDraft across all three device families on sequential doc loads, undo/redo, and new document", () => {
    // 1. VC-500W: Doc A -> Doc B -> edit -> undo -> redo -> newDocument
    const vcDocA = {
      ...makeDoc("full_color"),
      print_prefs: {
        mode: "color" as const,
        cut_mode: "half" as const,
        brightness: 2,
        color_balance: [-1, 2, 3] as [number, number, number],
      },
    };
    const vcDocB = {
      ...makeDoc("full_color"),
      print_prefs: {
        mode: "vivid" as const,
        cut_mode: "full" as const,
        brightness: -2,
        color_balance: [3, -2, 1] as [number, number, number],
      },
    };
    const vcStore = createUnifiedEditorStore(vcDocA);
    const vcHook = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store: vcStore,
          doc,
          selectedPrinter: PRINTER_VC500W as unknown as PrinterSummary,
          capabilities: CAPS_VC500W as unknown as PrinterPrintCapabilities,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: vcStore.getState().document, sessionNonce: 0 } },
    );
    expect(vcHook.result.current.printDraft.half_cut).toBe(true);
    expect(vcHook.result.current.printDraft.mode).toBe("standard");

    // Load Doc B WITHOUT bumping sessionNonce (direct store.loadDocument) -> still updates!
    act(() => {
      vcStore.getState().loadDocument(vcDocB);
    });
    vcHook.rerender({ doc: vcStore.getState().document, sessionNonce: 0 });
    expect(vcHook.result.current.printDraft.half_cut).toBe(false);
    expect(vcHook.result.current.printDraft.mode).toBe("vivid");
    expect(vcHook.result.current.printDraft.brightness).toBe(-2);
    expect(vcHook.result.current.printDraft.color_balance).toEqual([3, -2, 1]);

    // Mutate print_prefs via quick settings -> undo -> redo
    act(() => {
      vcHook.result.current.patchPrintDraft({ half_cut: true, brightness: 1 }, "half_cut");
    });
    vcHook.rerender({ doc: vcStore.getState().document, sessionNonce: 0 });
    expect(vcStore.getState().document.print_prefs.cut_mode).toBe("half");
    expect(vcHook.result.current.printDraft.half_cut).toBe(true);

    act(() => {
      vcStore.getState().undo();
    });
    vcHook.rerender({ doc: vcStore.getState().document, sessionNonce: 0 });
    expect(vcHook.result.current.printDraft.half_cut).toBe(false);
    expect(vcHook.result.current.printDraft.brightness).toBe(-2);

    act(() => {
      vcStore.getState().redo();
    });
    vcHook.rerender({ doc: vcStore.getState().document, sessionNonce: 0 });
    expect(vcHook.result.current.printDraft.half_cut).toBe(true);
    expect(vcHook.result.current.printDraft.brightness).toBe(1);

    // New document resets back to default full-cut vivid
    act(() => {
      vcStore.getState().newDocument({ colorMode: "full_color" });
    });
    vcHook.rerender({ doc: vcStore.getState().document, sessionNonce: 2 });
    expect(vcHook.result.current.printDraft.half_cut).toBe(false);
    expect(vcHook.result.current.printDraft.mode).toBe("vivid");
    expect(vcHook.result.current.printDraft.brightness).toBe(0);
    expect(vcHook.result.current.printDraft.color_balance).toEqual([0, 0, 0]);
    vcHook.unmount();

    // 2. QL bicolor: Doc A (cut=none, mirror=true) -> Doc B (cut=full, mirror=false)
    const qlDocA = {
      ...makeDoc("bicolor_black_red"),
      mirror_output: true,
      print_prefs: {
        mode: "vivid" as const,
        cut_mode: "none" as const,
        brightness: 0,
        color_balance: [0, 0, 0] as [number, number, number],
      },
    };
    const qlDocB = {
      ...makeDoc("bicolor_black_red"),
      mirror_output: false,
      print_prefs: {
        mode: "vivid" as const,
        cut_mode: "full" as const,
        brightness: 0,
        color_balance: [0, 0, 0] as [number, number, number],
      },
    };
    const qlStore = createUnifiedEditorStore(qlDocA);
    const qlHook = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store: qlStore,
          doc,
          selectedPrinter: PRINTER_QL_BICOLOR as unknown as PrinterSummary,
          capabilities: CAPS_QL_BICOLOR as unknown as PrinterPrintCapabilities,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: qlStore.getState().document, sessionNonce: 0 } },
    );
    expect(qlHook.result.current.printDraft.cut_mode).toBe("none");
    expect(qlHook.result.current.printDraft.mirror).toBe(true);

    act(() => {
      qlStore.getState().loadDocument(qlDocB);
    });
    qlHook.rerender({ doc: qlStore.getState().document, sessionNonce: 1 });
    expect(qlHook.result.current.printDraft.cut_mode).toBe("each_label");
    expect(qlHook.result.current.printDraft.mirror).toBe(false);
    qlHook.unmount();

    // 3. Mono (PT + Epson + FBPL): sequential docs with distinct mirror & margins/size
    const ptDocA = {
      ...makeDoc("monochrome", {
        width_mm: 60,
        height_mm: 24,
        margins_mm: { top: 2, right: 6, bottom: 2, left: 6 },
      }),
      mirror_output: true,
    };
    const ptDocB = {
      ...makeDoc("monochrome", {
        width_mm: 60,
        height_mm: 24,
        margins_mm: { top: 2, right: 3, bottom: 2, left: 3 },
      }),
      mirror_output: false,
    };
    const ptStore = createUnifiedEditorStore(ptDocA);
    const ptHook = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store: ptStore,
          doc,
          selectedPrinter: PRINTER_PT as unknown as PrinterSummary,
          capabilities: CAPS_PT as unknown as PrinterPrintCapabilities,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: ptStore.getState().document, sessionNonce: 0 } },
    );
    expect(ptHook.result.current.printDraft.mirror).toBe(true);
    expect(ptHook.result.current.printDraft.margin_mm).toBeCloseTo(6, 1);

    act(() => {
      ptStore.getState().loadDocument(ptDocB);
    });
    ptHook.rerender({ doc: ptStore.getState().document, sessionNonce: 1 });
    expect(ptHook.result.current.printDraft.mirror).toBe(false);
    expect(ptHook.result.current.printDraft.margin_mm).toBeCloseTo(3, 1);
    ptHook.unmount();

    // Epson + FBPL quick checks
    const epsonDocA = { ...makeDoc("monochrome"), mirror_output: true };
    const epsonDocB = { ...makeDoc("monochrome"), mirror_output: false };
    const epsonStore = createUnifiedEditorStore(epsonDocA);
    const epsonHook = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store: epsonStore,
          doc,
          selectedPrinter: PRINTER_EPSON as unknown as PrinterSummary,
          capabilities: CAPS_EPSON as unknown as PrinterPrintCapabilities,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: epsonStore.getState().document, sessionNonce: 0 } },
    );
    expect(epsonHook.result.current.printDraft.mirror).toBe(true);
    act(() => {
      epsonStore.getState().loadDocument(epsonDocB);
    });
    epsonHook.rerender({ doc: epsonStore.getState().document, sessionNonce: 1 });
    expect(epsonHook.result.current.printDraft.mirror).toBe(false);
    epsonHook.unmount();

    const fbplDocA = {
      ...makeDoc("monochrome", { width_mm: 50, height_mm: 40 }),
      mirror_output: true,
    };
    const fbplDocB = {
      ...makeDoc("monochrome", { width_mm: 80, height_mm: 30 }),
      mirror_output: false,
    };
    const fbplStore = createUnifiedEditorStore(fbplDocA);
    const fbplHook = renderHook(
      ({ doc, sessionNonce }) =>
        useUnifiedPrintState({
          store: fbplStore,
          doc,
          selectedPrinter: PRINTER_FBPL as unknown as PrinterSummary,
          capabilities: CAPS_FBPL as unknown as PrinterPrintCapabilities,
          documentSessionNonce: sessionNonce,
        }),
      { initialProps: { doc: fbplStore.getState().document, sessionNonce: 0 } },
    );
    expect(fbplHook.result.current.printDraft.mirror).toBe(true);
    expect(fbplHook.result.current.printDraft.label_width_mm).toBe(50);
    expect(fbplHook.result.current.printDraft.label_length_mm).toBe(40);
    act(() => {
      fbplStore.getState().loadDocument(fbplDocB);
    });
    fbplHook.rerender({ doc: fbplStore.getState().document, sessionNonce: 1 });
    expect(fbplHook.result.current.printDraft.mirror).toBe(false);
    expect(fbplHook.result.current.printDraft.label_width_mm).toBe(80);
    expect(fbplHook.result.current.printDraft.label_length_mm).toBe(30);
    fbplHook.unmount();
  });
});
