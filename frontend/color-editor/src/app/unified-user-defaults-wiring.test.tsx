// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { insertFieldPlaceholderInStore } from "../features/data-merge/index.ts";
import { createCustomFontRegistry, createMemoryFontStorage } from "../features/fonts/index.ts";
import {
  USER_DEFAULTS_STORAGE_KEY,
  UserDefaultsModal,
  writeRawUserDefaultOverrides,
} from "../features/insert-tools/index.ts";
import { SymbolsDrawer } from "../features/library/index.ts";
import { insertSequenceFieldIntoStore, SequenceDialog } from "../features/sequence/index.ts";
import {
  createUnifiedHostEventBus,
  type StorageLike,
  type UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedLineObject,
  type UnifiedObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../model/index.ts";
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

function setupWiredEditor(colorMode: UnifiedColorMode = "full_color") {
  const toasts: Array<{ message: string; kind: string | undefined }> = [];
  const bridge: UnifiedEditorHostBridge = {
    api: async <T = unknown>() => ({ items: [] }) as T,
    apiBinary: async () => new Blob(),
    navigateTo: () => {},
    toast: (message, kind) => {
      toasts.push({ message, kind });
    },
    onSubmitted: () => {},
    getPrinters: () => [],
    syncPrinters: async () => {},
    getDefaultStrategy: () => "smart",
    eventBus: createUnifiedHostEventBus(),
  };
  const store = createUnifiedEditorStore(createDefaultUnifiedDocument({ colorMode }));
  const controller = createUnifiedHostController(bridge, store, { storage: createMemoryStorage() });
  const fontRegistry = createCustomFontRegistry({ storage: createMemoryFontStorage() });

  const view = render(
    <UnifiedEditorApp store={store} controller={controller} fontRegistry={fontRegistry} />,
  );

  return { store, controller, fontRegistry, toasts, ...view };
}

function lastObject<T extends UnifiedObject>(
  store: ReturnType<typeof createUnifiedEditorStore>,
): T {
  const objs = store.getState().document.objects;
  const item = objs[objs.length - 1];
  if (!item) throw new Error("Expected at least one object");
  return item as T;
}

function stripIdentityAndOrigin(obj: UnifiedObject): Record<string, unknown> {
  const { id: _id, x_mm: _x, y_mm: _y, ...rest } = obj;
  return rest;
}

afterEach(() => {
  cleanup();
  window.localStorage.removeItem(USER_DEFAULTS_STORAGE_KEY);
  vi.restoreAllMocks();
});

describe("InsertTab parity baseline (before and after unified store hook)", () => {
  it("matches exact field-by-field output for text, datetime, all 6 shapes, and all 3 lines with custom defaults", () => {
    writeRawUserDefaultOverrides({
      text: {
        font_family: "Noto Sans CJK SC",
        font_size_mm: 7.5,
        bold: true,
        italic: true,
        align: "center",
        line_height: 1.4,
        color: "#CC2200",
        text_box_mode: "auto_length",
        text_effect: "outline",
      },
      shape: {
        stroke: "#FF0000",
        stroke_mm: 0.7,
        line_style: "dash",
        fill: "#0055FF",
        fill_pattern: "solid",
        radius_mm: 3.5,
        sides: 8,
        star: false,
        star_ratio: 42,
        line_start_cap: "circle",
        line_end_cap: "square",
        cap_angle: 35,
        cap_length_mm: 2.5,
      },
      datetime: {
        font_family: "Noto Sans CJK SC",
        font_size_mm: 5.5,
        bold: true,
        dt_format: "YYYY/MM/DD HH:mm",
        dt_update_mode: "manual",
        dt_half_width: false,
        color: "#FF1100",
      },
    });

    const { store } = setupWiredEditor("bicolor_black_red");
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));

    // 1. Text
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    const txt = lastObject<UnifiedTextObject>(store);
    expect(txt.type).toBe("text");
    expect(txt.font_family).toBe("Noto Sans CJK SC");
    expect(txt.font_size_mm).toBe(7.5);
    expect(txt.bold).toBe(true);
    expect(txt.italic).toBe(true);
    expect(txt.align).toBe("center");
    expect(txt.line_height).toBe(1.4);
    expect(txt.color).toBe("#D62828");
    expect(txt.text_box_mode).toBe("auto_length");
    expect(txt.mono_effect).toBe("outline");

    // 2. DateTime
    fireEvent.click(screen.getByTestId("ribbon-insert-datetime"));
    const dt = lastObject<UnifiedDateTimeObject>(store);
    expect(dt.type).toBe("datetime");
    expect(dt.font_family).toBe("Noto Sans CJK SC");
    expect(dt.font_size_mm).toBe(5.5);
    expect(dt.bold).toBe(true);
    expect(dt.dt_format).toBe("YYYY/MM/DD HH:mm");
    expect(dt.dt_update_mode).toBe("manual");
    expect(dt.dt_half_width).toBe(false);
    expect(dt.color).toBe("#D62828");

    // 3. Shapes (rect inherits radius_mm; roundRect overrides radius_mm=2; ellipse ignores radius_mm;
    //    polygon overrides sides=6,star=false while inheriting star_ratio; star overrides sides=5,star=true,star_ratio=45)
    const clickShape = (id: string) => {
      fireEvent.click(screen.getByTestId("ribbon-insert-shape"));
      fireEvent.click(screen.getByTestId(`ribbon-insert-shape-${id}`));
      return lastObject<UnifiedShapeObject>(store);
    };

    const rect = clickShape("rect");
    expect(rect.shape_kind).toBe("rect");
    expect(rect.radius_mm).toBe(3.5);
    expect(rect.stroke_color).toBe("#D62828");
    expect(rect.stroke_width_mm).toBe(0.7);
    expect(rect.line_style).toBe("dash");
    expect(rect.fill_pattern).toBe("solid");
    expect(rect.fill_color).toBe("#000000");

    const roundRect = clickShape("roundRect");
    expect(roundRect.shape_kind).toBe("rect");
    expect(roundRect.radius_mm).toBe(2);
    expect(roundRect.stroke_width_mm).toBe(0.7);

    const ellipse = clickShape("ellipse");
    expect(ellipse.shape_kind).toBe("ellipse");
    expect(ellipse.radius_mm).toBe(0);
    expect(ellipse.stroke_width_mm).toBe(0.7);

    const polygon = clickShape("polygon");
    expect(polygon.shape_kind).toBe("polygon");
    expect(polygon.sides).toBe(6);
    expect(polygon.star).toBe(false);
    expect(polygon.star_ratio).toBe(42);
    expect(polygon.stroke_width_mm).toBe(0.7);

    const star = clickShape("star");
    expect(star.shape_kind).toBe("polygon");
    expect(star.sides).toBe(5);
    expect(star.star).toBe(true);
    expect(star.star_ratio).toBe(45);
    expect(star.stroke_width_mm).toBe(0.7);

    const arc = clickShape("arc");
    expect(arc.shape_kind).toBe("arc");
    expect(arc.arc_kind).toBe("pie");
    expect(arc.start_angle).toBe(0);
    expect(arc.end_angle).toBe(270);
    expect(arc.stroke_width_mm).toBe(0.7);

    // 4. Lines (plain inherits start_cap/end_cap; arrow & doubleArrow override caps while inheriting stroke/style)
    const clickLine = (id: string) => {
      fireEvent.click(screen.getByTestId("ribbon-insert-line"));
      fireEvent.click(screen.getByTestId(`ribbon-insert-line-${id}`));
      return lastObject<UnifiedLineObject>(store);
    };

    const plainLine = clickLine("plain");
    expect(plainLine.start_cap).toBe("circle");
    expect(plainLine.end_cap).toBe("square");
    expect(plainLine.stroke_color).toBe("#D62828");
    expect(plainLine.stroke_width_mm).toBe(0.7);
    expect(plainLine.line_style).toBe("dash");
    expect(plainLine.cap_angle).toBe(35);
    expect(plainLine.cap_length_mm).toBe(2.5);

    const arrowLine = clickLine("arrow");
    expect(arrowLine.start_cap).toBe("none");
    expect(arrowLine.end_cap).toBe("arrow_filled");
    expect(arrowLine.stroke_width_mm).toBe(0.7);
    expect(arrowLine.cap_angle).toBe(35);

    const doubleArrowLine = clickLine("doubleArrow");
    expect(doubleArrowLine.start_cap).toBe("arrow_filled");
    expect(doubleArrowLine.end_cap).toBe("arrow_filled");
    expect(doubleArrowLine.stroke_width_mm).toBe(0.7);

    expect(validateUnifiedDocument(store.getState().document).valid).toBe(true);
  });

  it("produces identical objects with no user defaults configured", () => {
    const { store } = setupWiredEditor("monochrome");
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    const txt = lastObject<UnifiedTextObject>(store);
    expect(stripIdentityAndOrigin(txt)).toMatchObject({
      type: "text",
      content: "标签文字",
      font_family: "system-ui",
      font_size_mm: 4,
      bold: false,
      italic: false,
      color: "#000000",
      align: "left",
    });
  });
});

describe("Unified user defaults across all creation entry points", () => {
  it("applies user defaults consistently across layers empty-add, sequence, data-merge, symbols chars, barcode caption, and clipboard text", async () => {
    writeRawUserDefaultOverrides({
      text: {
        font_family: "Noto Sans CJK SC",
        font_size_mm: 8,
        bold: true,
        italic: true,
        color: "#1155CC",
      },
      datetime: {
        font_family: "Noto Sans CJK SC",
        font_size_mm: 6,
        bold: true,
        dt_format: "YYYY/MM/DD",
        color: "#228844",
      },
    });

    const { store } = setupWiredEditor("full_color");

    // 1. Layers panel empty-state add object button
    fireEvent.click(screen.getByTestId("layers-empty-add"));
    const fromLayers = lastObject<UnifiedTextObject>(store);
    expect(fromLayers.type).toBe("text");
    expect(fromLayers.font_family).toBe("Noto Sans CJK SC");
    expect(fromLayers.font_size_mm).toBe(8);
    expect(fromLayers.bold).toBe(true);
    expect(fromLayers.italic).toBe(true);
    expect(fromLayers.color).toBe("#1155CC");

    // 2. Sequence field insertion into empty selection
    act(() => {
      store.getState().clearSelection();
      expect(insertSequenceFieldIntoStore(store, "seq")).toBe(true);
    });
    const fromSeqField = lastObject<UnifiedTextObject>(store);
    expect(fromSeqField.content).toBe("{{seq}}");
    expect(fromSeqField.font_size_mm).toBe(8);
    expect(fromSeqField.bold).toBe(true);
    expect(fromSeqField.color).toBe("#1155CC");

    // 3. Sequence dialog -> Date offset tab -> Insert datetime button
    const seqRender = render(
      <SequenceDialog open store={store} initialTab="dateOffset" onClose={vi.fn()} />,
    );
    fireEvent.click(screen.getByTestId("dt-offset-insert"));
    const fromSeqDt = lastObject<UnifiedDateTimeObject>(store);
    expect(fromSeqDt.type).toBe("datetime");
    expect(fromSeqDt.font_family).toBe("Noto Sans CJK SC");
    expect(fromSeqDt.font_size_mm).toBe(6);
    expect(fromSeqDt.bold).toBe(true);
    expect(fromSeqDt.dt_format).toBe("YYYY/MM/DD");
    expect(fromSeqDt.color).toBe("#228844");
    seqRender.unmount();

    // 4. Data merge column insertion (used by DataTab, DataPreviewBar, DataDatasetPanel)
    act(() => {
      store.getState().clearSelection();
      const res = insertFieldPlaceholderInStore(store, "SKU");
      expect(res.ok).toBe(true);
      expect(res.createdNew).toBe(true);
    });
    const fromDataMerge = lastObject<UnifiedTextObject>(store);
    expect(fromDataMerge.content).toBe("{{SKU}}");
    expect(fromDataMerge.font_size_mm).toBe(8);
    expect(fromDataMerge.bold).toBe(true);
    expect(fromDataMerge.color).toBe("#1155CC");

    // 5. Symbols drawer -> Common chars tab inserts a text object inheriting user defaults including color
    const symRender = render(<SymbolsDrawer store={store} />);
    fireEvent.click(screen.getByTestId("drawer-symbol-cat-chars"));
    const firstCharBtn = screen
      .getByTestId("drawer-symbol-chars-grid")
      .querySelector("button") as HTMLButtonElement;
    fireEvent.click(firstCharBtn);
    const fromSymbolsChar = lastObject<UnifiedTextObject>(store);
    expect(fromSymbolsChar.type).toBe("text");
    expect(fromSymbolsChar.font_size_mm).toBe(8);
    expect(fromSymbolsChar.bold).toBe(true);
    expect(fromSymbolsChar.color).toBe("#1155CC");
    symRender.unmount();

    // 6. Barcode inspector -> Add linked caption inherits text style defaults while keeping explicit layout overrides
    act(() => {
      const bc = store
        .getState()
        .createAndAddObject("barcode", { content: "BC-9001" }, { select: true });
      expect(bc.ok).toBe(true);
    });
    const addCaptionBtn = await screen.findByTestId("ext-barcode-add-caption");
    fireEvent.click(addCaptionBtn);
    const fromCaption = lastObject<UnifiedTextObject>(store);
    expect(fromCaption.type).toBe("text");
    expect(fromCaption.content).toBe("BC-9001");
    expect(fromCaption.font_family).toBe("Noto Sans CJK SC");
    expect(fromCaption.bold).toBe(true);
    expect(fromCaption.italic).toBe(true);
    expect(fromCaption.color).toBe("#1155CC");
    // Explicit layout overrides from barcode caption still win over user defaults
    expect(fromCaption.align).toBe("center");
    expect(fromCaption.font_size_mm).toBe(2.5);
  });

  it("exposes save-as-default and reset-defaults icon buttons in text, shape, line, and datetime inspectors", async () => {
    const { store, toasts } = setupWiredEditor("full_color");

    // Text inspector: edit style + non-style fields, click save-as-default
    act(() => {
      store.getState().createAndAddObject(
        "text",
        {
          content: "DoNotStoreContent",
          x_mm: 15,
          y_mm: 7,
          width_mm: 28,
          height_mm: 11,
          font_family: "serif",
          font_size_mm: 9,
          bold: true,
          color: "#0066AA",
        },
        { select: true },
      );
    });

    const saveTextBtn = await screen.findByTestId("inspector-defaults-save");
    const resetTextBtn = screen.getByTestId("inspector-defaults-reset");
    fireEvent.click(saveTextBtn);

    const storedAfterText = JSON.parse(
      window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}",
    ) as { text?: Record<string, unknown> };
    expect(storedAfterText.text?.font_family).toBe("serif");
    expect(storedAfterText.text?.font_size_mm).toBe(9);
    expect(storedAfterText.text?.bold).toBe(true);
    expect(storedAfterText.text?.color).toBe("#0066AA");
    expect(storedAfterText.text?.content).toBeUndefined();
    expect(storedAfterText.text?.x_mm).toBeUndefined();
    expect(storedAfterText.text?.width_mm).toBeUndefined();
    expect(toasts.length).toBeGreaterThan(0);

    // Opening UserDefaultsModal shows the freshly captured text values
    const modalView = render(<UserDefaultsModal open store={store} onClose={vi.fn()} />);
    expect((screen.getByTestId("user-defaults-text-font-size") as HTMLInputElement).value).toBe(
      "9",
    );
    expect(screen.getByTestId("user-defaults-text-bold").getAttribute("aria-checked")).toBe("true");
    modalView.unmount();

    // Reset text defaults from inspector
    fireEvent.click(resetTextBtn);
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();

    // Shape inspector
    act(() => {
      store
        .getState()
        .createAndAddObject(
          "shape",
          { shape_kind: "rect", stroke_width_mm: 1.2, radius_mm: 4, stroke_color: "#224488" },
          { select: true },
        );
    });
    fireEvent.click(await screen.findByTestId("inspector-defaults-save"));
    const storedAfterShape = JSON.parse(
      window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}",
    ) as { shape?: Record<string, unknown> };
    expect(storedAfterShape.shape?.stroke_mm).toBe(1.2);
    expect(storedAfterShape.shape?.radius_mm).toBe(4);
    expect(storedAfterShape.shape?.stroke).toBe("#224488");
    expect(storedAfterShape.shape?.x_mm).toBeUndefined();
    fireEvent.click(screen.getByTestId("inspector-defaults-reset"));
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();

    // Line inspector
    act(() => {
      store
        .getState()
        .createAndAddObject(
          "line",
          { stroke_width_mm: 0.9, start_cap: "circle", end_cap: "arrow_filled" },
          { select: true },
        );
    });
    fireEvent.click(await screen.findByTestId("inspector-defaults-save"));
    const storedAfterLine = JSON.parse(
      window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}",
    ) as { shape?: Record<string, unknown> };
    expect(storedAfterLine.shape?.stroke_mm).toBe(0.9);
    expect(storedAfterLine.shape?.line_start_cap).toBe("circle");
    expect(storedAfterLine.shape?.line_end_cap).toBe("arrow_filled");
    fireEvent.click(screen.getByTestId("inspector-defaults-reset"));
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();

    // DateTime inspector (does not store dt_fixed_value or dt_offset_field data binding)
    act(() => {
      store.getState().createAndAddObject(
        "datetime",
        {
          font_size_mm: 6.5,
          dt_format: "YYYY/MM/DD",
          dt_update_mode: "manual",
          dt_fixed_value: "2026-12-01T09:00:00",
          dt_offset_field: "ShelfLifeDays",
        },
        { select: true },
      );
    });
    fireEvent.click(await screen.findByTestId("inspector-defaults-save"));
    const storedAfterDt = JSON.parse(
      window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}",
    ) as { datetime?: Record<string, unknown> };
    expect(storedAfterDt.datetime?.font_size_mm).toBe(6.5);
    expect(storedAfterDt.datetime?.dt_format).toBe("YYYY/MM/DD");
    expect(storedAfterDt.datetime?.dt_fixed_value).toBeUndefined();
    expect(storedAfterDt.datetime?.dt_offset_field).toBeUndefined();
    fireEvent.click(screen.getByTestId("inspector-defaults-reset"));
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();
  });

  it("propagates inspector save/reset immediately to subsequent creations and keeps corrupt storage intact", async () => {
    const { store } = setupWiredEditor("full_color");

    // Create a styled text object, save it as default via inspector button
    act(() => {
      store
        .getState()
        .createAndAddObject(
          "text",
          { content: "Source", font_size_mm: 10, bold: true, color: "#991122" },
          { select: true },
        );
    });
    fireEvent.click(await screen.findByTestId("inspector-defaults-save"));

    // Next text created via Ribbon Insert inherits the newly saved style
    fireEvent.click(screen.getByTestId("ribbon-tab-insert"));
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    const nextTxt = lastObject<UnifiedTextObject>(store);
    expect(nextTxt.content).toBe("标签文字");
    expect(nextTxt.font_size_mm).toBe(10);
    expect(nextTxt.bold).toBe(true);
    expect(nextTxt.color).toBe("#991122");

    // Reset via inspector button -> next text returns to built-in defaults
    fireEvent.click(await screen.findByTestId("inspector-defaults-reset"));
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    const resetTxt = lastObject<UnifiedTextObject>(store);
    expect(resetTxt.font_size_mm).toBe(4);
    expect(resetTxt.bold).toBe(false);
    expect(resetTxt.color).toBe("#000000");

    // Corrupt storage: creation falls back to built-in defaults without throwing or clearing storage
    window.localStorage.setItem(USER_DEFAULTS_STORAGE_KEY, "{broken-json");
    fireEvent.click(screen.getByTestId("ribbon-insert-text"));
    const afterCorrupt = lastObject<UnifiedTextObject>(store);
    expect(afterCorrupt.font_size_mm).toBe(4);
    expect(afterCorrupt.bold).toBe(false);
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBe("{broken-json");
  });
});
