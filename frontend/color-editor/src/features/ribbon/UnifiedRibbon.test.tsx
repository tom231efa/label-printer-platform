// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UNIFIED_SNIPPETS_STORAGE_KEY } from "../../assets/unified-catalog.ts";
import { translateUnifiedStoreError } from "../../i18n/index.ts";
import { createDefaultUnifiedDocument, UNIFIED_MAX_OBJECT_COUNT } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import { UNIFIED_RIBBON_TABS, UnifiedRibbon, type UnifiedRibbonActions } from "./UnifiedRibbon.tsx";

afterEach(() => {
  cleanup();
  globalThis.localStorage?.removeItem(UNIFIED_SNIPPETS_STORAGE_KEY);
});

function createStubActions(): Required<
  Pick<
    UnifiedRibbonActions,
    | "onNewDocument"
    | "onOpenTemplates"
    | "onOpenDrafts"
    | "onSaveTemplate"
    | "onSaveTemplateAs"
    | "onImportFile"
    | "onExport"
    | "onUploadImage"
    | "onUploadBackgroundImage"
    | "onSyncPaperFromDevice"
    | "onAutoLength"
    | "onOpenLayoutWizard"
    | "onOpenTilingSettings"
    | "onOpenDatasetManager"
    | "onOpenDataPage"
    | "onImportDataset"
    | "onOpenSequenceDialog"
    | "onOpenDataFilter"
    | "onToggleDataBar"
    | "onFitCanvas"
    | "onResetLayout"
    | "onOpenFontManager"
    | "onOpenPrint"
  >
> {
  return {
    onNewDocument: vi.fn(),
    onOpenTemplates: vi.fn(),
    onOpenDrafts: vi.fn(),
    onSaveTemplate: vi.fn(),
    onSaveTemplateAs: vi.fn(),
    onImportFile: vi.fn(),
    onExport: vi.fn(),
    onUploadImage: vi.fn(async () => ({
      assetId: "asset_img_1",
      naturalWidth: 320,
      naturalHeight: 200,
    })),
    onUploadBackgroundImage: vi.fn(async () => ({
      assetId: "asset_bg_1",
      naturalWidth: 600,
      naturalHeight: 300,
    })),
    onSyncPaperFromDevice: vi.fn(),
    onAutoLength: vi.fn(),
    onOpenLayoutWizard: vi.fn(),
    onOpenTilingSettings: vi.fn(),
    onOpenDatasetManager: vi.fn(),
    onOpenDataPage: vi.fn(),
    onImportDataset: vi.fn(),
    onOpenSequenceDialog: vi.fn(),
    onOpenDataFilter: vi.fn(),
    onToggleDataBar: vi.fn(),
    onFitCanvas: vi.fn(),
    onResetLayout: vi.fn(),
    onOpenFontManager: vi.fn(),
    onOpenPrint: vi.fn(),
  };
}

describe("UnifiedRibbon", () => {
  it("renders all 7 tabs with keyboard navigation and keeps ribbon free of inline input piles", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const actions = createStubActions();

    render(<UnifiedRibbon store={store} actions={actions} bindGlobalShortcuts={false} />);

    for (const tabId of UNIFIED_RIBBON_TABS) {
      expect(screen.getByTestId(`ribbon-tab-${tabId}`)).toBeTruthy();
    }

    const homeTab = screen.getByTestId("ribbon-tab-home");
    expect(homeTab.getAttribute("aria-selected")).toBe("true");

    // Keyboard arrow navigation across tabs
    fireEvent.keyDown(homeTab, { key: "ArrowRight" });
    expect(screen.getByTestId("ribbon-tab-insert").getAttribute("aria-selected")).toBe("true");

    fireEvent.keyDown(screen.getByTestId("ribbon-tab-insert"), { key: "End" });
    expect(screen.getByTestId("ribbon-tab-view").getAttribute("aria-selected")).toBe("true");

    fireEvent.keyDown(screen.getByTestId("ribbon-tab-view"), { key: "Home" });
    expect(screen.getByTestId("ribbon-tab-file").getAttribute("aria-selected")).toBe("true");

    // Verify no tab strip renders inline number/text inputs or select boxes
    for (const tabId of UNIFIED_RIBBON_TABS) {
      fireEvent.click(screen.getByTestId(`ribbon-tab-${tabId}`));
      const panel = screen.getByTestId(`ribbon-panel-${tabId}`);
      expect(panel.querySelectorAll("input, select, textarea")).toHaveLength(0);
    }
  });

  it("enforces color mode visibility rules across monochrome, bicolor, and full_color", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const actions = createStubActions();

    render(
      <UnifiedRibbon
        store={store}
        actions={actions}
        bindGlobalShortcuts={false}
        colorModeSlot={<div data-testid="injected-color-switcher" />}
      />,
    );

    // 1. Monochrome: hide sticker, hide background group, hide bleed, 20 page frames, hide text color (P-03)
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    expect(screen.queryByTestId("ribbon-insert-sticker")).toBeNull();
    expect(screen.getByTestId("ribbon-insert-object-frame")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.queryByTestId("ribbon-page-bleed")).toBeNull();

    fireEvent.click(screen.getByTestId("ribbon-tab-design"));
    expect(screen.queryByTestId("ribbon-design-color-mode-group")).toBeNull();
    expect(screen.queryByTestId("injected-color-switcher")).toBeNull();
    expect(screen.queryByTestId("ribbon-design-bg-group")).toBeNull();
    expect(screen.queryByTestId("ribbon-design-bg-photo")).toBeNull();
    expect(screen.queryByTestId("ribbon-design-bicolor-preview")).toBeNull();
    expect(screen.queryByTestId("ribbon-design-tape-preview")).toBeNull();

    fireEvent.click(screen.getByTestId("ribbon-design-page-frame"));
    const monoFrames = screen
      .getByTestId("ribbon-design-page-frame-grid")
      .querySelectorAll("button");
    expect(monoFrames).toHaveLength(20);

    // Monochrome hides text color picker so text cannot be turned white-on-white (P-03)
    act(() => {
      store.getState().createAndAddObject("text", undefined, { select: true });
    });
    fireEvent.click(screen.getByTestId("ribbon-tab-home"));
    expect(screen.queryByTestId("ribbon-home-text-color")).toBeNull();

    // 2. Bicolor black/red: show sticker, solid (3 colors) + pattern bg, 32 frames, bicolor preview, 3 text swatches; hide photo & bleed
    act(() => {
      store.getState().requestColorModeChange("bicolor_black_red");
    });

    fireEvent.click(screen.getByTestId("ribbon-home-text-color"));
    expect(screen.getByTestId("ribbon-home-color-palette").querySelectorAll("button")).toHaveLength(
      3,
    );

    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    expect(screen.getByTestId("ribbon-insert-sticker")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.queryByTestId("ribbon-page-bleed")).toBeNull();

    fireEvent.click(screen.getByTestId("ribbon-tab-design"));
    expect(screen.getByTestId("ribbon-design-bg-solid")).toBeTruthy();
    expect(screen.getByTestId("ribbon-design-bg-pattern")).toBeTruthy();
    expect(screen.queryByTestId("ribbon-design-bg-photo")).toBeNull();
    expect(screen.getByTestId("ribbon-design-bicolor-preview")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-design-bg-solid"));
    expect(
      screen.getByTestId("ribbon-design-bg-solid-palette").querySelectorAll("button"),
    ).toHaveLength(3);

    fireEvent.click(screen.getByTestId("ribbon-design-page-frame"));
    const bicolorFrames = screen
      .getByTestId("ribbon-design-page-frame-grid")
      .querySelectorAll("button");
    expect(bicolorFrames).toHaveLength(32);

    // 3. Full color: show photo background, bleed switch, 12 text swatches
    act(() => {
      store.getState().requestColorModeChange("full_color");
    });

    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.getByTestId("ribbon-page-bleed")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-tab-design"));
    expect(screen.getByTestId("ribbon-design-bg-photo")).toBeTruthy();
    expect(screen.queryByTestId("ribbon-design-bicolor-preview")).toBeNull();

    fireEvent.click(screen.getByTestId("ribbon-tab-home"));
    fireEvent.click(screen.getByTestId("ribbon-home-text-color"));
    expect(screen.getByTestId("ribbon-home-color-palette").querySelectorAll("button")).toHaveLength(
      12,
    );
  });

  it("handles File, Insert, and Design tab actions including uploads and exports", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const actions = createStubActions();

    render(<UnifiedRibbon store={store} actions={actions} bindGlobalShortcuts={false} />);

    // File tab: new, templates, drafts, save, save-as, export, properties
    fireEvent.click(screen.getByTestId("ribbon-tab-file"));
    fireEvent.click(screen.getByTestId("ribbon-file-new"));
    expect(actions.onNewDocument).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-file-templates"));
    expect(actions.onOpenTemplates).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-file-drafts"));
    expect(actions.onOpenDrafts).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-file-save"));
    expect(actions.onSaveTemplate).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-file-save-as"));
    expect(actions.onSaveTemplateAs).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("ribbon-file-export"));
    fireEvent.click(screen.getByTestId("ribbon-file-export-pdf"));
    expect(actions.onExport).toHaveBeenCalledWith("pdf");

    // Import file input
    const importInput = screen.getByTestId("unified-ribbon-import-input") as HTMLInputElement;
    const importFile = new File(["{}"], "sample.json", { type: "application/json" });
    fireEvent.change(importInput, { target: { files: [importFile] } });
    expect(actions.onImportFile).toHaveBeenCalledWith(importFile);

    // Insert tab: text, datetime, barcode, qrcode, shape, line, symbol, table, object frame, sticker, image
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    fireEvent.click(screen.getByTestId("ribbon-insert-datetime"));
    fireEvent.click(screen.getByTestId("ribbon-insert-barcode"));
    fireEvent.click(screen.getByTestId("ribbon-insert-qrcode"));

    fireEvent.click(screen.getByTestId("ribbon-insert-shape"));
    fireEvent.click(screen.getByTestId("ribbon-insert-shape-star"));

    fireEvent.click(screen.getByTestId("ribbon-insert-line"));
    fireEvent.click(screen.getByTestId("ribbon-insert-line-arrow"));

    fireEvent.click(screen.getByTestId("ribbon-insert-symbol"));

    fireEvent.click(screen.getByTestId("ribbon-insert-object-frame"));
    fireEvent.click(screen.getByTestId("ribbon-insert-frame-single"));

    fireEvent.click(screen.getByTestId("ribbon-insert-sticker"));
    const firstStickerBtn = screen
      .getByTestId("ribbon-sticker-grid")
      .querySelector("button") as HTMLButtonElement;
    fireEvent.click(firstStickerBtn);

    const imgInput = screen.getByTestId("unified-ribbon-image-input") as HTMLInputElement;
    const fakeImg = new File(["png"], "photo.png", { type: "image/png" });
    fireEvent.change(imgInput, { target: { files: [fakeImg] } });
    await waitFor(() => {
      expect(store.getState().document.objects.some((o) => o.type === "image")).toBe(true);
    });

    fireEvent.click(screen.getByTestId("ribbon-insert-table"));
    fireEvent.click(screen.getByTestId("ribbon-insert-table-2x2"));
    expect(store.getState().document.table_groups).toHaveLength(1);

    const types = new Set(store.getState().document.objects.map((o) => o.type));
    expect(types.has("text")).toBe(true);
    expect(types.has("datetime")).toBe(true);
    expect(types.has("barcode")).toBe(true);
    expect(types.has("shape")).toBe(true);
    expect(types.has("line")).toBe(true);
    expect(types.has("symbol")).toBe(true);
    expect(types.has("frame")).toBe(true);
    expect(types.has("sticker")).toBe(true);
    expect(types.has("image")).toBe(true);

    // Design tab: page frame, solid bg, pattern bg, photo bg upload
    fireEvent.click(screen.getByTestId("ribbon-tab-design"));
    fireEvent.click(screen.getByTestId("ribbon-design-page-frame"));
    fireEvent.click(screen.getByTestId("ribbon-design-frame-single"));
    expect(store.getState().document.page_frame?.frame_id).toBe("single");

    fireEvent.click(screen.getByTestId("ribbon-design-bg-solid"));
    fireEvent.click(screen.getByTestId("ribbon-design-bg-swatch-D62828"));
    expect(store.getState().document.background).toEqual({ kind: "color", color: "#D62828" });

    fireEvent.click(screen.getByTestId("ribbon-design-bg-pattern"));
    const firstPattern = screen
      .getByTestId("ribbon-design-bg-pattern-grid")
      .querySelector("button") as HTMLButtonElement;
    fireEvent.click(firstPattern);
    expect(store.getState().document.background.kind).toBe("pattern");

    const bgInput = screen.getByTestId("unified-ribbon-bg-image-input") as HTMLInputElement;
    fireEvent.change(bgInput, { target: { files: [fakeImg] } });
    await waitFor(() => {
      expect(store.getState().document.background.kind).toBe("image");
    });
  });

  it("handles Home, Page, Data, and View tab workflows", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const actions = createStubActions();

    act(() => {
      const t1 = store.getState().createAndAddObject("text", { content: "A", x_mm: 5 });
      const t2 = store.getState().createAndAddObject("text", { content: "B", x_mm: 20 });
      if (t1.ok && t2.ok) {
        store.getState().setSelectedIds([t1.value.id, t2.value.id]);
      }
    });

    render(
      <UnifiedRibbon
        store={store}
        actions={actions}
        bindGlobalShortcuts={false}
        activeDatasetName="RackList"
        datasetFields={[{ name: "Port" }, { name: "Rack" }]}
      />,
    );

    // Home tab: quick text style, link/unlink, group/ungroup, snippets
    fireEvent.click(screen.getByTestId("ribbon-home-bold"));
    expect(store.getState().document.objects.every((o) => o.type === "text" && o.bold)).toBe(true);

    fireEvent.click(screen.getByTestId("ribbon-home-font-size"));
    fireEvent.click(screen.getByTestId("ribbon-home-size-6"));
    expect(
      store.getState().document.objects.every((o) => o.type === "text" && o.font_size_mm === 6),
    ).toBe(true);

    fireEvent.click(screen.getByTestId("ribbon-home-link"));
    expect(store.getState().document.objects.every((o) => Boolean(o.link_id))).toBe(true);
    fireEvent.click(screen.getByTestId("ribbon-home-unlink"));
    expect(store.getState().document.objects.every((o) => !o.link_id)).toBe(true);

    fireEvent.click(screen.getByTestId("ribbon-home-group"));
    expect(store.getState().document.groups).toHaveLength(1);
    fireEvent.click(screen.getByTestId("ribbon-home-ungroup"));
    expect(store.getState().document.groups).toHaveLength(0);

    // Save snippet and insert it back
    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippet-save"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    const snippetItem = screen.getByRole("menuitem", { name: "A" });
    fireEvent.click(snippetItem);
    expect(store.getState().document.objects.length).toBeGreaterThan(2);

    // Page tab: unified media selector, orientation, length mode, margin, bleed, mirror, wizard, tiling
    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.queryByTestId("ribbon-page-size-preset")).toBeNull();
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    const widthInput = screen.getByTestId("ribbon-page-width-input") as HTMLInputElement;
    const heightInput = screen.getByTestId("ribbon-page-height-input") as HTMLInputElement;
    fireEvent.change(widthInput, { target: { value: "85" } });
    fireEvent.blur(widthInput);
    fireEvent.change(heightInput, { target: { value: "50" } });
    fireEvent.keyDown(heightInput, { key: "Enter" });
    expect(store.getState().document.canvas.width_mm).toBe(85);
    expect(store.getState().document.canvas.height_mm).toBe(50);
    expect((screen.getByTestId("ribbon-page-bleed") as HTMLButtonElement).disabled).toBe(true);

    // Narrower full-color roll (< 45 mm cross) enables bleed toggle
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    const narrowHeightInput = screen.getByTestId("ribbon-page-height-input") as HTMLInputElement;
    fireEvent.change(narrowHeightInput, { target: { value: "25" } });
    fireEvent.keyDown(narrowHeightInput, { key: "Enter" });
    expect((screen.getByTestId("ribbon-page-bleed") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByTestId("ribbon-page-bleed"));
    expect(store.getState().document.canvas.bleed_mm).toBeGreaterThan(0);

    fireEvent.click(screen.getByTestId("ribbon-page-portrait"));
    expect(store.getState().document.canvas.orientation).toBe("portrait");

    fireEvent.click(screen.getByTestId("ribbon-page-length-auto"));
    expect(store.getState().document.canvas.length_mode).toBe("auto");

    fireEvent.click(screen.getByTestId("ribbon-page-auto-length"));
    expect(actions.onAutoLength).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("ribbon-page-margin"));
    fireEvent.click(screen.getByTestId("ribbon-page-margin-large"));
    expect(store.getState().document.canvas.margin_preset).toBe("large");

    fireEvent.click(screen.getByTestId("ribbon-page-bleed"));
    expect(store.getState().document.canvas.bleed_mm).toBe(0);
    fireEvent.click(screen.getByTestId("ribbon-page-bleed"));
    expect(store.getState().document.canvas.bleed_mm).toBeGreaterThan(0);

    fireEvent.click(screen.getByTestId("ribbon-page-mirror"));
    expect(store.getState().document.mirror_output).toBe(true);

    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));
    fireEvent.click(screen.getByTestId("ribbon-page-layout-cable_wrap"));
    expect(actions.onOpenLayoutWizard).toHaveBeenCalledWith("cable_wrap");

    fireEvent.click(screen.getByTestId("ribbon-page-tiling"));
    expect(actions.onOpenTilingSettings).toHaveBeenCalledTimes(1);

    // Data tab: available in all color modes
    fireEvent.click(screen.getByTestId("ribbon-tab-data"));
    expect(screen.getByTestId("ribbon-data-active-name").textContent).toBe("RackList");
    fireEvent.click(screen.getByTestId("ribbon-data-insert-field"));
    fireEvent.click(screen.getByTestId("ribbon-data-field-Port"));
    expect(
      store
        .getState()
        .document.objects.some((o) => o.type === "text" && o.content.includes("{{Port}}")),
    ).toBe(true);
    fireEvent.click(screen.getByTestId("ribbon-data-sequence"));
    expect(actions.onOpenSequenceDialog).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-data-toggle-bar"));
    expect(actions.onToggleDataBar).toHaveBeenCalledTimes(1);

    // View tab: zoom, rulers, grid, snap, guides, reset layout, font manager, shortcuts modal
    fireEvent.click(screen.getByTestId("ribbon-tab-view"));
    fireEvent.click(screen.getByTestId("ribbon-view-zoom-in"));
    expect(store.getState().zoom).toBeGreaterThan(1);
    fireEvent.click(screen.getByTestId("ribbon-view-zoom-reset"));
    expect(store.getState().zoom).toBe(1);
    fireEvent.click(screen.getByTestId("ribbon-view-grid"));
    expect(store.getState().showGrid).toBe(true);
    fireEvent.click(screen.getByTestId("ribbon-view-guides"));
    fireEvent.click(screen.getByTestId("ribbon-view-guides-lock"));
    expect(store.getState().document.guides_locked).toBe(true);
    fireEvent.click(screen.getByTestId("ribbon-view-reset-layout"));
    expect(actions.onResetLayout).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-view-fonts"));
    expect(actions.onOpenFontManager).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("ribbon-view-shortcuts"));
    expect(await screen.findByTestId("ribbon-shortcuts-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ribbon-shortcuts-close"));
    expect(screen.queryByTestId("ribbon-shortcuts-modal")).toBeNull();
  });

  it("preserves nested groups and tables in a single undo step when inserting a snippet from HomeTab", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 90, heightMm: 50 }),
    );
    const actions = createStubActions();

    act(() => {
      const t1 = store.getState().createAndAddObject("text", { id: "h_t1", content: "CardTitle" });
      const s1 = store.getState().createAndAddObject("shape", { id: "h_s1" });
      if (t1.ok && s1.ok) {
        store.getState().createGroup([t1.value.id, s1.value.id], { id: "h_g1", name: "Card" });
      }
      store.getState().addTable({ id: "h_tbl", rows: 1, columns: 2, x_mm: 5, y_mm: 20 });
      store.getState().setSelectedIds(store.getState().document.objects.map((obj) => obj.id));
    });

    const objsBefore = store.getState().document.objects.length;
    const groupsBefore = store.getState().document.groups.length;
    const tablesBefore = store.getState().document.table_groups.length;

    render(<UnifiedRibbon store={store} actions={actions} bindGlobalShortcuts={false} />);

    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippet-save"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    fireEvent.click(screen.getByRole("menuitem", { name: "CardTitle" }));

    expect(store.getState().document.objects.length).toBe(objsBefore * 2);
    expect(store.getState().document.groups.length).toBe(groupsBefore * 2);
    expect(store.getState().document.table_groups.length).toBe(tablesBefore * 2);

    // Single undo reverts the entire snippet (objects, groups, and tables)
    expect(store.getState().undo().ok).toBe(true);
    expect(store.getState().document.objects.length).toBe(objsBefore);
    expect(store.getState().document.groups.length).toBe(groupsBefore);
    expect(store.getState().document.table_groups.length).toBe(tablesBefore);
  });

  it("keeps icon+label consistency in PageTab and ViewTab and houses tape preview in ViewTab (V-19)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const actions = createStubActions();

    render(<UnifiedRibbon store={store} actions={actions} bindGlobalShortcuts={false} />);

    // PageTab: orientation buttons alongside size preset all display inline labels
    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    expect(screen.getByTestId("ribbon-page-landscape").textContent?.trim()).toBe("横向");
    expect(screen.getByTestId("ribbon-page-portrait").textContent?.trim()).toBe("纵向");

    // ViewTab: guideRegions, tapePreview, and shortcuts all display inline labels
    fireEvent.click(screen.getByTestId("ribbon-tab-view"));
    expect(screen.getByTestId("ribbon-view-guide-regions").textContent?.trim()).toBe("辅助区域");
    expect(screen.getByTestId("ribbon-view-tape-preview").textContent?.trim()).toBe("耗材预览");
    expect(screen.getByTestId("ribbon-view-shortcuts").textContent?.trim()).toBe("快捷键");

    const initialTapePreview = store.getState().tapePreviewEnabled;
    fireEvent.click(screen.getByTestId("ribbon-view-tape-preview"));
    expect(store.getState().tapePreviewEnabled).toBe(!initialTapePreview);
    fireEvent.click(screen.getByTestId("ribbon-view-tape-preview"));
    expect(store.getState().tapePreviewEnabled).toBe(initialTapePreview);
  });

  it("UF-14: surfaces specific translated store error codes across Home, Insert, and Data tabs", () => {
    const fullDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i++) {
      fullDoc.objects.push(
        createUnifiedObject(
          "text",
          fullDoc,
          { id: `lim_${String(i)}`, content: `T${String(i)}` },
          { stagger: false },
        ),
      );
    }
    const store = createUnifiedEditorStore(fullDoc);
    store.getState().setSelectedIds(["lim_0"]);
    const onError = vi.fn();

    render(
      <UnifiedRibbon
        store={store}
        bindGlobalShortcuts={false}
        datasetFields={[{ name: "Code" }]}
        onError={onError}
      />,
    );

    const limitMsg = translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED");
    const lockedMsg = translateUnifiedStoreError("OBJECT_LOCKED");

    // Home tab: duplicate & paste & insert snippet at object limit
    fireEvent.click(screen.getByTestId("ribbon-home-duplicate"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);

    fireEvent.click(screen.getByTestId("ribbon-home-copy"));
    fireEvent.click(screen.getByTestId("ribbon-home-paste"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);

    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippet-save"));
    fireEvent.click(screen.getByTestId("ribbon-home-snippets"));
    fireEvent.click(screen.getByRole("menuitem", { name: "T0" }));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);

    // Home tab: locked object mutation reports OBJECT_LOCKED
    act(() => {
      store.getState().setObjectsLocked(["lim_0"], true);
    });
    fireEvent.click(screen.getByTestId("ribbon-home-bold"));
    expect(onError).toHaveBeenLastCalledWith(lockedMsg);
    fireEvent.click(screen.getByTestId("ribbon-home-delete"));
    expect(onError).toHaveBeenLastCalledWith(lockedMsg);

    // Data tab: appending field to locked text reports OBJECT_LOCKED, creating new text at limit reports OBJECTS_COUNT_EXCEEDED
    fireEvent.click(screen.getByTestId("ribbon-tab-data"));
    fireEvent.click(screen.getByTestId("ribbon-data-insert-field"));
    fireEvent.click(screen.getByTestId("ribbon-data-field-Code"));
    expect(onError).toHaveBeenLastCalledWith(lockedMsg);

    act(() => {
      store.getState().clearSelection();
    });
    fireEvent.click(screen.getByTestId("ribbon-data-insert-field"));
    fireEvent.click(screen.getByTestId("ribbon-data-field-Code"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);

    // Insert tab: direct inserts & popover inserts at object limit
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
    fireEvent.click(screen.getByTestId("ribbon-insert-datetime"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
    fireEvent.click(screen.getByTestId("ribbon-insert-barcode"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
    fireEvent.click(screen.getByTestId("ribbon-insert-shape"));
    fireEvent.click(screen.getByTestId("ribbon-insert-shape-rect"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
    fireEvent.click(screen.getByTestId("ribbon-insert-line"));
    fireEvent.click(screen.getByTestId("ribbon-insert-line-plain"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
    fireEvent.click(screen.getByTestId("ribbon-insert-table"));
    fireEvent.click(screen.getByTestId("ribbon-insert-table-2x2"));
    expect(onError).toHaveBeenLastCalledWith(limitMsg);
  });

  it("shows mixed state in HomeTab font dropdown when selected texts have differing fonts and applies selected font to all", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const actions = createStubActions();

    act(() => {
      const t1 = store.getState().createAndAddObject("text", {
        id: "rf_t1",
        content: "First",
        font_family: "serif",
      });
      const t2 = store.getState().createAndAddObject("text", {
        id: "rf_t2",
        content: "Second",
        font_family: "monospace",
      });
      if (t1.ok && t2.ok) {
        store.getState().setSelectedIds([t1.value.id, t2.value.id]);
      }
    });

    render(<UnifiedRibbon store={store} actions={actions} bindGlobalShortcuts={false} />);

    const fontTrigger = screen.getByTestId("ribbon-home-font");
    expect(fontTrigger.getAttribute("data-mixed")).toBe("true");

    // Open font dropdown -> shows mixed notice and no font item has a checkmark
    fireEvent.click(fontTrigger);
    expect(screen.getByTestId("ribbon-home-font-mixed").textContent).toBe("多个值");
    expect(screen.getByTestId("ribbon-home-font-serif").querySelector("svg")).toBeNull();
    expect(screen.getByTestId("ribbon-home-font-monospace").querySelector("svg")).toBeNull();

    // Selecting a font applies to all selected text objects and clears mixed state
    fireEvent.click(screen.getByTestId("ribbon-home-font-sans-serif"));
    const objs = store.getState().document.objects;
    expect(objs.every((o) => o.type === "text" && o.font_family === "sans-serif")).toBe(true);
    expect(screen.getByTestId("ribbon-home-font").getAttribute("data-mixed")).toBe("false");

    // Reopening shows checkmark on sans-serif and no mixed notice
    fireEvent.click(screen.getByTestId("ribbon-home-font"));
    expect(screen.queryByTestId("ribbon-home-font-mixed")).toBeNull();
    expect(screen.getByTestId("ribbon-home-font-sans-serif").querySelector("svg")).toBeTruthy();
  });

  it("B-5: opens spreadsheet file picker directly from DataTab when no dataset exists", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onImportDataset = vi.fn();
    const onImportDatasetFile = vi.fn();

    const { rerender } = render(
      <UnifiedRibbon
        store={store}
        defaultTab="data"
        actions={{ onImportDataset, onImportDatasetFile }}
        bindGlobalShortcuts={false}
      />,
    );

    const input = screen.getByTestId("unified-ribbon-dataset-import-input") as HTMLInputElement;
    const clickSpy = vi.spyOn(input, "click");
    fireEvent.click(screen.getByTestId("ribbon-data-import"));
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(onImportDataset).not.toHaveBeenCalled();

    const csv = new File(["Name\nA\n"], "items.csv", { type: "text/csv" });
    fireEvent.change(input, { target: { files: [csv] } });
    expect(onImportDatasetFile).toHaveBeenCalledWith(csv);

    // When a dataset is already active, open dataset manager so user can choose replace vs append
    rerender(
      <UnifiedRibbon
        store={store}
        defaultTab="data"
        activeDatasetName="Existing"
        actions={{ onImportDataset, onImportDatasetFile }}
        bindGlobalShortcuts={false}
      />,
    );
    fireEvent.click(screen.getByTestId("ribbon-data-import"));
    expect(onImportDataset).toHaveBeenCalledTimes(1);
  });
});
