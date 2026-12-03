import { cutStatusBadge } from "@mono/editor-native-print.js";
import { describe, expect, it } from "vitest";
import symbolsArrows from "../../../../web/symbols-arrows.json" with { type: "json" };
import * as mono from "./index.ts";

const expectKeys = (value: object | null | undefined, csv: string): void => {
  expect(
    Object.keys(value ?? {})
      .sort()
      .join(","),
  ).toBe(csv);
};

describe("shared-mono runtime contract against web/*.js (anti-drift)", () => {
  it("matches editor-data-model and editor-data-ops runtime shapes", () => {
    const dm = mono.editorDataModel;
    expect(dm.FILTER_OPERATORS.map((o) => o.id).join(",")).toBe(
      "eq,neq,contains,not_contains,starts_with,not_starts_with,ends_with,not_ends_with,gt,gte,lt,lte",
    );
    expectKeys(dm.CONTROL_CODES, "crlf,gs,lf,space,tab");

    const filter = dm.validateFilter({ field: "Name", operator: "not_starts_with", value: "X" });
    expectKeys(filter, "case_sensitive,compare,field,operator,value");

    const parts = [
      { kind: "column" as const, column: "Name" },
      { kind: "control" as const, code: "space" as const },
      { kind: "text" as const, value: "OK" },
    ];
    expect(dm.validateJointField({ name: "Full", parts }, ["Name"])).toEqual({
      name: "Full",
      parts,
    });

    const ds = dm.createEmptyDataset({ columns: ["Name", "Qty"], rowCount: 2 }).data;
    ds.rows = [
      ["Beta", "2"],
      ["Alpha", "10"],
    ];
    const view = dm.evaluateDataView(ds, {
      filters: [{ field: "Name", operator: "not_ends_with", value: "z" }],
      query: "",
      search_match_case: false,
      search_exact_field: false,
      sorts: [{ column: "Name", descending: false }],
    });
    expectKeys(
      view,
      "activeFilters,activeSorts,allRows,hiddenCount,markedCount,markedVisibleCount,visibleRows",
    );
    expectKeys(view.visibleRows[0], "hidden,marked,row,sourceIndex,values,visible");
    expect(view.visibleRows[0]?.row.Name).toBe("Alpha");

    const markRes = dm.applyMarkAction(ds, "selected", { selectedIndices: [0] });
    expectKeys(markRes, "changed,marked");
    expect(markRes).toEqual({ marked: [true, false], changed: 1 });

    const incoming = dm.createEmptyDataset({ columns: ["Name", "Extra"], rowCount: 1 }).data;
    incoming.rows = [["Gamma", "ignored"]];
    const merged = dm.mergeImportedData(ds, incoming, {
      mode: "append",
      mismatch: "existing_only",
    });
    expectKeys(merged, "data,summary,warnings");
    expectKeys(
      merged.summary,
      "addedColumns,addedRows,ignoredColumns,matchedColumns,missingColumns,mode,noCommonColumns",
    );
    expect(merged.summary.ignoredColumns).toEqual(["Extra"]);

    const seq = {
      ...mono.editorSequence.sequenceDefaults(),
      enabled: true,
      start: 1,
      digits: 2,
      zero_fill: true,
    };
    const filled = dm.fillColumnWithSequence(null, {
      sequence: seq,
      count: 3,
      newColumnName: "Code",
      mode: "overwrite",
    });
    expectKeys(filled, "addedRows,columnIndex,columnName,data,filledCount,startRow");
    expect(filled.filledCount).toBe(3);

    const doc = mono.editorModel.newDocument();
    const t1 = mono.editorModel.createObject("text", doc, { text: "A" });
    const t2 = mono.editorModel.createObject("text", doc, { text: "B" });
    doc.objects.push(t1, t2);
    const scope = dm.resolveAutoMatchScope(doc, new Set([t1.id, t2.id]));
    expectKeys(scope, "scoped,selectedIds");
    expect(scope.scoped).toBe(true);
    expect(scope.selectedIds instanceof Set).toBe(true);

    const matched = dm.autoMatchColumnsToDocument(doc, ["Name", "Qty"], {
      mode: "order",
      selectedIds: scope.selectedIds,
    });
    expectKeys(
      matched,
      "bindings,changed,document,matchedCount,scoped,skippedLocked,totalFields,totalTargets,truncatedByObjectLimit",
    );
    expect(matched.matchedCount).toBe(2);
  });

  it("matches editor-layouts, cable presets, datetime, and fonts runtime shapes", () => {
    const table = {
      id: "tbl-1",
      rows: 2,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 40,
      height_mm: 16,
      cells: mono.editorLayouts.tableCells(2, 2),
    };
    const mergedCell = mono.editorLayouts.mergeCells(table, new Set(["0:0", "0:1"]));
    expect(mergedCell).toMatchObject({ row: 0, col: 0, rowspan: 1, colspan: 2 });
    expect(table.cells).toHaveLength(3);
    expect(mono.editorLayouts.splitTableCells(table, new Set(["0:0"]))).toBeUndefined();
    expect(table.cells).toHaveLength(4);

    const doc = mono.editorModel.newDocument();
    doc.margins_mm = { top: 50, right: 50, bottom: 50, left: 50 };
    expect(mono.editorLayouts.sanitizeLayoutMargins(doc)).toBeUndefined();
    expect(doc.margins_mm.left + doc.margins_mm.right).toBeLessThan(doc.width_mm);

    const portraitDoc = mono.editorModel.newDocument();
    portraitDoc.guide_regions = [];
    portraitDoc.objects.push(
      mono.editorModel.createObject("text", portraitDoc, { x_mm: 2, y_mm: 2 }),
    );
    expect(mono.editorLayoutsCable.orientGeneratedLayoutToPortrait(portraitDoc)).toBeUndefined();
    expect(portraitDoc.orientation).toBe("portrait");

    expectKeys(
      mono.editorLayouts.EQUIPMENT_TEMPLATES[0],
      "barcodeKind,defaultBarcode,fields,heightMm,id,name,widthMm,widths",
    );
    expectKeys(mono.editorLayouts.PUNCHDOWN_BLOCK_TYPES[0], "id,label,pairs");
    expectKeys(
      mono.editorLayouts.WIRE_GAUGE_PRESETS[0],
      "circumferenceMm,diameterMm,id,label,overlapMm,vendor",
    );
    expectKeys(
      mono.editorLayouts.SELF_LAMINATING_PRESETS[0],
      "heightMm,id,label,printableRatio,widthMm",
    );
    expectKeys(mono.editorLayouts.HEAT_SHRINK_PRESETS[0], "heightMm,id,kind,label,widthMm");

    expect(mono.editorDatetime.DATETIME_UPDATE_MODE_IDS.join(",")).toBe(
      "at_print,manual,at_open,at_save",
    );
    const dtNow = new Date(2026, 4, 10, 8, 0, 0);
    const dtRes = mono.editorDatetime.resolveDateTimeText(
      {
        dt_format: "YYYY-MM-DD",
        dt_update_mode: "at_save",
        dt_fixed_value: "2026-05-01T00:00:00",
        dt_offset_field: "shift",
        dt_offset_field_unit: "days",
        dt_offset_field_sign: 1,
      },
      { now: dtNow, row: { shift: 2, empty: null } },
    );
    expect(dtRes.text).toBe("2026-05-03");
    const dtDoc = mono.editorModel.newDocument();
    dtDoc.objects.push(
      mono.editorModel.createObject("datetime", dtDoc, {
        dt_update_mode: "at_save",
        dt_format: "YYYY-MM-DD",
      }),
    );
    expect(mono.editorDatetime.refreshDocumentDateTimes(dtDoc, "at_save", dtNow)).toBe(1);

    const probe = mono.editorFonts.createFontAvailabilityProbe({
      platform: "linux",
      localFamilies: ["CustomLocalFont"],
      measureTextWidth: (spec) => (spec.includes("CustomLocalFont") ? 120 : 100),
    });
    expectKeys(probe, "addLocalFamilies,clearCache,isAvailable,removeLocalFamilies");
    expect(probe.isAvailable("CustomLocalFont")).toBe(true);
    const groups = mono.editorFonts.buildFontSelectGroups({
      selectedFamily: "MissingFamily",
      platform: "linux",
      isAvailable: (family) => family === "CustomLocalFont",
      recentFamilies: ["CustomLocalFont"],
      localFamilies: ["CustomLocalFont"],
    });
    expect(groups.length).toBeGreaterThan(0);
    expectKeys(groups[0]?.items[0], "family,label,missing");
  });

  it("matches geometry, symbols, text, table-cell, print, and supply runtime shapes", () => {
    const state = mono.editorModel.createState();
    expect(state.selection instanceof Set && Array.isArray(state.history)).toBe(true);
    const obj = mono.editorModel.addObject(state, "text", {
      x_mm: 5,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
    });
    mono.editorModel.change(state, (d) => {
      if (d.objects[0]) d.objects[0].x_mm = 8;
    });
    expect(mono.editorModel.historyStep(state, "undo")).toBe(true);
    const restoredId = state.document.objects[0]?.id ?? obj.id;
    state.selection.add(restoredId);
    expect(mono.editorModel.expandGroups(state, new Set([restoredId])) instanceof Set).toBe(true);
    const bounds = mono.editorModel.selectionBounds(state.document.objects);
    expectKeys(bounds, "height_mm,width_mm,x_mm,y_mm");
    if (bounds) {
      const moved = mono.editorModel.moveSelectionWithSnap(state.document, [obj], bounds, 1, 0, {
        guides: [{ id: "g1", axis: "x", pos_mm: 6 }],
        guideThresholdMm: 0.5,
      });
      expectKeys(moved, "moveDx,moveDy,snappedGuides");
      expectKeys(
        mono.editorModel.resizeSelectionFromCorner(state.document, [obj], bounds, "se", 1, 1),
        "snappedGuides",
      );
      expectKeys(
        mono.editorCanvasGuides.snapResizeDeltaToGuides(bounds, "se", 1, 0, [], 0.5),
        "dx,dy,snappedGuides",
      );
    }
    expect(mono.editorArrange.flipSelection(state, "x")).toBe(true);
    expect(
      mono.editorArrange.reorderObjectsByLayer(
        state.document.objects,
        new Set([restoredId]),
        "front",
      ),
    ).toHaveLength(1);
    expect(mono.editorCanvas.hitObject(state.document, { x: 999, y: 999 })).toBeUndefined();
    expect(
      mono.editorCanvas.clientToDocumentPoint(
        10,
        10,
        { left: 0, top: 0, width: 100, height: 50 },
        { width_mm: 50, height_mm: 25 },
      ),
    ).toEqual({ x: 5, y: 5 });
    expect(
      mono.editorCanvasGuides.hitGuide(
        [{ id: "g1", axis: "x", pos_mm: 10 }],
        { x: 10.1, y: 2 },
        0.5,
      )?.id,
    ).toBe("g1");
    expect(
      mono.editorCanvasGuides.resolveGuideDrop([{ id: "g1", axis: "x", pos_mm: 10 }], {
        id: "g1",
        axis: "x",
        posMm: -5,
        maxMm: 50,
      }).action,
    ).toBe("delete");

    expectKeys(mono.editorPage.rulerTicks(20, "mm", 1)[0], "label,major,posMm");
    expect(mono.editorBuiltinTemplates.TEMPLATE_TAPES.every((v) => typeof v === "number")).toBe(
      true,
    );
    expect(
      mono.editorBuiltinTemplates.scaleTapeDocument(mono.editorModel.newDocument(), 1, 24),
    ).toBeUndefined();

    expectKeys(
      mono.editorSymbols.insetPolygon(
        [
          [0, 0],
          [10, 0],
          [10, 10],
          [0, 10],
        ],
        1,
      ),
      "inner,outer",
    );
    expectKeys(mono.editorSymbols.compileSymbol("r 4 4 40 40; -; c 24 24 8")[0], "cut,paths");
    expectKeys(
      mono.editorSymbols.buildSymbolLibrary([symbolsArrows]).categories[0],
      "id,name,symbols",
    );

    expect(mono.editorTextLayout.TEXT_EFFECT_IDS).toContain("horizontal_stripe");
    expect(mono.editorTextLayout.TEXT_EFFECT_IDS).toContain("faded");
    const tile = mono.editorText.textPatternTile("stripe", 6);
    expectKeys(tile, "height,pixels,width");
    expect(tile.pixels instanceof Int8Array).toBe(true);

    const dtCell = mono.editorTableCellContent.defaultCellDateTime();
    expect(
      mono.editorTableCellContent.applyDateTimeCellEdit(dtCell, "dt_update_mode", "at_save"),
    ).toEqual({ rerenderPanel: true });
    expect(
      mono.editorTableCellContent.setCellKind(
        { row: 0, col: 0, rowspan: 1, colspan: 1, text: "" },
        "datetime",
      ).kind,
    ).toBe("datetime");

    const cutStatus = mono.editorNativePrint.pageCutStatus({
      cut_after: true,
      half_cut_after: false,
    });
    expectKeys(cutStatus, "label,tip,tone");
    expect(cutStatusBadge(cutStatus)).toContain(cutStatus.label);
    expectKeys(
      mono.editorNativePrint.createNativeSubmission(async () => ({})),
      "discard,hasPending,send",
    );

    expect(typeof mono.printPool.poolPeerReason(null, null)).toBe("string");
    expect(
      mono.printPool.queueMoveBody(
        { id: "j2", status: "queued", priority: 50 },
        [
          { id: "j1", status: "queued", priority: 50 },
          { id: "j2", status: "queued", priority: 50 },
        ],
        3,
        "up",
      ),
    ).toEqual({ priority: 50, before_job_id: "j1", expected_revision: 3 });

    const profile = {
      feed_dpi: 180,
      head_dpi: 180,
      printable_height_points: 128,
      min_length_dots: 64,
      max_length_dots: 4000,
    };
    const grouped = mono.printPoolVariants.groupPoolCandidates({
      primaryPrinter: { id: "p1" },
      primaryCapabilities: { native: true, adapter: "epson_labelworks" },
      primarySettings: mono.printConfiguration.defaultPrintSettings(),
      primaryProfile: profile,
      candidates: [],
    });
    expectKeys(grouped, "groupRejections,groups,primaryKey");
    expectKeys(
      mono.printPoolVariants.prepareGroupDocument(mono.editorModel.newDocument(), profile),
      "cross_height_mm,doc,feed_length_mm,overflow",
    );

    const diffs = mono.printSettings.recommendationDifferences(
      mono.printConfiguration.defaultPrintSettings(),
      { adapter: "epson_labelworks", recommendations: { settings: { cut_mode: "none" } } },
    );
    expectKeys(diffs[0], "current,key,label,recommended");
    expect(mono.printSettingsBrother.displayBrotherValue("x", "mode", null)).toBeNull();
    expect(
      mono.printSettingsBrother.summarizeBrotherSettings(
        mono.printConfiguration.defaultPrintSettings(),
        { adapter: "epson_labelworks" },
      ),
    ).toBeNull();
    expectKeys(
      mono.printCoordination.applyCutUiToSettings(
        mono.printConfiguration.defaultPrintSettings(),
        null,
        { style: "full", endCut: true },
      ),
      "adjusted,settings,ui",
    );

    const look = mono.supplyArt.lookOfCombination(
      {
        tape_colors: [{ code: 1, name: "白色", rgb: "#ffffff", finish: "plain" }],
        text_colors: [{ code: 8, name: "黑色", rgb: "#000000", finish: "plain" }],
      },
      { kind: "tape", tape: 1, text: 8 },
      12,
    );
    expectKeys(look, "kind,kindName,tape,text,widthMm");
    expect(typeof mono.labelStyleArtParts.n(1.2345)).toBe("number");
  });
});
