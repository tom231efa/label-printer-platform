import { describe, expect, it, vi } from "vitest";
import { t } from "../../i18n/index.ts";
import { createDefaultUnifiedDocument, type LabelShape } from "../../model/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import {
  aggregateStatusIssues,
  buildColorCompatibilityIssue,
  collectDocumentIssues,
  formatPhysicalSize,
  formatSelectionSummary,
  resolveDraftPresentation,
} from "./index.ts";
import type { ColorCompatibilityIssueInput } from "./types.ts";

describe("status-metrics", () => {
  it("formats physical label dimensions in mm and in without exposing pixel dimensions", () => {
    const mono = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
      dpi: 360,
    });
    expect(formatPhysicalSize(mono.canvas, "mm")).toBe("60 × 24 mm");
    expect(formatPhysicalSize(mono.canvas, "in")).toBe("2.362 × 0.945 in");
    expect(formatPhysicalSize({ ...mono.canvas, width_mm: 60, height_mm: 22.5777 }, "mm")).toBe(
      "60 × 22.58 mm",
    );
  });

  it("formats selection summary across none, single, multi, group, table, and cell", () => {
    expect(
      formatSelectionSummary({
        selectedIds: [],
        selectedGroupIds: [],
        selectedTableId: null,
        selectedTableCell: null,
      }),
    ).toEqual({ kind: "none", count: 0, label: "" });

    expect(
      formatSelectionSummary({
        selectedIds: ["obj_1"],
        selectedGroupIds: [],
        selectedTableId: null,
        selectedTableCell: null,
      }),
    ).toEqual({ kind: "single", count: 1, label: "已选 1 项" });

    expect(
      formatSelectionSummary({
        selectedIds: ["obj_1", "obj_2"],
        selectedGroupIds: [],
        selectedTableId: null,
        selectedTableCell: null,
      }),
    ).toEqual({ kind: "multi", count: 2, label: "已选 2 项" });

    expect(
      formatSelectionSummary({
        selectedIds: ["obj_1", "obj_2", "obj_3"],
        selectedGroupIds: ["grp_1"],
        selectedTableId: null,
        selectedTableCell: null,
      }),
    ).toEqual({ kind: "group", count: 3, label: "编组 · 3 项" });

    expect(
      formatSelectionSummary({
        selectedIds: ["cell_1"],
        selectedGroupIds: [],
        selectedTableId: "tbl_1",
        selectedTableCell: null,
      }),
    ).toEqual({ kind: "table", count: 1, label: "表格" });

    expect(
      formatSelectionSummary({
        selectedIds: ["cell_1"],
        selectedGroupIds: [],
        selectedTableId: "tbl_1",
        selectedTableCell: { row: 1, col: 2 },
      }),
    ).toEqual({ kind: "table_cell", count: 1, label: "单元格 2,3" });
  });

  it("resolves all draft sync presentations", () => {
    const onFork = vi.fn();
    const onOpen = vi.fn();

    expect(resolveDraftPresentation({ isDirty: false })).toMatchObject({
      text: "未存为模板",
      tone: "neutral",
      action: null,
    });
    expect(resolveDraftPresentation({ isDirty: false, isBlank: false })).toMatchObject({
      text: "未保存",
      tone: "warn",
      action: null,
    });
    expect(resolveDraftPresentation({ isDirty: true })).toMatchObject({
      text: "未保存",
      tone: "warn",
      action: null,
    });

    expect(
      resolveDraftPresentation({
        draftState: { status: "idle", hasSavedTemplate: true, isBlank: false, hasUnsaved: false },
        isDirty: false,
      }),
    ).toMatchObject({
      text: "已保存",
      tone: "neutral",
      action: null,
    });

    expect(
      resolveDraftPresentation({
        draftState: { status: "idle", hasSavedTemplate: false, isBlank: false, hasUnsaved: false },
        isDirty: false,
      }),
    ).toMatchObject({
      text: "未保存",
      tone: "warn",
      action: null,
    });

    expect(
      resolveDraftPresentation({
        draftState: { status: "conflict" },
        isDirty: true,
        onForkDraft: onFork,
      }),
    ).toMatchObject({
      text: "草稿冲突",
      tone: "warn",
      action: { label: "另存草稿", onClick: onFork },
    });

    expect(
      resolveDraftPresentation({
        draftState: { status: "session_expired" },
        isDirty: false,
      }),
    ).toMatchObject({ text: "登录已过期", tone: "error" });

    expect(
      resolveDraftPresentation({
        draftState: { status: "saving" },
        isDirty: true,
      }),
    ).toMatchObject({ text: "保存中…", tone: "neutral" });

    expect(
      resolveDraftPresentation({
        draftState: { status: "paused" },
        isDirty: false,
      }),
    ).toMatchObject({ text: "已暂停保存", tone: "warn" });

    expect(
      resolveDraftPresentation({
        draftState: { status: "error", message: "网络中断" },
        isDirty: true,
      }),
    ).toMatchObject({ text: "网络中断", tone: "error" });

    expect(
      resolveDraftPresentation({
        draftState: { status: "idle", draftCount: 3, isBlank: true, hasUnsaved: false },
        isDirty: false,
        onOpenDrafts: onOpen,
      }),
    ).toMatchObject({
      text: "3 份草稿",
      tone: "neutral",
      action: { label: "恢复", onClick: onOpen },
    });

    // Even when store.isDirty is true after autosave, hasUnsaved=false displays draft saved time
    const savedWithTime = resolveDraftPresentation({
      draftState: { status: "saved", updatedAt: 1700000000, hasUnsaved: false },
      isDirty: true,
    });
    expect(savedWithTime.text).toMatch(/^草稿已保存 \d{2}:\d{2}$/);
    expect(savedWithTime.tone).toBe("neutral");
  });
});

describe("status-issues", () => {
  it("detects paper overflow, margin overflow, barcode low contrast, and ignores hidden objects", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 24,
      marginPreset: "small", // 2mm
    });

    const hiddenOverflow = createUnifiedObject("text", doc, {
      x_mm: 58,
      y_mm: 4,
      width_mm: 20,
      height_mm: 6,
      visible: false,
    });
    doc.objects.push(hiddenOverflow);
    expect(collectDocumentIssues(doc)).toHaveLength(0);

    const marginObj = createUnifiedObject("text", doc, {
      x_mm: 0.5,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
    });
    const paperObj = createUnifiedObject("text", doc, {
      x_mm: 55,
      y_mm: 4,
      width_mm: 12,
      height_mm: 6,
    });
    const lowContrastBarcode = createUnifiedObject("barcode", doc, {
      x_mm: 20,
      y_mm: 4,
      width_mm: 20,
      height_mm: 10,
      color: "#F0E68C",
    });
    doc.objects.push(marginObj, paperObj, lowContrastBarcode);

    const onUploadMissingFont = vi.fn();
    const issues = collectDocumentIssues(doc, {
      missingFonts: ["CustomFont"],
      onUploadMissingFont,
    });
    expect(issues.map((i) => i.code)).toEqual([
      "paper_overflow",
      "margin_overflow",
      "barcode_low_contrast",
      "missing_fonts",
    ]);
    expect(issues[0]?.targetObjectId).toBe(paperObj.id);
    expect(issues[1]?.targetObjectId).toBe(marginObj.id);
    expect(issues[2]?.targetObjectId).toBe(lowContrastBarcode.id);
    expect(issues[3]?.actions?.[0]?.label).toBe("上传字体");
    issues[3]?.actions?.[0]?.onClick();
    expect(onUploadMissingFont).toHaveBeenCalledTimes(1);
  });

  it("respects group visibility and detects rotated object paper overflow", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 20,
      marginPreset: "none",
    });

    const hiddenGroup = {
      id: "grp_hidden",
      name: "编组 1",
      parent_id: null,
      collapsed: false,
      visible: false,
      locked: false,
    };
    doc.groups.push(hiddenGroup);

    const groupedOverflow = createUnifiedObject("text", doc, {
      parent_id: hiddenGroup.id,
      x_mm: 35,
      y_mm: 5,
      width_mm: 20,
      height_mm: 6,
    });
    doc.objects.push(groupedOverflow);
    // Hidden ancestor group hides member -> zero overflow issues.
    expect(collectDocumentIssues(doc)).toHaveLength(0);

    // A wide bar rotated 90 degrees around center (20, 10) extends vertically beyond [0, 20].
    const rotated = createUnifiedObject("shape", doc, {
      x_mm: 5,
      y_mm: 8,
      width_mm: 30,
      height_mm: 4,
      rotation_deg: 90,
    });
    doc.objects.push(rotated);
    const issues = collectDocumentIssues(doc);
    expect(issues).toHaveLength(1);
    expect(issues[0]?.code).toBe("paper_overflow");
    expect(issues[0]?.targetObjectId).toBe(rotated.id);
  });

  it("receives controller color_exceeds_supply issue and deduplicates against store mismatch", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const controllerIssue: ColorCompatibilityIssueInput = {
      code: "color_exceeds_supply",
      severity: "warning",
      messageKey: "colorMode.issue.exceedsSupply",
      documentMode: "full_color",
      targetMode: "monochrome",
      targetName: "PT-P950NW",
    };

    const single = buildColorCompatibilityIssue(controllerIssue);
    expect(single).toMatchObject({
      code: "color_exceeds_supply",
      severity: "warning",
      source: "color",
      message: t("colorMode.issue.exceedsSupply"),
    });

    const summary = aggregateStatusIssues({
      document: doc,
      colorCompatibilityIssue: controllerIssue,
      colorCapabilityMismatch: {
        documentMode: "full_color",
        deviceMaxMode: "monochrome",
        deviceId: "p1",
        deviceName: "PT-P950NW",
      },
      deviceIssues: [
        { code: "device_offline", severity: "error", message: "设备离线，请同步" },
        { code: "low_remain", severity: "warning", message: "余量低，请备卷" },
      ],
      externalIssues: [
        // Duplicate of controller issue by code should merge rather than double-count.
        {
          code: "color_exceeds_supply",
          severity: "warning",
          messageKey: "colorMode.issue.exceedsSupply",
        },
      ],
    });

    expect(summary.count).toBe(3);
    expect(summary.errorCount).toBe(1);
    expect(summary.warningCount).toBe(2);
    expect(summary.tone).toBe("error");
    // Errors sort ahead of warnings.
    expect(summary.items[0]?.code).toBe("device_offline");
    expect(summary.items.map((item) => item.code)).toEqual([
      "device_offline",
      "color_exceeds_supply",
      "low_remain",
    ]);
  });

  it("falls back to store colorCapabilityMismatch when controller issue is absent", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    const summary = aggregateStatusIssues({
      document: doc,
      colorCapabilityMismatch: {
        documentMode: "bicolor_black_red",
        deviceMaxMode: "monochrome",
        deviceId: "p1",
        deviceName: "PT-P950NW",
      },
    });
    expect(summary.count).toBe(1);
    expect(summary.items[0]?.code).toBe("color_exceeds_supply");
    expect(summary.items[0]?.message).toBe("色彩超出当前耗材");
  });

  it("detects round corner dead-zone overflow, 58dia center-hole overlap, and spares inscribed hollow rings (S-09)", () => {
    const cdShape: LabelShape = { kind: "round", center_hole: { diameter_mm: 22 } };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      marginPreset: "none",
      labelShape: cdShape,
    });

    // Inscribed hollow ring (like F3 cd_dvd_label outer border) must NOT false-alarm on corner or center hole
    const outerRing = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 2,
      y_mm: 2,
      width_mm: 54,
      height_mm: 54,
      fill_pattern: "none",
      fill_color: "none",
      stroke_color: "#000000",
      stroke_width_mm: 0.4,
    });
    // Safe text along top arc (well inside R=29, outside hole R=11)
    const safeTopText = createUnifiedObject("text", doc, {
      x_mm: 21,
      y_mm: 7,
      width_mm: 16,
      height_mm: 6,
    });
    doc.objects.push(outerRing, safeTopText);
    expect(collectDocumentIssues(doc)).toHaveLength(0);

    // Text in top-left corner dead zone (inside 58x58 square, outside inscribed circle R=29)
    const cornerText = createUnifiedObject("text", doc, {
      x_mm: 2,
      y_mm: 2,
      width_mm: 12,
      height_mm: 6,
    });
    // Text overlapping 22mm center hole (center 29, 29, R=11 -> [18..40])
    const holeText = createUnifiedObject("text", doc, {
      x_mm: 24,
      y_mm: 26,
      width_mm: 10,
      height_mm: 6,
    });
    doc.objects.push(cornerText, holeText);

    const issues = collectDocumentIssues(doc);
    expect(issues.map((i) => i.code)).toEqual(["shape_outline_overflow", "center_hole_overflow"]);
    expect(issues[0]?.targetObjectId).toBe(cornerText.id);
    expect(issues[1]?.targetObjectId).toBe(holeText.id);

    // Live rectangular supply overrides saved document round shape -> zero shape warnings
    expect(collectDocumentIssues(doc, { labelShape: { kind: "rectangular" } })).toHaveLength(0);
  });

  it("detects oval, rounded_rectangle corner, keepout_zones (mask vs warn), laminate_zone, folds, multi_column, guide_regions, and cut_lines inset", () => {
    // 1. Oval overflow
    const ovalDoc = createDefaultUnifiedDocument({
      widthMm: 60,
      heightMm: 30,
      marginPreset: "none",
    });
    const ovalCornerObj = createUnifiedObject("text", ovalDoc, {
      x_mm: 1,
      y_mm: 1,
      width_mm: 8,
      height_mm: 5,
    });
    ovalDoc.objects.push(ovalCornerObj);
    expect(
      collectDocumentIssues(ovalDoc, { labelShape: { kind: "oval" } }).map((i) => i.code),
    ).toEqual(["shape_outline_overflow"]);

    // 2. Explicit rounded_rectangle corner overflow
    const rrDoc = createDefaultUnifiedDocument({ widthMm: 40, heightMm: 20, marginPreset: "none" });
    rrDoc.objects.push(
      createUnifiedObject("text", rrDoc, { x_mm: 0.2, y_mm: 0.2, width_mm: 6, height_mm: 4 }),
    );
    expect(
      collectDocumentIssues(rrDoc, {
        labelShape: { kind: "rounded_rectangle", corner_radius_mm: 4 },
      }).map((i) => i.code),
    ).toEqual(["shape_outline_overflow"]);

    // 3. Keepout zones (mask + warn) + fold crossing
    const complexDoc = createDefaultUnifiedDocument({
      widthMm: 60,
      heightMm: 24,
      marginPreset: "none",
    });
    const maskObj = createUnifiedObject("text", complexDoc, {
      x_mm: 3,
      y_mm: 9,
      width_mm: 6,
      height_mm: 6,
    });
    const warnObj = createUnifiedObject("text", complexDoc, {
      x_mm: 44,
      y_mm: 8,
      width_mm: 8,
      height_mm: 6,
    });
    const foldObj = createUnifiedObject("text", complexDoc, {
      x_mm: 24,
      y_mm: 8,
      width_mm: 12,
      height_mm: 6,
    });
    complexDoc.objects.push(maskObj, warnObj, foldObj);
    const complexShape: LabelShape = {
      kind: "hang_tag",
      keepout_zones: [
        { kind: "cutout", circle: { feed_mm: 6, cross_mm: 12, diameter_mm: 5 } },
        {
          kind: "rfid_inlay",
          rect: { feed_start_mm: 42, feed_end_mm: 56, cross_start_mm: 4, cross_end_mm: 20 },
        },
      ],
      folds: [{ position_axis: "feed", position_mm: 30, style: "perforation" }],
    };
    const complexIssues = collectDocumentIssues(complexDoc, { labelShape: complexShape });
    expect(complexIssues.map((i) => i.code)).toEqual([
      "keepout_mask_overflow",
      "keepout_warn_overlap",
      "fold_line_cross",
    ]);
    expect(complexIssues[0]?.targetObjectId).toBe(maskObj.id);
    expect(complexIssues[1]?.targetObjectId).toBe(warnObj.id);
    expect(complexIssues[2]?.targetObjectId).toBe(foldObj.id);

    // 4. Self-laminating: inside printable warns; outside_printable: true does NOT warn
    const lamDoc = createDefaultUnifiedDocument({
      widthMm: 60,
      heightMm: 24,
      marginPreset: "none",
    });
    lamDoc.objects.push(
      createUnifiedObject("text", lamDoc, { x_mm: 10, y_mm: 15, width_mm: 20, height_mm: 6 }),
    );
    expect(
      collectDocumentIssues(lamDoc, {
        labelShape: {
          kind: "self_laminating",
          laminate_zone: { region: { cross_start_mm: 12, cross_end_mm: 24 } },
        },
      }).map((i) => i.code),
    ).toEqual(["laminate_zone_overflow"]);
    expect(
      collectDocumentIssues(lamDoc, {
        labelShape: {
          kind: "self_laminating",
          laminate_zone: {
            region: { cross_start_mm: 24, cross_end_mm: 48 },
            outside_printable: true,
          },
        },
      }),
    ).toHaveLength(0);

    // 5. Multi-column inter-column gap overlap (uprightBitmap portrait mapping)
    const mcDoc = createDefaultUnifiedDocument({
      widthMm: 50,
      heightMm: 30,
      orientation: "portrait",
      marginPreset: "none",
    });
    mcDoc.objects.push(
      createUnifiedObject("text", mcDoc, { x_mm: 22, y_mm: 10, width_mm: 6, height_mm: 8 }),
    );
    expect(
      collectDocumentIssues(mcDoc, {
        labelShape: { kind: "rectangular", multi_column: { columns: 2, cross_gap_mm: 4 } },
        uprightBitmap: true,
      }).map((i) => i.code),
    ).toEqual(["multi_column_gap_overflow"]);

    // 6. Guide regions with no_print: true and legacy 透明覆膜区
    const regDoc = createDefaultUnifiedDocument({
      widthMm: 60,
      heightMm: 24,
      marginPreset: "none",
    });
    regDoc.guide_regions = [
      { x_mm: 0, y_mm: 12, width_mm: 60, height_mm: 12, name: "透明覆膜区", no_print: true },
    ];
    regDoc.objects.push(
      createUnifiedObject("text", regDoc, { x_mm: 10, y_mm: 14, width_mm: 20, height_mm: 6 }),
    );
    expect(collectDocumentIssues(regDoc).map((i) => i.code)).toEqual(["laminate_zone_overflow"]);

    // 7. Manual cut lines violating min_edge_inset_mm (S-15)
    const vcDoc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 25, marginPreset: "none" });
    vcDoc.canvas.cut_lines = [
      { id: "cut-1", shape: "rectangle", x_mm: 0.5, y_mm: 4, width_mm: 20, height_mm: 15 },
    ];
    const vcShape: LabelShape = {
      kind: "continuous",
      manual_cut_lines: { supported: true, shapes: ["rectangle"], min_edge_inset_mm: 2 },
    };
    const insetIssues = collectDocumentIssues(vcDoc, { labelShape: vcShape });
    expect(insetIssues.map((i) => i.code)).toEqual(["cut_line_edge_inset"]);
    expect(insetIssues[0]?.targetObjectId).toBe("cut-1");

    // 8. Manual cut line extending outside printable bounds warns even without safe inset (F6-1)
    vcDoc.canvas.cut_lines = [
      { id: "cut-out", shape: "rectangle", x_mm: -2, y_mm: 4, width_mm: 20, height_mm: 15 },
    ];
    const overflowIssues = collectDocumentIssues(vcDoc, { labelShape: vcShape });
    expect(overflowIssues.map((i) => i.code)).toEqual(["cut_line_overflow"]);
    expect(overflowIssues[0]?.targetObjectId).toBe("cut-out");
  });

  it("supports info severity with error > warning > info ordering and info-only pill tone", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });

    const infoOnly = aggregateStatusIssues({
      document: doc,
      externalIssues: [
        { code: "supply_manual_cut", severity: "info", message: "此耗材需剪刀裁切" },
        { code: "supply_mirror_transfer", severity: "info", message: "转印耗材需开启镜像" },
      ],
    });
    expect(infoOnly.count).toBe(2);
    expect(infoOnly.errorCount).toBe(0);
    expect(infoOnly.warningCount).toBe(0);
    expect(infoOnly.infoCount).toBe(2);
    expect(infoOnly.tone).toBe("info");
    expect(infoOnly.items.every((i) => i.severity === "info")).toBe(true);

    const mixed = aggregateStatusIssues({
      document: doc,
      deviceIssues: [
        { code: "supply_manual_cut", severity: "info", message: "此耗材需剪刀裁切" },
        { code: "low_remain", severity: "warning", message: "余量低" },
        { code: "offline", severity: "error", message: "设备离线" },
      ],
    });
    expect(mixed.errorCount).toBe(1);
    expect(mixed.warningCount).toBe(1);
    expect(mixed.infoCount).toBe(1);
    expect(mixed.tone).toBe("error");
    expect(mixed.items.map((i) => i.severity)).toEqual(["error", "warning", "info"]);
  });

  it("checks margin_overflow against unified contentBox safe area including hardware feed floor", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 25.91,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    // Placed at x=2 mm: inside raw 1 mm margin, but outside QL 2.963 mm hardware feed margin
    doc.objects.push(
      createUnifiedObject("text", doc, { x_mm: 2, y_mm: 5, width_mm: 12, height_mm: 6 }),
    );

    expect(collectDocumentIssues(doc).map((i) => i.code)).toEqual([]);

    const qlProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 306,
      min_length_dots: 150,
      max_length_dots: 11811,
      margin_dots: 35,
      min_margin_dots: 35,
      max_margin_dots: 1500,
      tape_width_mm: 29,
      cross_min_margin_mm: 1.524,
      media_shape: "continuous",
    };
    const qlCaps = {
      native: true,
      adapter: "brother_ql",
      model: "QL-820NWB",
      fields: { margin_mm: { supported: true, adjustable: true, min: 2.963, max: 127 } },
      modes: [qlProfile],
    };

    const issues = collectDocumentIssues(doc, { capabilities: qlCaps, profile: qlProfile });
    expect(issues.map((i) => i.code)).toEqual(["margin_overflow"]);
  });

  it("T4: enforces half-device-dot tolerance, two-level mutual exclusivity, auto-length exemption, merged printed range, and fixed-box truncation", () => {
    // 1. Half-device-dot tolerance at 360 DPI (25.4 / 720 ≈ 0.03528 mm)
    const doc360 = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44.87,
      heightMm: 10.58,
      dpi: 360,
    });
    doc360.canvas.margin_preset = "custom";
    doc360.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const withinHalfDot = createUnifiedObject("text", doc360, {
      x_mm: 2,
      y_mm: 0.975, // 0.025 mm past top margin (< 0.03528 mm)
      width_mm: 20,
      height_mm: 8.63, // bottom = 9.605 (0.025 mm past bottom margin 9.58 < 0.03528 mm)
    });
    doc360.objects.push(withinHalfDot);
    expect(collectDocumentIssues(doc360)).toHaveLength(0);

    // Pushing 0.06 mm past margin (> 0.03528 mm) triggers ONLY margin_overflow with concise copy
    withinHalfDot.y_mm = 0.94;
    const marginOnly = collectDocumentIssues(doc360);
    expect(marginOnly.map((i) => i.code)).toEqual(["margin_overflow"]);
    expect(marginOnly[0]?.message).toBe("对象超出可打印范围");

    // 2. Single object exceeding both paper and margin reports ONLY paper_overflow (mutually exclusive)
    withinHalfDot.x_mm = -0.2;
    const paperOnly = collectDocumentIssues(doc360);
    expect(paperOnly.map((i) => i.code)).toEqual(["paper_overflow"]);
    expect(paperOnly[0]?.message).toBe("对象超出标签范围");

    // 3. Auto-length mode only relaxes the trailing feed end; leading paper edge, leading margin,
    //    and device/media max length are still strictly checked.
    const autoLandscape = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 30,
      heightMm: 12,
      dpi: 360,
      orientation: "landscape",
      marginPreset: "small", // 2mm
    });
    autoLandscape.canvas.length_mode = "auto";
    autoLandscape.objects.push(
      createUnifiedObject("shape", autoLandscape, {
        x_mm: 2.5, // inside leading margin (2mm), extends past stored width 30mm (52.5mm)
        y_mm: 3, // inside cross axis Y [2, 10]
        width_mm: 50,
        height_mm: 6,
      }),
    );
    expect(collectDocumentIssues(autoLandscape)).toHaveLength(0);

    // Leading feed margin violation in landscape auto-length STILL reports margin_overflow!
    const autoShape = autoLandscape.objects[0];
    if (autoShape) autoShape.x_mm = 0.5;
    expect(collectDocumentIssues(autoLandscape).map((i) => i.code)).toEqual(["margin_overflow"]);

    // Negative feed start in landscape auto-length STILL reports paper_overflow!
    if (autoShape) autoShape.x_mm = -5;
    expect(collectDocumentIssues(autoLandscape).map((i) => i.code)).toEqual(["paper_overflow"]);

    // Cross-axis (Y) overflow in landscape auto-length STILL reports!
    if (autoShape) {
      autoShape.x_mm = 2.5;
      autoShape.y_mm = 0.5;
    }
    expect(collectDocumentIssues(autoLandscape).map((i) => i.code)).toEqual(["margin_overflow"]);

    // Auto-length portrait relaxes only trailing Y end; leading Y & cross-axis X still checked.
    const autoPortrait = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 12,
      heightMm: 30,
      dpi: 360,
      orientation: "portrait",
      marginPreset: "small",
    });
    autoPortrait.canvas.length_mode = "auto";
    autoPortrait.objects.push(
      createUnifiedObject("shape", autoPortrait, {
        x_mm: 3, // inside width axis X [2, 10]
        y_mm: 2.5, // inside top margin (2mm), extends past stored height 30mm
        width_mm: 6,
        height_mm: 50,
      }),
    );
    expect(collectDocumentIssues(autoPortrait)).toHaveLength(0);
    const portraitShape = autoPortrait.objects[0];
    if (portraitShape) portraitShape.y_mm = 0.5;
    expect(collectDocumentIssues(autoPortrait).map((i) => i.code)).toEqual(["margin_overflow"]);
    if (portraitShape) portraitShape.y_mm = -4;
    expect(collectDocumentIssues(autoPortrait).map((i) => i.code)).toEqual(["paper_overflow"]);

    // 4. Fixed-box truncated text inside safe area: 0 paper/margin overflow, 1 locatable text_truncated
    const clipDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 50,
      heightMm: 20,
      dpi: 300,
      marginPreset: "small",
    });
    const clippedText = createUnifiedObject("text", clipDoc, {
      x_mm: 5,
      y_mm: 5,
      width_mm: 10,
      height_mm: 6,
      font_size_mm: 5,
      text_box_mode: "clip",
      fix_frame_size: true,
      content: "这是一段明显超出固定文本框宽度的超长内容",
    });
    clipDoc.objects.push(clippedText);
    const clipIssues = collectDocumentIssues(clipDoc);
    expect(clipIssues.map((i) => i.code)).toEqual(["text_truncated"]);
    expect(clipIssues[0]?.message).toBe("文字超出文本框");
    expect(clipIssues[0]?.targetObjectId).toBe(clippedText.id);

    // 5. Auto-sized text uses merged content for current record (short = 0 issues, long = paper_overflow, never text_truncated)
    const mergeDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 45,
      heightMm: 12,
      dpi: 360,
    });
    mergeDoc.canvas.margin_preset = "custom";
    mergeDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const mergeText = createUnifiedObject("text", mergeDoc, {
      x_mm: 5,
      y_mm: 2,
      font_size_mm: 5,
      content: "标签{{列1}}",
    });
    mergeDoc.objects.push(mergeText);
    expect(
      collectDocumentIssues(mergeDoc, {
        dataContext: { row: { 列1: "1" }, sequence: mergeDoc.sequence, index: 0 },
      }),
    ).toHaveLength(0);
    const longRecordIssues = collectDocumentIssues(mergeDoc, {
      dataContext: {
        row: { 列1: "超级无敌特别长的型号规格说明文字" },
        sequence: mergeDoc.sequence,
        index: 0,
      },
    });
    expect(longRecordIssues.map((i) => i.code)).toEqual(["paper_overflow"]);
  });
});
