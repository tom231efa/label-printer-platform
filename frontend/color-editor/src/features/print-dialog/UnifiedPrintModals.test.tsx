// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { ResumeCutModal } from "./ResumeCutModal.tsx";
import { TileSelectModal } from "./TileSelectModal.tsx";
import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { DEFAULT_UNIFIED_DRAFT_SETTINGS } from "./unified-print-settings.ts";
import {
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_FBPL,
  PRINTER_PT,
  PRINTER_QL_BICOLOR,
  PRINTER_TDRJ,
  PRINTER_VC500W,
  SAMPLE_RECOVERY_OPTIONS,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintHostServices } from "./unified-print-types.ts";

afterEach(cleanup);

function makeSimpleHost(): UnifiedPrintHostServices {
  return {
    getPrintCapabilities: vi.fn(async () => CAPS_PT),
    previewPrint: vi.fn(async () => ({
      source_pages: [],
      output_order: [],
      cut_after: [],
      half_cut_after: [],
      half_cut_requested: false,
      profile: CAPS_PT.modes[0],
      priority: 50,
      warnings: [],
      effective_settings: { mode: "standard", cut_mode: "each_label" },
      media_signature: "sig-pt-24-white",
      target_fingerprint: "a".repeat(64),
      dispatch_mode: "fixed",
      auto_distribute: false,
    })) as never,
    submitNativeJob: vi.fn() as never,
    recoverJob: vi.fn(async () => ({ created: true })),
    resolveJob: vi.fn(async () => ({ id: "job-rec-1", status: "completed" })),
  };
}

function FocusTestHarness({ host }: { readonly host: UnifiedPrintHostServices }) {
  const [printOpen, setPrintOpen] = useState(false);
  const [tileOpen, setTileOpen] = useState(false);
  const [resumeOpen, setResumeOpen] = useState(false);
  return (
    <div>
      <button type="button" data-testid="outer-print-trigger" onClick={() => setPrintOpen(true)}>
        open-print
      </button>
      <button type="button" data-testid="outer-tile-trigger" onClick={() => setTileOpen(true)}>
        open-tile
      </button>
      <button type="button" data-testid="outer-resume-trigger" onClick={() => setResumeOpen(true)}>
        open-resume
      </button>
      <UnifiedPrintDialog
        open={printOpen}
        document={makeDoc("monochrome")}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={() => setPrintOpen(false)}
      />
      <TileSelectModal
        open={tileOpen}
        doc={makeDoc("monochrome", { width_mm: 120, height_mm: 48 })}
        capabilities={CAPS_PT}
        profile={CAPS_PT.modes[0] ?? null}
        value={{
          enabled: true,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: null,
        }}
        onApply={vi.fn()}
        onClose={() => setTileOpen(false)}
      />
      <ResumeCutModal
        open={resumeOpen}
        initialOptions={SAMPLE_RECOVERY_OPTIONS}
        host={host}
        onClose={() => setResumeOpen(false)}
      />
    </div>
  );
}

describe("Print modals audit fixes (V-05 / V-11 / V-15 / V-20 / V-22)", () => {
  it("renders TileSelectModal cells with custom checkbox visuals immune to global switch styles (V-05)", () => {
    const onApply = vi.fn();
    render(
      <TileSelectModal
        open
        doc={makeDoc("monochrome", { width_mm: 120, height_mm: 48 })}
        capabilities={CAPS_PT}
        profile={CAPS_PT.modes[0] ?? null}
        value={{
          enabled: true,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: null,
        }}
        onApply={onApply}
        onClose={vi.fn()}
      />,
    );

    const grid = screen.getByTestId("tile-grid");
    expect(grid).toBeTruthy();

    const input1 = screen.getByTestId("tile-cell-1") as HTMLInputElement;
    expect(input1.type).toBe("checkbox");
    expect(input1.getAttribute("role")).toBeNull();
    expect(input1.checked).toBe(true);

    // Custom checkbox box renders visually instead of native switch-hijacked checkbox
    const box1 = screen.getByTestId("tile-cell-box-1");
    expect(box1.querySelector("svg")).not.toBeNull();

    // Toggling unchecks cell 1 and removes the checkmark SVG
    fireEvent.click(input1);
    expect(input1.checked).toBe(false);
    expect(box1.querySelector("svg")).toBeNull();
  });

  it("moves focus inside, traps Tab, closes on Esc, and restores trigger focus across all 3 modals (V-11)", async () => {
    const host = makeSimpleHost();
    render(<FocusTestHarness host={host} />);

    for (const [triggerId, modalId] of [
      ["outer-tile-trigger", "tile-select-modal"],
      ["outer-resume-trigger", "resume-cut-modal"],
      ["outer-print-trigger", "unified-print-dialog"],
    ] as const) {
      const trigger = screen.getByTestId(triggerId);
      trigger.focus();
      expect(document.activeElement).toBe(trigger);

      fireEvent.click(trigger);
      const backdrop = await screen.findByTestId(modalId);
      const dialog = backdrop.querySelector('[role="dialog"]') as HTMLElement;
      expect(dialog).not.toBeNull();
      // 1. Focus moves inside dialog on open
      expect(dialog.contains(document.activeElement)).toBe(true);

      // 2. Shift+Tab from first focusable wraps to last focusable inside dialog
      const focusables = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), [tabindex]:not([tabindex="-1"])',
        ),
      );
      expect(focusables.length).toBeGreaterThan(1);
      focusables[0]?.focus();
      fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
      expect(document.activeElement).toBe(focusables[focusables.length - 1]);

      // 3. Forward Tab from last focusable wraps back to first focusable inside dialog
      fireEvent.keyDown(window, { key: "Tab" });
      expect(document.activeElement).toBe(focusables[0]);

      // 4. Esc closes modal and restores focus to trigger
      fireEvent.keyDown(window, { key: "Escape" });
      await waitFor(() => expect(screen.queryByTestId(modalId)).toBeNull());
      expect(document.activeElement).toBe(trigger);
    }

    // Nested modal focus chain: outer trigger -> PrintDialog -> TileSelectModal -> Esc -> tile btn -> Esc -> outer trigger
    // Also verify a pre-registered global bubbling Escape listener (like UnifiedRibbon closeTopmostModal) is NOT triggered while a print submodal intercepts Esc.
    const globalBubblingEsc = vi.fn();
    const onGlobalKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") globalBubblingEsc();
    };
    window.addEventListener("keydown", onGlobalKey);
    try {
      const printTrigger = screen.getByTestId("outer-print-trigger");
      printTrigger.focus();
      fireEvent.click(printTrigger);
      await screen.findByTestId("unified-print-dialog");
      const tileBtn = await screen.findByTestId("open-tiling-modal-btn");
      tileBtn.focus();
      fireEvent.click(tileBtn);
      const tileModal = await screen.findByTestId("tile-select-modal");
      const tileDialog = tileModal.querySelector('[role="dialog"]') as HTMLElement;
      expect(tileDialog.contains(document.activeElement)).toBe(true);

      fireEvent.keyDown(window, { key: "Escape" });
      await waitFor(() => expect(screen.queryByTestId("tile-select-modal")).toBeNull());
      expect(screen.getByTestId("unified-print-dialog")).toBeTruthy();
      expect(document.activeElement).toBe(tileBtn);
      expect(globalBubblingEsc).not.toHaveBeenCalled();

      fireEvent.keyDown(window, { key: "Escape" });
      await waitFor(() => expect(screen.queryByTestId("unified-print-dialog")).toBeNull());
      expect(document.activeElement).toBe(printTrigger);
      expect(globalBubblingEsc).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener("keydown", onGlobalKey);
    }
  });

  it("uses borderless IconButton close controls with title tooltips in all 3 modals (V-15)", () => {
    const host = makeSimpleHost();
    render(
      <div>
        <UnifiedPrintDialog
          open
          document={makeDoc("monochrome")}
          printers={[PRINTER_PT]}
          selectedPrinterId="pt-1"
          onSelectPrinter={vi.fn()}
          host={host}
          onClose={vi.fn()}
        />
        <TileSelectModal
          open
          doc={makeDoc("monochrome")}
          capabilities={CAPS_PT}
          profile={CAPS_PT.modes[0] ?? null}
          value={{
            enabled: false,
            width_mm: 60,
            height_mm: 24,
            overlap_mm: 0,
            selected_tiles: null,
          }}
          onApply={vi.fn()}
          onClose={vi.fn()}
        />
        <ResumeCutModal
          open
          initialOptions={SAMPLE_RECOVERY_OPTIONS}
          host={host}
          onClose={vi.fn()}
        />
      </div>,
    );

    for (const testId of ["unified-print-close-btn", "tile-close-btn", "resume-close-btn"]) {
      const btn = screen.getByTestId(testId);
      expect(btn.getAttribute("title")).toBe("关闭");
      expect(btn.getAttribute("aria-label")).toBe("关闭");
      // Uses IconButton ghost style instead of boxed .btn/.btnSmall
      expect(btn.className).not.toMatch(/\bbtnSmall\b/);
      const svg = btn.querySelector("svg");
      expect(svg?.getAttribute("viewBox")).toBe("0 0 20 20");
    }
  });

  it("unifies print dialog icons on 20x20 viewBox with 1.5 stroke and adds title tooltips to icon/symbol buttons (V-20)", async () => {
    const host = makeSimpleHost();
    const { container } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    await screen.findByTestId("vendor-options-brother_raster");

    // Preview prev/next buttons and copies −/+ steppers all expose short Chinese tooltips
    expect(screen.getByLabelText("上一张").getAttribute("title")).toBe("上一张");
    expect(screen.getByLabelText("下一张").getAttribute("title")).toBe("下一张");
    expect(screen.getByLabelText("减一份").getAttribute("title")).toBe("减一份");
    expect(screen.getByLabelText("加一份").getAttribute("title")).toBe("加一份");

    // No 16x16 icons remain in the print dialog icon set
    const svgs = Array.from(container.querySelectorAll("svg"));
    expect(svgs.length).toBeGreaterThan(0);
    for (const svg of svgs) {
      expect(svg.getAttribute("viewBox")).not.toBe("0 0 16 16");
    }
  });

  it("renders high-contrast inner stroke on dark-on-dark and light-on-light supply swatches (V-16)", async () => {
    const darkOnDarkCaps = {
      ...CAPS_PT,
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      loaded_media: {
        width_mm: 24,
        media_type: 0,
        appearance: {
          kind: "tape",
          width_mm: 24,
          tape: { name: "黑色", rgb: "#000000", finish: "plain" },
          text: { name: "黑色", rgb: "#000000", finish: "plain" },
        },
      },
    };
    const host: UnifiedPrintHostServices = {
      ...makeSimpleHost(),
      getPrintCapabilities: vi.fn(async () => darkOnDarkCaps),
    };
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[{ ...PRINTER_PT, id: "lw-1", adapter: "epson_labelworks", model: "LW-Z5000" }]}
        selectedPrinterId="lw-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    const swatch = await screen.findByTestId("supply-swatch-svg");
    const bars = swatch.querySelectorAll('[data-swatch-bar="true"]');
    expect(bars.length).toBe(2);
    // Dark-on-dark bars must carry a high-contrast light stroke so they never collapse into a black rectangle
    expect(bars[0]?.getAttribute("stroke")).toBeTruthy();
    expect(bars[0]?.getAttribute("stroke")).not.toBe("none");
  });

  it("displays readable media names for TD-RJ and QL instead of raw codes, and tucks long notes behind info icons (V-18)", async () => {
    const tdrjCaps = {
      ...CAPS_TDRJ,
      fields: {
        ...CAPS_TDRJ.fields,
        media_code: {
          supported: true,
          synthesis_supported: true,
          allow_raw: true,
          values: [
            {
              paper_id: 426,
              code: "426",
              name: "RD 58mm",
              sensor_mode: "continuous",
              width_mm: 58,
              length_mm: null,
            },
            {
              paper_id: 420,
              code: "420",
              name: "RD 102mm x 152mm",
              sensor_mode: "die_cut",
              width_mm: 101.6,
              length_mm: 152.4,
            },
          ],
        },
      },
    };
    const qlCaps = {
      ...CAPS_QL_BICOLOR,
      fields: {
        ...CAPS_QL_BICOLOR.fields,
        media_code: {
          supported: true,
          locked: false,
          values: [
            { code: "62", name: "62 mm", kind: "continuous", width_mm: 62, length_mm: null },
            { code: "29x90", name: "29×90 mm", kind: "die_cut", width_mm: 29, length_mm: 90 },
          ],
        },
      },
    };
    const fbplCaps = {
      ...CAPS_FBPL,
      persistent_settings_note: "切刀与撕纸设置将保留至下次打印",
    };

    const capsMap: Record<string, typeof CAPS_PT> = {
      [PRINTER_TDRJ.id]: tdrjCaps,
      [PRINTER_QL_BICOLOR.id]: qlCaps,
      [PRINTER_FBPL.id]: fbplCaps,
      [PRINTER_VC500W.id]: CAPS_VC500W,
    };
    const host: UnifiedPrintHostServices = {
      ...makeSimpleHost(),
      getPrintCapabilities: vi.fn(async (id: string) => capsMap[id] ?? CAPS_PT),
    };

    // 1. TD-RJ media labels (58 mm 连续卷 & 102 × 152 mm 模切, never raw "426" or "RD ")
    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_TDRJ, PRINTER_QL_BICOLOR, PRINTER_FBPL, PRINTER_VC500W]}
        selectedPrinterId={PRINTER_TDRJ.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    const tdrjSelect = (await screen.findByTestId("tdrj-media-select")) as HTMLSelectElement;
    const tdrjOpt426 = tdrjSelect.querySelector('option[value="426"]');
    const tdrjOpt420 = tdrjSelect.querySelector('option[value="420"]');
    expect(tdrjOpt426?.textContent).toBe("58 mm 连续卷");
    expect(tdrjOpt420?.textContent).toBe("102 × 152 mm 模切");
    expect(tdrjOpt420?.parentElement?.getAttribute("label")).toBe("模切标签");

    // 2. QL media labels ("62 mm 连续卷", never bare "62")
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("bicolor_black_red")}
        printers={[PRINTER_TDRJ, PRINTER_QL_BICOLOR, PRINTER_FBPL, PRINTER_VC500W]}
        selectedPrinterId={PRINTER_QL_BICOLOR.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    const qlSelect = (await screen.findByTestId("ql-media-code-select")) as HTMLSelectElement;
    expect(qlSelect.querySelector('option[value="62"]')?.textContent).toBe("62 mm 连续卷");
    expect(qlSelect.querySelector('option[value="29x90"]')?.textContent).toBe("29 × 90 mm 模切");

    // 3. FBPL persistent note is tucked behind info icon, not shown permanently
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_TDRJ, PRINTER_QL_BICOLOR, PRINTER_FBPL, PRINTER_VC500W]}
        selectedPrinterId={PRINTER_FBPL.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await screen.findByTestId("vendor-fbpl-fields");
    expect(screen.queryByText("切刀与撕纸设置将保留至下次打印")).toBeNull();
    const fbplInfoBtn = screen.getByTestId("vendor-persistent-note-btn");
    fireEvent.click(fbplInfoBtn);
    expect(screen.getByText("切刀与撕纸设置将保留至下次打印")).toBeTruthy();

    // 4. VC-500W multi-copy note is tucked behind info icon, not shown permanently
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("full_color")}
        printers={[PRINTER_TDRJ, PRINTER_QL_BICOLOR, PRINTER_FBPL, PRINTER_VC500W]}
        selectedPrinterId={PRINTER_VC500W.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await screen.findByTestId("vendor-vc500w-fields");
    expect(screen.queryByText("多份非末张自动半切")).toBeNull();
    const vcNoteBtn = screen.getByTestId("vc500w-multicopy-note-btn");
    // Must sit immediately beside the cut-mode label (not pushed to the far right edge)
    expect(vcNoteBtn.parentElement?.previousElementSibling?.textContent).toBe("切割方式");
    fireEvent.click(vcNoteBtn);
    expect(screen.getByText("多份非末张自动半切")).toBeTruthy();
  });

  it("fixes V-22: cut-mode graphics on VC-500W/TD-RJ, margin unit & rounding, downgrade preview hint without duplicate CTA, and single primary button in ResumeCutModal", async () => {
    const ptCapsWithFloatMargin = {
      ...CAPS_PT,
      default_settings: { ...CAPS_PT.default_settings, margin_mm: 1.987654 },
    };
    const capsMap: Record<string, typeof CAPS_PT> = {
      [PRINTER_PT.id]: ptCapsWithFloatMargin,
      [PRINTER_VC500W.id]: CAPS_VC500W,
      [PRINTER_TDRJ.id]: CAPS_TDRJ,
    };
    const host: UnifiedPrintHostServices = {
      ...makeSimpleHost(),
      getPrintCapabilities: vi.fn(async (id: string) => capsMap[id] ?? CAPS_PT),
    };

    // 1. VC-500W cut buttons include CutModeGraphic SVGs
    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("full_color")}
        printers={[PRINTER_VC500W, PRINTER_TDRJ, PRINTER_PT]}
        selectedPrinterId={PRINTER_VC500W.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    const vcFull = await screen.findByTestId("vc500w-cut-full");
    const vcHalf = screen.getByTestId("vc500w-cut-half");
    expect(vcFull.querySelector("svg")).not.toBeNull();
    expect(vcHalf.querySelector("svg")).not.toBeNull();

    // 2. TD-4550DNWB cut buttons include CutModeGraphic SVGs
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_VC500W, PRINTER_TDRJ, PRINTER_PT]}
        selectedPrinterId={PRINTER_TDRJ.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    const tdrjCutGrid = await screen.findByTestId("tdrj-cut-controls");
    expect(tdrjCutGrid.querySelectorAll("button svg").length).toBeGreaterThanOrEqual(2);

    // 3. PT margin shows (mm) unit and <= 2 decimals; full-color doc on mono PT shows preview downgrade hint and only 1 降级并继续 button
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("full_color")}
        printers={[PRINTER_VC500W, PRINTER_TDRJ, PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onRequestColorDowngrade={vi.fn(() => ({ status: "pending_downgrade" as const }))}
        onClose={vi.fn()}
      />,
    );
    await screen.findByTestId("color-downgrade-banner");
    await screen.findByTestId("vendor-options-brother_raster");
    expect(screen.getByTestId("preview-downgrade-hint").textContent).toBe("确认降级后生成预览");
    expect(screen.getAllByRole("button", { name: /降级并继续/ })).toHaveLength(1);

    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    const marginInput = screen.getByLabelText("设备边距 (mm)") as HTMLInputElement;
    expect(marginInput.value).toBe("1.99");

    // 4. ResumeCutModal footer has at most ONE primaryBtn
    cleanup();
    render(
      <ResumeCutModal
        open
        initialOptions={SAMPLE_RECOVERY_OPTIONS}
        host={host}
        onClose={vi.fn()}
      />,
    );
    const retryBtn = screen.getByTestId("resume-retry-btn");
    const switchBtn = screen.getByTestId("resume-switch-btn");
    const primaryCount = [retryBtn, switchBtn].filter((btn) =>
      btn.className.includes("primaryBtn"),
    ).length;
    expect(primaryCount).toBe(1);
  });

  it("syncs UnifiedPrintPreviewPane physical dimensions with mm / in unit setting (V-23)", async () => {
    const host = makeSimpleHost();
    const doc = makeDoc("monochrome", { width_mm: 50.8, height_mm: 25.4 });
    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={doc}
        unit="mm"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("preview-physical-size").textContent).toBe("50.8 × 25.4 mm");

    rerender(
      <UnifiedPrintDialog
        open
        document={doc}
        unit="in"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("preview-physical-size").textContent).toBe("2 × 1 in");
  });

  it("removes redundant sync button when printers exist while keeping empty-state sync action (V-26)", () => {
    const host: UnifiedPrintHostServices = {
      ...makeSimpleHost(),
      syncPrinters: vi.fn(async () => {}),
    };
    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("uprint-sync-btn")).toBeNull();

    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[]}
        selectedPrinterId={null}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    expect(screen.getByTestId("empty-printers-actions").querySelector("button")).not.toBeNull();
  });

  it("ensures disabled buttons in print/tile/resume modals avoid double-fading opacity and override global button:disabled (V-13)", () => {
    const dialogCss = readFileSync(
      join(import.meta.dirname, "UnifiedPrintDialog.module.css"),
      "utf8",
    );
    const modalsCss = readFileSync(
      join(import.meta.dirname, "UnifiedPrintModals.module.css"),
      "utf8",
    );

    expect(dialogCss).toContain("button.btn:disabled");
    expect(dialogCss).toContain("button.btn.primaryBtn:disabled");
    expect(dialogCss).toContain("button.btn.dangerBtn:disabled");
    expect(dialogCss).toContain("button.segBtn:disabled");
    expect(dialogCss).toContain("button.stepBtn:disabled");
    expect(modalsCss).toContain("button.cutCard:disabled");

    // No disabled rule in print dialog CSS should rely on low opacity (< 1) over global button:disabled
    expect(dialogCss).not.toMatch(/:disabled\s*\{[^}]*opacity:\s*0\./);
    expect(modalsCss).not.toMatch(/:disabled\s*\{[^}]*opacity:\s*0\./);
  });

  it("hides Retry button on empty-canvas preview errors while keeping Retry on transient errors (V-33)", () => {
    const emptyDoc = makeDoc("monochrome");
    const store = createUnifiedEditorStore(emptyDoc);
    store.getState().createAndAddObject("text", { content: "Hello" });
    const nonEmptyDoc = store.getState().document;

    const baseProps = {
      preview: null,
      loading: false,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: { enabled: false, width_mm: 60, height_mm: 24, overlap_mm: 0, selected_tiles: null },
      tilingSupported: false,
      activeResume: null,
      canOpenResume: false,
      canMatchDevice: false,
      matchingDevice: false,
      diagnostics: [],
      monoComparePair: null,
      onRetryPreview: vi.fn(),
      onOpenTiling: vi.fn(),
      onOpenResume: vi.fn(),
      onMatchDevice: vi.fn(),
      onToggleMonoCompare: vi.fn(),
    };

    // 1. Empty canvas -> hide Retry button for both concise "标签没有内容" and legacy wording
    const { rerender } = render(
      <UnifiedPrintPreviewPane {...baseProps} doc={emptyDoc} error="标签没有内容" />,
    );
    expect(screen.getByTestId("preview-error").textContent).toBe("标签没有内容");
    expect(screen.queryByRole("button", { name: "重试" })).toBeNull();

    rerender(<UnifiedPrintPreviewPane {...baseProps} doc={nonEmptyDoc} error="标签没有内容" />);
    expect(screen.queryByRole("button", { name: "重试" })).toBeNull();

    // 2. Transient backend/render error on non-empty canvas -> keep Retry button
    rerender(<UnifiedPrintPreviewPane {...baseProps} doc={nonEmptyDoc} error="网络超时" />);
    expect(screen.getByRole("button", { name: "重试" })).toBeTruthy();
  });
});
