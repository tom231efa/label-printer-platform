import { describe, expect, it } from "vitest";
import { resolveUnifiedPrintPlan } from "../canvas/export/unified-geometry.ts";
import {
  buildCanvasDataContext,
  EMPTY_VIEW_FILTER,
  evaluateDatasetView,
  normalizeEditableDataset,
} from "../features/data-merge/index.ts";
import { buildDefaultRange, buildUnifiedPlanInput } from "../features/print-dialog/index.ts";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../model/index.ts";
import {
  editorModel,
  editorOutputRange,
  type MonoDataView,
  type MonoSequence,
} from "../shared-mono/index.ts";

const ALL_COLOR_MODES: readonly UnifiedColorMode[] = [
  "monochrome",
  "bicolor_black_red",
  "full_color",
];

function createTenRowDataset() {
  return normalizeEditableDataset({
    columns: ["prefix", "group"],
    rows: Array.from({ length: 10 }, (_, idx) => ["BOX", idx % 2 === 0 ? "A" : "B"]),
  });
}

function createReviewDoc(colorMode: UnifiedColorMode, resetPerRecord = false) {
  const doc = createDefaultUnifiedDocument({ colorMode });
  doc.sequence = {
    ...doc.sequence,
    enabled: true,
    field: "seq",
    mode: "numeric",
    radix: 10,
    start: 1,
    start_text: "1",
    step: 1,
    digits: 3,
    zero_fill: true,
    reset_after_print: false,
    reset_per_record: resetPerRecord,
  };
  return doc;
}

describe("B5-1: print dialog current/range/filtered serial cursor matches single-record plan", () => {
  it.each(ALL_COLOR_MODES)(
    "prints record 9 as BOX-009 under range_mode=current across all 3 color modes (%s)",
    (colorMode) => {
      const doc = createReviewDoc(colorMode, false);
      const dataset = createTenRowDataset();
      const dataView = evaluateDatasetView(dataset, EMPTY_VIEW_FILTER);
      const previewRow = 8; // 9th record (0-based)
      const range = buildDefaultRange("box-test", { range_mode: "current" }, doc.sequence);

      const planInput = buildUnifiedPlanInput({
        doc,
        range,
        tilingEnabled: false,
        dataInput: {
          dataView: dataView as unknown as MonoDataView,
          previewRow,
          currentRow: dataView.visibleRows[previewRow]?.row,
        },
        sequenceInput: { sequence: doc.sequence },
      });

      const plan = resolveUnifiedPrintPlan(doc, planInput);
      expect(plan.uniqueEntries).toHaveLength(1);
      const entry = plan.uniqueEntries[0];
      expect(entry?.displayRowNumber).toBe(9);
      expect(entry?.serialIndex).toBe(8);
      const rendered = editorModel.bindText(
        "{{prefix}}-{{seq}}",
        entry?.row ?? {},
        doc.sequence as MonoSequence,
        entry?.serialIndex ?? 0,
      );
      expect(rendered).toBe("BOX-009");

      // Must also match the 9th page of range_mode=all and live canvas context.
      const allPlan = resolveUnifiedPrintPlan(
        doc,
        buildUnifiedPlanInput({
          doc,
          range: buildDefaultRange("box-test", { range_mode: "all" }, doc.sequence),
          tilingEnabled: false,
          dataInput: {
            dataView: dataView as unknown as MonoDataView,
            previewRow,
            currentRow: dataView.visibleRows[previewRow]?.row,
          },
          sequenceInput: { sequence: doc.sequence },
        }),
      );
      expect(allPlan.uniqueEntries[8]?.serialIndex).toBe(entry?.serialIndex);

      const canvasCtx = buildCanvasDataContext(doc, dataView.visibleRows, previewRow, true);
      expect(canvasCtx.context.index).toBe(8);
    },
  );

  it("preserves view-based serial cursor for range 5..9, filtered 3rd record, and marked subset", () => {
    const doc = createReviewDoc("monochrome", false);
    const dataset = createTenRowDataset();
    dataset.marked[1] = true;
    dataset.marked[5] = true;
    const fullView = evaluateDatasetView(dataset, EMPTY_VIEW_FILTER);

    // 1. Range 5..9 -> BOX-005 .. BOX-009 (serialIndex 4..8)
    const rangePlan = resolveUnifiedPrintPlan(
      doc,
      buildUnifiedPlanInput({
        doc,
        range: buildDefaultRange(
          "range-5-9",
          { range_mode: "range", row_start: 5, row_end: 9 },
          doc.sequence,
        ),
        tilingEnabled: false,
        dataInput: {
          dataView: fullView as unknown as MonoDataView,
          previewRow: 8,
          currentRow: fullView.visibleRows[8]?.row,
        },
        sequenceInput: { sequence: doc.sequence },
      }),
    );
    expect(rangePlan.uniqueEntries.map((e) => e.serialIndex)).toEqual([4, 5, 6, 7, 8]);
    expect(
      rangePlan.uniqueEntries.map((e) =>
        editorModel.bindText(
          "{{prefix}}-{{seq}}",
          e.row,
          doc.sequence as MonoSequence,
          e.serialIndex,
        ),
      ),
    ).toEqual(["BOX-005", "BOX-006", "BOX-007", "BOX-008", "BOX-009"]);

    // 2. Filtered view (group == 'B' -> 5 visible rows: sourceIndex 1,3,5,7,9), 3rd visible row (previewRow=2)
    const filteredView = evaluateDatasetView(dataset, {
      ...EMPTY_VIEW_FILTER,
      filters: [
        { field: "group", operator: "eq", value: "B", compare: "text", case_sensitive: false },
      ],
    });
    expect(filteredView.visibleRows).toHaveLength(5);
    const filteredCurrentPlan = resolveUnifiedPrintPlan(
      doc,
      buildUnifiedPlanInput({
        doc,
        range: buildDefaultRange("filtered-3", { range_mode: "current" }, doc.sequence),
        tilingEnabled: false,
        dataInput: {
          dataView: filteredView as unknown as MonoDataView,
          previewRow: 2,
          currentRow: filteredView.visibleRows[2]?.row,
        },
        sequenceInput: { sequence: doc.sequence },
      }),
    );
    expect(filteredCurrentPlan.uniqueEntries).toHaveLength(1);
    expect(filteredCurrentPlan.uniqueEntries[0]?.displayRowNumber).toBe(3);
    expect(filteredCurrentPlan.uniqueEntries[0]?.sourceIndex).toBe(5);
    expect(filteredCurrentPlan.uniqueEntries[0]?.serialIndex).toBe(2);
    expect(
      editorModel.bindText(
        "{{prefix}}-{{seq}}",
        filteredCurrentPlan.uniqueEntries[0]?.row ?? {},
        doc.sequence as MonoSequence,
        filteredCurrentPlan.uniqueEntries[0]?.serialIndex ?? 0,
      ),
    ).toBe("BOX-003");

    // 3. Marked rows in filtered view (sourceIndex 1 -> viewIndex 0, sourceIndex 5 -> viewIndex 2)
    const markedPlan = editorOutputRange.buildPrintPlan({
      hasDataset: true,
      dataView: filteredView as unknown as MonoDataView,
      sequence: doc.sequence as MonoSequence,
      options: { range_mode: "marked", include_hidden: false, serial_count: 1 },
    });
    expect(markedPlan.uniqueEntries.map((e) => e.serialIndex)).toEqual([0, 2]);
  });

  it("resets every record serial cursor to 0 when reset_per_record is enabled (print plan + canvas context)", () => {
    const doc = createReviewDoc("full_color", true);
    const dataset = createTenRowDataset();
    const dataView = evaluateDatasetView(dataset, EMPTY_VIEW_FILTER);

    const currentPlan = resolveUnifiedPrintPlan(
      doc,
      buildUnifiedPlanInput({
        doc,
        range: buildDefaultRange(
          "reset-on",
          { range_mode: "current", reset_per_record: true },
          doc.sequence,
        ),
        tilingEnabled: false,
        dataInput: {
          dataView: dataView as unknown as MonoDataView,
          previewRow: 8,
          currentRow: dataView.visibleRows[8]?.row,
        },
        sequenceInput: { sequence: doc.sequence },
      }),
    );
    expect(currentPlan.uniqueEntries[0]?.serialIndex).toBe(0);
    expect(
      editorModel.bindText(
        "{{prefix}}-{{seq}}",
        currentPlan.uniqueEntries[0]?.row ?? {},
        doc.sequence as MonoSequence,
        currentPlan.uniqueEntries[0]?.serialIndex ?? 0,
      ),
    ).toBe("BOX-001");

    const canvasCtx = buildCanvasDataContext(doc, dataView.visibleRows, 8, true);
    expect(canvasCtx.clampedRow).toBe(8);
    expect(canvasCtx.context.index).toBe(0);
    expect(
      editorModel.bindText(
        "{{prefix}}-{{seq}}",
        canvasCtx.context.row,
        canvasCtx.context.sequence as MonoSequence,
        canvasCtx.context.index,
      ),
    ).toBe("BOX-001");
  });
});
