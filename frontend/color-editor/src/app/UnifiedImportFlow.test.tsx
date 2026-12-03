// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createCustomFontRegistry, createMemoryFontStorage } from "../features/fonts/index.ts";
import { formatImportFormatLabel, formatPlatformJsonLabel } from "../features/library/index.ts";
import {
  createUnifiedHostEventBus,
  type PrinterSummary,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { UnifiedEditorApp } from "./UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./unified-host-controller.ts";

vi.mock("../canvas/UnifiedStageCanvas.tsx", () => ({
  UnifiedStageCanvas: () => <div data-testid="mock-unified-stage" />,
}));

const PRINTERS: PrinterSummary[] = [
  {
    id: "pt-1",
    name: "PT-P950NW",
    adapter: "brother_pt",
    model: "PT-P950NW",
    enabled: true,
    online: true,
    state: "ready",
  },
];

function createAppHarness() {
  const toasts: Array<{ message: string; kind: string }> = [];
  const identifyMock = vi.fn(async () => ({
    format: "brother_lbx",
    editable: true,
    supported: true,
    warnings: [],
    document: {
      schema_version: 1,
      width_mm: 72,
      height_mm: 24,
      dpi: 360,
      objects: [],
      table_groups: [],
      image_settings: {},
    },
  }));

  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>(path: string): Promise<T> => {
      if (path === "/api/labels/identify") return (await identifyMock()) as T;
      if (path === "/api/barcodes") return { types: [] } as T;
      if (path === "/api/label-types") return { styles: [] } as T;
      if (path.startsWith("/api/templates")) return { templates: [] } as T;
      if (path.startsWith("/api/drafts")) return { drafts: [] } as T;
      if (path.startsWith("/api/datasets")) return { datasets: [] } as T;
      if (path.endsWith("/print-capabilities")) return { native: true, profiles: [] } as T;
      if (path.endsWith("/media")) return { width_mm: 24 } as T;
      return {} as T;
    },
    apiBinary: async () => new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }),
    getPrinters: () => [...PRINTERS],
    getDefaultStrategy: () => "least_loaded",
    syncPrinters: vi.fn(async () => {}),
    navigateTo: vi.fn(),
    toast: (message, kind = "info") => {
      toasts.push({ message, kind });
    },
    onSubmitted: vi.fn(),
    eventBus: createUnifiedHostEventBus(),
    staticAssetBasePath: "",
    fetchStaticText: async () => JSON.stringify({ items: [] }),
  };

  const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode: "monochrome" }));
  const controller = createUnifiedHostController(bridge, store, { storage: null });
  const fontRegistry = createCustomFontRegistry({ storage: createMemoryFontStorage() });

  render(<UnifiedEditorApp store={store} controller={controller} fontRegistry={fontRegistry} />);

  return { store, controller, toasts, identifyMock };
}

afterEach(() => {
  cleanup();
});

describe("Unified file and template-library import flow parity", () => {
  it("routes File -> Import and Template Library -> Import through the same direct-picker and identification flow", async () => {
    const { store, controller, toasts, identifyMock } = createAppHarness();
    await act(async () => {
      await controller.activate({ printerId: "pt-1" });
    });

    const v3Doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 90,
      heightMm: 24,
    });
    const jsonFile = new File([JSON.stringify(v3Doc)], "from-file-tab.json", {
      type: "application/json",
    });

    // Entry 1: File -> Import triggers native file input directly, then opens unified preview modal.
    fireEvent.click(screen.getByTestId("ribbon-tab-file"));
    const ribbonInput = screen.getByTestId("unified-ribbon-import-input") as HTMLInputElement;
    const ribbonClickSpy = vi.spyOn(ribbonInput, "click");
    fireEvent.click(screen.getByTestId("ribbon-file-import"));
    expect(ribbonClickSpy).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("label-import-modal")).toBeNull();

    fireEvent.change(ribbonInput, { target: { files: [jsonFile] } });
    await waitFor(() => {
      expect(screen.getByTestId("label-import-modal")).toBeTruthy();
      expect(screen.getByTestId("import-preview-card")).toBeTruthy();
    });
    expect(screen.getByTestId("import-format-value").textContent).toBe(formatPlatformJsonLabel(3));

    fireEvent.click(screen.getByTestId("import-confirm-btn"));
    await waitFor(() => {
      expect(screen.queryByTestId("label-import-modal")).toBeNull();
    });
    expect(store.getState().document.canvas.width_mm).toBe(90);
    expect(store.getState().documentName).toBe("from-file-tab");
    const firstNotice = toasts.at(-1)?.message;
    expect(firstNotice).toBe("导入完成");

    // Entry 2: Template Library -> Import triggers shared file input directly without opening an empty modal first.
    fireEvent.click(screen.getByTestId("ribbon-file-templates"));
    await waitFor(() => {
      expect(screen.getByTestId("template-library-modal")).toBeTruthy();
    });
    const sharedInput = screen.getByTestId("unified-import-file-input") as HTMLInputElement;
    const sharedClickSpy = vi.spyOn(sharedInput, "click");
    fireEvent.click(screen.getByTestId("tpl-header-import"));
    expect(sharedClickSpy).toHaveBeenCalledTimes(1);
    // Template library stays open until a file is actually selected (no extra empty import modal step).
    expect(screen.getByTestId("template-library-modal")).toBeTruthy();
    expect(screen.queryByTestId("label-import-modal")).toBeNull();

    const lbxFile = new File(["PK\x03\x04sample"], "from-templates.lbx", {
      type: "application/octet-stream",
    });
    fireEvent.change(sharedInput, { target: { files: [lbxFile] } });

    await waitFor(() => {
      expect(screen.queryByTestId("template-library-modal")).toBeNull();
      expect(screen.getByTestId("label-import-modal")).toBeTruthy();
      expect(screen.getByTestId("import-preview-card")).toBeTruthy();
    });
    expect(identifyMock).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("import-format-value").textContent).toBe(
      formatImportFormatLabel("brother_lbx"),
    );

    fireEvent.click(screen.getByTestId("import-confirm-btn"));
    await waitFor(() => {
      expect(screen.queryByTestId("label-import-modal")).toBeNull();
    });
    expect(store.getState().document.canvas.width_mm).toBe(72);
    expect(store.getState().documentName).toBe("from-templates");
    expect(toasts.at(-1)?.message).toBe(firstNotice);

    controller.dispose();
  });
});
