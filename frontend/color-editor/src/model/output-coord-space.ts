import type { ManualCutLineItem } from "./label-shape.ts";
import type { BoxGeometryMm, CanvasPointMm } from "./label-shape-geometry.ts";
import type { UnifiedDocument, UnifiedObject } from "./unified-schema.ts";

/**
 * Classifies whether a `guide_regions` entry represents a physical non-print / laminate
 * region of the real consumable (fixed in physical tape coordinates even when `mirror_output`
 * is enabled), rather than a user design layout region.
 */
export function classifyPhysicalGuideRegion(region: {
  readonly name?: string;
  readonly no_print?: boolean;
}): {
  readonly isLaminateRegion: boolean;
  readonly isPhysicalNonPrint: boolean;
} {
  const isLaminateRegion =
    region.name === "透明覆膜区" || Boolean(region.name?.includes("透明覆膜"));
  const isPhysicalNonPrint =
    region.no_print === true || region.name === "非打印绕线尾" || isLaminateRegion;
  return { isLaminateRegion, isPhysicalNonPrint };
}

/**
 * Spatial transformation applied to document content (objects, cut lines, table groups) to map
 * design-space coordinates into physical output coordinates while keeping physical media guides
 * and masks fixed to the real consumable.
 */
export type OutputCoordTransformKind = "none" | "flip_x" | "flip_y" | "rotate_180";

/** Maps a single point in mm from design space into output space. */
export function transformPointForOutputSpace(
  point: CanvasPointMm,
  canvasWidthMm: number,
  canvasHeightMm: number,
  kind: OutputCoordTransformKind,
): CanvasPointMm {
  switch (kind) {
    case "flip_x":
      return { xMm: canvasWidthMm - point.xMm, yMm: point.yMm };
    case "flip_y":
      return { xMm: point.xMm, yMm: canvasHeightMm - point.yMm };
    case "rotate_180":
      return { xMm: canvasWidthMm - point.xMm, yMm: canvasHeightMm - point.yMm };
    default:
      return point;
  }
}

/** Maps a rotated bounding box in mm from design space into output space. */
export function transformBoxForOutputSpace(
  box: BoxGeometryMm,
  canvasWidthMm: number,
  canvasHeightMm: number,
  kind: OutputCoordTransformKind,
): BoxGeometryMm {
  if (kind === "none") return box;
  const rot = Number(box.rotation_deg) || 0;
  if (kind === "flip_x") {
    return {
      x_mm: canvasWidthMm - box.x_mm - box.width_mm,
      y_mm: box.y_mm,
      width_mm: box.width_mm,
      height_mm: box.height_mm,
      rotation_deg: rot === 0 ? 0 : -rot,
    };
  }
  if (kind === "flip_y") {
    return {
      x_mm: box.x_mm,
      y_mm: canvasHeightMm - box.y_mm - box.height_mm,
      width_mm: box.width_mm,
      height_mm: box.height_mm,
      rotation_deg: rot === 0 ? 0 : -rot,
    };
  }
  return {
    x_mm: canvasWidthMm - box.x_mm - box.width_mm,
    y_mm: canvasHeightMm - box.y_mm - box.height_mm,
    width_mm: box.width_mm,
    height_mm: box.height_mm,
    rotation_deg: rot + 180,
  };
}

function transformObjectForOutputSpace(
  obj: UnifiedObject,
  canvasWidthMm: number,
  canvasHeightMm: number,
  kind: OutputCoordTransformKind,
): UnifiedObject {
  const nextBox = transformBoxForOutputSpace(obj, canvasWidthMm, canvasHeightMm, kind);
  const baseFlipX = Boolean(obj.flip_x);
  const baseFlipY = Boolean(obj.flip_y);
  const next: UnifiedObject = {
    ...obj,
    x_mm: nextBox.x_mm,
    y_mm: nextBox.y_mm,
    rotation_deg: nextBox.rotation_deg ?? 0,
    flip_x: kind === "flip_x" ? !baseFlipX : baseFlipX,
    flip_y: kind === "flip_y" ? !baseFlipY : baseFlipY,
  };
  if ((next.type === "text" || next.type === "datetime") && next.auto_fit_anchor) {
    const anchor = transformPointForOutputSpace(
      { xMm: next.auto_fit_anchor.x_mm, yMm: next.auto_fit_anchor.y_mm },
      canvasWidthMm,
      canvasHeightMm,
      kind,
    );
    next.auto_fit_anchor = { x_mm: anchor.xMm, y_mm: anchor.yMm };
  }
  return next;
}

function transformCutLineForOutputSpace(
  cut: ManualCutLineItem,
  canvasWidthMm: number,
  canvasHeightMm: number,
  kind: OutputCoordTransformKind,
): ManualCutLineItem {
  const nextBox = transformBoxForOutputSpace(
    {
      x_mm: cut.x_mm,
      y_mm: cut.y_mm,
      width_mm: cut.width_mm,
      height_mm: cut.height_mm,
      rotation_deg: cut.rotation_deg ?? 0,
    },
    canvasWidthMm,
    canvasHeightMm,
    kind,
  );
  return {
    ...cut,
    x_mm: nextBox.x_mm,
    y_mm: nextBox.y_mm,
    rotation_deg: nextBox.rotation_deg ?? 0,
  };
}

/**
 * Returns a lightweight document view whose user content (`objects`, `canvas.cut_lines`,
 * `table_groups`) is transformed into the physical output coordinate system (`flip_x`, `flip_y`,
 * or `rotate_180`) while physical media geometry (`canvas` dimensions, `label_shape`,
 * `guide_regions`, physical margins) remains fixed to the physical consumable.
 *
 * Single source of truth shared by final-output judgment (`unified-color-pipeline`,
 * `unified-mono-pipeline`) and status-bar media-zone checks (`unified-shape-issues`).
 */
export function transformDocumentForOutputSpace(
  doc: UnifiedDocument,
  kind: OutputCoordTransformKind,
): UnifiedDocument {
  if (kind === "none") return doc;
  const widthMm = doc.canvas.width_mm;
  const heightMm = doc.canvas.height_mm;
  return {
    ...doc,
    canvas: {
      ...doc.canvas,
      ...(doc.canvas.cut_lines
        ? {
            cut_lines: doc.canvas.cut_lines.map((cut) =>
              transformCutLineForOutputSpace(cut, widthMm, heightMm, kind),
            ),
          }
        : {}),
    },
    objects: doc.objects.map((obj) => transformObjectForOutputSpace(obj, widthMm, heightMm, kind)),
    table_groups: doc.table_groups.map((tbl) => {
      const box = transformBoxForOutputSpace(
        {
          x_mm: tbl.x_mm,
          y_mm: tbl.y_mm,
          width_mm: tbl.width_mm,
          height_mm: tbl.height_mm,
          rotation_deg: 0,
        },
        widthMm,
        heightMm,
        kind,
      );
      return { ...tbl, x_mm: box.x_mm, y_mm: box.y_mm };
    }),
  };
}
