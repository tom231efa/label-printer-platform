// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedRibbon, type UnifiedRibbonActions } from "../UnifiedRibbon.tsx";

afterEach(cleanup);

type PageActionsWithGuards = UnifiedRibbonActions & {
  readonly fixedLengthMedia?: boolean;
  readonly tilingDisabledReason?: string | null;
  readonly pageConstraints?: {
    readonly fixedCross?: boolean;
    readonly fixedLength?: boolean;
    readonly widthMinMm?: number;
    readonly widthMaxMm?: number;
    readonly heightMinMm?: number;
    readonly heightMaxMm?: number;
    readonly widthDisabled?: boolean;
    readonly heightDisabled?: boolean;
    readonly orientationDisabled?: boolean;
    readonly autoLengthDisabled?: boolean;
  };
};

describe("PageTab fixed-size constraints & tiling sync", () => {
  it("disables both width/height inputs and presets on fixed-size die-cut supplies while keeping sync enabled", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 52.32,
        heightMm: 52.32,
        dpi: 300,
      }),
    );
    act(() => {
      store.getState().createAndAddObject("text", { content: "CD" });
    });
    const onSyncPaperFromDevice = vi.fn();
    const actions: PageActionsWithGuards = {
      onSyncPaperFromDevice,
      fixedLengthMedia: true,
      tilingDisabledReason: "模切标签不支持分片",
      pageConstraints: {
        fixedCross: true,
        fixedLength: true,
        widthDisabled: true,
        heightDisabled: true,
        orientationDisabled: false,
        autoLengthDisabled: true,
      },
    };

    render(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={actions}
        bindGlobalShortcuts={false}
      />,
    );

    // Closed ribbon strip stays free of inline inputs
    expect(screen.getByTestId("ribbon-panel-page").querySelectorAll("input, select")).toHaveLength(
      0,
    );

    // Auto-length mode, fit-content-length, and tiling are all disabled
    expect((screen.getByTestId("ribbon-page-length-auto") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect((screen.getByTestId("ribbon-page-auto-length") as HTMLButtonElement).disabled).toBe(
      true,
    );
    const tilingBtn = screen.getByTestId("ribbon-page-tiling") as HTMLButtonElement;
    expect(tilingBtn.disabled).toBe(true);
    expect(tilingBtn.getAttribute("title")).toBe("模切标签不支持分片");

    // Open media popover -> width/height inputs disabled on fixed die-cut; media options & sync stay clickable
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    expect((screen.getByTestId("ribbon-page-width-input") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("ribbon-page-height-input") as HTMLInputElement).disabled).toBe(
      true,
    );
    expect(screen.queryByTestId("ribbon-page-size-preset")).toBeNull();
    const syncBtn = screen.getByTestId("ribbon-page-sync-device") as HTMLButtonElement;
    expect(syncBtn.disabled).toBe(false);
    fireEvent.click(syncBtn);
    expect(onSyncPaperFromDevice).toHaveBeenCalledTimes(1);
  });

  it("locks only cross-axis on continuous tape and locks orientation on upright FBPL", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 18.06,
        dpi: 360,
      }),
    );

    const contActions: PageActionsWithGuards = {
      fixedLengthMedia: false,
      pageConstraints: {
        fixedCross: true,
        fixedLength: false,
        widthMinMm: 10,
        widthMaxMm: 500,
        heightMinMm: 1,
        heightMaxMm: 1000,
        widthDisabled: false,
        heightDisabled: true,
        orientationDisabled: false,
        autoLengthDisabled: false,
      },
    };

    const { rerender } = render(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={contActions}
        bindGlobalShortcuts={false}
      />,
    );

    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    const widthInput = screen.getByTestId("ribbon-page-width-input") as HTMLInputElement;
    const heightInput = screen.getByTestId("ribbon-page-height-input") as HTMLInputElement;
    expect(widthInput.disabled).toBe(false);
    expect(heightInput.disabled).toBe(true);

    fireEvent.change(widthInput, { target: { value: "80" } });
    fireEvent.keyDown(widthInput, { key: "Enter" });
    expect(store.getState().document.canvas.width_mm).toBe(80);

    // Upright FBPL locks orientation & auto-length while leaving width/height editable
    const fbplActions: PageActionsWithGuards = {
      fixedLengthMedia: true,
      pageConstraints: {
        fixedCross: false,
        fixedLength: true,
        widthDisabled: false,
        heightDisabled: false,
        orientationDisabled: true,
        autoLengthDisabled: true,
      },
    };
    rerender(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={fbplActions}
        bindGlobalShortcuts={false}
      />,
    );
    expect((screen.getByTestId("ribbon-page-landscape") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("ribbon-page-portrait") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("ribbon-page-length-auto") as HTMLButtonElement).disabled).toBe(
      true,
    );
    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    expect((screen.getByTestId("ribbon-page-width-input") as HTMLInputElement).disabled).toBe(
      false,
    );
    expect((screen.getByTestId("ribbon-page-height-input") as HTMLInputElement).disabled).toBe(
      false,
    );
  });

  it("B-2: filters layout quick menu by availableLayoutCategories and shows all when unbound", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onOpenLayoutWizard = vi.fn();

    const { rerender } = render(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{ onOpenLayoutWizard }}
        bindGlobalShortcuts={false}
      />,
    );

    // Unbound (undefined availableLayoutCategories): all quick menu items shown
    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));
    expect(screen.getByTestId("ribbon-page-layout-all")).toBeTruthy();
    expect(screen.getByTestId("ribbon-page-layout-heat_shrink")).toBeTruthy();
    expect(screen.getByTestId("ribbon-page-layout-cable_wrap")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));

    // Bound QL / VC-500W (no heat_shrink)
    rerender(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{
          onOpenLayoutWizard,
          availableLayoutCategories: ["all", "cable_wrap", "flag", "patch_panel"],
        }}
        bindGlobalShortcuts={false}
      />,
    );
    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));
    expect(screen.getByTestId("ribbon-page-layout-all")).toBeTruthy();
    expect(screen.getByTestId("ribbon-page-layout-cable_wrap")).toBeTruthy();
    expect(screen.queryByTestId("ribbon-page-layout-heat_shrink")).toBeNull();
    expect(screen.queryByTestId("ribbon-page-layout-ribbon_repeat")).toBeNull();

    // Bound FBPL on gap die-cut: only "all" remains in quick menu
    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));
    rerender(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{
          onOpenLayoutWizard,
          availableLayoutCategories: ["all"],
        }}
        bindGlobalShortcuts={false}
      />,
    );
    fireEvent.click(screen.getByTestId("ribbon-page-layout-wizard"));
    expect(screen.getByTestId("ribbon-page-layout-all")).toBeTruthy();
    expect(screen.queryByTestId("ribbon-page-layout-cable_wrap")).toBeNull();
    expect(screen.queryByTestId("ribbon-page-layout-heat_shrink")).toBeNull();
    fireEvent.click(screen.getByTestId("ribbon-page-layout-all"));
    expect(onOpenLayoutWizard).toHaveBeenCalledWith("all");
  });

  it("B-4: matches PageTab locked-axis tooltip to landscape height lock vs portrait width lock and drops .lbl/.dt3 from ribbon import accept", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 18.06,
        orientation: "landscape",
      }),
    );

    const { rerender } = render(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{
          pageConstraints: {
            fixedCross: true,
            fixedLength: false,
            widthDisabled: false,
            heightDisabled: true,
          },
        }}
        bindGlobalShortcuts={false}
      />,
    );

    const importInput = screen.getByTestId("unified-ribbon-import-input") as HTMLInputElement;
    expect(importInput.accept).toBe(".lbx,.leb,.lea,.xml,.json");

    fireEvent.click(screen.getByTestId("ribbon-page-media-select"));
    const heightLabel = screen.getByTestId("ribbon-page-height-input").closest("label");
    expect(heightLabel?.getAttribute("title")).toBe("高度随耗材固定");

    act(() => {
      store.getState().updateCanvas({ orientation: "portrait" });
    });
    rerender(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{
          pageConstraints: {
            fixedCross: true,
            fixedLength: false,
            widthDisabled: true,
            heightDisabled: false,
          },
        }}
        bindGlobalShortcuts={false}
      />,
    );
    const widthLabel = screen.getByTestId("ribbon-page-width-input").closest("label");
    expect(widthLabel?.getAttribute("title")).toBe("宽度随耗材固定");
  });

  it("M2: clamps PageTab margin presets against device marginLimits (hardware feed floor preserved, cross 0 mm allowed)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 22.58,
        orientation: "landscape",
      }),
    );

    render(
      <UnifiedRibbon
        store={store}
        defaultTab="page"
        actions={{
          pageConstraints: {
            marginLimits: {
              horizontal: { isFeed: true, floor: 0.9877, minInput: 0.99, max: 29.5, fixed: false },
              vertical: { isFeed: false, floor: 0, minInput: 0, max: 10.79, fixed: false },
              locked: { floor: 0.9877, minInput: 0.99, max: 10.79, canLock: true, fixed: false },
            } as unknown as NonNullable<UnifiedRibbonActions["pageConstraints"]>["marginLimits"],
          },
        }}
        bindGlobalShortcuts={false}
      />,
    );

    fireEvent.click(screen.getByTestId("ribbon-page-margin"));
    fireEvent.click(screen.getByTestId("ribbon-page-margin-none"));
    expect(store.getState().document.canvas.margins_mm).toEqual({
      top: 0,
      right: 0.99,
      bottom: 0,
      left: 0.99,
    });
    expect(store.getState().document.canvas.margin_uniform).toBe(false);
  });
});
