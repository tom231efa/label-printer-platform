// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  createDefaultCropRect,
  createDefaultImageFilter,
  createDefaultUnifiedDocument,
  UNIFIED_MAX_OBJECT_COUNT,
} from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject, unifiedFail } from "../../store/index.ts";
import { UnifiedRibbon } from "./UnifiedRibbon.tsx";

afterEach(() => {
  cleanup();
});

describe("Wave 3 ribbon fixes", () => {
  it("UF-14: translates store error codes in PageTab, DesignTab, ViewTab, and UnifiedRibbon uploads", async () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    doc.guides = [{ id: "g_1", axis: "x", pos_mm: 10 }];
    doc.background = {
      kind: "image",
      asset_id: "asset_bg_old",
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    const store = createUnifiedEditorStore(doc);
    const onError = vi.fn();

    const state = store.getState();
    vi.spyOn(state, "updateCanvas").mockReturnValue(unifiedFail("CANVAS_MARGIN_EXCEEDS_SIZE"));
    vi.spyOn(state, "setMirrorOutput").mockReturnValue(unifiedFail("VALIDATION_FAILED"));
    vi.spyOn(state, "setPageFrame").mockReturnValue(unifiedFail("PAGE_FRAME_INVALID"));
    vi.spyOn(state, "setBackground").mockReturnValue(unifiedFail("BACKGROUND_NOT_ALLOWED_IN_MODE"));
    vi.spyOn(state, "setGuidesLocked").mockReturnValue(unifiedFail("GUIDES_INVALID"));
    vi.spyOn(state, "clearGuides").mockReturnValue(unifiedFail("GUIDE_NOT_FOUND"));

    const uploadImg = vi.fn(async () => ({
      assetId: "asset_up_1",
      naturalWidth: 200,
      naturalHeight: 120,
    }));

    render(
      <UnifiedRibbon
        store={store}
        bindGlobalShortcuts={false}
        actions={{
          onUploadImage: uploadImg,
          onUploadBackgroundImage: uploadImg,
        }}
        onError={onError}
      />,
    );

    // PageTab: updateCanvas & setMirrorOutput
    fireEvent.click(screen.getByTestId("ribbon-tab-page"));
    fireEvent.click(screen.getByTestId("ribbon-page-portrait"));
    expect(onError).toHaveBeenLastCalledWith(
      translateUnifiedStoreError("CANVAS_MARGIN_EXCEEDS_SIZE"),
    );

    fireEvent.click(screen.getByTestId("ribbon-page-mirror"));
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("VALIDATION_FAILED"));

    // DesignTab: setPageFrame, solid bg, pattern bg, clear photo bg
    fireEvent.click(screen.getByTestId("ribbon-tab-design"));
    fireEvent.click(screen.getByTestId("ribbon-design-page-frame"));
    fireEvent.click(screen.getByTestId("ribbon-design-page-frame-none"));
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("PAGE_FRAME_INVALID"));

    fireEvent.click(screen.getByTestId("ribbon-design-bg-solid"));
    fireEvent.click(screen.getByTestId("ribbon-design-bg-swatch-D62828"));
    expect(onError).toHaveBeenLastCalledWith(
      translateUnifiedStoreError("BACKGROUND_NOT_ALLOWED_IN_MODE"),
    );

    fireEvent.click(screen.getByTestId("ribbon-design-bg-pattern"));
    const firstPattern = screen
      .getByTestId("ribbon-design-bg-pattern-grid")
      .querySelector("button") as HTMLButtonElement;
    fireEvent.click(firstPattern);
    expect(onError).toHaveBeenLastCalledWith(
      translateUnifiedStoreError("BACKGROUND_NOT_ALLOWED_IN_MODE"),
    );

    fireEvent.click(screen.getByTestId("ribbon-design-bg-photo"));
    fireEvent.click(screen.getByTestId("ribbon-design-bg-photo-clear"));
    expect(onError).toHaveBeenLastCalledWith(
      translateUnifiedStoreError("BACKGROUND_NOT_ALLOWED_IN_MODE"),
    );

    // ViewTab: setGuidesLocked & clearGuides
    fireEvent.click(screen.getByTestId("ribbon-tab-view"));
    fireEvent.click(screen.getByTestId("ribbon-view-guides"));
    fireEvent.click(screen.getByTestId("ribbon-view-guides-lock"));
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("GUIDES_INVALID"));

    fireEvent.click(screen.getByTestId("ribbon-view-guides"));
    fireEvent.click(screen.getByTestId("ribbon-view-guides-clear"));
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("GUIDE_NOT_FOUND"));

    // UnifiedRibbon: background image upload failure from store
    const bgInput = screen.getByTestId("unified-ribbon-bg-image-input") as HTMLInputElement;
    const fakeImg = new File(["png"], "bg.png", { type: "image/png" });
    fireEvent.change(bgInput, { target: { files: [fakeImg] } });
    await waitFor(() => {
      expect(onError).toHaveBeenLastCalledWith(
        translateUnifiedStoreError("BACKGROUND_NOT_ALLOWED_IN_MODE"),
        { source: "image-upload:bg.png" },
      );
    });

    // UnifiedRibbon: image upload at object limit reports OBJECTS_COUNT_EXCEEDED
    const fullDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i++) {
      fullDoc.objects.push(
        createUnifiedObject("text", fullDoc, { id: `uf14_${String(i)}` }, { stagger: false }),
      );
    }
    act(() => {
      store.getState().loadDocument(fullDoc);
    });
    const imgInput = screen.getByTestId("unified-ribbon-image-input") as HTMLInputElement;
    fireEvent.change(imgInput, { target: { files: [fakeImg] } });
    await waitFor(() => {
      expect(onError).toHaveBeenLastCalledWith(
        translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"),
        { source: "image-upload:bg.png" },
      );
    });
  });

  it("V-11: moves focus into ShortcutsHelpModal, traps Tab, closes on Esc without clearing selection, and restores trigger focus", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let textId = "";
    act(() => {
      const added = store.getState().createAndAddObject("text", { content: "FocusKeep" });
      if (added.ok) {
        textId = added.value.id;
        store.getState().setSelectedIds([textId]);
      }
    });

    render(
      <div>
        <UnifiedRibbon store={store} defaultTab="view" />
        <button type="button" data-testid="unified-stage-root" aria-label="stage" />
      </div>,
    );

    const shortcutsBtn = screen.getByTestId("ribbon-view-shortcuts");
    shortcutsBtn.focus();
    expect(document.activeElement).toBe(shortcutsBtn);

    fireEvent.click(shortcutsBtn);
    const modal = await screen.findByTestId("ribbon-shortcuts-modal");
    const closeBtn = screen.getByTestId("ribbon-shortcuts-close");

    // 1. Focus moves inside the shortcuts modal on open
    expect(modal.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).toBe(closeBtn);

    // 2. Tab / Shift+Tab stays trapped inside the modal
    fireEvent.keyDown(closeBtn, { key: "Tab" });
    expect(modal.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(closeBtn, { key: "Tab", shiftKey: true });
    expect(modal.contains(document.activeElement)).toBe(true);

    // 3. Esc closes modal, preserves canvas selection, and restores focus to trigger button
    fireEvent.keyDown(closeBtn, { key: "Escape" });
    expect(screen.queryByTestId("ribbon-shortcuts-modal")).toBeNull();
    expect(store.getState().selectedIds).toEqual([textId]);
    expect(document.activeElement).toBe(shortcutsBtn);

    // 4. Opening via '?' from canvas restores focus to canvas stage on Esc
    const stageRoot = screen.getByTestId("unified-stage-root");
    stageRoot.focus();
    fireEvent.keyDown(stageRoot, { key: "?" });
    const modalFromKey = await screen.findByTestId("ribbon-shortcuts-modal");
    expect(modalFromKey.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    expect(screen.queryByTestId("ribbon-shortcuts-modal")).toBeNull();
    expect(document.activeElement).toBe(stageRoot);
  });

  it("V-11: modal-opening ribbon buttons keep focus for dialog restoration instead of stealing focus to canvas", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(
      <div>
        <UnifiedRibbon
          store={store}
          bindGlobalShortcuts={false}
          actions={{
            onOpenTemplates: vi.fn(),
            onOpenDrafts: vi.fn(),
            onSaveTemplateAs: vi.fn(),
            onImportFile: vi.fn(),
            onOpenBarcodeDecode: vi.fn(),
            onOpenScreenCapture: vi.fn(),
            onOpenSymbols: vi.fn(),
            onOpenDatasetManager: vi.fn(),
            onImportDataset: vi.fn(),
            onOpenSequenceDialog: vi.fn(),
            onOpenDataFilter: vi.fn(),
            onOpenFontManager: vi.fn(),
            onOpenUserDefaults: vi.fn(),
          }}
        />
        <button type="button" data-testid="unified-stage-root" aria-label="stage" />
      </div>,
    );

    const modalButtonsByTab: ReadonlyArray<readonly [string, readonly string[]]> = [
      [
        "file",
        [
          "ribbon-file-templates",
          "ribbon-file-drafts",
          "ribbon-file-save-as",
          "ribbon-file-import",
        ],
      ],
      [
        "insert",
        ["ribbon-insert-decode-barcode", "ribbon-insert-screen-capture", "ribbon-insert-symbol"],
      ],
      [
        "data",
        ["ribbon-data-dataset", "ribbon-data-import", "ribbon-data-sequence", "ribbon-data-filter"],
      ],
      ["view", ["ribbon-view-fonts", "ribbon-view-user-defaults"]],
    ];

    for (const [tabId, buttonIds] of modalButtonsByTab) {
      fireEvent.click(screen.getByTestId(`ribbon-tab-${tabId}`));
      for (const btnId of buttonIds) {
        const btn = screen.getByTestId(btnId);
        btn.focus();
        fireEvent.click(btn);
        expect(document.activeElement, `${btnId} should retain focus for modal restoration`).toBe(
          btn,
        );
      }
    }

    // Immediate canvas action buttons still return focus to canvas (UF-08 preserved)
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    const insertTextBtn = screen.getByTestId("ribbon-insert-text");
    insertTextBtn.focus();
    fireEvent.click(insertTextBtn);
    expect(document.activeElement).toBe(screen.getByTestId("unified-stage-root"));
  });

  it("P-22: ViewTab provides grid spacing presets and custom input inside popover without inline strip inputs", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(<UnifiedRibbon store={store} defaultTab="view" bindGlobalShortcuts={false} />);

    // Closed ribbon strip stays free of inline inputs
    const viewPanel = screen.getByTestId("ribbon-panel-view");
    expect(viewPanel.querySelectorAll("input, select, textarea")).toHaveLength(0);

    // Preset selection updates gridStepMm in store
    fireEvent.click(screen.getByTestId("ribbon-view-grid-step"));
    fireEvent.click(screen.getByTestId("ribbon-view-grid-step-5"));
    expect(store.getState().gridStepMm).toBe(5);
    expect(screen.queryByRole("menu")).toBeNull();

    // Custom numeric input commits valid spacing and clamps out-of-range values to [0.2, 20]
    fireEvent.click(screen.getByTestId("ribbon-view-grid-step"));
    const input = screen.getByTestId("ribbon-view-grid-step-input") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "2.4" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(store.getState().gridStepMm).toBe(2.4);
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.click(screen.getByTestId("ribbon-view-grid-step"));
    const input2 = screen.getByTestId("ribbon-view-grid-step-input") as HTMLInputElement;
    fireEvent.change(input2, { target: { value: "0.05" } });
    fireEvent.keyDown(input2, { key: "Enter" });
    expect(store.getState().gridStepMm).toBe(0.2);

    fireEvent.click(screen.getByTestId("ribbon-view-grid-step"));
    const input3 = screen.getByTestId("ribbon-view-grid-step-input") as HTMLInputElement;
    fireEvent.change(input3, { target: { value: "50" } });
    fireEvent.keyDown(input3, { key: "Enter" });
    expect(store.getState().gridStepMm).toBe(20);
  });

  it("P-24: HomeTab provides compact icon buttons for strike, vertical, rotate/flip, lock/unlock, and select-all", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let textId = "";
    let barcodeId = "";
    act(() => {
      const tRes = store.getState().createAndAddObject("text", { content: "Hi" });
      const bRes = store.getState().createAndAddObject("barcode", { content: "12345" });
      if (tRes.ok && bRes.ok) {
        textId = tRes.value.id;
        barcodeId = bRes.value.id;
        store.getState().setSelectedIds([textId]);
      }
    });

    render(<UnifiedRibbon store={store} defaultTab="home" bindGlobalShortcuts={false} />);

    // Strikethrough & vertical text toggles
    const strikeBtn = screen.getByTestId("ribbon-home-strike");
    const verticalBtn = screen.getByTestId("ribbon-home-vertical");
    expect(strikeBtn.getAttribute("title")).toBeTruthy();
    expect(verticalBtn.getAttribute("title")).toBeTruthy();

    fireEvent.click(strikeBtn);
    fireEvent.click(verticalBtn);
    const updatedText = store.getState().document.objects.find((o) => o.id === textId);
    expect(updatedText?.type === "text" && updatedText.strike).toBe(true);
    expect(updatedText?.type === "text" && updatedText.vertical).toBe(true);

    // Rotate left/right and flip X/Y via transform menu
    fireEvent.click(screen.getByTestId("ribbon-home-transform"));
    fireEvent.click(screen.getByTestId("ribbon-home-rotate-right"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.rotation_deg).toBe(90);

    fireEvent.click(screen.getByTestId("ribbon-home-transform"));
    fireEvent.click(screen.getByTestId("ribbon-home-rotate-left"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.rotation_deg).toBe(0);

    fireEvent.click(screen.getByTestId("ribbon-home-transform"));
    fireEvent.click(screen.getByTestId("ribbon-home-flip-x"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.flip_x).toBe(true);

    fireEvent.click(screen.getByTestId("ribbon-home-transform"));
    fireEvent.click(screen.getByTestId("ribbon-home-flip-y"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.flip_y).toBe(true);

    // Barcode selection disables flip items inside transform menu
    act(() => {
      store.getState().setSelectedIds([barcodeId]);
    });
    fireEvent.click(screen.getByTestId("ribbon-home-transform"));
    expect((screen.getByTestId("ribbon-home-flip-x") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("ribbon-home-flip-y") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.keyDown(window, { key: "Escape" });

    // Lock / unlock toggle
    act(() => {
      store.getState().setSelectedIds([textId]);
    });
    fireEvent.click(screen.getByTestId("ribbon-home-lock"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.locked).toBe(true);
    fireEvent.click(screen.getByTestId("ribbon-home-lock"));
    expect(store.getState().document.objects.find((o) => o.id === textId)?.locked).toBe(false);

    // Select all button selects all visible objects
    act(() => {
      store.getState().clearSelection();
    });
    fireEvent.click(screen.getByTestId("ribbon-home-select-all"));
    expect(store.getState().selectedIds).toEqual([textId, barcodeId]);
  });
});
