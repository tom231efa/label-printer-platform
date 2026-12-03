import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  getRotatedObjectCornersMm,
  isPointInsideResolvedOutline,
  type LabelShape,
  resolveLabelShapeCanvasGeometry,
  sampleRotatedEllipsePerimeterMm,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  BUILTIN_LAYOUT_STYLES,
  extractMediaContext,
  styleMediaCompatibility,
} from "./layout-catalog.ts";
import { generateUnifiedLayoutDocument } from "./layout-engine.ts";
import { isDeviceProfileMatchedForStyle } from "./special-shape-geometry.ts";

function styleById(id: string) {
  const found = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!found) throw new Error(`missing style ${id}`);
  return found;
}

function makeBaseDoc(): UnifiedDocument {
  return createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 60,
    heightMm: 24,
    dpi: 360,
  });
}

function makeDeviceContext(params: {
  readonly adapter: string;
  readonly model: string;
  readonly profile: PrintModeProfile;
  readonly loadedMedia: Record<string, unknown>;
}): MarginContextLike {
  const capabilities = {
    adapter: params.adapter,
    model: params.model,
    native: true,
    loaded_media: params.loadedMedia,
    fields: {
      margin_mm: {
        supported: params.adapter !== "epson_labelworks",
        adjustable: params.profile.min_margin_dots !== params.profile.max_margin_dots,
      },
    },
    default_settings: {},
  } as unknown as PrintCapabilities;
  const labelShape =
    (params.profile as unknown as { label_shape?: LabelShape }).label_shape ?? null;
  return {
    adapter: params.adapter,
    capabilities,
    profile: params.profile,
    loadedMedia: params.loadedMedia,
    deviceLabelShape: labelShape,
  } as unknown as MarginContextLike;
}

function assertContentInsideOutline(doc: UnifiedDocument): void {
  const shape = doc.canvas.label_shape;
  expect(shape).toBeDefined();
  if (!shape) return;
  const geom = resolveLabelShapeCanvasGeometry(shape, {
    widthMm: doc.canvas.width_mm,
    heightMm: doc.canvas.height_mm,
    orientation: doc.canvas.orientation,
  });
  for (const obj of doc.objects) {
    const box = {
      x_mm: obj.x_mm,
      y_mm: obj.y_mm,
      width_mm: obj.width_mm,
      height_mm: obj.height_mm,
      rotation_deg: obj.rotation_deg,
    };
    const pts =
      obj.type === "shape" && obj.shape_kind === "ellipse"
        ? sampleRotatedEllipsePerimeterMm(box, 24)
        : getRotatedObjectCornersMm(box);
    const inside = pts.every((pt) => isPointInsideResolvedOutline(pt, geom.outline, 0.01));
    expect(inside, `${doc.canvas.type_id} obj ${obj.name} overflows outline`).toBe(true);
  }
}

describe("Epson 36 mm die-cut parity and backend center-hole classification", () => {
  it("matches offline fallback canvas dots and mm with live LW-Z900 TR=96/97 profiles", () => {
    const cases = [
      {
        name: "Epson TR=96 1in round",
        styleId: "round_label",
        offlineOpts: { roundPreset: "epson_25" as const },
        tr: 96,
        shape: "round" as const,
        kind: "die_cut_round",
        dotsW: 354,
        dotsH: 354,
        labelLenMm: 25.4,
      },
      {
        name: "Epson TR=97 1x1.5in oval",
        styleId: "oval_label",
        offlineOpts: {},
        tr: 97,
        shape: "oval" as const,
        kind: "die_cut_oval",
        dotsW: 538,
        dotsH: 354,
        labelLenMm: 38.1,
      },
    ];

    for (const c of cases) {
      const offline = generateUnifiedLayoutDocument(
        makeBaseDoc(),
        styleById(c.styleId),
        c.offlineOpts,
      );
      const marginContext = makeDeviceContext({
        adapter: "epson_labelworks",
        model: "LW-Z900",
        loadedMedia: { kind: c.kind, shape: c.shape, width_mm: 36, media_type: c.tr },
        profile: {
          id: "standard",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: c.dotsH,
          min_length_dots: c.dotsW,
          max_length_dots: c.dotsW,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 36,
          cross_min_margin_mm: (25.4 - (c.dotsH * 25.4) / 360) / 2,
          length_offset_mm: (c.labelLenMm - (c.dotsW * 25.4) / 360) / 2,
          label_width_mm: 25.4,
          label_length_mm: c.labelLenMm,
          media_shape: c.shape,
          label_shape: { kind: c.shape },
        } as unknown as PrintModeProfile,
      });
      const online = generateUnifiedLayoutDocument(makeBaseDoc(), styleById(c.styleId), {
        ...c.offlineOpts,
        context: marginContext,
      });

      expect(offline.document.canvas.dpi, `${c.name} dpi`).toBe(online.document.canvas.dpi);
      expect(offline.document.canvas.width_mm, `${c.name} width_mm`).toBeCloseTo(
        online.document.canvas.width_mm,
        2,
      );
      expect(offline.document.canvas.height_mm, `${c.name} height_mm`).toBeCloseTo(
        online.document.canvas.height_mm,
        2,
      );
      expect(Math.round((offline.document.canvas.width_mm * 360) / 25.4)).toBe(c.dotsW);
      expect(Math.round((offline.document.canvas.height_mm * 360) / 25.4)).toBe(c.dotsH);
      expect(Math.round((online.document.canvas.width_mm * 360) / 25.4)).toBe(c.dotsW);
      expect(Math.round((online.document.canvas.height_mm * 360) / 25.4)).toBe(c.dotsH);
      assertContentInsideOutline(offline.document);
      assertContentInsideOutline(online.document);
    }
  });

  it("uses backend center-hole fields instead of guessing from round width >= 50 mm", () => {
    // 60 mm solid round label WITHOUT center_hole metadata must NOT match cd_dvd_label.
    const solidContext = makeDeviceContext({
      adapter: "brother_tdrj",
      model: "TD-4550DNWB",
      loadedMedia: {
        kind: "die_cut_round",
        shape: "round",
        width_mm: 60,
        length_mm: 60,
        media_type: 0x0b,
      },
      profile: {
        id: "standard",
        head_dpi: 300,
        feed_dpi: 300,
        printable_height_points: 680,
        min_length_dots: 680,
        max_length_dots: 680,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        tape_width_mm: 60,
        label_width_mm: 60,
        label_length_mm: 60,
        media_shape: "round",
        label_shape: { kind: "round" },
      } as unknown as PrintModeProfile,
    });
    const solidMedia = extractMediaContext(solidContext);
    expect(solidMedia?.mediaKind).toBe("die_cut_round");
    expect(isDeviceProfileMatchedForStyle("cd_dvd_label", solidContext)).toBe(false);
    expect(isDeviceProfileMatchedForStyle("round_label", solidContext)).toBe(true);
    expect(styleMediaCompatibility(styleById("cd_dvd_label"), solidMedia).compatible).toBe(false);
    expect(styleMediaCompatibility(styleById("round_label"), solidMedia).compatible).toBe(true);

    // Round label WITH explicit backend center_hole field matches cd_dvd_label even below 50 mm.
    const holeContext = makeDeviceContext({
      adapter: "brother_ql",
      model: "QL-820NWB",
      loadedMedia: {
        kind: "die_cut_round",
        shape: "round",
        width_mm: 45,
        length_mm: 45,
        center_hole_no_print_mm: 15,
        media_type: 0x0b,
      },
      profile: {
        id: "standard",
        head_dpi: 300,
        feed_dpi: 300,
        printable_height_points: 480,
        min_length_dots: 480,
        max_length_dots: 480,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        tape_width_mm: 45,
        center_hole_no_print_mm: 15,
        media_shape: "round",
        label_shape: { kind: "round", center_hole: { diameter_mm: 15 } },
      } as unknown as PrintModeProfile,
    });
    const holeMedia = extractMediaContext(holeContext);
    expect(holeMedia?.mediaKind).toBe("cd_dvd");
    expect(isDeviceProfileMatchedForStyle("cd_dvd_label", holeContext)).toBe(true);
    expect(styleMediaCompatibility(styleById("cd_dvd_label"), holeMedia).compatible).toBe(true);
  });
});
