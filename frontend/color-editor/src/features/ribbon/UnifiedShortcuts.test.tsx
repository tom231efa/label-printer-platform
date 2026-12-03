// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import { createDefaultUnifiedDocument, UNIFIED_MAX_OBJECT_COUNT } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  cycleUnifiedSelection,
  isEditableTarget,
  isInteractiveTarget,
  matchUnifiedShortcut,
  UNIFIED_SHORTCUT_GROUPS,
  useUnifiedShortcuts,
} from "./shortcuts.ts";
import { UnifiedRibbon } from "./UnifiedRibbon.tsx";

afterEach(() => {
  cleanup();
});

function ShortcutHost({
  store,
  onSave,
  onPrint,
}: {
  readonly store: ReturnType<typeof createUnifiedEditorStore>;
  readonly onSave: () => void;
  readonly onPrint: () => void;
}) {
  useUnifiedShortcuts({
    store,
    handlers: {
      onSaveTemplate: onSave,
      onOpenPrint: onPrint,
    },
  });
  return (
    <div>
      <input type="text" data-testid="sample-input" />
    </div>
  );
}

function ControlHarness({
  store,
  onSave,
  onPrint,
  onOpenShortcutsHelp,
}: {
  readonly store: ReturnType<typeof createUnifiedEditorStore>;
  readonly onSave: () => void;
  readonly onPrint: () => void;
  readonly onOpenShortcutsHelp: () => void;
}) {
  useUnifiedShortcuts({
    store,
    handlers: {
      onSaveTemplate: onSave,
      onOpenPrint: onPrint,
      onOpenShortcutsHelp,
    },
  });
  return (
    <div>
      <input type="text" data-testid="ctrl-text" />
      <input type="number" data-testid="ctrl-number" />
      <textarea data-testid="ctrl-textarea" />
      <select data-testid="ctrl-select">
        <option value="a">A</option>
      </select>
      <div contentEditable suppressContentEditableWarning data-testid="ctrl-ce" />
      <input type="checkbox" role="switch" aria-checked={false} data-testid="ctrl-switch" />
      <input type="range" data-testid="ctrl-range" />
      <button type="button" data-testid="ctrl-button">
        Action
      </button>
      <button type="button" role="tab" data-testid="ctrl-tab">
        Tab
      </button>
      <button type="button" role="menuitem" data-testid="ctrl-menuitem">
        Item
      </button>
    </div>
  );
}

describe("Unified ribbon shortcuts", () => {
  it("matches document, editing, formatting, grouping, z-order, zoom, and navigation keys", () => {
    expect(matchUnifiedShortcut({ key: "s", ctrlKey: true }, { inEditable: true })).toEqual({
      type: "action",
      action: "save",
    });
    expect(
      matchUnifiedShortcut({ key: "s", ctrlKey: true, shiftKey: true }, { inEditable: true }),
    ).toEqual({
      type: "action",
      action: "save-as",
    });
    expect(matchUnifiedShortcut({ key: "p", ctrlKey: true }, { inEditable: true })).toEqual({
      type: "action",
      action: "print",
    });
    // Ordinary shortcuts stay disabled while editing text inputs
    expect(matchUnifiedShortcut({ key: "z", ctrlKey: true }, { inEditable: true })).toBeNull();
    expect(matchUnifiedShortcut({ key: "Delete" }, { inEditable: true })).toBeNull();
    // Modal open only lets Escape through
    expect(matchUnifiedShortcut({ key: "s", ctrlKey: true }, { modalOpen: true })).toBeNull();
    expect(matchUnifiedShortcut({ key: "Escape" }, { modalOpen: true })).toEqual({
      type: "escape",
    });

    expect(matchUnifiedShortcut({ key: "g", ctrlKey: true })).toEqual({
      type: "action",
      action: "group",
    });
    expect(matchUnifiedShortcut({ key: "g", ctrlKey: true, shiftKey: true })).toEqual({
      type: "action",
      action: "ungroup",
    });
    expect(matchUnifiedShortcut({ key: "]", ctrlKey: true })).toEqual({
      type: "action",
      action: "forward",
    });
    expect(matchUnifiedShortcut({ key: "]", ctrlKey: true, shiftKey: true })).toEqual({
      type: "action",
      action: "front",
    });
    expect(matchUnifiedShortcut({ key: "b", ctrlKey: true }, { hasTextSelected: true })).toEqual({
      type: "text-toggle",
      prop: "bold",
    });
    expect(matchUnifiedShortcut({ key: "ArrowRight", shiftKey: true })).toEqual({
      type: "nudge",
      dx: 1,
      dy: 0,
    });
    expect(matchUnifiedShortcut({ key: "0", ctrlKey: true })).toEqual({
      type: "action",
      action: "zoom-fit",
    });
    expect(matchUnifiedShortcut({ key: "?" })).toEqual({
      type: "action",
      action: "shortcuts-help",
    });
  });

  it("cycles selection across visible top-level objects and groups", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const a = store.getState().createAndAddObject("text", { content: "A" });
    const b = store.getState().createAndAddObject("text", { content: "B" });
    const c = store.getState().createAndAddObject("text", { content: "C" });
    expect(a.ok && b.ok && c.ok).toBe(true);
    if (!a.ok || !b.ok || !c.ok) return;

    const grp = store.getState().createGroup([a.value.id, b.value.id]);
    expect(grp.ok).toBe(true);
    if (!grp.ok) return;

    const doc = store.getState().document;
    const first = cycleUnifiedSelection(doc, [], null, false);
    expect(first?.kind).toBe("group");
    expect(first?.id).toBe(grp.value.id);

    const second = cycleUnifiedSelection(doc, [a.value.id, b.value.id], null, false);
    expect(second?.kind).toBe("object");
    expect(second?.id).toBe(c.value.id);

    const wrappedBack = cycleUnifiedSelection(doc, [c.value.id], null, true);
    expect(wrappedBack?.kind).toBe("group");
    expect(wrappedBack?.id).toBe(grp.value.id);
  });

  it("dispatches store mutations and respects editable input focus via keyboard events", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onSave = vi.fn();
    const onPrint = vi.fn();

    render(<ShortcutHost store={store} onSave={onSave} onPrint={onPrint} />);

    let id1 = "";
    let id2 = "";
    act(() => {
      const r1 = store.getState().createAndAddObject("text", { content: "One", x_mm: 10 });
      const r2 = store.getState().createAndAddObject("text", { content: "Two", x_mm: 20 });
      if (r1.ok && r2.ok) {
        id1 = r1.value.id;
        id2 = r2.value.id;
        store.getState().setSelectedIds([id1]);
      }
    });

    // Nudge + undo + redo
    fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(11);

    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(10);

    fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(11);

    // Bold toggle
    fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    const obj1 = store.getState().document.objects.find((o) => o.id === id1);
    expect(obj1?.type === "text" && obj1.bold).toBe(true);

    // Group & enter group edit, then Escape exits group edit before clearing selection
    act(() => {
      store.getState().setSelectedIds([id1, id2]);
    });
    fireEvent.keyDown(window, { key: "g", ctrlKey: true });
    expect(store.getState().document.groups).toHaveLength(1);
    const groupId = store.getState().document.groups[0]?.id ?? "";

    act(() => {
      store.getState().enterGroupEdit(groupId);
    });
    expect(store.getState().editingGroupId).toBe(groupId);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(store.getState().editingGroupId).toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(store.getState().selectedIds).toHaveLength(0);

    // Ctrl+S works even inside input, while Delete does not delete canvas objects
    act(() => {
      store.getState().setSelectedIds([id1]);
    });
    const input = screen.getByTestId("sample-input");
    fireEvent.keyDown(input, { key: "Delete" });
    expect(store.getState().document.objects).toHaveLength(2);
    fireEvent.keyDown(input, { key: "s", ctrlKey: true });
    expect(onSave).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(input, { key: "p", ctrlKey: true });
    expect(onPrint).toHaveBeenCalledTimes(1);
  });

  it("opens built-in shortcut help modal on '?' when bound via UnifiedRibbon", async () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(<UnifiedRibbon store={store} />);

    fireEvent.keyDown(window, { key: "?" });
    expect(await screen.findByTestId("ribbon-shortcuts-modal")).toBeTruthy();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("ribbon-shortcuts-modal")).toBeNull();
  });

  it("skips defaultPrevented events, avoids stealing keys from layers panel, and yields F2 when canvas is mounted", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onSave = vi.fn();
    const onPrint = vi.fn();

    let id1 = "";
    act(() => {
      const r1 = store.getState().createAndAddObject("text", { content: "Solo", x_mm: 10 });
      if (r1.ok) {
        id1 = r1.value.id;
        store.getState().createGroup([id1], { id: "g1", name: "Group 1" });
        store.getState().enterGroupEdit("g1");
        store.getState().selectObject(id1);
      }
    });

    const { getByTestId, rerender } = render(
      <div>
        <ShortcutHost store={store} onSave={onSave} onPrint={onPrint} />
        <aside data-testid="unified-layers-panel">
          <div role="tree">
            <div role="treeitem" tabIndex={0} aria-selected="true" data-testid="layers-item">
              Solo
            </div>
          </div>
        </aside>
      </div>,
    );

    // 1. defaultPrevented Escape does NOT exit group edit or clear selection
    const handledEsc = new KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
      cancelable: true,
    });
    handledEsc.preventDefault();
    window.dispatchEvent(handledEsc);
    expect(store.getState().editingGroupId).toBe("g1");

    // 2. Focus inside layers panel: ArrowRight does not nudge, F2 does not set editingTextId
    const layersItem = getByTestId("layers-item");
    fireEvent.keyDown(layersItem, { key: "ArrowRight", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(10);
    fireEvent.keyDown(layersItem, { key: "F2" });
    expect(store.getState().editingTextId).toBeNull();

    // 3. Without canvas mounted, F2 on window sets editingTextId and calls preventDefault
    const f2NoCanvas = new KeyboardEvent("keydown", {
      key: "F2",
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(f2NoCanvas);
    expect(f2NoCanvas.defaultPrevented).toBe(true);
    expect(store.getState().editingTextId).toBe(id1);

    // 4. With canvas ([data-testid="unified-stage-root"]) mounted, shortcuts yield F2 to canvas
    act(() => {
      store.getState().setEditingTextId(null);
    });
    rerender(
      <div>
        <ShortcutHost store={store} onSave={onSave} onPrint={onPrint} />
        <div data-testid="unified-stage-root" />
      </div>,
    );
    const f2WithCanvas = new KeyboardEvent("keydown", {
      key: "F2",
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(f2WithCanvas);
    expect(f2WithCanvas.defaultPrevented).toBe(false);
    expect(store.getState().editingTextId).toBeNull();
  });

  it("UF-08: returns focus after ribbon button actions so arrows, Tab, and '?' work immediately", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    render(
      <div>
        <UnifiedRibbon store={store} defaultTab="insert" />
        <div data-testid="unified-stage-root" />
      </div>,
    );

    const insertTextBtn = screen.getByTestId("ribbon-insert-text");
    insertTextBtn.focus();
    expect(document.activeElement).toBe(insertTextBtn);
    fireEvent.click(insertTextBtn);

    expect(store.getState().document.objects).toHaveLength(1);
    const firstId = store.getState().selectedIds[0] ?? "";
    const initialX = store.getState().document.objects[0]?.x_mm ?? 0;

    // Focus must not remain trapped on the ribbon button after action execution
    expect(document.activeElement).not.toBe(insertTextBtn);

    const keyTarget = document.activeElement ?? window;
    fireEvent.keyDown(keyTarget, { key: "ArrowRight", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === firstId)?.x_mm).toBeCloseTo(
      initialX + 1,
      3,
    );

    // Insert a second object via ribbon popover menu, then Tab-cycle and open '?' help
    const shapeBtn = screen.getByTestId("ribbon-insert-shape");
    shapeBtn.focus();
    fireEvent.click(shapeBtn);
    const rectItem = screen.getByTestId("ribbon-insert-shape-rect");
    rectItem.focus();
    fireEvent.click(rectItem);

    expect(store.getState().document.objects).toHaveLength(2);
    const secondId = store.getState().selectedIds[0] ?? "";
    expect(secondId).not.toBe(firstId);
    expect(document.activeElement?.closest('[data-testid="unified-ribbon"]')).toBeNull();

    fireEvent.keyDown(document.activeElement ?? window, { key: "Tab" });
    expect(store.getState().selectedIds).toEqual([firstId]);

    fireEvent.keyDown(document.activeElement ?? window, { key: "?" });
    expect(screen.getByTestId("ribbon-shortcuts-modal")).toBeTruthy();
  });

  it("UF-08: treats only real text-entry controls as editable and allows canvas keys from plain buttons/switches", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onSave = vi.fn();
    const onPrint = vi.fn();

    let id1 = "";
    let id2 = "";
    act(() => {
      const r1 = store.getState().createAndAddObject("text", { content: "A", x_mm: 10, y_mm: 5 });
      const r2 = store.getState().createAndAddObject("text", { content: "B", x_mm: 25, y_mm: 5 });
      if (r1.ok && r2.ok) {
        id1 = r1.value.id;
        id2 = r2.value.id;
        store.getState().setSelectedIds([id1]);
      }
    });

    const onOpenShortcutsHelp = vi.fn();
    render(
      <ControlHarness
        store={store}
        onSave={onSave}
        onPrint={onPrint}
        onOpenShortcutsHelp={onOpenShortcutsHelp}
      />,
    );

    // Real text-entry controls
    expect(isEditableTarget(screen.getByTestId("ctrl-text"))).toBe(true);
    expect(isEditableTarget(screen.getByTestId("ctrl-number"))).toBe(true);
    expect(isEditableTarget(screen.getByTestId("ctrl-textarea"))).toBe(true);
    expect(isEditableTarget(screen.getByTestId("ctrl-select"))).toBe(true);
    expect(isEditableTarget(screen.getByTestId("ctrl-ce"))).toBe(true);

    // Non-text inputs & plain buttons are NOT text-entry controls
    const plainButton = screen.getByTestId("ctrl-button");
    const switchInput = screen.getByTestId("ctrl-switch");
    const rangeInput = screen.getByTestId("ctrl-range");
    expect(isEditableTarget(plainButton)).toBe(false);
    expect(isEditableTarget(switchInput)).toBe(false);
    expect(isEditableTarget(rangeInput)).toBe(false);

    // Plain button and checkbox switch do not swallow arrows, Tab, or '?'
    expect(isInteractiveTarget(plainButton)).toBe(false);
    expect(isInteractiveTarget(switchInput)).toBe(false);

    // Range sliders, tabs, and menu items still protect their own arrow/Tab navigation
    expect(isInteractiveTarget(rangeInput)).toBe(true);
    expect(isInteractiveTarget(screen.getByTestId("ctrl-tab"))).toBe(true);
    expect(isInteractiveTarget(screen.getByTestId("ctrl-menuitem"))).toBe(true);

    // Dispatching keys directly from a plain button works
    fireEvent.keyDown(plainButton, { key: "ArrowRight", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(11);
    fireEvent.keyDown(plainButton, { key: "Tab" });
    expect(store.getState().selectedIds).toEqual([id2]);
    fireEvent.keyDown(plainButton, { key: "?" });
    expect(onOpenShortcutsHelp).toHaveBeenCalledTimes(1);

    // Dispatching keys from a ToggleSwitch (checkbox) works (including undo & nudge)
    fireEvent.keyDown(switchInput, { key: "z", ctrlKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id1)?.x_mm).toBe(10);
    fireEvent.keyDown(switchInput, { key: "ArrowDown", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id2)?.y_mm).toBe(6);

    // Range slider keeps arrow keys for itself
    fireEvent.keyDown(rangeInput, { key: "ArrowRight", shiftKey: true });
    expect(store.getState().document.objects.find((o) => o.id === id2)?.x_mm).toBe(25);
  });

  it("UF-14: reports specific translated store errors for object limit and locked object shortcuts", () => {
    const fullDoc = createDefaultUnifiedDocument();
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i++) {
      fullDoc.objects.push(
        createUnifiedObject("text", fullDoc, { id: `u14_${String(i)}` }, { stagger: false }),
      );
    }
    const store = createUnifiedEditorStore(fullDoc);
    store.getState().setSelectedIds(["u14_0"]);
    const onError = vi.fn();

    render(<UnifiedRibbon store={store} onError={onError} />);

    // Exceeding object count via Ctrl+D and native copy/paste reports OBJECTS_COUNT_EXCEEDED
    fireEvent.keyDown(window, { key: "d", ctrlKey: true });
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"));

    onError.mockClear();
    act(() => {
      window.dispatchEvent(new Event("copy", { bubbles: true, cancelable: true }));
      window.dispatchEvent(new Event("paste", { bubbles: true, cancelable: true }));
    });
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"));

    // Locked object removal via Delete reports OBJECT_LOCKED
    act(() => {
      store.getState().setObjectsLocked(["u14_0"], true);
    });
    fireEvent.keyDown(window, { key: "Delete" });
    expect(onError).toHaveBeenLastCalledWith(translateUnifiedStoreError("OBJECT_LOCKED"));
  });

  it("UF-27: supports Ctrl+1 actual-size zoom, step scale, grid/guides toggles, Alt+Enter focus, and help modal sync", () => {
    expect(matchUnifiedShortcut({ key: "1", ctrlKey: true })).toEqual({
      type: "action",
      action: "zoom-100",
    });
    expect(matchUnifiedShortcut({ key: "1", code: "Numpad1", ctrlKey: true })).toEqual({
      type: "action",
      action: "zoom-100",
    });
    expect(
      matchUnifiedShortcut(
        { key: ">", code: "Period", ctrlKey: true, shiftKey: true },
        { unlockedCount: 1 },
      ),
    ).toEqual({
      type: "action",
      action: "step-larger",
    });
    expect(
      matchUnifiedShortcut(
        { key: "<", code: "Comma", ctrlKey: true, shiftKey: true },
        { unlockedCount: 1 },
      ),
    ).toEqual({
      type: "action",
      action: "step-smaller",
    });
    expect(matchUnifiedShortcut({ key: "'", code: "Quote", ctrlKey: true })).toEqual({
      type: "action",
      action: "toggle-grid",
    });
    expect(matchUnifiedShortcut({ key: ";", code: "Semicolon", ctrlKey: true })).toEqual({
      type: "action",
      action: "toggle-guides",
    });
    expect(matchUnifiedShortcut({ key: "Enter", altKey: true })).toEqual({
      type: "action",
      action: "focus-properties",
    });

    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let textId = "";
    act(() => {
      const added = store.getState().createAndAddObject("text", {
        content: "ZoomTest",
        x_mm: 10,
        y_mm: 5,
        width_mm: 20,
        height_mm: 10,
        font_size_mm: 4,
      });
      if (added.ok) {
        textId = added.value.id;
        store.getState().setSelectedIds([textId]);
      }
      store.getState().setZoom(3.13);
    });

    render(
      <div>
        <UnifiedRibbon store={store} />
        <aside data-testid="unified-shell-inspector">
          <input type="text" data-testid="inspector-first-input" />
        </aside>
      </div>,
    );

    // Ctrl+1 resets zoom from 313% to 100%
    fireEvent.keyDown(window, { key: "1", code: "Digit1", ctrlKey: true });
    expect(store.getState().zoom).toBe(1);

    // Ctrl+Shift+> scales selected object up 10% (including font size) in a single undo step
    fireEvent.keyDown(window, { key: ">", code: "Period", ctrlKey: true, shiftKey: true });
    const enlarged = store.getState().document.objects.find((o) => o.id === textId);
    expect(enlarged?.width_mm).toBeCloseTo(22, 2);
    expect(enlarged?.height_mm).toBeCloseTo(11, 2);
    expect(enlarged?.type === "text" ? enlarged.font_size_mm : 0).toBeCloseTo(4.4, 2);

    // Ctrl+Shift+< scales selected object back down 10%, and Ctrl+Z undoes cleanly
    fireEvent.keyDown(window, { key: "<", code: "Comma", ctrlKey: true, shiftKey: true });
    const shrunk = store.getState().document.objects.find((o) => o.id === textId);
    expect(shrunk?.width_mm).toBeCloseTo(20, 2);
    expect(shrunk?.height_mm).toBeCloseTo(10, 2);
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(store.getState().document.objects.find((o) => o.id === textId)?.width_mm).toBeCloseTo(
      22,
      2,
    );

    // Ctrl+' toggles grid, Ctrl+; toggles guides
    const initialGrid = store.getState().showGrid;
    fireEvent.keyDown(window, { key: "'", code: "Quote", ctrlKey: true });
    expect(store.getState().showGrid).toBe(!initialGrid);

    const initialGuides = store.getState().showGuides;
    fireEvent.keyDown(window, { key: ";", code: "Semicolon", ctrlKey: true });
    expect(store.getState().showGuides).toBe(!initialGuides);

    // Alt+Enter focuses the first available inspector control
    fireEvent.keyDown(window, { key: "Enter", altKey: true });
    expect(document.activeElement).toBe(screen.getByTestId("inspector-first-input"));
    (document.activeElement as HTMLElement).blur();

    // Shortcuts help modal renders all newly added shortcuts with translated labels
    fireEvent.keyDown(window, { key: "?" });
    const modal = screen.getByTestId("ribbon-shortcuts-modal");
    expect(modal.textContent).toContain("Ctrl + 1");
    expect(modal.textContent).toContain("Ctrl + Shift + > / <");
    expect(modal.textContent).toContain("Ctrl + '");
    expect(modal.textContent).toContain("Ctrl + ;");
    expect(modal.textContent).toContain("Alt + Enter");
    for (const group of UNIFIED_SHORTCUT_GROUPS) {
      for (const item of group.items) {
        expect(t(item.labelKey)).not.toBe(item.labelKey);
      }
    }
  });

  it("P-16: pressing Escape closes an open ribbon PopoverMenu without clearing canvas selection", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    let textId = "";
    act(() => {
      const added = store.getState().createAndAddObject("text", { content: "KeepSelected" });
      if (added.ok) {
        textId = added.value.id;
        store.getState().setSelectedIds([textId]);
      }
    });

    render(<UnifiedRibbon store={store} defaultTab="home" />);

    const fontBtn = screen.getByTestId("ribbon-home-font");
    fireEvent.click(fontBtn);
    expect(screen.getByRole("menu")).toBeTruthy();

    // First Escape closes the ribbon dropdown menu only; canvas selection stays intact
    fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(store.getState().selectedIds).toEqual([textId]);

    // Second Escape (no menu open) clears canvas selection
    fireEvent.keyDown(window, { key: "Escape" });
    expect(store.getState().selectedIds).toEqual([]);
  });
});
