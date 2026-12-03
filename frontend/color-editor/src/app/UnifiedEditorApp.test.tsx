// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnifiedCanvasObjectRenderProps } from "../canvas/guides/unified-stage-helpers.ts";
import type { CanvasNodeRenderIssueHandler } from "../canvas/nodes/node-render-fallback.ts";
import { createCustomFontRegistry, createMemoryFontStorage } from "../features/fonts/index.ts";
import { UNIFIED_RIBBON_TABS } from "../features/ribbon/index.ts";
import {
  createUnifiedHostEventBus,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";
import type { UnifiedPrintDialogSlotContext } from "./unified-print-slot.ts";

const stageCapture: {
  renderObjectNode: ((props: UnifiedCanvasObjectRenderProps) => ReactElement | null) | null;
} = { renderObjectNode: null };

function getCapturedRenderObjectNode():
  | ((props: UnifiedCanvasObjectRenderProps) => ReactElement | null)
  | null {
  return stageCapture.renderObjectNode;
}

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: {
    readonly document: { readonly objects: readonly { readonly id: string }[] };
    readonly selectedIds: readonly string[];
    readonly renderObjectNode?: (props: UnifiedCanvasObjectRenderProps) => ReactElement | null;
  }) => {
    stageCapture.renderObjectNode = props.renderObjectNode ?? null;
    return (
      <div
        data-testid="mock-unified-stage-canvas"
        data-object-count={props.document.objects.length}
        data-selected-count={props.selectedIds.length}
      />
    );
  },
}));

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
  };
}

const TEST_PRINTERS: readonly PrinterSummary[] = [
  {
    id: "vc-1",
    name: "VC-500W",
    adapter: "brother_vc500w",
    enabled: true,
    status: "ready",
    color_capability: "full_color_rgb24",
    media_width_mm: 50,
  },
  {
    id: "ql-1",
    name: "QL-820NWB",
    adapter: "brother_ql",
    enabled: true,
    status: "ready",
    color_capability: "bicolor_black_red",
    roll_media_kind: "dk_2251_bicolor",
    roll_media_confirmable: true,
    media_width_mm: 62,
  },
  {
    id: "pt-1",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
];

function setupApp(
  options: { readonly withPrintSlot?: boolean; readonly printers?: readonly PrinterSummary[] } = {},
) {
  const eventBus = createUnifiedHostEventBus();
  const printers = [...(options.printers ?? TEST_PRINTERS)];
  const navigated: string[] = [];
  const toasts: string[] = [];

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
      const method = String(init?.method ?? "GET").toUpperCase();
      if (path.startsWith("/api/barcodes")) {
        return {
          items: [
            {
              id: "QR_CODE",
              name: "QR Code",
              group: "2d",
              group_label: "二维码",
              two_dimensional: true,
              supports_bar_height: false,
              supports_include_text: false,
              supports_mm_size: true,
              narrow_bar_mm_range: [0.2, 2],
              bar_height_mm_range: null,
              options: [],
            },
          ],
          unsupported_official: [],
        } as T;
      }
      if (path.startsWith("/api/label-types")) {
        return { items: [] } as T;
      }
      if (path.startsWith("/api/templates") && method === "GET") {
        return { items: [] } as T;
      }
      if (path.startsWith("/api/templates") && method === "POST") {
        const body = JSON.parse(String(init?.body ?? "{}")) as { name: string; document: unknown };
        return {
          id: "tpl-created-1",
          name: body.name,
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          document: body.document,
        } as T;
      }
      if (path.startsWith("/api/drafts") && method === "GET") {
        return { items: [] } as T;
      }
      if (path.startsWith("/api/datasets") && method === "GET") {
        return { items: [] } as T;
      }
      if (path.includes("/print-capabilities")) {
        const id = path.split("/")[3] ?? "";
        const found = printers.find((p) => p.id === id);
        const isVc = found?.adapter === "brother_vc500w";
        return {
          adapter: found?.adapter ?? "brother_raster",
          model: found?.name ?? "PT",
          native: true,
          color_capability: found?.color_capability ?? "monochrome_1bit",
          roll_media_kind: found?.roll_media_kind,
          roll_media_confirmable: found?.roll_media_confirmable,
          default_settings: isVc
            ? {
                mode: "vivid",
                cut_mode: "each_label",
                half_cut: false,
                collate: true,
                brightness: 0,
                color_balance: [0, 0, 0],
              }
            : {
                mode: "standard",
                cut_mode: "each_label",
                mirror: false,
                reverse_order: false,
                collate: false,
              },
          modes: [
            {
              adapter: found?.adapter ?? "brother_raster",
              model: found?.name ?? "PT",
              id: isVc ? "vivid" : "standard",
              label: isVc ? "鲜艳" : "标准",
              feed_dpi: isVc ? 320 : 360,
              head_dpi: isVc ? 320 : 360,
              printable_height_points: isVc ? 616 : 256,
              min_length_dots: 64,
              max_length_dots: 5000,
              total_max_length_dots: 5000,
              margin_dots: 0,
              actual_margin_mm: 0,
              tape_width_mm: found?.media_width_mm ?? 24,
              cross_min_margin_mm: 0,
            },
          ],
          fields: isVc
            ? {
                mode: { supported: true, values: ["vivid", "standard"] },
                cut_mode: { supported: true, values: ["each_label"] },
                half_cut: { supported: true },
                brightness: { supported: true, min: -3, max: 3, step: 1 },
                color_balance: { supported: true, min: -3, max: 3, step: 1 },
              }
            : {
                mode: { supported: true, values: ["standard"] },
                cut_mode: {
                  supported: true,
                  values: ["each_label", "after_job", "every_n", "none"],
                },
                mirror: { supported: true },
                reverse_order: { supported: true },
                collate: { supported: true },
              },
        } as T;
      }
      if (path.startsWith("/api/jobs/") && path.endsWith("/recovery")) {
        return {
          job: {
            id: "job-rec-99",
            printer_id: "pt-1",
            name: "待恢复任务",
            document_format: "application/vnd.label-printer.native",
            copies: 1,
            status: "failed",
            created_at: 1000,
            updated_at: 1001,
            payload_sha256: "0".repeat(64),
            payload_bytes: 16,
            detail: "测试断切",
            native: {
              settings: { mode: "standard", cut_mode: "each_label" },
              source_pages: 4,
              output_pages: 4,
              codec_version: 1,
              media_signature: "sig-pt-24",
            },
          },
          can_recover: true,
          already_handled: false,
          is_native: true,
          total_pages: 4,
          confirmed_pages: 1,
          confirmed_known: true,
          default_resume_page: 2,
          page_start_global: 1,
          page_end_global: 4,
          strategy: "model_and_media",
          original_printer: {
            printer_id: "pt-1",
            name: "PT-P950NW",
            status: "ready",
            can_retry: true,
            reasons: [],
            target_fingerprint: "fp-pt-1",
            media_signature: "sig-pt-24",
          },
          candidates: [],
        } as T;
      }
      if (path.includes("/media")) {
        const id = path.split("/")[3] ?? "";
        const found = printers.find((p) => p.id === id);
        return {
          source: "probe",
          recognized: true,
          width_mm: found?.media_width_mm ?? 24,
          roll_media_kind: found?.roll_media_kind,
          roll_media_confirmable: found?.roll_media_confirmable,
        } as T;
      }
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => printers,
    getDefaultStrategy: () => "least_loaded",
    toast: (msg) => {
      toasts.push(msg);
    },
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: (hash) => {
      navigated.push(hash);
    },
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store, {
    storage: createMemoryStorage(),
  });
  const fontRegistry = createCustomFontRegistry({ storage: createMemoryFontStorage() });

  let lastPrintCtx: UnifiedPrintDialogSlotContext | null = null;
  const renderPrintDialog = options.withPrintSlot
    ? (ctx: UnifiedPrintDialogSlotContext) => {
        lastPrintCtx = ctx;
        if (!ctx.open) return null;
        return (
          <div data-testid="injected-print-dialog">
            <button type="button" data-testid="injected-print-close" onClick={ctx.onClose}>
              close
            </button>
          </div>
        );
      }
    : undefined;

  const view = render(
    <UnifiedEditorApp
      store={store}
      controller={controller}
      fontRegistry={fontRegistry}
      renderPrintDialog={renderPrintDialog}
    />,
  );

  return {
    view,
    store,
    controller,
    eventBus,
    navigated,
    toasts,
    getLastPrintCtx: () => lastPrintCtx,
  };
}

afterEach(() => {
  cleanup();
});

describe("UnifiedEditorApp integration wiring", () => {
  it("wires default UnifiedPrintDialog by default, switches all 7 ribbon tabs, and supports custom slot override", async () => {
    const { controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1" });
    });

    const appRoot = screen.getByTestId("unified-editor-app");
    expect(appRoot.getAttribute("data-unified-editor-ready")).toBe("true");
    expect(appRoot.getAttribute("data-host-active")).toBe("true");
    expect(appRoot.getAttribute("data-print-slot")).toBe("ready");
    const defaultPrintBtn = screen.getByTestId("topbar-print") as HTMLButtonElement;
    expect(defaultPrintBtn.disabled).toBe(false);

    fireEvent.click(defaultPrintBtn);
    expect(await screen.findByTestId("unified-print-dialog")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-print-close-btn"));
    expect(screen.queryByTestId("unified-print-dialog")).toBeNull();

    for (const tabId of UNIFIED_RIBBON_TABS) {
      fireEvent.click(screen.getByTestId(`ribbon-tab-${tabId}`));
      expect(screen.getByTestId(`ribbon-panel-${tabId}`)).toBeTruthy();
    }
    controller.dispose();
    cleanup();

    const withSlot = setupApp({ withPrintSlot: true });
    await act(async () => {
      await withSlot.controller.activate({ printerId: "vc-1" });
    });
    expect(screen.getByTestId("unified-editor-app").getAttribute("data-print-slot")).toBe("ready");
    const printBtn = screen.getByTestId("topbar-print") as HTMLButtonElement;
    expect(printBtn.disabled).toBe(false);
    fireEvent.click(printBtn);
    expect(screen.getByTestId("injected-print-dialog")).toBeTruthy();
    expect(withSlot.getLastPrintCtx()?.selectedPrinterId).toBe("vc-1");
    expect(withSlot.getLastPrintCtx()?.store).toBe(withSlot.store);
    expect(withSlot.getLastPrintCtx()?.dataMerge).toBeDefined();
    expect(withSlot.getLastPrintCtx()?.colorModeController).toBeDefined();
    fireEvent.click(screen.getByTestId("injected-print-close"));
    expect(screen.queryByTestId("injected-print-dialog")).toBeNull();
    withSlot.controller.dispose();
  });

  it("shares print settings draft between 14th inspector panel and UnifiedPrintDialog, shares tiling state, and opens recovery modal on recovery route", async () => {
    const { controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    // 1. Toggle mirror in 14th inspector panel -> visible inside UnifiedPrintDialog
    fireEvent.click(screen.getByTestId("topbar-print-quick-settings"));
    await waitFor(() => {
      expect(screen.getByTestId("inspector-unified-print")).toBeTruthy();
    });
    fireEvent.click(screen.getByTestId("unified-print-mirror"));
    fireEvent.click(screen.getByTestId("unified-print-open-dialog"));
    await waitFor(() => {
      expect(screen.getByTestId("unified-print-dialog")).toBeTruthy();
    });
    const moreToggle = await screen.findByTestId("vendor-more-toggle");
    fireEvent.click(moreToggle);
    await waitFor(() => {
      expect(screen.getByTestId("vendor-mirror-toggle").getAttribute("aria-checked")).toBe("true");
    });
    // Toggle mirror back off inside dialog -> reflected in 14th inspector panel
    fireEvent.click(screen.getByTestId("vendor-mirror-toggle"));
    fireEvent.click(screen.getByTestId("unified-print-close-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("unified-print-mirror").getAttribute("aria-checked")).toBe("false");
    });

    // 2. Enable tiling in Page ribbon -> same tiling state visible inside UnifiedPrintDialog
    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    fireEvent.click(screen.getByTestId("ribbon-page-tiling"));
    expect(await screen.findByTestId("tile-select-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("tile-enable-toggle"));
    fireEvent.change(screen.getByTestId("tile-width-input"), { target: { value: "30" } });
    fireEvent.change(screen.getByTestId("tile-height-input"), { target: { value: "12" } });
    fireEvent.click(screen.getByTestId("tile-apply-btn"));
    expect(screen.queryByTestId("tile-select-modal")).toBeNull();

    fireEvent.click(screen.getByTestId("topbar-print"));
    await waitFor(() => expect(screen.getByTestId("open-tiling-modal-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("open-tiling-modal-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("tile-enable-toggle").getAttribute("aria-checked")).toBe("true");
      expect((screen.getByTestId("tile-width-input") as HTMLInputElement).value).toBe("30");
    });
    fireEvent.click(screen.getByTestId("tile-apply-btn"));
    fireEvent.click(screen.getByTestId("unified-print-close-btn"));

    // 3. Activate with recoveryJobId -> opens UnifiedPrintDialog and ResumeCutModal automatically
    await act(async () => {
      await controller.activate({ recoveryJobId: "job-rec-99" });
    });
    await waitFor(() => {
      expect(screen.getByTestId("unified-print-dialog")).toBeTruthy();
      expect(screen.getByTestId("resume-cut-modal")).toBeTruthy();
    });

    controller.dispose();
  });

  it("reaches all 14 inspector states including print quick settings", async () => {
    const { store, controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1" });
    });

    const expectTarget = (target: string) =>
      waitFor(() => {
        expect(screen.getByTestId("unified-inspector").getAttribute("data-inspector-target")).toBe(
          target,
        );
      });

    // 1. page
    await expectTarget("page");

    // 2-10: single object types
    let textId = "";
    let shapeId = "";
    act(() => {
      const r = store.getState().createAndAddObject("text", undefined, { select: true });
      if (r.ok) textId = r.value.id;
    });
    await expectTarget("text");

    act(() => {
      store.getState().createAndAddObject("datetime", undefined, { select: true });
    });
    await expectTarget("datetime");

    act(() => {
      const r = store.getState().createAndAddObject(
        "image",
        {
          asset_id: "0123456789abcdef0123456789abcdef",
          natural_width: 120,
          natural_height: 80,
        },
        { select: true },
      );
      expect(r.ok).toBe(true);
    });
    await expectTarget("image");

    act(() => {
      const r = store.getState().createAndAddObject("shape", undefined, { select: true });
      if (r.ok) shapeId = r.value.id;
    });
    await expectTarget("shape");

    act(() => {
      store.getState().createAndAddObject("line", undefined, { select: true });
    });
    await expectTarget("line");

    act(() => {
      store.getState().createAndAddObject("barcode", undefined, { select: true });
    });
    await expectTarget("barcode");

    act(() => {
      store.getState().createAndAddObject("symbol", undefined, { select: true });
    });
    await expectTarget("symbol");

    act(() => {
      store.getState().createAndAddObject("sticker", undefined, { select: true });
    });
    await expectTarget("sticker");

    act(() => {
      store.getState().createAndAddObject("frame", undefined, { select: true });
    });
    await expectTarget("frame");

    // 11. table
    act(() => {
      const r = store.getState().addTable({ rows: 2, columns: 2 });
      expect(r.ok).toBe(true);
      if (r.ok) store.getState().selectTable(r.value.id);
    });
    await expectTarget("table");

    // 12. multi
    act(() => {
      store.getState().setSelectedIds([textId, shapeId]);
    });
    await expectTarget("multi");

    // 13. group
    act(() => {
      const g = store.getState().createGroup([textId, shapeId], { select: true });
      expect(g.ok).toBe(true);
      if (g.ok) store.getState().selectGroup(g.value.id);
    });
    await expectTarget("group");

    // 14. print quick settings
    fireEvent.click(screen.getByTestId("topbar-print-quick-settings"));
    await expectTarget("print");
    fireEvent.click(await screen.findByTestId("unified-print-back"));
    expect(screen.getByTestId("unified-inspector").getAttribute("data-inspector-target")).not.toBe(
      "print",
    );

    controller.dispose();
  });

  it("triggers color-mode downgrade on lower-capability device switch and undoes entire downgrade in 1 step", async () => {
    const { store, controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1" });
    });

    act(() => {
      store.getState().createAndAddObject("sticker", undefined, { select: true });
    });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    fireEvent.click(screen.getByTestId("topbar-device-picker"));
    expect(screen.getByTestId("unified-device-popover")).toBeTruthy();
    fireEvent.click(screen.getByTestId("device-popover-item-pt-1"));

    const removeBtn = await screen.findByTestId("color-mode-downgrade-remove");
    fireEvent.click(removeBtn);

    await waitFor(() => {
      expect(store.getState().document.color_mode).toBe("monochrome");
      expect(store.getState().document.objects).toHaveLength(0);
    });

    act(() => {
      store.getState().undo();
    });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    controller.dispose();
  });

  it("selects the lower-capability device without asking twice when the downgrade is dismissed", async () => {
    const { store, controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1" });
    });
    act(() => {
      store.getState().createAndAddObject("sticker", undefined, { select: true });
    });

    fireEvent.click(screen.getByTestId("topbar-device-picker"));
    fireEvent.click(screen.getByTestId("device-popover-item-pt-1"));
    fireEvent.click(await screen.findByTestId("color-mode-downgrade-cancel"));

    await waitFor(() => {
      expect(controller.getState().selectedPrinterId).toBe("pt-1");
    });
    // Let the live capability lookup that follows the selection settle.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(screen.queryByTestId("color-mode-downgrade-dialog")).toBeNull();
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    controller.dispose();
  });

  it("syncs dataset bidirectionally over shared event bus and opens modals & asset drawer cleanly", async () => {
    const { controller, eventBus } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1" });
    });

    act(() => {
      eventBus.setActiveDataset(
        {
          id: "ds-live",
          revision: 1,
          name: "设备标签表",
          data: {
            columns: ["名称", "编号"],
            rows: [
              ["交换机", "SW-01"],
              ["路由器", "RT-02"],
            ],
          },
        },
        { source: "data-view" },
      );
    });

    fireEvent.click(screen.getByTestId("ribbon-tab-data"));
    await waitFor(() => {
      expect(screen.getByTestId("ribbon-data-active-name").textContent).toContain("设备标签表");
      expect(screen.getByTestId("unified-shell-data-bar")).toBeTruthy();
    });
    fireEvent.click(screen.getByTestId("ribbon-data-toggle-bar"));
    expect(screen.queryByTestId("unified-shell-data-bar")).toBeNull();
    fireEvent.click(screen.getByTestId("ribbon-data-toggle-bar"));
    expect(screen.getByTestId("unified-shell-data-bar")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-data-sequence"));
    expect(await screen.findByTestId("sequence-dialog")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    // P-20: VC-500W color roll does not support tiling; button is disabled with concise reason
    const vcTilingBtn = screen.getByTestId("ribbon-page-tiling") as HTMLButtonElement;
    expect(vcTilingBtn.disabled).toBe(true);
    expect(vcTilingBtn.title).toContain("彩色卷不支持分片");

    fireEvent.click(screen.getByTestId("ribbon-tab-view"));
    fireEvent.click(screen.getByTestId("ribbon-view-fonts"));
    expect(await screen.findByTestId("font-manager-dialog")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });

    fireEvent.click(screen.getByTestId("ribbon-tab-file"));
    fireEvent.click(screen.getByTestId("ribbon-file-templates"));
    expect(await screen.findByTestId("template-library-modal")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });

    fireEvent.click(screen.getByTestId("ribbon-file-drafts"));
    expect(await screen.findByTestId("drafts-modal")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });

    fireEvent.click(screen.getByTestId("ribbon-file-save-as"));
    expect(await screen.findByTestId("unified-save-as-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-save-as-cancel"));

    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-symbol"));
    expect(await screen.findByTestId("asset-library-drawer")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-shell-left-drawer-close"));
    expect(screen.queryByTestId("asset-library-drawer")).toBeNull();

    act(() => {
      controller.deactivate();
    });
    expect(screen.getByTestId("unified-editor-app").getAttribute("data-host-active")).toBe("false");

    controller.dispose();
  });

  it("surfaces canvas barcode render issues in status bar issue drawer and prunes them on removal (V-03)", async () => {
    stageCapture.renderObjectNode = null;
    const { store, controller } = setupApp();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_small_1",
      width_mm: 5,
      height_mm: 3,
    });
    act(() => {
      store.getState().addObject(bc);
    });

    const renderObjectNode = getCapturedRenderObjectNode();
    expect(renderObjectNode).toBeTruthy();
    const element = renderObjectNode?.({
      document: store.getState().document,
      object: bc,
      selected: false,
      inEditingScope: true,
      effectivelyLocked: false,
      pxPerMm: 4,
      interactive: true,
      onSelect: () => {},
      onDragStart: () => {},
      onDragMove: () => {},
      onDragEnd: () => {},
      onDoubleClick: () => {},
      registerNodeRef: () => {},
    }) as ReactElement<{ readonly onRenderIssue?: CanvasNodeRenderIssueHandler }> | null;
    expect(typeof element?.props.onRenderIssue).toBe("function");

    act(() => {
      element?.props.onRenderIssue?.("bc_small_1", {
        code: "barcode_too_small",
        severity: "error",
        message: "条码尺寸不足，请放大或调细",
        targetObjectId: "bc_small_1",
      });
    });

    const trigger = await screen.findByTestId("status-bar-issues-trigger");
    fireEvent.click(trigger);
    await waitFor(() => {
      const drawer = screen.getByTestId("status-bar-issues-drawer");
      expect(drawer.textContent).toContain("条码尺寸不足，请放大或调细");
    });

    act(() => {
      store.getState().removeObjects(["bc_small_1"]);
    });
    await waitFor(() => {
      const drawer = screen.queryByTestId("status-bar-issues-drawer");
      expect(drawer?.textContent ?? "").not.toContain("条码尺寸不足，请放大或调细");
    });

    controller.dispose();
  });
});
