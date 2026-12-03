import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import {
  computeRotatedObjectBoundsMm,
  createUnifiedObject,
  evaluateDocumentBoundsIssues,
} from "../../store/index.ts";
import { aggregateStatusIssues, collectDocumentIssues } from "./index.ts";

describe("R3 bounds false alerts, arc text reason, and per-object issue deduplication", () => {
  it("uses exact rotated ellipse extent so a 10mm circle at x=1.2mm rotated 45deg has zero overflow in all 3 modes", () => {
    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 65,
        heightMm: 18,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      const circle = createUnifiedObject("shape", doc, {
        shape_kind: "ellipse",
        x_mm: 1.2,
        y_mm: 4,
        width_mm: 10,
        height_mm: 10,
        rotation_deg: 45,
        fill_pattern: "solid",
        fill_color: "#000000",
        stroke_color: "none",
        stroke_width_mm: 0,
      });
      doc.objects.push(circle);

      const bounds = computeRotatedObjectBoundsMm(circle);
      expect(bounds.left).toBeCloseTo(1.2, 4);
      expect(bounds.right).toBeCloseTo(11.2, 4);
      expect(bounds.top).toBeCloseTo(4, 4);
      expect(bounds.bottom).toBeCloseTo(14, 4);

      const ev = evaluateDocumentBoundsIssues(doc);
      expect(ev.paperOverflowIds.size).toBe(0);
      expect(ev.marginOverflowIds.size).toBe(0);
      expect(collectDocumentIssues(doc)).toHaveLength(0);
    }

    // Non-circular rotated ellipse (14x6 at 45deg): exact rx = ry = hypot(7*cos45, 3*sin45)
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 40,
      heightMm: 20,
      dpi: 300,
      marginPreset: "none",
      bleedMm: 0,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const ellipse = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 10,
      y_mm: 7,
      width_mm: 14,
      height_mm: 6,
      rotation_deg: 45,
    });
    const b = computeRotatedObjectBoundsMm(ellipse);
    const expectedRadius = Math.hypot(7 * Math.SQRT1_2, 3 * Math.SQRT1_2);
    expect(b.right - b.left).toBeCloseTo(expectedRadius * 2, 4);
    expect(b.bottom - b.top).toBeCloseTo(expectedRadius * 2, 4);
  });

  it("reports specific arc-length overflow reason rather than generic box truncation to status bar", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 65,
      heightMm: 24,
      dpi: 300,
      marginPreset: "none",
      bleedMm: 0,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const arcObj = createUnifiedObject("text", doc, {
      content: "这是一段超过弧线长度的测试文本内容",
      x_mm: 4,
      y_mm: 3,
      width_mm: 54,
      height_mm: 18,
      font_size_mm: 5,
      text_path: "arc",
      arc_radius_mm: 8,
      arc_degrees: 90,
      text_box_mode: "clip",
      fix_frame_size: true,
    });
    doc.objects.push(arcObj);

    const issues = collectDocumentIssues(doc);
    expect(issues).toHaveLength(1);
    expect(issues[0]?.code).toBe("arc_length_overflow");
    expect(issues[0]?.message).toBe("文字超出弧线，请调大半径或缩字");
    expect(issues[0]?.targetObjectId).toBe(arcObj.id);

    // Multiline arc text also reports its actual reason
    arcObj.content = "第一行\n第二行";
    const multiIssues = collectDocumentIssues(doc);
    expect(multiIssues).toHaveLength(1);
    expect(multiIssues[0]?.code).toBe("arc_multiline_unsupported");
    expect(multiIssues[0]?.message).toBe("弧形文字仅支持单行横排");
  });

  it("lists every truncated text object separately while still deduplicating same-object same-code alerts", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 80,
      heightMm: 30,
      dpi: 300,
      marginPreset: "small",
    });
    const t1 = createUnifiedObject("text", doc, {
      x_mm: 4,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
      font_size_mm: 5,
      text_box_mode: "clip",
      fix_frame_size: true,
      content: "第一段明显超框的固定文本框文字",
    });
    doc.objects.push(t1);
    const t2 = createUnifiedObject("text", doc, {
      x_mm: 24,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
      font_size_mm: 5,
      text_box_mode: "clip",
      fix_frame_size: true,
      content: "第二段明显超框的固定文本框文字",
    });
    doc.objects.push(t2);
    const t3 = createUnifiedObject("text", doc, {
      x_mm: 44,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
      font_size_mm: 5,
      text_box_mode: "clip",
      fix_frame_size: true,
      content: "第三段明显超框的固定文本框文字",
    });
    doc.objects.push(t3);

    const summary = aggregateStatusIssues({
      document: doc,
      externalIssues: [
        {
          code: "text_truncated",
          severity: "warning",
          message: "文字超出文本框",
          targetObjectId: t1.id,
        },
      ],
    });
    const truncItems = summary.items.filter((i) => i.code === "text_truncated");
    expect(truncItems).toHaveLength(3);
    expect(truncItems.map((i) => i.targetObjectId)).toEqual([t1.id, t2.id, t3.id]);
    expect(new Set(truncItems.map((i) => i.id)).size).toBe(3);
  });
});
