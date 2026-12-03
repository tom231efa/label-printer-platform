// @vitest-environment happy-dom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useDataMergeController } from "../features/data-merge/index.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../store/index.ts";

function makeDataset(rows: number, cols: number) {
  const columns = Array.from({ length: cols }, (_, i) => `C${String(i + 1)}`);
  const rowTemplate = Array.from({ length: cols }, (_, i) => `v${String(i)}`);
  const dataRows = Array.from({ length: rows }, () => [...rowTemplate]);
  return {
    id: null,
    revision: null,
    name: "LargeTable",
    data: { columns, rows: dataRows },
    dirty: false,
  };
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Optional polish: large dataset history first-truncation notice", () => {
  it("notifies once per document with actual retained step count when large dataset history is truncated", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const notifications: Array<{ message: string; kind?: string }> = [];
    // 1,001 rows * 200 cols = 200,200 cells (> 200,000 threshold -> maxChannelEntries = 2)
    const largeDs = makeDataset(1001, 200);

    const { result, rerender } = renderHook(
      ({ sessionKey }: { sessionKey: number }) =>
        useDataMergeController({
          store,
          initialDataset: largeDs,
          documentSessionKey: sessionKey,
          onNotify: (message, kind) => {
            notifications.push({ message, kind });
          },
        }),
      { initialProps: { sessionKey: 1 } },
    );

    // 1. First two edits fit within the 2-step cap -> no truncation notice yet.
    act(() => {
      result.current.updateCell(0, 0, "edit-1");
    });
    act(() => {
      result.current.updateCell(0, 0, "edit-2");
    });
    expect(notifications.filter((n) => n.message.includes("仅保留"))).toHaveLength(0);
    expect(store.getState().past).toHaveLength(2);

    // 2. Third edit triggers first truncation -> concise <=15-char notice fires ONCE.
    act(() => {
      result.current.updateCell(0, 0, "edit-3");
    });
    const afterThird = notifications.filter((n) => n.message.includes("仅保留"));
    expect(afterThird).toEqual([{ message: "仅保留最近 2 步", kind: "info" }]);
    expect(afterThird[0]?.message.length ?? 99).toBeLessThanOrEqual(15);
    expect(store.getState().past).toHaveLength(2);

    // 3. Subsequent truncations on the same document (including after markSaved/undo) must NOT re-notify.
    act(() => {
      result.current.updateCell(0, 0, "edit-4");
      store.getState().markSaved();
      result.current.undoData();
      result.current.updateCell(0, 0, "edit-5");
      result.current.updateCell(0, 0, "edit-6");
    });
    expect(notifications.filter((n) => n.message.includes("仅保留"))).toHaveLength(1);

    // 4. Switching to a new document resets the per-document notice so first truncation reports actual retained steps.
    notifications.length = 0;
    act(() => {
      store.getState().loadDocument(createDefaultUnifiedDocument());
    });
    rerender({ sessionKey: 2 });

    // 1 data edit + 1 canvas edit + 2 data edits -> overflowing data edit 1 drops index 0, leaving 3 retained steps!
    act(() => {
      result.current.updateCell(0, 0, "doc2-edit-1");
    });
    act(() => {
      const doc = store.getState().document;
      store.getState().addObject(
        createUnifiedObject("shape", doc, {
          id: "rect-1",
          x_mm: 5,
          y_mm: 5,
          width_mm: 10,
          height_mm: 5,
        }),
      );
    });
    act(() => {
      result.current.updateCell(0, 0, "doc2-edit-2");
    });
    expect(notifications.filter((n) => n.message.includes("仅保留"))).toHaveLength(0);
    act(() => {
      result.current.updateCell(0, 0, "doc2-edit-3");
    });
    const doc2Notices = notifications.filter((n) => n.message.includes("仅保留"));
    expect(store.getState().past).toHaveLength(3);
    expect(doc2Notices).toEqual([{ message: "仅保留最近 3 步", kind: "info" }]);
    expect(doc2Notices[0]?.message.length ?? 99).toBeLessThanOrEqual(15);
  });

  it("never notifies when dataset stays within the normal 200,000-cell limit", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const notifications: string[] = [];
    const smallDs = makeDataset(20, 5);

    const { result } = renderHook(() =>
      useDataMergeController({
        store,
        initialDataset: smallDs,
        onNotify: (message) => notifications.push(message),
      }),
    );

    act(() => {
      for (let i = 1; i <= 5; i += 1) {
        result.current.updateCell(0, 0, `small-${String(i)}`);
      }
    });
    expect(store.getState().past).toHaveLength(5);
    expect(notifications.filter((m) => m.includes("仅保留"))).toHaveLength(0);
  });
});
