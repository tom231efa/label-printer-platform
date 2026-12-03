import { describe, expect, it } from "vitest";
import {
  createDefaultDocument,
  createDefaultUnifiedDocument,
  migrateV2ToV3,
  type UnifiedDocument,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { computeDocumentExportGeometry } from "../coordinates.ts";
import {
  buildSelectedObjectsUnifiedDocument,
  computeNextSequenceAfterPrint,
  computeUnifiedExportGeometry,
  extractUnifiedAssetReferences,
  filterSelectedTilePieces,
  formatUnifiedDeviceResolutionLabel,
  normalizeSelectedTiles,
  resolveUnifiedExportRenderContext,
  resolveUnifiedPrintPlan,
} from "./unified-geometry.ts";

function makeRect(
  id: string,
  x: number,
  y: number,
  w: number,
  h: number,
  rot = 0,
): UnifiedShapeObject {
  return {
    id,
    type: "shape",
    name: id,
    parent_id: null,
    x_mm: x,
    y_mm: y,
    width_mm: w,
    height_mm: h,
    rotation_deg: rot,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 0,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#000000",
    fill_pattern: "solid",
    stroke_color: "#000000",
    stroke_width_mm: 0.3,
    line_style: "solid",
    dash: [],
  };
}

function makeText(id: string, content: string): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 30,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content,
    font_family: "sans-serif",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "fixed_frame_wrap",
    wrap_text: true,
    fix_frame_size: true,
    keep_aspect: true,
    drag_box: null,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: {
      style: "none",
      stroke_color: "#FFFFFF",
      stroke_width_mm: 0,
      shadow_color: "#000000",
      shadow_opacity: 0.35,
      shadow_blur_mm: 0,
      shadow_offset_x_mm: 0,
      shadow_offset_y_mm: 0,
    },
  };
}

describe("unified-geometry", () => {
  it("computes monochrome geometry matching symmetric, asymmetric, and dots_per_mm DPI", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 24,
      dpi: 360,
    });

    const sym = computeUnifiedExportGeometry(doc);
    expect(sym.colorMode).toBe("monochrome");
    expect(sym.exportWidthPx).toBe(Math.round((50 * 360) / 25.4));
    expect(sym.exportHeightPx).toBe(Math.round((24 * 360) / 25.4));
    expect(sym.feedDpi).toBe(360);
    expect(sym.headDpi).toBe(360);

    const asym = computeUnifiedExportGeometry(doc, { feed_dpi: 720, head_dpi: 360 });
    expect(asym.exportWidthPx).toBe(Math.round((50 * 720) / 25.4));
    expect(asym.exportHeightPx).toBe(Math.round((24 * 360) / 25.4));

    const upright = computeUnifiedExportGeometry(doc, { dots_per_mm: 8 });
    expect(upright.exportWidthPx).toBe(400);
    expect(upright.exportHeightPx).toBe(192);
    expect(upright.dotsPerMm).toBe(8);
  });

  it("matches legacy computeDocumentExportGeometry bit-for-bit across bicolor and full_color rolls", () => {
    for (const widthMm of [9, 12, 19, 25, 50] as const) {
      for (const orientation of ["horizontal", "vertical"] as const) {
        const v2 = createDefaultDocument({
          colorMode: "full_color",
          widthMm,
          lengthMm: 70,
          orientation,
        });
        const v3 = migrateV2ToV3(v2);
        const legacy = computeDocumentExportGeometry(v2);
        const unified = computeUnifiedExportGeometry(v3);

        expect(unified.exportWidthPx).toBe(legacy.exportWidthPx);
        expect(unified.exportHeightPx).toBe(legacy.exportHeightPx);
        expect(unified.baseDpi).toBe(legacy.baseDpi);
        expect(unified.bleedMm).toEqual(legacy.bleedMm);
        expect(unified.offsetXpx).toBeCloseTo(legacy.offsetXpx, 9);
        expect(unified.offsetYpx).toBeCloseTo(legacy.offsetYpx, 9);
        expect(unified.rotateForPrint).toBe(legacy.rotateForPrint);
        expect(unified.wireWidthPx).toBe(legacy.wireWidthPx);
        expect(unified.wireHeightPx).toBe(legacy.wireHeightPx);
      }
    }

    for (const orientation of ["horizontal", "vertical"] as const) {
      const v2Bi = createDefaultDocument({
        colorMode: "bicolor_black_red",
        widthMm: 62,
        lengthMm: 95,
        orientation,
      });
      const v3Bi = migrateV2ToV3(v2Bi);
      const legacy = computeDocumentExportGeometry(v2Bi);
      const unified = computeUnifiedExportGeometry(v3Bi);
      expect(unified.exportWidthPx).toBe(legacy.exportWidthPx);
      expect(unified.exportHeightPx).toBe(legacy.exportHeightPx);
      expect(unified.baseDpi).toBe(300);
      expect(unified.offsetXpx).toBeCloseTo(legacy.offsetXpx, 9);
      expect(unified.offsetYpx).toBeCloseTo(legacy.offsetYpx, 9);
      expect(unified.rotateForPrint).toBe(legacy.rotateForPrint);
    }
  });

  it("omits bleed when includeBleed is false on narrow full_color rolls", () => {
    const v2 = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 25,
      lengthMm: 60,
      orientation: "horizontal",
    });
    const v3 = migrateV2ToV3(v2);
    const withBleed = computeUnifiedExportGeometry(v3, { includeBleed: true });
    const withoutBleed = computeUnifiedExportGeometry(v3, { includeBleed: false });

    expect(withBleed.bleedMm.top).toBeGreaterThan(0);
    expect(withoutBleed.bleedMm).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    expect(withoutBleed.exportHeightPx).toBeLessThan(withBleed.exportHeightPx);
    expect(withoutBleed.offsetYpx).toBe(0);
  });

  it("crops selected visible objects using rotated bounds and rejects empty selections", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 30,
      dpi: 360,
    });
    const a = makeRect("a", 10, 5, 20, 10, 0);
    const b = makeRect("b", 40, 10, 10, 10, 90);
    const hidden = { ...makeRect("c", 0, 0, 5, 5), visible: false };
    const populated: UnifiedDocument = { ...doc, objects: [a, b, hidden] };

    const cropped = buildSelectedObjectsUnifiedDocument(populated, ["a", "b", "c"]);
    expect(cropped.objects.map((o) => o.id)).toEqual(["a", "b"]);
    expect(cropped.canvas.width_mm).toBeCloseTo(40, 6);
    expect(cropped.canvas.height_mm).toBeCloseTo(15, 6);
    expect(cropped.canvas.margins_mm).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    expect(cropped.canvas.length_mode).toBe("fixed");
    expect(cropped.objects[0]?.x_mm).toBeCloseTo(0, 6);
    expect(cropped.objects[0]?.y_mm).toBeCloseTo(0, 6);

    expect(() => buildSelectedObjectsUnifiedDocument(populated, ["c"])).toThrow(
      "EXPORT_SELECTION_EMPTY",
    );
  });

  it("resolves device resolution context and labels accurately", () => {
    const profile = {
      feed_dpi: 720,
      head_dpi: 360,
      printable_height_points: 454,
      min_length_dots: 200,
      max_length_dots: 14000,
    };

    expect(formatUnifiedDeviceResolutionLabel(profile)).toBe("360×720 DPI");
    expect(formatUnifiedDeviceResolutionLabel({ feed_dpi: 360, head_dpi: 360 })).toBe("360 DPI");

    const fullCtx = resolveUnifiedExportRenderContext({
      useDeviceResolution: true,
      selectedOnly: false,
      profile,
    });
    expect(fullCtx.profile).toBe(profile);
    expect(fullCtx.resolutionOverride).toBeNull();

    const selCtx = resolveUnifiedExportRenderContext({
      useDeviceResolution: true,
      selectedOnly: true,
      profile,
    });
    expect(selCtx.profile).toBeNull();
    expect(selCtx.resolutionOverride).toEqual({ feed_dpi: 720, head_dpi: 360 });
  });

  it("normalizes and filters 1-based tile indices deterministically", () => {
    expect(normalizeSelectedTiles(4, null)).toEqual([1, 2, 3, 4]);
    expect(normalizeSelectedTiles(4, [3, 1, 3, 9, 0])).toEqual([1, 3]);

    const pieces = ["t1", "t2", "t3", "t4"];
    const filtered = filterSelectedTilePieces(pieces, [4, 2]);
    expect(filtered).toEqual([
      { piece: "t2", tileNumber: 2, totalTiles: 4 },
      { piece: "t4", tileNumber: 4, totalTiles: 4 },
    ]);
    expect(() => filterSelectedTilePieces(pieces, [])).toThrow("EXPORT_TILE_SELECTION_EMPTY");
  });

  it("extracts asset references across background, images, and table cells", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const withAssets: UnifiedDocument = {
      ...doc,
      background: {
        kind: "image",
        asset_id: "bg-1",
        fit: "cover",
        crop_rect: { x: 0, y: 0, w: 1, h: 1 },
        filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
        opacity: 1,
      },
      objects: [
        {
          id: "img-1",
          type: "image",
          name: "img",
          parent_id: null,
          x_mm: 1,
          y_mm: 1,
          width_mm: 10,
          height_mm: 10,
          rotation_deg: 0,
          flip_x: false,
          flip_y: false,
          opacity: 1,
          visible: true,
          locked: false,
          asset_id: "asset-z",
          natural_width: 32,
          natural_height: 32,
          fit: "cover",
          crop_rect: { x: 0, y: 0, w: 1, h: 1 },
          trim_shape: "rectangle",
          transparent_bg: false,
          filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
          bicolor_mode: "threshold",
        },
      ],
      table_groups: [
        {
          id: "tbl-1",
          rows: 1,
          columns: 1,
          x_mm: 0,
          y_mm: 0,
          width_mm: 10,
          height_mm: 10,
          line_width_mm: 0.2,
          line_style: "solid",
          font_size_mm: 4,
          padding_mm: 1,
          cells: [
            {
              row: 0,
              col: 0,
              rowspan: 1,
              colspan: 1,
              text: "",
              kind: "image",
              image: {
                asset_id: "asset-a",
                fit: "cover",
                flip_x: false,
                flip_y: false,
                transparent_bg: false,
                crop_rect: { x: 0, y: 0, w: 1, h: 1 },
              },
            },
          ],
        },
      ],
    };
    expect(extractUnifiedAssetReferences(withAssets)).toEqual(["asset-a", "asset-z", "bg-1"]);
  });

  it("builds print plan with copies_column and advances or resets sequence after print", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const seqDoc: UnifiedDocument = {
      ...doc,
      objects: [makeText("t1", "{{name}}-{{seq}}")],
      sequence: {
        ...doc.sequence,
        enabled: true,
        field: "seq",
        start: 1,
        step: 1,
        digits: 3,
        continue_offset: 5,
        reset_after_print: false,
      },
    };
    const dataView = {
      allRows: [
        {
          sourceIndex: 0,
          row: { name: "A", qty: "2" },
          values: ["A", "2"],
          marked: true,
          visible: true,
          hidden: false,
        },
        {
          sourceIndex: 1,
          row: { name: "B", qty: "3" },
          values: ["B", "3"],
          marked: false,
          visible: true,
          hidden: false,
        },
      ],
      visibleRows: [
        {
          sourceIndex: 0,
          row: { name: "A", qty: "2" },
          values: ["A", "2"],
          marked: true,
          visible: true,
          hidden: false,
        },
        {
          sourceIndex: 1,
          row: { name: "B", qty: "3" },
          values: ["B", "3"],
          marked: false,
          visible: true,
          hidden: false,
        },
      ],
      hiddenCount: 0,
      markedCount: 1,
      markedVisibleCount: 1,
      activeFilters: [],
      activeSorts: [],
    };

    const plan = resolveUnifiedPrintPlan(seqDoc, {
      dataView,
      rangeOptions: { range_mode: "all", copies_column: "qty" },
    });
    expect(plan.usesCopiesColumn).toBe(true);
    expect(plan.uniqueEntries).toHaveLength(2);
    expect(plan.sourceSlots).toHaveLength(5);

    const advanced = computeNextSequenceAfterPrint(seqDoc.sequence, plan);
    expect(advanced?.continue_offset).toBe(7);

    const resetPlan = { ...plan, resetAfterPrint: true };
    const resetSeq = computeNextSequenceAfterPrint(
      { ...seqDoc.sequence, reset_after_print: true },
      resetPlan,
    );
    // Matches web/editor-output-range.js: resetAfterPrint preserves original sequence without advancing
    expect(resetSeq?.continue_offset).toBe(5);
  });
});
