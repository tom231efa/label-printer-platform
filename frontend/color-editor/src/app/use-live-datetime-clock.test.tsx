// @vitest-environment happy-dom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as M from "../model/index.ts";
import { selectUnifiedIsDirty } from "../store/index.ts";
import { createUnifiedEditorStore } from "../store/unified-store.ts";
import {
  computeDelayToNextPrecisionBoundaryMs,
  resolveDateTimeFormatPrecision,
  resolveDocumentLiveDateTimePrecision,
  useLiveDateTimeClock,
} from "./use-live-datetime-clock.ts";

function makeDocWithDateTime(overrides: Partial<M.UnifiedDateTimeObject>): {
  store: ReturnType<typeof createUnifiedEditorStore>;
  doc: M.UnifiedDocument;
} {
  const base = M.createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 60,
    heightMm: 20,
    dpi: 300,
    marginPreset: "small",
    bleedMm: 0,
  });
  const store = createUnifiedEditorStore(base);
  const res = store.getState().createAndAddObject("datetime", overrides);
  expect(res.ok).toBe(true);
  store.getState().markSaved();
  return { store, doc: store.getState().document };
}

describe("useLiveDateTimeClock", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-06-15T12:34:56.200"));
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("classifies format tokens by finest precision and ignores escaped literals", () => {
    expect(resolveDateTimeFormatPrecision("YYYY-MM-DD HH:mm:ss")).toBe("second");
    expect(resolveDateTimeFormatPrecision("s")).toBe("second");
    expect(resolveDateTimeFormatPrecision("HH:mm")).toBe("minute");
    expect(resolveDateTimeFormatPrecision("m")).toBe("minute");
    expect(resolveDateTimeFormatPrecision("YYYY-MM-DD HH")).toBe("hour");
    expect(resolveDateTimeFormatPrecision("AA")).toBe("hour");
    expect(resolveDateTimeFormatPrecision("YYYY-MM-DD")).toBe("day");
    expect(resolveDateTimeFormatPrecision("YYYY年M月D日 dddd")).toBe("day");
    expect(resolveDateTimeFormatPrecision("[sec ss mm HH] YYYY-MM-DD")).toBe("day");
    expect(resolveDateTimeFormatPrecision("[only literal text]")).toBeNull();
  });

  it("computes boundary-aligned delays for second, minute, hour, and day", () => {
    const t = new Date(2026, 5, 15, 12, 34, 56, 200);
    expect(computeDelayToNextPrecisionBoundaryMs(t, "second")).toBe(815);
    expect(computeDelayToNextPrecisionBoundaryMs(t, "minute")).toBe(3825);
    expect(computeDelayToNextPrecisionBoundaryMs(t, "hour")).toBe((25 * 60 + 4) * 1000 - 200 + 50);
    const dayDelay = computeDelayToNextPrecisionBoundaryMs(t, "day");
    expect(dayDelay).toBeGreaterThanOrEqual(50);
    expect(dayDelay).toBeLessThanOrEqual(60 * 60 * 1000);
  });

  it("schedules zero timers when no visible at_print datetime object exists", () => {
    const emptyDoc = M.createDefaultUnifiedDocument();
    expect(resolveDocumentLiveDateTimePrecision(emptyDoc)).toBeNull();
    const { result: rEmpty } = renderHook(() => useLiveDateTimeClock(emptyDoc));
    expect(rEmpty.current).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);

    const { doc: manualDoc } = makeDocWithDateTime({
      dt_update_mode: "manual",
      dt_format: "HH:mm:ss",
    });
    expect(resolveDocumentLiveDateTimePrecision(manualDoc)).toBeNull();
    const { result: rManual } = renderHook(() => useLiveDateTimeClock(manualDoc));
    expect(rManual.current).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);

    const { doc: hiddenDoc } = makeDocWithDateTime({
      dt_update_mode: "at_print",
      dt_format: "HH:mm:ss",
      visible: false,
    });
    expect(resolveDocumentLiveDateTimePrecision(hiddenDoc)).toBeNull();
    const { result: rHidden } = renderHook(() => useLiveDateTimeClock(hiddenDoc));
    expect(rHidden.current).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("ticks across second boundaries without mutating document, revision, dirty flag, or history", () => {
    const { store, doc } = makeDocWithDateTime({
      dt_update_mode: "at_print",
      dt_format: "HH:mm:ss",
      auto_fit: true,
    });
    const revBefore = store.getState().revision;
    const pastBefore = store.getState().past.length;
    const docJsonBefore = JSON.stringify(store.getState().document);

    const { result, unmount } = renderHook(() => useLiveDateTimeClock(doc));
    expect(result.current?.getSeconds()).toBe(56);
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      vi.advanceTimersByTime(850);
    });
    expect(result.current?.getSeconds()).toBe(57);

    act(() => {
      vi.advanceTimersByTime(1020);
    });
    expect(result.current?.getSeconds()).toBe(58);

    // Document, dirty state, revision, and undo stack remain completely untouched.
    expect(store.getState().revision).toBe(revBefore);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);
    expect(store.getState().past.length).toBe(pastBefore);
    expect(JSON.stringify(store.getState().document)).toBe(docJsonBefore);

    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("picks minute cadence when only HH:mm is present and switches off cleanly when disabled", () => {
    const { doc } = makeDocWithDateTime({
      dt_update_mode: "at_print",
      dt_format: "HH:mm",
    });
    expect(resolveDocumentLiveDateTimePrecision(doc)).toBe("minute");
    const { result, rerender } = renderHook(
      ({ enabled }) => useLiveDateTimeClock(doc, { enabled }),
      { initialProps: { enabled: true } },
    );
    expect(result.current?.getMinutes()).toBe(34);
    expect(vi.getTimerCount()).toBe(1);

    // 2 seconds later -> still minute 34 (no redundant second-level ticks)
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(result.current?.getMinutes()).toBe(34);

    // Cross into minute 35 (was at 12:34:56.200 -> boundary at +3825ms)
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(result.current?.getMinutes()).toBe(35);

    rerender({ enabled: false });
    expect(result.current).toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });
});
