// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  UNIFIED_COLOR_FRAMES,
  UNIFIED_PATTERNS,
  UNIFIED_STICKERS,
  type UnifiedSymbolCategory,
  type UnifiedSymbolLibrary,
  type UnifiedSymbolLoader,
  type UnifiedSymbolRecord,
} from "../../assets/unified-catalog.ts";
import {
  createDefaultCropRect,
  createDefaultImageFilter,
  createDefaultUnifiedDocument,
  type UnifiedFrameObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
} from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  AssetLibraryDrawer,
  BackgroundDrawer,
  FramesDrawer,
  StickersDrawer,
  SymbolsDrawer,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

function assertOnlyToggleSwitches(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);
  const switches = container.querySelectorAll('button[role="switch"]');
  for (const btn of switches) {
    const row = btn.parentElement;
    expect(row).toBeTruthy();
    const children = Array.from(row?.children ?? []);
    expect(children.indexOf(btn)).toBeGreaterThan(0);
  }
}

const MOCK_SYM_ELECTRIC: UnifiedSymbolRecord = {
  id: "elec-bolt",
  name: "高压电",
  category: "electric",
  categoryName: "电工安全",
  zh: ["高压电", "闪电"],
  en: ["high voltage", "bolt"],
  d: "M12 2L5 14h6l-1 8 7-12h-6z",
  layers: [],
};

const MOCK_SYM_ARROW: UnifiedSymbolRecord = {
  id: "arrow-up",
  name: "向上箭头",
  category: "arrows",
  categoryName: "箭头",
  zh: ["向上", "箭头"],
  en: ["up", "arrow"],
  d: "M12 4l8 8h-5v8H9v-8H4z",
  layers: [],
};

describe("BackgroundDrawer", () => {
  it("gates background options strictly by monochrome, bicolor_black_red, and full_color", async () => {
    // 1. Monochrome: tape preview ToggleSwitch + upgrade CTA, no patterns/photo
    const monoStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onUpgrade = vi.fn();
    const { container } = render(
      <BackgroundDrawer store={monoStore} onRequestColorModeChange={onUpgrade} />,
    );
    assertOnlyToggleSwitches(container);
    expect(screen.getByTestId("drawer-bg-mono-gate")).toBeTruthy();
    expect(screen.queryByTestId("drawer-bg-patterns-section")).toBeNull();
    expect(screen.queryByTestId("drawer-bg-photo-section")).toBeNull();

    const initialTapePreview = monoStore.getState().tapePreviewEnabled;
    fireEvent.click(screen.getByTestId("drawer-bg-tape-preview"));
    expect(monoStore.getState().tapePreviewEnabled).toBe(!initialTapePreview);
    fireEvent.click(screen.getByTestId("drawer-bg-upgrade-mode"));
    expect(onUpgrade).toHaveBeenCalledTimes(1);
    cleanup();

    // 2. Bicolor: 3-color solid + 12 patterns, NO photo section
    const biStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    render(<BackgroundDrawer store={biStore} onUploadImage={vi.fn()} />);
    expect(screen.getByTestId("drawer-bg-patterns-section")).toBeTruthy();
    expect(screen.queryByTestId("drawer-bg-photo-section")).toBeNull();
    const biSolid = screen.getByTestId("drawer-bg-solid-color");
    expect(biSolid.querySelectorAll("button").length).toBe(3);
    const firstPattern = UNIFIED_PATTERNS[0];
    expect(firstPattern).toBeTruthy();
    if (firstPattern) {
      fireEvent.click(screen.getByTestId(`drawer-pattern-${firstPattern.id}`));
    }
    expect(biStore.getState().document.background.kind).toBe("pattern");
    cleanup();

    // 3. Full color: photo background enabled
    const fullStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const onUploadImage = vi.fn().mockResolvedValue({
      assetId: "a".repeat(64),
      naturalWidth: 800,
      naturalHeight: 400,
    });
    render(<BackgroundDrawer store={fullStore} onUploadImage={onUploadImage} />);
    expect(screen.getByTestId("drawer-bg-photo-section")).toBeTruthy();
    const input = screen.getByTestId("drawer-bg-photo-input") as HTMLInputElement;
    fireEvent.change(input, {
      target: { files: [new File(["img"], "bg.png", { type: "image/png" })] },
    });
    await waitFor(() => {
      expect(fullStore.getState().document.background.kind).toBe("image");
    });
    fireEvent.click(screen.getByTestId("drawer-bg-fit-contain"));
    const bgAfterFit = fullStore.getState().document.background;
    expect(bgAfterFit.kind === "image" ? bgAfterFit.fit : null).toBe("contain");
    fireEvent.click(screen.getByTestId("drawer-bg-photo-clear"));
    expect(fullStore.getState().document.background.kind).toBe("color");
  });

  it("exposes crop and filter controls for full-color photo backgrounds (P-19)", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    doc.background = {
      kind: "image",
      asset_id: "b".repeat(64),
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    const store = createUnifiedEditorStore(doc);
    render(<BackgroundDrawer store={store} onUploadImage={vi.fn()} />);

    // Filter presets + sliders + reset
    expect(screen.getByTestId("drawer-bg-filter-vivid")).toBeTruthy();
    fireEvent.click(screen.getByTestId("drawer-bg-filter-vivid"));
    let bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter.preset : null).toBe("vivid");

    const brightness = screen.getByTestId("drawer-bg-brightness") as HTMLInputElement;
    fireEvent.change(brightness, { target: { value: "25" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter.brightness : null).toBe(25);

    const contrast = screen.getByTestId("drawer-bg-contrast") as HTMLInputElement;
    fireEvent.change(contrast, { target: { value: "-15" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter.contrast : null).toBe(-15);

    const saturation = screen.getByTestId("drawer-bg-saturation") as HTMLInputElement;
    fireEvent.change(saturation, { target: { value: "40" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter.saturation : null).toBe(40);

    fireEvent.click(screen.getByTestId("drawer-bg-reset-filter"));
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter : null).toEqual(createDefaultImageFilter());

    // Crop zoom + X/Y offset + reset
    const cropX = screen.getByTestId("drawer-bg-crop-x") as HTMLInputElement;
    expect(cropX.disabled).toBe(true);
    const cropZoom = screen.getByTestId("drawer-bg-crop-zoom") as HTMLInputElement;
    fireEvent.change(cropZoom, { target: { value: "200" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.crop_rect : null).toEqual({ x: 0.25, y: 0.25, w: 0.5, h: 0.5 });

    expect((screen.getByTestId("drawer-bg-crop-x") as HTMLInputElement).disabled).toBe(false);
    fireEvent.change(screen.getByTestId("drawer-bg-crop-x"), { target: { value: "100" } });
    fireEvent.change(screen.getByTestId("drawer-bg-crop-y"), { target: { value: "-100" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.crop_rect : null).toEqual({ x: 0.5, y: 0, w: 0.5, h: 0.5 });

    fireEvent.click(screen.getByTestId("drawer-bg-reset-crop"));
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.crop_rect : null).toEqual(createDefaultCropRect());
  });
});

describe("FramesDrawer", () => {
  it("lists 20 mono page frames in monochrome, 32 in full_color, and inserts standalone frame objects", () => {
    const monoStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<FramesDrawer store={monoStore} />);

    // 1 "none" tile + 20 mono page frames = 21 tiles
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(21);
    fireEvent.click(screen.getByTestId("drawer-frame-page-rounded"));
    expect(monoStore.getState().document.page_frame?.frame_id).toBe("rounded");
    expect(screen.queryByTestId("drawer-frame-primary-color")).toBeNull();

    // Switch to object frames -> 20 mono frames, inserts frame object
    fireEvent.click(screen.getByTestId("drawer-frame-scope-object"));
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(20);
    fireEvent.click(screen.getByTestId("drawer-frame-object-double"));
    expect(monoStore.getState().document.objects.length).toBe(1);
    expect((monoStore.getState().document.objects[0] as UnifiedFrameObject).frame_id).toBe(
      "double",
    );
    cleanup();

    // Full color: 1 "none" tile + 32 page frames (20 mono + 12 color) = 33 tiles
    const fullStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const firstColorFrame = UNIFIED_COLOR_FRAMES[0];
    expect(firstColorFrame).toBeTruthy();
    render(<FramesDrawer store={fullStore} />);
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(33);
    if (firstColorFrame) {
      fireEvent.click(screen.getByTestId(`drawer-frame-page-${firstColorFrame.id}`));
      expect(fullStore.getState().document.page_frame?.frame_id).toBe(firstColorFrame.id);
    }
    expect(screen.getByTestId("drawer-frame-primary-color")).toBeTruthy();
    expect(screen.getByTestId("drawer-frame-secondary-color")).toBeTruthy();
  });

  it("hides corner-decorated page frames on round and oval media while keeping object frames", () => {
    const roundDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 20,
      heightMm: 20,
    });
    roundDoc.canvas.label_shape = { kind: "round" };
    const roundStore = createUnifiedEditorStore(roundDoc);
    render(<FramesDrawer store={roundStore} />);

    // 1 "none" tile + 6 contour-capable mono page frames = 7 tiles
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(7);
    expect(screen.getByTestId("drawer-frame-page-dotted")).toBeTruthy();
    expect(screen.queryByTestId("drawer-frame-page-ornate")).toBeNull();
    expect(screen.queryByTestId("drawer-frame-page-brackets")).toBeNull();

    // Switching to object scope shows all 20 standalone object frames
    fireEvent.click(screen.getByTestId("drawer-frame-scope-object"));
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(20);
    cleanup();

    // Full-color oval via explicit labelShape prop: 1 "none" + 12 contour-capable frames = 13
    const ovalStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 38.1, heightMm: 25.4 }),
    );
    render(<FramesDrawer store={ovalStore} labelShape={{ kind: "oval" }} />);
    expect(screen.getByTestId("drawer-frame-grid").children.length).toBe(13);
    expect(screen.getByTestId("drawer-frame-page-frame-dotted")).toBeTruthy();
    expect(screen.queryByTestId("drawer-frame-page-frame-corners")).toBeNull();
  });

  it("formats and updates page frame inset according to unit preference with bounded decimals (P-14)", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.page_frame = {
      frame_id: "rounded",
      primary_color: "#000000",
      secondary_color: "#000000",
      inset_mm: 2.54,
      stroke_scale: 1,
    };
    const store = createUnifiedEditorStore(doc);
    render(<FramesDrawer store={store} unit="in" />);

    const controls = screen.getByTestId("drawer-page-frame-controls");
    expect(controls.textContent).toContain("0.1 in");
    expect(controls.textContent).not.toContain("mm");

    const insetSlider = screen.getByTestId("drawer-frame-inset") as HTMLInputElement;
    fireEvent.change(insetSlider, { target: { value: "0.2" } });
    expect(store.getState().document.page_frame?.inset_mm).toBeCloseTo(5.08, 2);
  });
});

describe("StickersDrawer", () => {
  it("gates monochrome mode and supports insert and replace in bicolor/full_color", () => {
    const monoStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onUpgrade = vi.fn();
    render(<StickersDrawer store={monoStore} onRequestColorModeChange={onUpgrade} />);
    expect(screen.getByTestId("drawer-stickers-mono-gate")).toBeTruthy();
    fireEvent.click(screen.getByTestId("drawer-stickers-upgrade-mode"));
    expect(onUpgrade).toHaveBeenCalledTimes(1);
    cleanup();

    const fullStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const { rerender } = render(<StickersDrawer store={fullStore} />);
    expect(screen.getByTestId("drawer-sticker-grid").children.length).toBe(40);

    // Insert sticker
    const firstSticker = UNIFIED_STICKERS[0];
    const secondSticker = UNIFIED_STICKERS[1];
    expect(firstSticker).toBeTruthy();
    expect(secondSticker).toBeTruthy();
    if (!firstSticker || !secondSticker) return;

    fireEvent.click(screen.getByTestId(`drawer-sticker-${firstSticker.id}`));
    expect(fullStore.getState().document.objects.length).toBe(1);
    const insertedId = fullStore.getState().document.objects[0]?.id ?? "";
    expect((fullStore.getState().document.objects[0] as UnifiedStickerObject).sticker_id).toBe(
      firstSticker.id,
    );

    // Replace mode updates existing sticker instead of adding
    rerender(<StickersDrawer store={fullStore} replaceObjectId={insertedId} />);
    fireEvent.click(screen.getByTestId(`drawer-sticker-${secondSticker.id}`));
    expect(fullStore.getState().document.objects.length).toBe(1);
    expect((fullStore.getState().document.objects[0] as UnifiedStickerObject).sticker_id).toBe(
      secondSticker.id,
    );
  });
});

describe("SymbolsDrawer & AssetLibraryDrawer", () => {
  it("lazily loads symbol packs via symbolLoader, searches across packs, supports replace and quick chars", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const electricPack: UnifiedSymbolCategory = {
      id: "electric",
      name: "电工安全",
      symbols: [MOCK_SYM_ELECTRIC],
    };
    const arrowPack: UnifiedSymbolCategory = {
      id: "arrows",
      name: "箭头",
      symbols: [MOCK_SYM_ARROW],
    };
    const fullLib: UnifiedSymbolLibrary = {
      categories: [electricPack, arrowPack],
      byId: new Map([
        [MOCK_SYM_ELECTRIC.id, MOCK_SYM_ELECTRIC],
        [MOCK_SYM_ARROW.id, MOCK_SYM_ARROW],
      ]),
      all: [MOCK_SYM_ELECTRIC, MOCK_SYM_ARROW],
    };
    const loader: UnifiedSymbolLoader = {
      loadPack: vi
        .fn()
        .mockImplementation(async (cat) => (cat === "arrows" ? arrowPack : electricPack)),
      loadAll: vi.fn().mockResolvedValue(fullLib),
      getLoadedLibrary: vi.fn().mockReturnValue(null),
      getLoadedSymbol: vi.fn().mockReturnValue(undefined),
      isPackLoaded: vi.fn().mockReturnValue(false),
    };

    const { rerender } = render(<SymbolsDrawer store={store} symbolLoader={loader} />);
    await waitFor(() => {
      expect(screen.getByTestId("drawer-symbol-elec-bolt")).toBeTruthy();
    });
    expect(loader.loadPack).toHaveBeenCalledWith("electric");

    // Insert symbol
    fireEvent.click(screen.getByTestId("drawer-symbol-elec-bolt"));
    expect(store.getState().document.objects.length).toBe(1);
    const symObjId = store.getState().document.objects[0]?.id ?? "";
    expect((store.getState().document.objects[0] as UnifiedSymbolObject).symbol_id).toBe(
      "elec-bolt",
    );

    // Search triggers loadAll and finds arrow
    fireEvent.change(screen.getByTestId("drawer-symbol-search"), { target: { value: "箭头" } });
    await waitFor(() => {
      expect(screen.getByTestId("drawer-symbol-arrow-up")).toBeTruthy();
    });
    expect(loader.loadAll).toHaveBeenCalledTimes(1);

    // Replace existing symbol
    rerender(<SymbolsDrawer store={store} symbolLoader={loader} replaceObjectId={symObjId} />);
    fireEvent.click(screen.getByTestId("drawer-symbol-arrow-up"));
    expect(store.getState().document.objects.length).toBe(1);
    expect((store.getState().document.objects[0] as UnifiedSymbolObject).symbol_id).toBe(
      "arrow-up",
    );

    // Quick chars tab
    rerender(<SymbolsDrawer store={store} symbolLibrary={fullLib} />);
    fireEvent.change(screen.getByTestId("drawer-symbol-search"), { target: { value: "" } });
    fireEvent.click(screen.getByTestId("drawer-symbol-cat-chars"));
    fireEvent.click(screen.getByTestId("drawer-symbol-char-★"));
    expect(store.getState().document.objects.length).toBe(2);
    cleanup();

    // AssetLibraryDrawer hides stickers tab in monochrome and shows all 4 in full_color
    const monoStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const { rerender: rerenderDrawer } = render(
      <AssetLibraryDrawer store={monoStore} symbolLibrary={fullLib} />,
    );
    expect(screen.queryByTestId("asset-drawer-tab-stickers")).toBeNull();
    expect(screen.getByTestId("asset-drawer-tab-symbols")).toBeTruthy();

    const colorStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const existing = createUnifiedObject("sticker", colorStore.getState().document, {
      id: "stk_1",
      sticker_id: "nature-leaf",
    });
    colorStore.getState().addObject(existing);
    rerenderDrawer(<AssetLibraryDrawer store={colorStore} symbolLibrary={fullLib} />);
    expect(screen.getByTestId("asset-drawer-tab-stickers")).toBeTruthy();
    fireEvent.click(screen.getByTestId("asset-drawer-tab-frames"));
    expect(screen.getByTestId("drawer-frames")).toBeTruthy();
  });
});
