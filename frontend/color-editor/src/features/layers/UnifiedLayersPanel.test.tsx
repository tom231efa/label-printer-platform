// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import path from "node:path";
import { act, cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  checkContiguousZBands,
  isEffectivelyLocked,
  isEffectivelyVisible,
} from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedDocument,
  selectUnifiedEditingGroupId,
  selectUnifiedGroups,
  selectUnifiedHistoryDepth,
  selectUnifiedObjects,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedTableCell,
  selectUnifiedSelectedTableId,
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

interface MockDataTransfer {
  effectAllowed: string;
  dropEffect: string;
  setData: (type: string, val: string) => void;
  getData: (type: string) => string;
}

function makeDataTransfer(): MockDataTransfer {
  const store = new Map<string, string>();
  return {
    effectAllowed: "move",
    dropEffect: "move",
    setData(type: string, val: string) {
      store.set(type, val);
    },
    getData(type: string) {
      return store.get(type) ?? "";
    },
  };
}

function fireDrag(
  el: HTMLElement,
  type: "dragStart" | "dragOver" | "drop",
  opts: { clientY?: number; dataTransfer: MockDataTransfer },
): void {
  const ev = createEvent[type](el);
  Object.defineProperty(ev, "dataTransfer", { configurable: true, value: opts.dataTransfer });
  if (opts.clientY !== undefined) {
    Object.defineProperty(ev, "clientY", { configurable: true, value: opts.clientY });
  }
  fireEvent(el, ev);
}

describe("UnifiedLayersPanel", () => {
  it("renders nested groups with indentation, member counts, expand/collapse, and clean rows", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "主标题" });
    store.getState().createAndAddObject("barcode", { id: "b1", content: "88001" });
    store.getState().createAndAddObject("shape", { id: "s1", shape_kind: "rect" });
    store.getState().createGroup(["t1", "b1"], { id: "g_inner", name: "标题组" });
    store.getState().createGroup(["g_inner", "s1"], { id: "g_outer", name: "主区块" });

    render(<UnifiedLayersPanel store={store} />);

    // Outer group depth 0 with 3 members; inner group depth 1 with 2 members; children depth 2
    expect(screen.getByTestId("layer-row-g_outer").getAttribute("data-layer-depth")).toBe("0");
    expect(screen.getByTestId("layer-count-g_outer").textContent).toBe("3");
    expect(screen.getByTestId("layer-row-g_inner").getAttribute("data-layer-depth")).toBe("1");
    expect(screen.getByTestId("layer-count-g_inner").textContent).toBe("2");
    expect(screen.getByTestId("layer-row-t1").getAttribute("data-layer-depth")).toBe("2");
    expect(screen.getByTestId("layer-name-t1").textContent).toBe("主标题");
    expect(screen.getByTestId("layer-name-b1").textContent).toBe("88001");

    // Rows contain only name (+ numeric count badge on groups), no extra prose
    expect(screen.getByTestId("layer-row-t1").textContent).toBe("主标题");
    expect(screen.getByTestId("layer-row-g_inner").textContent).toBe("标题组2");

    // Collapse inner group does not pollute undo history and hides its children
    const historyBefore = selectUnifiedHistoryDepth(store.getState()).past;
    fireEvent.click(screen.getByTestId("layer-toggle-g_inner"));
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g_inner")?.collapsed).toBe(
      true,
    );
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(historyBefore);
    expect(screen.queryByTestId("layer-row-t1")).toBeNull();
    expect(screen.queryByTestId("layer-row-b1")).toBeNull();

    // Expand inner group restores children
    fireEvent.click(screen.getByTestId("layer-toggle-g_inner"));
    expect(screen.getByTestId("layer-row-t1")).toBeTruthy();
    expect(screen.getByTestId("layer-row-b1")).toBeTruthy();
  });

  it("supports double-click rename on groups, objects, and tables with Enter commit and Esc cancel", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "标签" });
    store.getState().createGroup(["t1"], { id: "g1", name: "原编组" });
    store.getState().addTable({ id: "tbl_1", name: "原表格", rows: 1, columns: 2 });

    render(<UnifiedLayersPanel store={store} />);

    // Double-click group name -> rename & commit with Enter
    fireEvent.doubleClick(screen.getByTestId("layer-name-g1"));
    const groupInput = screen.getByTestId("layer-rename-input-g1");
    fireEvent.change(groupInput, { target: { value: "端口区" } });
    fireEvent.keyDown(groupInput, { key: "Enter" });
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.name).toBe("端口区");

    // Double-click object name -> edit then cancel with Esc leaves name unchanged
    fireEvent.doubleClick(screen.getByTestId("layer-name-t1"));
    const objInput = screen.getByTestId("layer-rename-input-t1");
    fireEvent.change(objInput, { target: { value: "不应保存" } });
    fireEvent.keyDown(objInput, { key: "Escape" });
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "t1")?.name).toBe("文字");

    // Rename object and commit
    fireEvent.doubleClick(screen.getByTestId("layer-name-t1"));
    const objInput2 = screen.getByTestId("layer-rename-input-t1");
    fireEvent.change(objInput2, { target: { value: "机柜号" } });
    fireEvent.keyDown(objInput2, { key: "Enter" });
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "t1")?.name).toBe("机柜号");

    // Rename table via double-click
    fireEvent.doubleClick(screen.getByTestId("layer-name-tbl_1"));
    const tblInput = screen.getByTestId("layer-rename-input-tbl_1");
    fireEvent.change(tblInput, { target: { value: "参数表" } });
    fireEvent.keyDown(tblInput, { key: "Enter" });
    expect(selectUnifiedDocument(store.getState()).table_groups[0]?.name).toBe("参数表");
  });

  it("toggles whole-group visibility and lock without overwriting child original flags", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "可见且未锁" });
    store.getState().createAndAddObject("text", { id: "t2", content: "本来隐藏" });
    store.getState().setObjectsVisible(["t2"], false);
    store.getState().setObjectsLocked(["t2"], true);
    store.getState().createGroup(["t1", "t2"], { id: "g1", name: "测试组" });

    render(<UnifiedLayersPanel store={store} />);

    // Hide whole group
    fireEvent.click(screen.getByTestId("layer-vis-g1"));
    let doc = selectUnifiedDocument(store.getState());
    let t1 = doc.objects.find((o) => o.id === "t1");
    let t2 = doc.objects.find((o) => o.id === "t2");
    expect(doc.groups.find((g) => g.id === "g1")?.visible).toBe(false);
    expect(t1?.visible).toBe(true);
    expect(t2?.visible).toBe(false);
    expect(t1 && isEffectivelyVisible(doc, t1)).toBe(false);
    expect(screen.getByTestId("layer-row-t1").getAttribute("data-inherited-hidden")).toBe("true");
    expect(screen.getByTestId("layer-vis-t1").getAttribute("data-own-visible")).toBe("true");

    // Lock whole group
    fireEvent.click(screen.getByTestId("layer-lock-g1"));
    doc = selectUnifiedDocument(store.getState());
    t1 = doc.objects.find((o) => o.id === "t1");
    t2 = doc.objects.find((o) => o.id === "t2");
    expect(doc.groups.find((g) => g.id === "g1")?.locked).toBe(true);
    expect(t1?.locked).toBe(false);
    expect(t2?.locked).toBe(true);
    expect(t1 && isEffectivelyLocked(doc, t1)).toBe(true);
    expect(screen.getByTestId("layer-row-t1").getAttribute("data-inherited-locked")).toBe("true");
    expect(screen.getByTestId("layer-lock-t1").getAttribute("data-own-locked")).toBe("false");

    // Restore group visibility & lock -> t1 becomes visible/unlocked while t2 keeps hidden/locked
    fireEvent.click(screen.getByTestId("layer-vis-g1"));
    fireEvent.click(screen.getByTestId("layer-lock-g1"));
    doc = selectUnifiedDocument(store.getState());
    t1 = doc.objects.find((o) => o.id === "t1");
    t2 = doc.objects.find((o) => o.id === "t2");
    expect(t1 && isEffectivelyVisible(doc, t1)).toBe(true);
    expect(t1 && isEffectivelyLocked(doc, t1)).toBe(false);
    expect(t2 && isEffectivelyVisible(doc, t2)).toBe(false);
    expect(t2 && isEffectivelyLocked(doc, t2)).toBe(true);
  });

  it("supports drag-and-drop into group, out of group, subgroup nesting, and blocks dropping into tables", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "一" });
    store.getState().createAndAddObject("text", { id: "o2", content: "二" });
    store.getState().createAndAddObject("text", { id: "o3", content: "三" });
    store.getState().createGroup(["o1"], { id: "g1", name: "目标组" });
    store.getState().setGroupCollapsed("g1", true);
    store.getState().addTable({ id: "tbl_1", name: "数据表", rows: 1, columns: 2 });

    const onNotify = vi.fn();
    const onError = vi.fn();
    render(<UnifiedLayersPanel store={store} onNotify={onNotify} onError={onError} />);

    // 1. Drag o2 INSIDE collapsed g1 -> moves into g1 and auto-expands g1
    const o2Row = screen.getByTestId("layer-row-o2");
    const g1Row = screen.getByTestId("layer-row-g1");
    mockRowRect(g1Row, 100, 28);
    const dt1 = makeDataTransfer();
    fireDrag(o2Row, "dragStart", { dataTransfer: dt1 });
    fireDrag(g1Row, "dragOver", { clientY: 114, dataTransfer: dt1 });
    expect(g1Row.getAttribute("data-drop-position")).toBe("inside");
    fireDrag(g1Row, "drop", { clientY: 114, dataTransfer: dt1 });

    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o2")?.parent_id).toBe("g1");
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.collapsed).toBe(false);
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // 2. Even while g1 is selected, dragging child o2 ABOVE g1 pulls only o2 OUT of g1
    fireEvent.click(screen.getByTestId("layer-row-g1"));
    const o2InsideRow = screen.getByTestId("layer-row-o2");
    const g1RowExpanded = screen.getByTestId("layer-row-g1");
    mockRowRect(g1RowExpanded, 100, 28);
    const dt2 = makeDataTransfer();
    fireDrag(o2InsideRow, "dragStart", { dataTransfer: dt2 });
    fireDrag(g1RowExpanded, "dragOver", { clientY: 102, dataTransfer: dt2 });
    expect(g1RowExpanded.getAttribute("data-drop-position")).toBe("above");
    fireDrag(g1RowExpanded, "drop", { clientY: 102, dataTransfer: dt2 });

    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o2")?.parent_id).toBeNull();
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o1")?.parent_id).toBe("g1");
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // 3. Drag o1 OUT of single-member g1 to root drop zone -> prunes empty g1
    const o1Row = screen.getByTestId("layer-row-o1");
    const rootZone = screen.getByTestId("layer-root-drop-zone");
    const dt3 = makeDataTransfer();
    fireDrag(o1Row, "dragStart", { dataTransfer: dt3 });
    fireDrag(rootZone, "dragOver", { dataTransfer: dt3 });
    fireDrag(rootZone, "drop", { dataTransfer: dt3 });

    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o1")?.parent_id).toBeNull();
    expect(selectUnifiedGroups(store.getState())).toEqual([]);

    // 4. Attempt to drag o3 INSIDE table tbl_1 -> rejected with TABLE_DROP_FORBIDDEN & concise hint
    const o3Row = screen.getByTestId("layer-row-o3");
    const tblRow = screen.getByTestId("layer-row-tbl_1");
    mockRowRect(tblRow, 200, 28);
    const dt4 = makeDataTransfer();
    fireDrag(o3Row, "dragStart", { dataTransfer: dt4 });
    fireDrag(tblRow, "dragOver", { clientY: 214, dataTransfer: dt4 });
    expect(tblRow.getAttribute("data-drop-forbidden")).toBe("true");
    fireDrag(tblRow, "drop", { clientY: 214, dataTransfer: dt4 });

    expect(onNotify).toHaveBeenCalledWith("不可拖入表格");
    expect(onError).not.toHaveBeenCalled();
    expect(screen.getByTestId("layers-feedback").textContent).toContain("不可拖入表格");
    expect(
      selectUnifiedObjects(store.getState()).find((o) => o.id === "o3")?.table_group,
    ).toBeFalsy();

    // 5. Attempt to drag o3 onto an expanded table cell -> also rejected with TABLE_DROP_FORBIDDEN
    const cellRow = screen.getByTestId("layer-row-cell:tbl_1:0:0");
    const dt5 = makeDataTransfer();
    fireDrag(o3Row, "dragStart", { dataTransfer: dt5 });
    fireDrag(cellRow, "dragOver", { clientY: 240, dataTransfer: dt5 });
    expect(cellRow.getAttribute("data-drop-forbidden")).toBe("true");
    fireDrag(cellRow, "drop", { clientY: 240, dataTransfer: dt5 });
    expect(onNotify).toHaveBeenLastCalledWith("不可拖入表格");
  });

  it("syncs selection bidirectionally with canvas, supports multi-select, and enters group edit on double-click", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "A" });
    store.getState().createAndAddObject("text", { id: "o2", content: "B" });
    store.getState().createAndAddObject("text", { id: "o3", content: "C" });
    store.getState().createGroup(["o1", "o2"], { id: "g1", name: "组一" });

    render(<UnifiedLayersPanel store={store} />);

    // External canvas selection reflects immediately in layer tree
    act(() => {
      store.getState().selectObject("o3");
    });
    expect(screen.getByTestId("layer-row-o3").getAttribute("aria-selected")).toBe("true");

    // Collapsed group shows descendant-selected indicator when canvas selects its inner member
    act(() => {
      store.getState().setGroupCollapsed("g1", true);
      store.getState().selectObject("o1");
    });
    expect(screen.getByTestId("layer-row-g1").getAttribute("data-has-selected-descendant")).toBe(
      "true",
    );

    // Clicking group selects whole group in store (synced back to canvas)
    fireEvent.click(screen.getByTestId("layer-row-g1"));
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o1", "o2"]);
    expect(screen.getByTestId("layer-row-g1").getAttribute("aria-selected")).toBe("true");

    // Double-clicking collapsed group row enters group edit mode, auto-expands, and displays breadcrumb
    fireEvent.doubleClick(screen.getByTestId("layer-row-g1"));
    expect(selectUnifiedEditingGroupId(store.getState())).toBe("g1");
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.collapsed).toBe(false);
    expect(screen.getByTestId("layers-editing-breadcrumb")).toBeTruthy();
    expect(screen.getByTestId("layer-row-g1").getAttribute("data-editing-group")).toBe("true");

    // Clicking exit group button exits back to root and selects g1
    fireEvent.click(screen.getByTestId("layers-exit-group"));
    expect(selectUnifiedEditingGroupId(store.getState())).toBeNull();
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);

    // Multi-select via Ctrl+click on objects
    fireEvent.click(screen.getByTestId("layer-row-o3"));
    fireEvent.click(screen.getByTestId("layer-row-o1"), { ctrlKey: true });
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o3", "o1"]);
  });

  it("supports keyboard navigation, expand/collapse, F2 rename, Enter group edit, z-order, and group/ungroup shortcuts", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "底" });
    store.getState().createAndAddObject("text", { id: "o2", content: "中" });
    store.getState().createAndAddObject("text", { id: "o3", content: "顶" });
    store.getState().createGroup(["o1", "o2"], { id: "g1", name: "编组一" });

    render(<UnifiedLayersPanel store={store} />);

    // Top-to-bottom order: o3, g1, o2, o1
    const o3Row = screen.getByTestId("layer-row-o3");
    fireEvent.click(o3Row);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o3"]);

    // ArrowDown moves to g1 and selects g1
    fireEvent.keyDown(o3Row, { key: "ArrowDown" });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);

    // ArrowLeft collapses expanded g1
    const g1Row = screen.getByTestId("layer-row-g1");
    fireEvent.keyDown(g1Row, { key: "ArrowLeft" });
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.collapsed).toBe(true);

    // ArrowRight expands collapsed g1
    fireEvent.keyDown(g1Row, { key: "ArrowRight" });
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.collapsed).toBe(false);

    // Enter on group enters group edit; Esc exits group edit
    fireEvent.keyDown(g1Row, { key: "Enter" });
    expect(selectUnifiedEditingGroupId(store.getState())).toBe("g1");
    fireEvent.keyDown(g1Row, { key: "Escape" });
    expect(selectUnifiedEditingGroupId(store.getState())).toBeNull();

    // F2 starts rename on focused group row
    fireEvent.keyDown(g1Row, { key: "F2" });
    const renameInput = screen.getByTestId("layer-rename-input-g1");
    fireEvent.change(renameInput, { target: { value: "键盘重命名" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    expect(selectUnifiedGroups(store.getState()).find((g) => g.id === "g1")?.name).toBe(
      "键盘重命名",
    );

    // Ctrl+] moves group g1 forward above o3
    fireEvent.click(screen.getByTestId("layer-row-g1"));
    fireEvent.keyDown(screen.getByTestId("layer-row-g1"), { key: "]", ctrlKey: true });
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual(["o3", "o1", "o2"]);

    // Ctrl+Shift+G ungroups g1
    fireEvent.keyDown(screen.getByTestId("layer-row-g1"), {
      key: "G",
      ctrlKey: true,
      shiftKey: true,
    });
    expect(selectUnifiedGroups(store.getState())).toEqual([]);
  });

  it("supports toolbar actions, table cell selection, and collapsible panel rail", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "一" });
    store.getState().createAndAddObject("text", { id: "o2", content: "二" });
    store.getState().addTable({ id: "tbl_1", name: "明细表", rows: 1, columns: 2 });

    render(<UnifiedLayersPanel store={store} />);

    // Select table cell directly from expanded table node
    fireEvent.click(screen.getByTestId("layer-row-cell:tbl_1:0:1"));
    expect(selectUnifiedSelectedTableId(store.getState())).toBe("tbl_1");
    expect(selectUnifiedSelectedTableCell(store.getState())).toEqual({ row: 0, col: 1 });

    // Multi-select o1 + o2 with Shift+click and group via toolbar button
    fireEvent.click(screen.getByTestId("layer-row-o2"));
    fireEvent.click(screen.getByTestId("layer-row-o1"), { shiftKey: true });
    fireEvent.click(screen.getByTestId("layers-action-group"));
    expect(selectUnifiedGroups(store.getState())).toHaveLength(1);

    // Move group to front via toolbar button
    fireEvent.click(screen.getByTestId("layers-action-front"));
    const objsAfterFront = selectUnifiedObjects(store.getState());
    expect(objsAfterFront[objsAfterFront.length - 1]?.id).toBe("o2");

    // Collapse panel to narrow rail and expand back
    fireEvent.click(screen.getByTestId("layers-collapse-panel"));
    expect(screen.getByTestId("unified-layers-panel").getAttribute("data-collapsed")).toBe("true");
    fireEvent.click(screen.getByTestId("layers-expand-panel"));
    expect(screen.getByTestId("unified-layers-panel").getAttribute("data-collapsed")).toBe("false");
  });

  it("rejects dropping a parent group into its own descendant with a concise hint", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "内" });
    store.getState().createGroup(["o1"], { id: "g_child", name: "子组" });
    store.getState().createGroup(["g_child"], { id: "g_parent", name: "父组" });

    const onError = vi.fn();
    render(<UnifiedLayersPanel store={store} onError={onError} />);

    const parentRow = screen.getByTestId("layer-row-g_parent");
    const childRow = screen.getByTestId("layer-row-g_child");
    mockRowRect(childRow, 120, 28);
    const dt = makeDataTransfer();
    fireDrag(parentRow, "dragStart", { dataTransfer: dt });
    fireDrag(childRow, "dragOver", { clientY: 134, dataTransfer: dt });
    expect(childRow.getAttribute("data-drop-forbidden")).toBe("true");
    fireDrag(childRow, "drop", { clientY: 134, dataTransfer: dt });

    expect(onError).toHaveBeenCalledWith("不能拖入自身子组");
    expect(screen.getByTestId("layers-feedback").textContent).toContain("不能拖入自身子组");
  });

  it("keeps red error feedback visible without auto-dismissing until dismissed or next success (N2)", () => {
    vi.useFakeTimers();
    try {
      const store = createUnifiedEditorStore();
      store.getState().createAndAddObject("text", { id: "o1", content: "内" });
      store.getState().createGroup(["o1"], { id: "g_child", name: "子组" });
      store.getState().createGroup(["g_child"], { id: "g_parent", name: "父组" });

      render(<UnifiedLayersPanel store={store} />);

      const parentRow = screen.getByTestId("layer-row-g_parent");
      const childRow = screen.getByTestId("layer-row-g_child");
      mockRowRect(childRow, 120, 28);
      const dt = makeDataTransfer();
      fireDrag(parentRow, "dragStart", { dataTransfer: dt });
      fireDrag(childRow, "dragOver", { clientY: 134, dataTransfer: dt });
      fireDrag(childRow, "drop", { clientY: 134, dataTransfer: dt });

      expect(screen.getByTestId("layers-feedback")).toBeTruthy();

      act(() => {
        vi.advanceTimersByTime(30000);
      });
      expect(screen.getByTestId("layers-feedback")).toBeTruthy();

      fireEvent.click(screen.getByTestId("layers-feedback-dismiss"));
      expect(screen.queryByTestId("layers-feedback")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("prevents default on F2, Escape, navigation, and shortcut keys so window-level listeners never double-fire", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1", content: "内文" });
    store.getState().createAndAddObject("text", { id: "o2", content: "外文" });
    store.getState().createGroup(["o1"], { id: "g_inner", name: "内组" });
    store.getState().createGroup(["g_inner", "o2"], { id: "g_outer", name: "外组" });
    store.getState().enterGroupEdit("g_inner");

    const windowHits: string[] = [];
    const windowSpy = (e: KeyboardEvent) => {
      if (!e.defaultPrevented) {
        windowHits.push(e.key);
      }
    };
    window.addEventListener("keydown", windowSpy);

    const dispatchKey = (target: HTMLElement, init: KeyboardEventInit) => {
      const ev = createEvent.keyDown(target, init);
      fireEvent(target, ev);
      return ev;
    };

    try {
      render(<UnifiedLayersPanel store={store} />);
      const innerRow = screen.getByTestId("layer-row-g_inner");
      innerRow.focus();

      // F2 starts layer rename and marks event defaultPrevented
      const f2Ev = dispatchKey(innerRow, { key: "F2" });
      const renameInput = screen.getByTestId("layer-rename-input-g_inner");
      expect(renameInput).toBeTruthy();
      expect(f2Ev.defaultPrevented).toBe(true);

      // Escape cancels rename and marks event defaultPrevented (without exiting group edit)
      const cancelEv = dispatchKey(renameInput, { key: "Escape" });
      expect(screen.queryByTestId("layer-rename-input-g_inner")).toBeNull();
      expect(selectUnifiedEditingGroupId(store.getState())).toBe("g_inner");
      expect(cancelEv.defaultPrevented).toBe(true);

      // Escape on focused row exits exactly one group level and marks event defaultPrevented
      const escEv = dispatchKey(screen.getByTestId("layer-row-g_inner"), { key: "Escape" });
      expect(selectUnifiedEditingGroupId(store.getState())).toBe("g_outer");
      expect(escEv.defaultPrevented).toBe(true);

      // ArrowDown and Space also set defaultPrevented
      expect(
        dispatchKey(screen.getByTestId("layer-row-g_inner"), { key: "ArrowDown" }).defaultPrevented,
      ).toBe(true);
      expect(
        dispatchKey(screen.getByTestId("layer-row-g_inner"), { key: " " }).defaultPrevented,
      ).toBe(true);

      // No un-prevented key events leaked to window-level listeners
      expect(windowHits).toEqual([]);
    } finally {
      window.removeEventListener("keydown", windowSpy);
    }
  });

  it("fills parent pane width without clipping toolbar actions and left-aligns layer names (V-12)", () => {
    const css = readFileSync(
      path.join(import.meta.dirname, "UnifiedLayersPanel.module.css"),
      "utf8",
    );

    const panelBlock = css.match(/\.panel\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(panelBlock).toContain("width: 100%");
    expect(panelBlock).toContain("min-width: 0");

    const nameBtnBlock = css.match(/\.nameBtn\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(nameBtnBlock).toContain("text-align: left");
    expect(
      nameBtnBlock.includes("display: block") ||
        nameBtnBlock.includes("justify-content: flex-start"),
    ).toBe(true);

    const toolBtnBlock = css.match(/\.toolBtn\s*\{([^}]*)\}/)?.[1] ?? "";
    const btnWidth = Number(toolBtnBlock.match(/width:\s*(\d+)px/)?.[1] ?? 999);
    const toolbarBlock = css.match(/\.toolbar\s*\{([^}]*)\}/)?.[1] ?? "";
    const toolbarGap = Number(toolbarBlock.match(/gap:\s*(\d+)px/)?.[1] ?? 0);
    const groupBlock = css.match(/\.toolbarGroup\s*\{([^}]*)\}/)?.[1] ?? "";
    const groupGap = Number(groupBlock.match(/gap:\s*(\d+)px/)?.[1] ?? 0);
    const dividerBlock = css.match(/\.toolbarDivider\s*\{([^}]*)\}/)?.[1] ?? "";
    const dividerMargin = Number(dividerBlock.match(/margin:\s*0\s+(\d+)px/)?.[1] ?? 0);
    const paddingX = Number(toolbarBlock.match(/padding:\s*\d+px\s+(\d+)px/)?.[1] ?? 0);

    // 8 buttons (3 + 4 + 1), 5 internal group gaps, 2 dividers, 4 top-level gaps, 2x horizontal padding
    const totalToolbarMinWidth =
      8 * btnWidth + 5 * groupGap + 2 * (1 + dividerMargin * 2) + 4 * toolbarGap + paddingX * 2;
    expect(totalToolbarMinWidth).toBeLessThanOrEqual(216);
  });
});
