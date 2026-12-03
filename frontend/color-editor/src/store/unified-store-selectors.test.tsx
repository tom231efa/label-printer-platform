// @vitest-environment happy-dom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedActiveTable,
  selectUnifiedBackground,
  selectUnifiedCanvas,
  selectUnifiedCanvasDisplayOptions,
  selectUnifiedColorCapabilityMismatch,
  selectUnifiedColorModeCapabilities,
  selectUnifiedDocument,
  selectUnifiedGroupById,
  selectUnifiedGroups,
  selectUnifiedGuideRegions,
  selectUnifiedGuides,
  selectUnifiedHistoryDepth,
  selectUnifiedImageSettings,
  selectUnifiedInspectorTarget,
  selectUnifiedLayerTree,
  selectUnifiedObjectById,
  selectUnifiedObjects,
  selectUnifiedPageFrame,
  selectUnifiedPan,
  selectUnifiedPendingColorDowngrade,
  selectUnifiedPrintPrefs,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedObjects,
  selectUnifiedSelectedTableCell,
  selectUnifiedSequence,
  selectUnifiedSingleSelectedGroup,
  selectUnifiedSingleSelectedObject,
  selectUnifiedTableById,
  selectUnifiedTableGroups,
  type UnifiedEditorStore,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "./unified-store.ts";

afterEach(() => {
  cleanup();
});

interface NonPrimitiveSelectorCase {
  readonly name: string;
  readonly setup: (store: UnifiedEditorStoreApi) => (state: UnifiedEditorStore) => unknown;
  readonly mutateRelated: (store: UnifiedEditorStoreApi) => void;
  readonly mutateUnrelated: (store: UnifiedEditorStoreApi) => void;
}

function makeRichStore(): UnifiedEditorStoreApi {
  const store = createUnifiedEditorStore(
    createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 60, heightMm: 24 }),
  );
  store.getState().createAndAddObject("text", { id: "t1", content: "One", color: "#0F6CBD" });
  store.getState().createAndAddObject("shape", { id: "s1", fill_color: "#D62828" });
  store.getState().createGroup(["s1"], { id: "g1", name: "Group 1" });
  store.getState().addTable({ id: "tbl1", name: "Table 1", rows: 1, columns: 2 });
  store.getState().addGuide("x", 10, "guide1");
  store.getState().setPageFrame({
    frame_id: "single",
    primary_color: "#000000",
    secondary_color: "#D62828",
    inset_mm: 1,
    stroke_scale: 1,
  });
  store.getState().selectObject("t1");
  return store;
}

const NON_PRIMITIVE_SELECTOR_CASES: readonly NonPrimitiveSelectorCase[] = [
  {
    name: "selectUnifiedDocument",
    setup: () => selectUnifiedDocument,
    mutateRelated: (s) => {
      s.getState().setMirrorOutput(true);
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
    },
  },
  {
    name: "selectUnifiedCanvas",
    setup: () => selectUnifiedCanvas,
    mutateRelated: (s) => {
      s.getState().updateCanvas({ width_mm: 80 });
    },
    mutateUnrelated: (s) => {
      s.getState().setMirrorOutput(true);
      s.getState().setZoom(2);
    },
  },
  {
    name: "selectUnifiedColorModeCapabilities",
    setup: () => selectUnifiedColorModeCapabilities,
    mutateRelated: (s) => {
      s.getState().applyColorModeChange("monochrome");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedBackground",
    setup: () => selectUnifiedBackground,
    mutateRelated: (s) => {
      s.getState().setBackground({ kind: "color", color: "#FFEEAA" });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedPageFrame",
    setup: () => selectUnifiedPageFrame,
    mutateRelated: (s) => {
      s.getState().setPageFrame(null);
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedObjects",
    setup: () => selectUnifiedObjects,
    mutateRelated: (s) => {
      s.getState().updateObject("t1", { x_mm: 12 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedGroups",
    setup: () => selectUnifiedGroups,
    mutateRelated: (s) => {
      s.getState().renameGroup("g1", "Renamed");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedTableGroups",
    setup: () => selectUnifiedTableGroups,
    mutateRelated: (s) => {
      s.getState().renameTable("tbl1", "Renamed Table");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedGuides",
    setup: () => selectUnifiedGuides,
    mutateRelated: (s) => {
      s.getState().addGuide("y", 8, "guide2");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedGuideRegions",
    setup: () => selectUnifiedGuideRegions,
    mutateRelated: (s) => {
      s.getState().setGuideRegions([{ x_mm: 1, y_mm: 1, width_mm: 10, height_mm: 10 }]);
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedSequence",
    setup: () => selectUnifiedSequence,
    mutateRelated: (s) => {
      s.getState().updateSequence({ enabled: true });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedImageSettings",
    setup: () => selectUnifiedImageSettings,
    mutateRelated: (s) => {
      s.getState().updateImageSettings({ invert: true });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedPrintPrefs",
    setup: () => selectUnifiedPrintPrefs,
    mutateRelated: (s) => {
      s.getState().updatePrintPrefs({ brightness: 2 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedLayerTree",
    setup: () => selectUnifiedLayerTree,
    mutateRelated: (s) => {
      s.getState().setGroupCollapsed("g1", true);
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
      s.getState().selectGroup("g1");
    },
  },
  {
    name: "selectUnifiedObjectById",
    setup: () => selectUnifiedObjectById("t1"),
    mutateRelated: (s) => {
      s.getState().updateObject("t1", { x_mm: 15 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().updateObject("s1", { x_mm: 18 });
    },
  },
  {
    name: "selectUnifiedGroupById",
    setup: () => selectUnifiedGroupById("g1"),
    mutateRelated: (s) => {
      s.getState().renameGroup("g1", "New Group");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().updateObject("t1", { x_mm: 15 });
    },
  },
  {
    name: "selectUnifiedTableById",
    setup: () => selectUnifiedTableById("tbl1"),
    mutateRelated: (s) => {
      s.getState().renameTable("tbl1", "New Table");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedSelectedIds",
    setup: () => selectUnifiedSelectedIds,
    mutateRelated: (s) => {
      s.getState().selectObject("s1");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedSelectedGroupIds",
    setup: (s) => {
      s.getState().selectGroup("g1");
      return selectUnifiedSelectedGroupIds;
    },
    mutateRelated: (s) => {
      s.getState().clearSelection();
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedSelectedTableCell",
    setup: (s) => {
      s.getState().selectTableCell("tbl1", { row: 0, col: 0 });
      return selectUnifiedSelectedTableCell;
    },
    mutateRelated: (s) => {
      s.getState().selectTableCell("tbl1", { row: 0, col: 1 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedSelectedObjects",
    setup: () => selectUnifiedSelectedObjects,
    mutateRelated: (s) => {
      s.getState().updateObject("t1", { x_mm: 22 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
      s.getState().updateObject("s1", { x_mm: 25 });
    },
  },
  {
    name: "selectUnifiedSingleSelectedObject",
    setup: () => selectUnifiedSingleSelectedObject,
    mutateRelated: (s) => {
      s.getState().updateObject("t1", { x_mm: 24 });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().updateObject("s1", { x_mm: 25 });
    },
  },
  {
    name: "selectUnifiedSingleSelectedGroup",
    setup: (s) => {
      s.getState().selectGroup("g1");
      return selectUnifiedSingleSelectedGroup;
    },
    mutateRelated: (s) => {
      s.getState().renameGroup("g1", "Updated");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedActiveTable",
    setup: (s) => {
      s.getState().selectTable("tbl1");
      return selectUnifiedActiveTable;
    },
    mutateRelated: (s) => {
      s.getState().renameTable("tbl1", "Updated");
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedHistoryDepth",
    setup: () => selectUnifiedHistoryDepth,
    mutateRelated: (s) => {
      s.getState().undo();
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setPan(10, 20);
      s.getState().selectObject("s1");
    },
  },
  {
    name: "selectUnifiedPendingColorDowngrade",
    setup: (s) => {
      s.getState().requestColorModeChange("monochrome");
      return selectUnifiedPendingColorDowngrade;
    },
    mutateRelated: (s) => {
      s.getState().cancelColorModeDowngrade();
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
    },
  },
  {
    name: "selectUnifiedColorCapabilityMismatch",
    setup: (s) => {
      s.getState().requestColorModeChange("monochrome", { trigger: "device_change" });
      s.getState().cancelColorModeDowngrade();
      return selectUnifiedColorCapabilityMismatch;
    },
    mutateRelated: (s) => {
      s.getState().clearColorCapabilityMismatch();
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
    },
  },
  {
    name: "selectUnifiedPan",
    setup: () => selectUnifiedPan,
    mutateRelated: (s) => {
      s.getState().setPan(12, -8);
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setMirrorOutput(true);
    },
  },
  {
    name: "selectUnifiedCanvasDisplayOptions",
    setup: () => selectUnifiedCanvasDisplayOptions,
    mutateRelated: (s) => {
      s.getState().setCanvasDisplayOptions({ showGrid: true });
    },
    mutateUnrelated: (s) => {
      s.getState().setZoom(2);
      s.getState().setPan(5, 6);
    },
  },
];

interface SelectorProbeProps {
  readonly store: UnifiedEditorStoreApi;
  readonly selector: (state: UnifiedEditorStore) => unknown;
  readonly onRender: () => void;
}

function SelectorProbe({ store, selector, onRender }: SelectorProbeProps) {
  onRender();
  const value = useUnifiedEditorStore(selector, store);
  return <div data-testid="probe">{value === null ? "null" : typeof value}</div>;
}

describe("unified store selector referential stability and React subscription safety", () => {
  it("preserves references when unchanged or on unrelated mutations, and updates on related mutations", () => {
    for (const tc of NON_PRIMITIVE_SELECTOR_CASES) {
      const store = makeRichStore();
      const selector = tc.setup(store);

      const first = selector(store.getState());
      const second = selector(store.getState());
      expect(second, `${tc.name}: unchanged state must keep identical reference`).toBe(first);

      tc.mutateUnrelated(store);
      const afterUnrelated = selector(store.getState());
      expect(
        afterUnrelated,
        `${tc.name}: unrelated state change must keep identical reference`,
      ).toBe(first);

      tc.mutateRelated(store);
      const afterRelated = selector(store.getState());
      expect(afterRelated, `${tc.name}: related state change must return new reference`).not.toBe(
        first,
      );

      const stableAgain = selector(store.getState());
      expect(stableAgain, `${tc.name}: stable again after related change`).toBe(afterRelated);
    }
  });

  it("isolates memoized selector caches across independent store instances", () => {
    const storeA = makeRichStore();
    const storeB = makeRichStore();
    storeA.getState().setPan(1, 2);
    storeB.getState().setPan(30, 40);
    storeA.getState().setCanvasDisplayOptions({ showGrid: true });
    storeB.getState().setCanvasDisplayOptions({ showGrid: false, gridStepMm: 5 });

    const treeA1 = selectUnifiedLayerTree(storeA.getState());
    const treeB1 = selectUnifiedLayerTree(storeB.getState());
    expect(treeA1).not.toBe(treeB1);
    expect(selectUnifiedLayerTree(storeA.getState())).toBe(treeA1);
    expect(selectUnifiedLayerTree(storeB.getState())).toBe(treeB1);

    const selA1 = selectUnifiedSelectedObjects(storeA.getState());
    const selB1 = selectUnifiedSelectedObjects(storeB.getState());
    expect(selA1).not.toBe(selB1);
    expect(selectUnifiedSelectedObjects(storeA.getState())).toBe(selA1);

    const depthA1 = selectUnifiedHistoryDepth(storeA.getState());
    storeB.getState().undo();
    const depthB1 = selectUnifiedHistoryDepth(storeB.getState());
    expect(depthA1.past).not.toBe(depthB1.past);
    expect(selectUnifiedHistoryDepth(storeA.getState())).toBe(depthA1);

    const panA1 = selectUnifiedPan(storeA.getState());
    const panB1 = selectUnifiedPan(storeB.getState());
    expect(panA1).toEqual({ panX: 1, panY: 2 });
    expect(panB1).toEqual({ panX: 30, panY: 40 });
    expect(selectUnifiedPan(storeA.getState())).toBe(panA1);
    expect(selectUnifiedPan(storeB.getState())).toBe(panB1);

    const dispA1 = selectUnifiedCanvasDisplayOptions(storeA.getState());
    const dispB1 = selectUnifiedCanvasDisplayOptions(storeB.getState());
    expect(dispA1.showGrid).toBe(true);
    expect(dispB1.showGrid).toBe(false);
    expect(selectUnifiedCanvasDisplayOptions(storeA.getState())).toBe(dispA1);
    expect(selectUnifiedCanvasDisplayOptions(storeB.getState())).toBe(dispB1);
  });

  it("mounts React subscribers directly with every non-primitive selector and selectUnifiedInspectorTarget with bounded renders", () => {
    const selectorsToRender: readonly {
      readonly name: string;
      readonly setup: (store: UnifiedEditorStoreApi) => (state: UnifiedEditorStore) => unknown;
      readonly mutateRelated: (store: UnifiedEditorStoreApi) => void;
      readonly mutateUnrelated: (store: UnifiedEditorStoreApi) => void;
    }[] = [
      ...NON_PRIMITIVE_SELECTOR_CASES,
      {
        name: "selectUnifiedInspectorTarget",
        setup: () => selectUnifiedInspectorTarget,
        mutateRelated: (s) => {
          s.getState().selectGroup("g1");
        },
        mutateUnrelated: (s) => {
          s.getState().setZoom(2);
        },
      },
    ];

    for (const entry of selectorsToRender) {
      const store = makeRichStore();
      const selector = entry.setup(store);
      let renderCount = 0;

      const view = render(
        <SelectorProbe
          store={store}
          selector={selector}
          onRender={() => {
            renderCount += 1;
          }}
        />,
      );
      expect(
        renderCount,
        `${entry.name}: initial mount renders must stay bounded`,
      ).toBeLessThanOrEqual(2);
      const afterMount = renderCount;

      act(() => {
        entry.mutateUnrelated(store);
      });
      expect(renderCount, `${entry.name}: unrelated update must not trigger re-render`).toBe(
        afterMount,
      );

      act(() => {
        entry.mutateRelated(store);
      });
      expect(
        renderCount,
        `${entry.name}: related update should re-render at most twice`,
      ).toBeGreaterThan(afterMount);
      expect(renderCount).toBeLessThanOrEqual(afterMount + 2);

      view.unmount();
    }
  });
});
