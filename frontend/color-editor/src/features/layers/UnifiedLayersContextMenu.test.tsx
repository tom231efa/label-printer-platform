// @vitest-environment happy-dom
import { act, cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { isEffectivelyLocked, isEffectivelyVisible } from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  resolveEffectiveDocumentLayout,
  selectUnifiedDocument,
  selectUnifiedEditingGroupId,
  selectUnifiedGroups,
  selectUnifiedHistoryDepth,
  selectUnifiedObjects,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
} from "../../store/index.ts";
import { UnifiedLayersPanel } from "./index.ts";

afterEach(() => {
  cleanup();
});

function mockRowRect(el: HTMLElement, top: number, height = 28): void {
  Object.defineProperty(el, "getBoundingClientRect", {
    configurable: true,
    value: () => ({
      top,
      bottom: top + height,
      left: 0,
      right: 220,
      width: 220,
      height,
      x: 0,
      y: top,
      toJSON: () => ({}),
    }),
  });
}

function makeDataTransfer() {
  const data = new Map<string, string>();
  return {
    effectAllowed: "move",
    dropEffect: "move",
    setData(type: string, val: string) {
      data.set(type, val);
    },
    getData(type: string) {
      return data.get(type) ?? "";
    },
  };
}

function fireDrag(
  el: HTMLElement,
  type: "dragStart" | "dragOver" | "drop",
  opts: { clientY?: number; dataTransfer: ReturnType<typeof makeDataTransfer> },
): void {
  const ev = createEvent[type](el);
  Object.defineProperty(ev, "dataTransfer", { configurable: true, value: opts.dataTransfer });
  if (opts.clientY !== undefined) {
    Object.defineProperty(ev, "clientY", { configurable: true, value: opts.clientY });
  }
  fireEvent(el, ev);
}

describe("UnifiedLayersPanel context menu, multi-select, and keyboard accessibility (L1)", () => {
  it("opens row context menu preserving multi-selection, replaces selection on unselected row, and limits empty-area menu", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "甲", x_mm: 2, y_mm: 2 });
    store.getState().createAndAddObject("text", { id: "t2", content: "乙", x_mm: 15, y_mm: 2 });
    store.getState().createAndAddObject("text", { id: "t3", content: "丙", x_mm: 30, y_mm: 2 });

    render(<UnifiedLayersPanel store={store} />);

    // Multi-select t1 and t2, then right-click t2 -> keeps both selected
    fireEvent.click(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("layer-row-t2"), { ctrlKey: true });
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1", "t2"]);

    fireEvent.contextMenu(screen.getByTestId("layer-row-t2"), { clientX: 80, clientY: 60 });
    const menu = screen.getByTestId("layers-context-menu");
    expect(menu.getAttribute("role")).toBe("menu");
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1", "t2"]);

    // Multi-select menu shows group and align submenu, hides single-only rename & non-group ungroup
    expect(screen.getByTestId("ctx-item-group")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-align")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-order")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-copy")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-cut")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-paste")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-duplicate")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-delete")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-lock")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-hide")).toBeTruthy();
    expect(screen.queryByTestId("ctx-item-rename")).toBeNull();
    expect(screen.queryByTestId("ctx-item-ungroup")).toBeNull();

    // Right-click unselected row t3 -> switches selection to t3 only and shows single-select menu
    fireEvent.contextMenu(screen.getByTestId("layer-row-t3"), { clientX: 80, clientY: 90 });
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t3"]);
    expect(screen.getByTestId("ctx-item-rename")).toBeTruthy();
    expect(screen.queryByTestId("ctx-item-group")).toBeNull();
    expect(screen.queryByTestId("ctx-item-align")).toBeNull();

    // Right-click blank area -> only selection-independent items (paste, select-all, undo, redo)
    fireEvent.contextMenu(screen.getByTestId("layer-root-drop-zone"), {
      clientX: 80,
      clientY: 200,
    });
    expect(screen.getByTestId("ctx-item-paste")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-select-all")).toBeTruthy();
    expect(screen.queryByTestId("ctx-item-copy")).toBeNull();
    expect(screen.queryByTestId("ctx-item-delete")).toBeNull();
    expect(screen.queryByTestId("ctx-item-group")).toBeNull();
    expect(screen.queryByTestId("ctx-item-rename")).toBeNull();
  });

  it("executes group, ungroup, copy/paste/cut/duplicate, delete, rename, hide/show, lock/unlock, order, and align each as 1 undo step", () => {
    const store = createUnifiedEditorStore();
    store
      .getState()
      .createAndAddObject("text", { id: "t1", content: "A", x_mm: 4, y_mm: 4, width_mm: 10 });
    store
      .getState()
      .createAndAddObject("text", { id: "t2", content: "B", x_mm: 24, y_mm: 8, width_mm: 10 });
    store
      .getState()
      .createAndAddObject("text", { id: "t3", content: "C", x_mm: 40, y_mm: 12, width_mm: 10 });

    render(<UnifiedLayersPanel store={store} />);

    // 1. Align left on multi-selection (1 undo step)
    fireEvent.click(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("layer-row-t2"), { ctrlKey: true });
    const pastBeforeAlign = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.contextMenu(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("ctx-item-align"));
    fireEvent.click(screen.getByTestId("ctx-item-align-left"));
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "t2")?.x_mm).toBe(4);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeAlign + 1);
    act(() => {
      store.getState().undo();
    });
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "t2")?.x_mm).toBe(24);

    // 2. Group via context menu -> ungroup -> 1 undo restores group
    fireEvent.click(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("layer-row-t2"), { ctrlKey: true });
    const pastBeforeGroup = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.contextMenu(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("ctx-item-group"));
    expect(selectUnifiedGroups(store.getState())).toHaveLength(1);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeGroup + 1);
    const gid = selectUnifiedGroups(store.getState())[0]?.id ?? "";

    // Right-click group -> rename
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    expect(screen.getByTestId("ctx-item-ungroup")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-rename")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ctx-item-rename"));
    const renameInput = screen.getByTestId(`layer-rename-input-${gid}`);
    fireEvent.change(renameInput, { target: { value: "菜单编组" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === gid)?.name).toBe("菜单编组");

    // Hide & show whole group via context menu without mutating children's own visible flag
    const pastBeforeHide = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    fireEvent.click(screen.getByTestId("ctx-item-hide"));
    let doc = selectUnifiedDocument(store.getState());
    expect(doc.groups.find((g) => g.id === gid)?.visible).toBe(false);
    expect(doc.objects.find((o) => o.id === "t1")?.visible).toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeHide + 1);

    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    expect(screen.getByTestId("ctx-item-show")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ctx-item-show"));
    doc = selectUnifiedDocument(store.getState());
    expect(doc.groups.find((g) => g.id === gid)?.visible).toBe(true);

    // Lock & unlock mixed selection (group + standalone object t3) in 1 undo step
    fireEvent.click(screen.getByTestId(`layer-row-${gid}`));
    fireEvent.click(screen.getByTestId("layer-row-t3"), { ctrlKey: true });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual([gid]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1", "t2", "t3"]);

    const pastBeforeLock = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.contextMenu(screen.getByTestId("layer-row-t3"));
    fireEvent.click(screen.getByTestId("ctx-item-lock"));
    doc = selectUnifiedDocument(store.getState());
    expect(doc.groups.find((g) => g.id === gid)?.locked).toBe(true);
    expect(doc.objects.find((o) => o.id === "t3")?.locked).toBe(true);
    const t1Locked = doc.objects.find((o) => o.id === "t1");
    expect(t1Locked?.locked).toBe(false);
    expect(t1Locked && isEffectivelyLocked(doc, t1Locked)).toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeLock + 1);

    fireEvent.contextMenu(screen.getByTestId("layer-row-t3"));
    expect(screen.getByTestId("ctx-item-unlock")).toBeTruthy();
    fireEvent.click(screen.getByTestId("ctx-item-unlock"));
    doc = selectUnifiedDocument(store.getState());
    expect(doc.groups.find((g) => g.id === gid)?.locked).toBe(false);
    expect(doc.objects.find((o) => o.id === "t3")?.locked).toBe(false);

    // While all items [gid, t3] are selected, order submenu is disabled
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    expect((screen.getByTestId("ctx-item-order") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.keyDown(document, { key: "Escape" });

    // Select only gid, then order front via submenu on group (1 undo step)
    fireEvent.click(screen.getByTestId(`layer-row-${gid}`));
    const pastBeforeFront = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    fireEvent.click(screen.getByTestId("ctx-item-order"));
    fireEvent.click(screen.getByTestId("ctx-item-order-front"));
    const objsAfterFront = selectUnifiedObjects(store.getState());
    expect(objsAfterFront[objsAfterFront.length - 1]?.parent_id).toBe(gid);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeFront + 1);

    // Copy + Paste via blank area context menu -> creates duplicate group
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    fireEvent.click(screen.getByTestId("ctx-item-copy"));
    fireEvent.contextMenu(screen.getByTestId("layer-root-drop-zone"));
    expect((screen.getByTestId("ctx-item-paste") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByTestId("ctx-item-paste"));
    expect(selectUnifiedGroups(store.getState())).toHaveLength(2);
    act(() => {
      store.getState().undo();
    });
    expect(selectUnifiedGroups(store.getState())).toHaveLength(1);

    // Ungroup via context menu
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${gid}`));
    fireEvent.click(screen.getByTestId("ctx-item-ungroup"));
    expect(selectUnifiedGroups(store.getState())).toHaveLength(0);

    // Duplicate & delete
    fireEvent.contextMenu(screen.getByTestId("layer-row-t3"));
    fireEvent.click(screen.getByTestId("ctx-item-duplicate"));
    expect(selectUnifiedObjects(store.getState())).toHaveLength(4);
    const dupId = selectUnifiedSelectedIds(store.getState())[0] ?? "";
    fireEvent.contextMenu(screen.getByTestId(`layer-row-${dupId}`));
    fireEvent.click(screen.getByTestId("ctx-item-delete"));
    expect(selectUnifiedObjects(store.getState())).toHaveLength(3);
  });

  it("supports Ctrl/Cmd toggle, Shift range, Shift+Arrows, Ctrl+A current-level select, and multi-drag", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "一" });
    store.getState().createAndAddObject("text", { id: "o2", content: "二" });
    store.getState().createAndAddObject("text", { id: "o3", content: "三" });
    store.getState().createAndAddObject("text", { id: "o4", content: "四" });
    store.getState().createGroup(["o1", "o2"], { id: "g1", name: "组一" });

    render(<UnifiedLayersPanel store={store} />);

    // Visible order top-to-bottom: o4, o3, g1, o2, o1
    // Shift+ArrowDown extends selection from o4 -> o3 -> g1 (preserving group g1 in selectedGroupIds!)
    const o4Row = screen.getByTestId("layer-row-o4");
    fireEvent.click(o4Row);
    fireEvent.keyDown(o4Row, { key: "ArrowDown", shiftKey: true });
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o4", "o3"]);

    fireEvent.keyDown(screen.getByTestId("layer-row-o3"), { key: "ArrowDown", shiftKey: true });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);
    expect(screen.getByTestId("layer-row-g1").getAttribute("aria-selected")).toBe("true");
    expect(screen.getByTestId("layer-row-o4").getAttribute("aria-selected")).toBe("true");

    // Ctrl+A at root selects all top-level items (g1 + o3 + o4), marking g1 selected
    fireEvent.click(screen.getByTestId("layer-row-o4"));
    fireEvent.keyDown(screen.getByTestId("layer-row-o4"), { key: "a", ctrlKey: true });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);
    expect(screen.getByTestId("layer-row-g1").getAttribute("aria-selected")).toBe("true");
    expect(screen.getByTestId("layer-row-o3").getAttribute("aria-selected")).toBe("true");
    expect(screen.getByTestId("layer-row-o4").getAttribute("aria-selected")).toBe("true");

    // Enter group g1 and press Ctrl+A -> selects ONLY children inside g1 (o1, o2), NOT o3/o4
    act(() => {
      store.getState().enterGroupEdit("g1");
    });
    expect(selectUnifiedEditingGroupId(store.getState())).toBe("g1");
    fireEvent.keyDown(screen.getByTestId("layer-row-o2"), { key: "a", ctrlKey: true });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual([]);
    expect([...selectUnifiedSelectedIds(store.getState())].sort()).toEqual(["o1", "o2"]);

    act(() => {
      store.getState().exitAllGroupEdits();
    });

    // Multi-drag o3 and o4 together INSIDE group g1 in 1 undo step
    fireEvent.click(screen.getByTestId("layer-row-o4"));
    fireEvent.click(screen.getByTestId("layer-row-o3"), { ctrlKey: true });
    const pastBeforeDrag = selectUnifiedHistoryDepth(store.getState()).past;
    const g1Row = screen.getByTestId("layer-row-g1");
    mockRowRect(g1Row, 100, 28);
    const dt = makeDataTransfer();
    fireDrag(screen.getByTestId("layer-row-o4"), "dragStart", { dataTransfer: dt });
    fireDrag(g1Row, "dragOver", { clientY: 114, dataTransfer: dt });
    fireDrag(g1Row, "drop", { clientY: 114, dataTransfer: dt });

    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o3")?.parent_id).toBe("g1");
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o4")?.parent_id).toBe("g1");
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeDrag + 1);
  });

  it("opens menu via ContextMenu key and Shift+F10, navigates with arrows/Enter, and restores focus on Escape", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "甲" });
    store.getState().createAndAddObject("text", { id: "o2", content: "乙" });

    render(<UnifiedLayersPanel store={store} />);

    const o1Row = screen.getByTestId("layer-row-o1");
    o1Row.focus();
    fireEvent.click(o1Row);

    // Shift+F10 opens context menu and focuses first enabled item
    fireEvent.keyDown(o1Row, { key: "F10", shiftKey: true });
    const menu = screen.getByTestId("layers-context-menu");
    expect(menu).toBeTruthy();
    expect(menu.contains(document.activeElement)).toBe(true);

    // Escape closes menu and restores focus to o1Row
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByTestId("layers-context-menu")).toBeNull();
    expect(document.activeElement).toBe(o1Row);

    // ContextMenu key opens menu; navigate into order submenu via ArrowRight and execute via Enter
    fireEvent.keyDown(o1Row, { key: "ContextMenu" });
    const orderBtn = screen.getByTestId("ctx-item-order");
    orderBtn.focus();
    fireEvent.keyDown(orderBtn, { key: "ArrowRight" });
    const submenu = screen.getByTestId("ctx-submenu-order");
    expect(submenu).toBeTruthy();
    expect(submenu.contains(document.activeElement)).toBe(true);

    // ArrowLeft closes submenu and returns focus to order trigger
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "ArrowLeft" });
    expect(screen.queryByTestId("ctx-submenu-order")).toBeNull();
    expect(document.activeElement).toBe(orderBtn);

    // Execute hide via menu click/Enter and verify visibility toggled
    const hideBtn = screen.getByTestId("ctx-item-hide");
    hideBtn.focus();
    fireEvent.click(hideBtn);
    const doc = selectUnifiedDocument(store.getState());
    const o1AfterHide = doc.objects.find((o) => o.id === "o1");
    expect(o1AfterHide && isEffectivelyVisible(doc, o1AfterHide)).toBe(false);
  });

  it("reuses identical icons, labels, shortcuts, and disabled predicates from shared context-menu command definitions", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "A", x_mm: 2, y_mm: 2 });
    store.getState().createAndAddObject("text", { id: "t2", content: "B", x_mm: 20, y_mm: 2 });
    store.getState().createAndAddObject("text", { id: "t3", content: "C", x_mm: 36, y_mm: 2 });

    render(<UnifiedLayersPanel store={store} />);

    // Select 3 objects -> distribute horizontal & vertical appear inside align submenu
    fireEvent.click(screen.getByTestId("layer-row-t1"));
    fireEvent.click(screen.getByTestId("layer-row-t2"), { ctrlKey: true });
    fireEvent.click(screen.getByTestId("layer-row-t3"), { ctrlKey: true });
    fireEvent.contextMenu(screen.getByTestId("layer-row-t2"));

    expect(screen.getByTestId("ctx-item-group").textContent).toContain("编组");
    expect(screen.getByTestId("ctx-item-group").textContent).toContain("Ctrl+G");
    expect(screen.getByTestId("ctx-item-copy").textContent).toContain("复制");
    expect(screen.getByTestId("ctx-item-copy").textContent).toContain("Ctrl+C");
    expect(screen.getByTestId("ctx-item-cut").textContent).toContain("剪切");
    expect(screen.getByTestId("ctx-item-cut").textContent).toContain("Ctrl+X");
    expect(screen.getByTestId("ctx-item-delete").textContent).toContain("删除");
    expect(screen.getByTestId("ctx-item-delete").textContent).toContain("Delete");

    fireEvent.click(screen.getByTestId("ctx-item-align"));
    expect(screen.getByTestId("ctx-item-distribute-horizontal")).toBeTruthy();
    expect(screen.getByTestId("ctx-item-distribute-vertical")).toBeTruthy();

    // Execute distribute-horizontal and verify 1-step undo
    const pastBeforeDist = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.click(screen.getByTestId("ctx-item-distribute-horizontal"));
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(pastBeforeDist + 1);
  });

  it("supports empty-panel right-click when document has no objects and keeps select-all disabled", () => {
    const store = createUnifiedEditorStore();
    render(<UnifiedLayersPanel store={store} />);

    fireEvent.contextMenu(screen.getByTestId("layers-empty"), { clientX: 60, clientY: 60 });
    expect(screen.getByTestId("layers-context-menu")).toBeTruthy();
    expect((screen.getByTestId("ctx-item-paste") as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId("ctx-item-select-all") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByTestId("ctx-item-delete")).toBeNull();
  });

  it("shows and toggles auto-fit with checkmark in layers context menu for text objects only", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t_af", content: "AUTO", font_size_mm: 4 });
    store.getState().createAndAddObject("shape", { id: "s_af" });
    render(<UnifiedLayersPanel store={store} />);

    // Non-text row does not show auto-fit
    fireEvent.contextMenu(screen.getByTestId("layer-row-s_af"));
    expect(screen.queryByTestId("ctx-item-auto-fit")).toBeNull();
    fireEvent.keyDown(document, { key: "Escape" });

    // Text row shows "自动缩放" without checkmark initially
    fireEvent.contextMenu(screen.getByTestId("layer-row-t_af"));
    const itemOff = screen.getByTestId("ctx-item-auto-fit");
    expect(itemOff.textContent).toContain("自动缩放");
    expect(itemOff.querySelector("svg")).toBeNull();

    // Clicking toggles auto-fit ON and scales effective font without mutating stored design font
    fireEvent.click(itemOff);
    const docAfterOn = selectUnifiedDocument(store.getState());
    const afterOn = docAfterOn.objects.find((o) => o.id === "t_af");
    expect(afterOn?.type === "text" && afterOn.auto_fit).toBe(true);
    expect(afterOn?.type === "text" ? afterOn.font_size_mm : 0).toBe(4);
    const effAfterOn =
      resolveEffectiveDocumentLayout(docAfterOn).objectsById.get("t_af")?.effectiveObject;
    expect(effAfterOn?.type === "text" ? effAfterOn.font_size_mm : 0).toBeGreaterThan(4);

    // Reopening menu shows checkmark svg before "自动缩放", clicking toggles OFF
    fireEvent.contextMenu(screen.getByTestId("layer-row-t_af"));
    const itemOn = screen.getByTestId("ctx-item-auto-fit");
    expect(itemOn.querySelector("svg")).not.toBeNull();
    fireEvent.click(itemOn);
    const afterOff = selectUnifiedDocument(store.getState()).objects.find((o) => o.id === "t_af");
    expect(afterOff?.type === "text" && afterOff.auto_fit).toBe(false);
  });
});
