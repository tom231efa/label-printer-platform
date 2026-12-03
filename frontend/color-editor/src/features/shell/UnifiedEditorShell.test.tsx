// @vitest-environment happy-dom
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, type UnifiedEditorStoreApi } from "../../store/index.ts";
import {
  computeUnifiedViewportToFit,
  TopActionBar,
  UnifiedEditorShell,
} from "./UnifiedEditorShell.tsx";

function DrawerEscapeHarness({
  store,
  withDialog = false,
}: {
  readonly store: UnifiedEditorStoreApi;
  readonly withDialog?: boolean;
}) {
  const [drawerOpen, setDrawerOpen] = useState(false);
  return (
    <UnifiedEditorShell
      store={store}
      leftDrawerOpen={drawerOpen}
      onLeftDrawerClose={() => setDrawerOpen(false)}
      slots={{
        ribbon: (
          <button
            type="button"
            data-testid="mock-open-drawer-btn"
            onClick={() => setDrawerOpen(true)}
          >
            Open Drawer
          </button>
        ),
        leftDrawer: (
          <div>
            <button type="button" role="tab" aria-selected="true" data-testid="drawer-tab-btn">
              Symbols
            </button>
          </div>
        ),
        canvas: <div data-testid="slot-canvas" />,
        modal: withDialog ? (
          <div role="dialog" aria-label="Mock Dialog" data-testid="mock-top-dialog">
            Dialog
          </div>
        ) : undefined,
      }}
    />
  );
}

function PopoverDrawerHarness({ store }: { readonly store: UnifiedEditorStoreApi }) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  return (
    <UnifiedEditorShell
      store={store}
      leftDrawerOpen={drawerOpen}
      onLeftDrawerClose={() => setDrawerOpen(false)}
      slots={{
        ribbon: (
          <div>
            <button
              type="button"
              data-testid="mock-popover-trigger"
              onClick={() => setMenuOpen(true)}
            >
              Stickers
            </button>
            {menuOpen && (
              <div role="menu">
                <button
                  type="button"
                  role="menuitem"
                  data-testid="mock-popover-item"
                  onClick={() => {
                    setDrawerOpen(true);
                    setMenuOpen(false);
                  }}
                >
                  All Stickers
                </button>
              </div>
            )}
          </div>
        ),
        leftDrawer: <button type="button">Drawer Action</button>,
        canvas: <div />,
      }}
    />
  );
}

function ControlledShellHarness({ store }: { readonly store: UnifiedEditorStoreApi }) {
  const [layersOpen, setLayersOpen] = useState(true);
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [leftDrawerOpen, setLeftDrawerOpen] = useState(false);

  return (
    <UnifiedEditorShell
      store={store}
      layersOpen={layersOpen}
      onLayersOpenChange={setLayersOpen}
      inspectorOpen={inspectorOpen}
      onInspectorOpenChange={setInspectorOpen}
      leftDrawerOpen={leftDrawerOpen}
      onLeftDrawerClose={() => setLeftDrawerOpen(false)}
      slots={{
        ribbon: (
          <button
            type="button"
            data-testid="mock-controlled-open-drawer"
            onClick={() => setLeftDrawerOpen(true)}
          >
            Assets
          </button>
        ),
        layers: <div data-testid="slot-layers">Layers</div>,
        leftDrawer: <div data-testid="slot-left-drawer">Assets</div>,
        canvas: <div data-testid="slot-canvas">Canvas</div>,
        inspector: <div data-testid="slot-inspector">Inspector</div>,
      }}
    />
  );
}

afterEach(() => {
  cleanup();
});

describe("TopActionBar & UnifiedEditorShell", () => {
  it("renders persistent top bar controls: rename, undo/redo, color mode slot, device slot, save, print", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onSave = vi.fn();
    const onPrint = vi.fn();
    const onOpenDevice = vi.fn();

    render(
      <TopActionBar
        store={store}
        colorModeSlot={<div data-testid="mock-color-switcher">Switcher</div>}
        deviceSummary="PT-P950NW · 24mm"
        deviceStatus="ready"
        onOpenDevicePicker={onOpenDevice}
        onSave={onSave}
        onPrint={onPrint}
      />,
    );

    // Rename updates store documentName directly when uncontrolled
    const titleInput = screen.getByTestId("topbar-doc-title") as HTMLInputElement;
    fireEvent.change(titleInput, { target: { value: "Rack Cable A1" } });
    expect(store.getState().documentName).toBe("Rack Cable A1");

    // Undo / redo buttons track store history state
    const undoBtn = screen.getByTestId("topbar-undo") as HTMLButtonElement;
    const redoBtn = screen.getByTestId("topbar-redo") as HTMLButtonElement;
    expect(undoBtn.disabled).toBe(true);
    expect(redoBtn.disabled).toBe(true);

    act(() => {
      store.getState().createAndAddObject("text", { content: "Port 01" });
    });
    expect(undoBtn.disabled).toBe(false);
    expect(screen.getByTestId("topbar-dirty-dot")).toBeTruthy();

    fireEvent.click(undoBtn);
    expect(store.getState().document.objects).toHaveLength(0);
    expect(redoBtn.disabled).toBe(false);

    fireEvent.click(redoBtn);
    expect(store.getState().document.objects).toHaveLength(1);

    // Color mode slot, device button, save and print buttons
    expect(screen.getByTestId("mock-color-switcher")).toBeTruthy();
    fireEvent.click(screen.getByTestId("topbar-device-button"));
    expect(onOpenDevice).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("topbar-save"));
    expect(onSave).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("topbar-print"));
    expect(onPrint).toHaveBeenCalledTimes(1);
  });

  it("mounts all four shell regions plus drawer, data bar, status bar, and modal slots", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const onDismissError = vi.fn();
    const onLeftDrawerClose = vi.fn();

    render(
      <UnifiedEditorShell
        store={store}
        colorModeSlot={<div data-testid="shell-color-switcher" />}
        deviceSlot={<div data-testid="shell-device-widget" />}
        dataBarOpen
        leftDrawerOpen
        onLeftDrawerClose={onLeftDrawerClose}
        noticeBanner={<div data-testid="shell-notice">Notice</div>}
        errorMessage="Sample error"
        onDismissError={onDismissError}
        slots={{
          ribbon: <div data-testid="slot-ribbon">Ribbon</div>,
          layers: <div data-testid="slot-layers">Layers</div>,
          leftDrawer: <div data-testid="slot-left-drawer">Templates</div>,
          canvas: <div data-testid="slot-canvas">Canvas</div>,
          inspector: <div data-testid="slot-inspector">Inspector</div>,
          dataBar: <div data-testid="slot-data-bar">DataBar</div>,
          statusBar: <div data-testid="slot-status-bar">StatusBar</div>,
          modal: <div data-testid="slot-modal">Modal</div>,
        }}
      />,
    );

    const root = screen.getByTestId("unified-editor-shell");
    expect(root.getAttribute("data-color-mode")).toBe("full_color");
    expect(root.getAttribute("data-layers-open")).toBe("true");
    expect(root.getAttribute("data-inspector-open")).toBe("true");
    expect(root.getAttribute("data-databar-open")).toBe("true");

    expect(screen.getByTestId("slot-ribbon")).toBeTruthy();
    expect(screen.getByTestId("slot-layers")).toBeTruthy();
    expect(screen.getByTestId("slot-left-drawer")).toBeTruthy();
    expect(screen.getByTestId("slot-canvas")).toBeTruthy();
    expect(screen.getByTestId("slot-inspector")).toBeTruthy();
    expect(screen.getByTestId("slot-data-bar")).toBeTruthy();
    expect(screen.getByTestId("slot-status-bar")).toBeTruthy();
    expect(screen.getByTestId("slot-modal")).toBeTruthy();
    expect(screen.getByTestId("shell-color-switcher")).toBeTruthy();
    expect(screen.getByTestId("shell-device-widget")).toBeTruthy();
    expect(screen.getByTestId("shell-notice")).toBeTruthy();

    // Toggle left layers & right inspector panes via top bar buttons
    fireEvent.click(screen.getByTestId("topbar-toggle-layers"));
    expect(root.getAttribute("data-layers-open")).toBe("false");

    fireEvent.click(screen.getByTestId("topbar-toggle-inspector"));
    expect(root.getAttribute("data-inspector-open")).toBe("false");

    // Dismiss error & drawer
    fireEvent.click(screen.getByTestId("unified-shell-error-dismiss"));
    expect(onDismissError).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("unified-shell-left-drawer-close"));
    expect(onLeftDrawerClose).toHaveBeenCalledTimes(1);
  });

  it("computes valid viewport fit geometry for any UnifiedDocument", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
    const fit = computeUnifiedViewportToFit(doc, 800, 500, true);
    expect(fit.zoom).toBeGreaterThan(0.1);
    expect(fit.zoom).toBeLessThanOrEqual(8);
    expect(Number.isFinite(fit.panX)).toBe(true);
    expect(Number.isFinite(fit.panY)).toBe(true);
  });

  it("defines every --ce-* CSS custom property referenced in color-editor stylesheets (V-04)", () => {
    const srcRoot = path.resolve(import.meta.dirname, "../..");
    const tokensText = readFileSync(path.join(srcRoot, "ui/tokens.css"), "utf8");
    const defined = new Set(
      [...tokensText.matchAll(/(--ce-[a-z0-9-]+)\s*:/g)].map((m) => m[1] ?? ""),
    );

    const cssFiles: string[] = [];
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.name.endsWith(".css")) cssFiles.push(full);
      }
    };
    walk(srcRoot);

    const missing: string[] = [];
    for (const file of cssFiles) {
      const content = readFileSync(file, "utf8");
      const localDefined = new Set(
        [...content.matchAll(/(--ce-[a-z0-9-]+)\s*:/g)].map((m) => m[1] ?? ""),
      );
      for (const match of content.matchAll(/var\(\s*(--ce-[a-z0-9-]+)/g)) {
        const name = match[1] ?? "";
        if (!defined.has(name) && !localDefined.has(name)) {
          missing.push(`${path.relative(srcRoot, file)}:${name}`);
        }
      }
    }

    expect(missing).toEqual([]);
  });

  it("closes asset drawer on Escape, prevents leakage, and restores focus to its trigger (V-11)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const outerKeySpy = vi.fn();
    window.addEventListener("keydown", outerKeySpy);

    try {
      const { rerender } = render(<DrawerEscapeHarness store={store} />);
      const triggerBtn = screen.getByTestId("mock-open-drawer-btn");
      triggerBtn.focus();
      fireEvent.click(triggerBtn);

      const drawer = screen.getByTestId("unified-shell-left-drawer");
      expect(drawer).toBeTruthy();
      expect(drawer.contains(document.activeElement)).toBe(true);

      // While a higher-priority dialog is open, Escape must not close the asset drawer underneath.
      rerender(<DrawerEscapeHarness store={store} withDialog />);
      fireEvent.keyDown(window, { key: "Escape" });
      expect(screen.getByTestId("unified-shell-left-drawer")).toBeTruthy();

      // Without an open dialog, Escape closes the drawer, sets defaultPrevented, and restores focus.
      rerender(<DrawerEscapeHarness store={store} withDialog={false} />);
      outerKeySpy.mockClear();
      const escEvent = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      act(() => {
        window.dispatchEvent(escEvent);
      });

      expect(escEvent.defaultPrevented).toBe(true);
      expect(screen.queryByTestId("unified-shell-left-drawer")).toBeNull();
      expect(document.activeElement).toBe(triggerBtn);
    } finally {
      window.removeEventListener("keydown", outerKeySpy);
    }
  });

  it("restores focus to menu trigger when asset drawer is opened from an unmounting popover menuitem (V-11)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());

    render(<PopoverDrawerHarness store={store} />);
    const popoverTrigger = screen.getByTestId("mock-popover-trigger");
    fireEvent.click(popoverTrigger);
    const item = screen.getByTestId("mock-popover-item");
    item.focus();
    fireEvent.click(item);

    expect(screen.getByTestId("unified-shell-left-drawer")).toBeTruthy();

    act(() => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
      );
    });
    expect(screen.queryByTestId("unified-shell-left-drawer")).toBeNull();
    expect(document.activeElement).toBe(popoverTrigger);
  });

  it("exposes printTooltip directly on topbar-print and styles quickPrintBtn as an outlined icon button (V-19)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(<TopActionBar store={store} printDisabled printTooltip="请先选择设备" />);

    const printBtn = screen.getByTestId("topbar-print") as HTMLButtonElement;
    expect(printBtn.disabled).toBe(true);
    expect(printBtn.getAttribute("title")).toBe("请先选择设备");

    const appCss = readFileSync(
      path.resolve(import.meta.dirname, "../../app/UnifiedEditorApp.module.css"),
      "utf8",
    );
    const quickBtnBlock = appCss.match(/\.quickPrintBtn\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(quickBtnBlock).not.toContain("border: 1px solid transparent");
    expect(quickBtnBlock).toContain("var(--ce-stroke-strong");
    expect(appCss).toMatch(/\.quickPrintBtn::before\s*\{/);
  });

  it("keeps topbar single-row, avoids bloated input size, and collapses button text at narrow widths (V-02)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(
      <TopActionBar
        store={store}
        documentTitle="这是一个非常长的标签文档名称用于验证顶栏不会撑爆布局"
      />,
    );

    const titleInput = screen.getByTestId("topbar-doc-title") as HTMLInputElement;
    // HTML size must stay minimal (<= 1) so CSS flex/max-width governs width without intrinsic bloat.
    expect(Number(titleInput.getAttribute("size") ?? "20")).toBeLessThanOrEqual(1);
    expect(titleInput.getAttribute("title")).toContain("这是一个非常长的标签文档名称");

    const shellCss = readFileSync(
      path.join(import.meta.dirname, "UnifiedEditorShell.module.css"),
      "utf8",
    );
    const appCss = readFileSync(
      path.resolve(import.meta.dirname, "../../app/UnifiedEditorApp.module.css"),
      "utf8",
    );

    const topBarBlock = shellCss.match(/\.topBar\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(topBarBlock).toContain("flex-wrap: nowrap");

    const anchorBlock = appCss.match(/\.deviceAnchor\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(anchorBlock).toContain("max-width: 100%");
    expect(anchorBlock).toContain("min-width: 0");
    // Must not clip .devicePopover dropdown!
    expect(anchorBlock).not.toContain("overflow: hidden");

    const triggerBlock = appCss.match(/\.deviceTrigger\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(triggerBlock).toContain("min-width: 0");
    expect(triggerBlock).toContain("overflow: hidden");

    // Icon-first collapse container queries exist for quickPrintBtn and saveBtn
    expect(appCss).toMatch(/@container\s*\(max-width:\s*1280px\)/);
    expect(shellCss).toMatch(/@container\s*\(max-width:\s*1040px\)/);
  });

  it("places color mode slot in the left group right after undo/redo with a divider, no center gap, and matching Tab order (L2)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    store.getState().createAndAddObject("text", { content: "A" });
    store.getState().undo();
    store.getState().createAndAddObject("text", { content: "B" });

    render(
      <TopActionBar
        store={store}
        onToggleLayers={() => {}}
        onToggleInspector={() => {}}
        colorModeSlot={
          <button type="button" data-testid="mock-color-mode-btn">
            黑白
          </button>
        }
      />,
    );

    const header = screen.getByTestId("unified-top-action-bar");
    // Only two top-level groups (left & right); no center placeholder leaving a hole.
    expect(header.children).toHaveLength(2);

    const leftGroup = header.children[0] as HTMLElement;
    const undoBtn = screen.getByTestId("topbar-undo");
    const redoBtn = screen.getByTestId("topbar-redo");
    const divider = screen.getByTestId("topbar-color-mode-divider");
    const colorSlot = screen.getByTestId("topbar-color-mode-slot");
    const historyGroup = redoBtn.parentElement;

    expect(leftGroup.contains(undoBtn)).toBe(true);
    expect(leftGroup.contains(redoBtn)).toBe(true);
    expect(leftGroup.contains(divider)).toBe(true);
    expect(leftGroup.contains(colorSlot)).toBe(true);
    expect(historyGroup?.nextElementSibling).toBe(divider);
    expect(divider.nextElementSibling).toBe(colorSlot);

    // Keyboard Tab order matches visual left-to-right order
    const tabOrder = Array.from(header.querySelectorAll<HTMLElement>("button, input")).map((el) =>
      el.getAttribute("data-testid"),
    );
    expect(tabOrder).toEqual([
      "topbar-toggle-layers",
      "topbar-doc-title",
      "topbar-undo",
      "topbar-redo",
      "mock-color-mode-btn",
      "topbar-device-button",
      "topbar-save",
      "topbar-print",
      "topbar-toggle-inspector",
    ]);

    const shellCss = readFileSync(
      path.join(import.meta.dirname, "UnifiedEditorShell.module.css"),
      "utf8",
    );
    expect(shellCss).not.toContain(".topBarCenter");
    expect(shellCss).toContain(".colorModeSlot");
  });

  it("auto-collapses sidebars by priority and opens them as non-squeezing overlays on narrow viewports (V-14)", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let resizeCallback: ResizeObserverCallback | null = null;
    let currentWidth = 1372;

    const OriginalResizeObserver = globalThis.ResizeObserver;
    const origGetRect = HTMLElement.prototype.getBoundingClientRect;

    class MockResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        resizeCallback = cb;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }

    globalThis.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;
    HTMLElement.prototype.getBoundingClientRect = function () {
      if (this.getAttribute("data-testid") === "unified-editor-shell") {
        return {
          width: currentWidth,
          height: 800,
          top: 0,
          left: 0,
          right: currentWidth,
          bottom: 800,
          x: 0,
          y: 0,
          toJSON: () => ({}),
        } as DOMRect;
      }
      return origGetRect.call(this);
    };

    const emitWidth = (nextWidth: number) => {
      currentWidth = nextWidth;
      const shell = screen.getByTestId("unified-editor-shell");
      act(() => {
        resizeCallback?.(
          [
            {
              target: shell,
              contentRect: { width: nextWidth, height: 800 },
            } as unknown as ResizeObserverEntry,
          ],
          {} as ResizeObserver,
        );
      });
    };

    try {
      render(<ControlledShellHarness store={store} />);
      const shell = screen.getByTestId("unified-editor-shell");

      // 1372px (1440@100%): standard tier — Priority 1 asset drawer floats, layers & inspector stay docked
      expect(shell.getAttribute("data-layout-tier")).toBe("standard");
      expect(shell.getAttribute("data-left-drawer-overlay")).toBe("true");
      expect(shell.getAttribute("data-layers-open")).toBe("true");
      expect(shell.getAttribute("data-inspector-open")).toBe("true");

      // 892px (1440@150%): compact tier — Priority 2 layers auto-collapses, inspector stays docked
      emitWidth(892);
      expect(shell.getAttribute("data-layout-tier")).toBe("compact");
      expect(shell.getAttribute("data-layers-overlay")).toBe("true");
      expect(shell.getAttribute("data-layers-open")).toBe("false");
      expect(shell.getAttribute("data-inspector-overlay")).toBe("false");
      expect(shell.getAttribute("data-inspector-open")).toBe("true");

      // User can reopen layers as an overlay and dismiss via scrim
      fireEvent.click(screen.getByTestId("topbar-toggle-layers"));
      expect(shell.getAttribute("data-layers-open")).toBe("true");
      fireEvent.click(screen.getByTestId("unified-shell-overlay-scrim"));
      expect(shell.getAttribute("data-layers-open")).toBe("false");

      // 785px (1280@150%): narrow tier — Priority 3 inspector also auto-collapses
      emitWidth(785);
      expect(shell.getAttribute("data-layout-tier")).toBe("narrow");
      expect(shell.getAttribute("data-layers-open")).toBe("false");
      expect(shell.getAttribute("data-inspector-overlay")).toBe("true");
      expect(shell.getAttribute("data-inspector-open")).toBe("false");

      // Opening layers then opening inspector enforces mutual exclusion in overlay mode
      fireEvent.click(screen.getByTestId("topbar-toggle-layers"));
      expect(shell.getAttribute("data-layers-open")).toBe("true");
      expect(shell.getAttribute("data-inspector-open")).toBe("false");

      fireEvent.click(screen.getByTestId("topbar-toggle-inspector"));
      expect(shell.getAttribute("data-inspector-open")).toBe("true");
      expect(shell.getAttribute("data-layers-open")).toBe("false");

      // Escape dismisses active overlay inspector
      act(() => {
        document.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
        );
      });
      expect(shell.getAttribute("data-inspector-open")).toBe("false");

      // Widening back to 1852px (1920@100%) restores wide docked mode and auto-collapsed panels
      emitWidth(1852);
      expect(shell.getAttribute("data-layout-tier")).toBe("wide");
      expect(shell.getAttribute("data-left-drawer-overlay")).toBe("false");
      expect(shell.getAttribute("data-layers-open")).toBe("true");
      expect(shell.getAttribute("data-inspector-open")).toBe("true");
    } finally {
      globalThis.ResizeObserver = OriginalResizeObserver;
      HTMLElement.prototype.getBoundingClientRect = origGetRect;
    }
  });
});
