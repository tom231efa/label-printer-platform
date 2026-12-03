// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createUnifiedHostEventBus,
  type JobRecoveryOptionsResponse,
  type PrinterSummary,
  type StorageLike,
  type UnifiedEditorHostBridge,
  type UnifiedJobRecord,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: (props: {
    readonly document: { readonly objects: readonly { readonly id: string }[] };
    readonly selectedIds: readonly string[];
  }) => (
    <div
      data-testid="mock-unified-stage-canvas"
      data-object-count={props.document.objects.length}
      data-selected-count={props.selectedIds.length}
    />
  ),
}));

const DRAFT_ID = "22222222-2222-4222-8222-222222222201";

afterEach(() => {
  cleanup();
});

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

const PRINTERS: readonly PrinterSummary[] = [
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
    id: "pt-1",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
  },
];

function makeJob(overrides: Partial<UnifiedJobRecord> = {}): UnifiedJobRecord {
  return {
    id: "j-rec",
    name: "待续打任务",
    status: "failed",
    printer_id: "pt-1",
    document_format: "image/png",
    copies: 1,
    created_at: 1000,
    updated_at: 1000,
    payload_sha256: "abc",
    payload_bytes: 128,
    native: {
      source_pages: 5,
      output_pages: 5,
      settings: {},
      codec_version: 1,
      media_signature: null,
    },
    ...overrides,
  };
}

function makeRecovery(
  overrides: Partial<JobRecoveryOptionsResponse> = {},
): JobRecoveryOptionsResponse {
  return {
    job: makeJob(),
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 5,
    confirmed_pages: 1,
    confirmed_known: true,
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 5,
    strategy: "model_and_media",
    batch: null,
    source_ref: { draft_id: DRAFT_ID, editor_kind: "unified" },
    original_printer: {
      printer_id: "pt-1",
      name: "PT-P950NW",
      status: "ready",
      can_retry: true,
      reasons: [],
      target_fingerprint: "fp-pt",
      media_signature: null,
    },
    candidates: [],
    ...overrides,
  };
}

function setupEntryApp(apiImpl?: (path: string, init?: RequestInit) => Promise<unknown>) {
  const toasts: string[] = [];
  const eventBus = createUnifiedHostEventBus();
  const monoDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string, init?: RequestInit): Promise<T> => {
      if (apiImpl) {
        const custom = await apiImpl(path, init);
        if (custom !== undefined) return custom as T;
      }
      if (path.startsWith("/api/barcodes")) return { items: [], unsupported_official: [] } as T;
      if (path.startsWith("/api/label-types")) return { items: [] } as T;
      if (path.startsWith("/api/supplies")) return { manufacturers: [] } as T;
      if (path.includes("/print-capabilities")) {
        return {
          adapter: "brother_raster",
          model: "PT-P950NW",
          native: true,
          color_capability: "monochrome_1bit",
          default_settings: { mode: "standard", cut_mode: "each_label" },
          modes: [
            {
              id: "standard",
              label: "标准",
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 256,
              min_length_dots: 64,
              max_length_dots: 14000,
              tape_width_mm: 24,
            },
          ],
          fields: {},
        } as T;
      }
      if (path.includes("/media")) return { source: "probe", recognized: true, width_mm: 24 } as T;
      if (path === `/api/drafts/${DRAFT_ID}?editor_kind=all`) {
        return {
          id: DRAFT_ID,
          name: "测试草稿",
          editor_kind: "unified",
          schema_version: 3,
          revision: 1,
          updated_at: 1000,
          snapshot: { name: "测试草稿", document: monoDoc, printer_id: "pt-1" },
        } as T;
      }
      return { items: [] } as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => [...PRINTERS],
    getDefaultStrategy: () => "model_and_media",
    toast: (msg) => {
      toasts.push(msg);
    },
    onSubmitted: vi.fn(),
    syncPrinters: async () => {},
    navigateTo: vi.fn(),
    eventBus,
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store, {
    storage: createMemoryStorage(),
  });
  render(<UnifiedEditorApp store={store} controller={controller} />);
  return { store, controller, toasts };
}

describe("UnifiedEditorApp entry params & overlay teardown", () => {
  it("opens ColorModeDowngradeDialog on route mode= downgrade with cancel and 1-step undo confirm paths", async () => {
    const { store, controller } = setupEntryApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1", colorMode: "full_color", startNew: true });
    });
    act(() => {
      store.getState().createAndAddObject("sticker", undefined, { select: true });
    });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    // Route downgrade triggers the exact same confirmation dialog
    await act(async () => {
      await controller.activate({ printerId: "pt-1", colorMode: "monochrome" });
    });
    expect(await screen.findByTestId("color-mode-downgrade-dialog")).toBeTruthy();
    expect(store.getState().document.color_mode).toBe("full_color");

    // Cancel keeps document and color_mode intact
    fireEvent.click(screen.getByTestId("color-mode-downgrade-cancel"));
    await waitFor(() => {
      expect(screen.queryByTestId("color-mode-downgrade-dialog")).toBeNull();
    });
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().document.objects).toHaveLength(1);

    // Re-trigger via route and confirm "删除彩色元素", then undo in 1 step
    await act(async () => {
      await controller.activate({ colorMode: "monochrome" });
    });
    fireEvent.click(await screen.findByTestId("color-mode-downgrade-remove"));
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

  it("pre-fills ResumeCutModal start page from recoveryStartPage and skips dialog when job is not recoverable", async () => {
    const { controller } = setupEntryApp(async (path) => {
      if (path === "/api/jobs/j-rec/recovery") {
        return makeRecovery({ default_resume_page: 2, total_pages: 5 });
      }
      if (path === "/api/jobs/j-closed/recovery") {
        return makeRecovery({
          job: makeJob({ id: "j-closed", name: "已结束", status: "completed", printer_id: "pt-1" }),
          can_recover: false,
        });
      }
      return undefined;
    });

    // Recoverable job with explicit recoveryStartPage=4 pre-fills start page input to "4"
    await act(async () => {
      await controller.activate({ recoveryJobId: "j-rec", recoveryStartPage: 4 });
    });
    // The dialog loads on demand: the input can render one tick before the start page is filled in.
    const expectStartPage = (value: string) =>
      waitFor(
        () => {
          expect((screen.getByTestId("resume-start-page-input") as HTMLInputElement).value).toBe(
            value,
          );
        },
        { timeout: 8000 },
      );
    await expectStartPage("4");

    // Direct transition from recoverable route to non-recoverable route (without deactivate) must close resume modal
    await act(async () => {
      await controller.activate({ recoveryJobId: "j-closed" });
    });
    await waitFor(() => {
      expect(screen.queryByTestId("resume-cut-modal")).toBeNull();
      expect(screen.queryByTestId("unified-print-dialog")).toBeNull();
    });

    // Re-open recoverable job, then leave editor -> closes print + resume dialogs cleanly (Defect 6)
    await act(async () => {
      await controller.activate({ recoveryJobId: "j-rec", recoveryStartPage: 3 });
    });
    await expectStartPage("3");
    act(() => {
      controller.deactivate();
    });
    await waitFor(() => {
      expect(screen.queryByTestId("resume-cut-modal")).toBeNull();
      expect(screen.queryByTestId("unified-print-dialog")).toBeNull();
    });

    controller.dispose();
    // The print and resume dialogs load on demand; a parallel suite run can make that slow.
  }, 30_000);

  it("Defect 6: closes all modals, popovers, drawers, and downgrade dialogs when leaving editor", async () => {
    const { store, controller } = setupEntryApp();
    await act(async () => {
      await controller.activate({ printerId: "vc-1", colorMode: "full_color", startNew: true });
    });
    act(() => {
      store.getState().createAndAddObject("sticker", undefined);
    });

    // Open multiple overlays (device popover, asset drawer, templates modal, color downgrade dialog)
    fireEvent.click(screen.getByTestId("topbar-device-picker"));
    expect(screen.getByTestId("unified-device-popover")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-symbol"));
    // The drawer is loaded on demand.
    expect(await screen.findByTestId("asset-library-drawer")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-tab-file"));
    fireEvent.click(screen.getByTestId("ribbon-file-templates"));
    expect(await screen.findByTestId("template-library-modal")).toBeTruthy();

    await act(async () => {
      await controller.activate({ colorMode: "monochrome" });
    });
    expect(await screen.findByTestId("color-mode-downgrade-dialog")).toBeTruthy();

    // Navigating away calls deactivate() -> every overlay must close immediately
    act(() => {
      controller.deactivate();
    });
    await waitFor(() => {
      expect(screen.queryByTestId("color-mode-downgrade-dialog")).toBeNull();
      expect(screen.queryByTestId("template-library-modal")).toBeNull();
      expect(screen.queryByTestId("unified-device-popover")).toBeNull();
      expect(screen.queryByTestId("asset-library-drawer")).toBeNull();
    });

    // Re-entering editor without params keeps overlays closed
    await act(async () => {
      await controller.activate({});
    });
    expect(screen.queryByTestId("color-mode-downgrade-dialog")).toBeNull();
    expect(screen.queryByTestId("template-library-modal")).toBeNull();
    expect(screen.queryByTestId("unified-device-popover")).toBeNull();

    controller.dispose();
  });
});
