import { describe, expect, it } from "vitest";
import {
  applyDatasetMarkAction,
  bindPlaceholderText,
  cleanDatasetData,
  createEmptyEditableDataset,
  deleteDatasetColumn,
  deleteDatasetRows,
  EMPTY_VIEW_FILTER,
  evaluateDataJointField,
  evaluateDatasetView,
  fillDatasetColumnWithSequence,
  getAllDatasetFieldNames,
  getDefaultSequenceSpec,
  insertDatasetColumn,
  insertDatasetRow,
  mergeDatasetImport,
  normalizeEditableDataset,
  renameDatasetColumn,
  transformCellValue,
  updateDatasetCell,
  validateDataFilter,
  validateDataJointField,
} from "./mono-data-bridge.ts";
import type { DataFilterOperatorId } from "./types.ts";

describe("mono-data-bridge (shared-mono delegation)", () => {
  const baseDataset = () =>
    normalizeEditableDataset({
      columns: ["SKU", "Name", "Qty", "Price"],
      rows: [
        ["A-001", "Cable Red", "10", "12.50"],
        ["B-002", "cable blue", "2", "100.00"],
        ["A-010", "Switch Box", "25", "9.99"],
        ["C-003", "Adapter", "10", "12.500"],
      ],
    });

  it("evaluates all 12 filter operators, auto/text/number compare, and case sensitivity", () => {
    const ds = baseDataset();
    const cases: Array<{
      readonly op: DataFilterOperatorId;
      readonly field: string;
      readonly value: string;
      readonly compare?: "auto" | "text" | "number";
      readonly caseSensitive?: boolean;
      readonly expectedIndices: readonly number[];
    }> = [
      { op: "eq", field: "Price", value: "12.5", compare: "number", expectedIndices: [0, 3] },
      { op: "eq", field: "Price", value: "12.5", compare: "text", expectedIndices: [] },
      { op: "neq", field: "Qty", value: "10", compare: "number", expectedIndices: [1, 2] },
      {
        op: "contains",
        field: "Name",
        value: "cable",
        caseSensitive: false,
        expectedIndices: [0, 1],
      },
      { op: "contains", field: "Name", value: "cable", caseSensitive: true, expectedIndices: [1] },
      { op: "not_contains", field: "Name", value: "cable", expectedIndices: [2, 3] },
      { op: "starts_with", field: "SKU", value: "A-", expectedIndices: [0, 2] },
      { op: "not_starts_with", field: "SKU", value: "A-", expectedIndices: [1, 3] },
      { op: "ends_with", field: "SKU", value: "02", expectedIndices: [1] },
      { op: "not_ends_with", field: "SKU", value: "02", expectedIndices: [0, 2, 3] },
      { op: "gt", field: "Qty", value: "10", compare: "number", expectedIndices: [2] },
      { op: "gte", field: "Qty", value: "10", compare: "number", expectedIndices: [0, 2, 3] },
      { op: "lt", field: "Qty", value: "10", compare: "number", expectedIndices: [1] },
      { op: "lte", field: "Qty", value: "10", compare: "number", expectedIndices: [0, 1, 3] },
    ];

    for (const c of cases) {
      const rule = validateDataFilter({
        field: c.field,
        operator: c.op,
        value: c.value,
        compare: c.compare ?? "auto",
        case_sensitive: Boolean(c.caseSensitive),
      });
      const view = evaluateDatasetView(ds, { ...EMPTY_VIEW_FILTER, filters: [rule] });
      expect(view.visibleRows.map((r) => r.sourceIndex)).toEqual(c.expectedIndices);
    }

    expect(() =>
      validateDataFilter({
        field: "Qty",
        operator: "gt",
        value: "not-a-number",
        compare: "number",
        case_sensitive: false,
      }),
    ).toThrow();
  });

  it("supports search (case-sensitive / exact-field) and 3-level sorting", () => {
    const ds = baseDataset();

    const ciSearch = evaluateDatasetView(ds, { ...EMPTY_VIEW_FILTER, query: "cable" });
    expect(ciSearch.visibleRows.map((r) => r.sourceIndex)).toEqual([0, 1]);

    const csSearch = evaluateDatasetView(ds, {
      ...EMPTY_VIEW_FILTER,
      query: "Cable",
      search_match_case: true,
    });
    expect(csSearch.visibleRows.map((r) => r.sourceIndex)).toEqual([0]);

    const exactSearch = evaluateDatasetView(ds, {
      ...EMPTY_VIEW_FILTER,
      query: "Adapter",
      search_exact_field: true,
    });
    expect(exactSearch.visibleRows.map((r) => r.sourceIndex)).toEqual([3]);

    const sorted = evaluateDatasetView(ds, {
      ...EMPTY_VIEW_FILTER,
      sorts: [
        { column: "Qty", descending: false },
        { column: "SKU", descending: true },
      ],
    });
    expect(sorted.visibleRows.map((r) => r.row.SKU)).toEqual(["B-002", "C-003", "A-001", "A-010"]);
  });

  it("supports row marking actions (all, selected, none, unselect, none_all)", () => {
    const ds = baseDataset();
    const visibleSubset = [0, 2];

    const markAll = applyDatasetMarkAction(ds, "all", { visibleIndices: visibleSubset });
    expect(markAll.marked).toEqual([true, false, true, false]);
    expect(markAll.changed).toBe(2);

    ds.marked = markAll.marked;
    const markSel = applyDatasetMarkAction(ds, "selected", {
      visibleIndices: [0, 1, 2, 3],
      selectedIndices: [1],
    });
    expect(markSel.marked).toEqual([true, true, true, false]);

    ds.marked = markSel.marked;
    const unmarkVis = applyDatasetMarkAction(ds, "none", { visibleIndices: [0, 2] });
    expect(unmarkVis.marked).toEqual([false, true, false, false]);

    ds.marked = unmarkVis.marked;
    const unmarkSel = applyDatasetMarkAction(ds, "unselect", {
      visibleIndices: [0, 1, 2, 3],
      selectedIndices: [1],
    });
    expect(unmarkSel.marked).toEqual([false, false, false, false]);

    ds.marked = [true, true, true, true];
    const clearAll = applyDatasetMarkAction(ds, "none_all", { visibleIndices: [0] });
    expect(clearAll.marked).toEqual([false, false, false, false]);
    expect(clearAll.changed).toBe(4);
  });

  it("validates and evaluates joint fields with columns, literal text, and all 5 control codes", () => {
    const ds = baseDataset();
    const validated = validateDataJointField(
      {
        name: "FullCode",
        parts: [
          { kind: "column", column: "SKU" },
          { kind: "text", value: ":" },
          { kind: "column", column: "Name" },
          { kind: "control", code: "tab" },
          { kind: "control", code: "gs" },
          { kind: "control", code: "space" },
          { kind: "control", code: "lf" },
          { kind: "control", code: "crlf" },
        ],
      },
      ds.columns,
      ds.joint_fields,
      "seq_no",
      null,
    );
    ds.joint_fields = [validated];

    expect(getAllDatasetFieldNames(ds)).toEqual(["SKU", "Name", "Qty", "Price", "FullCode"]);
    const rendered = evaluateDataJointField(validated, { SKU: "A-001", Name: "Cable Red" });
    expect(rendered).toBe("A-001:Cable Red\t\x1d \n\r\n");

    const view = evaluateDatasetView(ds, EMPTY_VIEW_FILTER);
    expect(view.visibleRows[0]?.row.FullCode).toBe("A-001:Cable Red\t\x1d \n\r\n");
    expect(bindPlaceholderText("{{FullCode}}", view.visibleRows[0]?.row ?? {}, null, 0)).toBe(
      "A-001:Cable Red\t\x1d \n\r\n",
    );

    // Reject collisions with existing column or active sequence field.
    expect(() =>
      validateDataJointField(
        { name: "SKU", parts: [{ kind: "column", column: "Name" }] },
        ds.columns,
        ds.joint_fields,
        "seq_no",
      ),
    ).toThrow();
    expect(() =>
      validateDataJointField(
        { name: "seq_no", parts: [{ kind: "column", column: "Name" }] },
        ds.columns,
        ds.joint_fields,
        "seq_no",
      ),
    ).toThrow();
  });

  it("merges imported data under replace and append (union, existing_only, strict)", () => {
    const existing = normalizeEditableDataset({
      columns: ["SKU", "Name"],
      rows: [["A1", "Alpha"]],
    });
    const incoming = normalizeEditableDataset({
      columns: ["Name", "Extra"],
      rows: [["Beta", "X"]],
    });

    const unionRes = mergeDatasetImport(existing, incoming, { mode: "append", mismatch: "union" });
    expect(unionRes.data.columns).toEqual(["SKU", "Name", "Extra"]);
    expect(unionRes.data.rows).toEqual([
      ["A1", "Alpha", ""],
      ["", "Beta", "X"],
    ]);
    expect(unionRes.summary.addedRows).toBe(1);
    expect(unionRes.summary.noCommonColumns).toBe(false);

    const existingOnly = mergeDatasetImport(existing, incoming, {
      mode: "append",
      mismatch: "existing_only",
    });
    expect(existingOnly.data.columns).toEqual(["SKU", "Name"]);
    expect(existingOnly.data.rows).toEqual([
      ["A1", "Alpha"],
      ["", "Beta"],
    ]);

    expect(() =>
      mergeDatasetImport(existing, incoming, { mode: "append", mismatch: "strict" }),
    ).toThrow();

    const disjoint = normalizeEditableDataset({
      columns: ["Other"],
      rows: [["Z"]],
    });
    const disjointMerge = mergeDatasetImport(existing, disjoint, {
      mode: "append",
      mismatch: "union",
    });
    expect(disjointMerge.summary.noCommonColumns).toBe(true);
  });

  it("handles dataset CRUD, rename syncing joint fields, cleaning, transforms, and sequence fill", () => {
    const created = createEmptyEditableDataset({
      name: "Blank",
      columns: ["Code", "Label"],
      rowCount: 2,
    });
    expect(created.data.columns).toEqual(["Code", "Label"]);
    expect(created.data.rows).toHaveLength(2);

    let data = updateDatasetCell(created.data, 0, 0, "  ab-1  ");
    data = updateDatasetCell(data, 0, 1, "item");
    data = updateDatasetCell(data, 1, 0, "  ab-1  ");
    data = updateDatasetCell(data, 1, 1, "item");
    data = insertDatasetRow(data, { index: 2 }).data; // empty row

    const trimmed = cleanDatasetData(data, "trim");
    expect(trimmed.data.rows[0]?.[0]).toBe("ab-1");

    const noEmpty = cleanDatasetData(trimmed.data, "empty");
    expect(noEmpty.removedCount).toBe(1);
    expect(noEmpty.data.rows).toHaveLength(2);

    const dedup = cleanDatasetData(noEmpty.data, "duplicate");
    expect(dedup.removedCount).toBe(1);
    expect(dedup.data.rows).toHaveLength(1);

    const addedCol = insertDatasetColumn(dedup.data, { name: "Batch" });
    expect(addedCol.data.columns).toEqual(["Code", "Label", "Batch"]);

    addedCol.data.joint_fields = [
      { name: "Combined", parts: [{ kind: "column", column: "Code" }] },
    ];
    const renamed = renameDatasetColumn(addedCol.data, 0, "PartNo");
    expect(renamed.oldName).toBe("Code");
    expect(renamed.newName).toBe("PartNo");
    expect(renamed.data.joint_fields[0]?.parts[0]).toEqual({ kind: "column", column: "PartNo" });

    const delCol = deleteDatasetColumn(renamed.data, 2);
    expect(delCol.deletedName).toBe("Batch");
    expect(delCol.data.columns).toEqual(["PartNo", "Label"]);

    const filled = fillDatasetColumnWithSequence(delCol.data, {
      sequence: {
        ...getDefaultSequenceSpec(),
        enabled: true,
        field: "seq",
        mode: "numeric",
        radix: 10,
        start: 1,
        step: 1,
        digits: 3,
        zero_fill: true,
        prefix: "SN-",
      },
      count: 3,
      columnIndex: null,
      newColumnName: "Serial",
      startRow: 0,
      mode: "overwrite",
    });
    expect(filled.columnName).toBe("Serial");
    expect(filled.filledCount).toBe(3);
    expect(filled.data.rows.map((r) => r[2])).toEqual(["SN-001", "SN-002", "SN-003"]);

    const delRows = deleteDatasetRows(filled.data, [2]);
    expect(delRows.deletedCount).toBe(1);
    expect(delRows.data.rows).toHaveLength(2);

    // Transform operations (all 6 monochrome-compatible ops)
    expect(transformCellValue("2026/3/5", "date", "YYYY-MM-DD", "").value).toBe("2026-03-05");
    expect(transformCellValue("7", "pad", "4", "0").value).toBe("0007");
    expect(transformCellValue("abc", "affix", "P-", "-S").value).toBe("P-abc-S");
    expect(transformCellValue("a-b-a", "replace", "a", "x").value).toBe("x-b-x");
    expect(transformCellValue("abC", "upper", "", "").value).toBe("ABC");
    expect(transformCellValue("abC", "lower", "", "").value).toBe("abc");
  });
});
