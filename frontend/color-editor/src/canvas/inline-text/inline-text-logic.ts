import {
  isEffectivelyVisible,
  UNIFIED_MAX_TEXT_CONTENT_LENGTH,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableCellRef,
  type UnifiedTextAlign,
} from "../../model/index.ts";
import { buildFontFamilyStack } from "../../shared-mono/editor-fonts.ts";
import { overlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import type { TapePreviewState } from "../../shared-mono/editor-tape-preview.ts";
import { isObjectInEditingScope } from "../guides/group-editing.ts";

export type UnifiedInlineTextTarget =
  | {
      readonly kind: "text";
      readonly objectId: string;
      readonly tableGroupId: string | null;
      readonly tableCell: UnifiedTableCellRef | null;
    }
  | {
      readonly kind: "table-cell-empty";
      readonly shapeId: string;
      readonly tableGroupId: string;
      readonly tableCell: UnifiedTableCellRef;
    };

export type UnifiedInlineTextResolution =
  | UnifiedInlineTextTarget
  | {
      readonly kind: "locked";
      readonly objectId: string;
      readonly reasonKey: "canvas.inlineText.editLocked";
    }
  | null;

export interface InlineEditorBoxInfo {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly rotation_deg: number;
  readonly font_family: string;
  readonly font_size_mm: number;
  readonly line_height: number;
  readonly bold: boolean;
  readonly italic: boolean;
  readonly align: UnifiedTextAlign;
  readonly wrap_text: boolean;
  readonly color: string;
  readonly invert_text: boolean;
  readonly background_fill: "transparent" | "solid";
  readonly background_color: string;
}

export interface InlineEditorGeometry {
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
  readonly fontSizePx: number;
  readonly rotationDeg: number;
}

export interface InlineEditorComputedStyle {
  readonly fontFamily: string;
  readonly backgroundColor: string;
  readonly color: string;
  readonly caretColor: string;
  readonly borderColor: string;
  readonly boxShadow: string;
  readonly isDarkSurface: boolean;
}

function sameTableCell(
  a: UnifiedTableCellRef | null | undefined,
  b: UnifiedTableCellRef | null | undefined,
): boolean {
  return Boolean(a && b && a.row === b.row && a.col === b.col);
}

/** Hit-tests a document point (mm) against a rotated unified object box. */
export function pointInUnifiedObject(
  point: { readonly x: number; readonly y: number },
  obj: Pick<UnifiedObject, "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg">,
): boolean {
  const cx = obj.x_mm + obj.width_mm / 2;
  const cy = obj.y_mm + obj.height_mm / 2;
  const angle = -(obj.rotation_deg * Math.PI) / 180;
  const dx = point.x - cx;
  const dy = point.y - cy;
  const lx = dx * Math.cos(angle) - dy * Math.sin(angle) + obj.width_mm / 2;
  const ly = dx * Math.sin(angle) + dy * Math.cos(angle) + obj.height_mm / 2;
  return lx >= 0 && ly >= 0 && lx <= obj.width_mm && ly <= obj.height_mm;
}

function resolveTableCellShape(
  doc: UnifiedDocument,
  cellShape: UnifiedObject,
): UnifiedInlineTextResolution {
  const tableGroupId = cellShape.table_group;
  const tableCell = cellShape.table_cell;
  if (!tableGroupId || !tableCell) return null;

  const table = doc.table_groups.find((entry) => entry.id === tableGroupId);
  const cellMeta = table?.cells.find(
    (entry) => entry.row === tableCell.row && entry.col === tableCell.col,
  );
  if (cellMeta?.kind && cellMeta.kind !== "text") {
    return null;
  }

  const hasNonTextCellObj = doc.objects.some(
    (o) =>
      isEffectivelyVisible(doc, o) &&
      o.table_group === tableGroupId &&
      sameTableCell(o.table_cell, tableCell) &&
      (o.type === "barcode" || o.type === "image" || o.type === "datetime"),
  );
  if (hasNonTextCellObj) return null;

  const existingText = doc.objects.find(
    (o) =>
      isEffectivelyVisible(doc, o) &&
      o.type === "text" &&
      o.table_group === tableGroupId &&
      sameTableCell(o.table_cell, tableCell),
  );
  if (existingText) {
    if (existingText.edit_locked) {
      return {
        kind: "locked",
        objectId: existingText.id,
        reasonKey: "canvas.inlineText.editLocked",
      };
    }
    return {
      kind: "text",
      objectId: existingText.id,
      tableGroupId,
      tableCell,
    };
  }

  if (cellShape.edit_locked) {
    return { kind: "locked", objectId: cellShape.id, reasonKey: "canvas.inlineText.editLocked" };
  }
  return {
    kind: "table-cell-empty",
    shapeId: cellShape.id,
    tableGroupId,
    tableCell,
  };
}

/** Resolves a double-clicked object ID to an editable inline text target. */
export function resolveUnifiedInlineTargetByObjectId(
  doc: UnifiedDocument,
  objectId: string,
): UnifiedInlineTextResolution {
  const obj = doc.objects.find((o) => o.id === objectId);
  if (!obj || !isEffectivelyVisible(doc, obj)) return null;

  if (obj.type === "text") {
    if (obj.edit_locked) {
      return { kind: "locked", objectId: obj.id, reasonKey: "canvas.inlineText.editLocked" };
    }
    return {
      kind: "text",
      objectId: obj.id,
      tableGroupId: obj.table_group ?? null,
      tableCell: obj.table_cell ?? null,
    };
  }

  if (obj.type === "shape" && obj.shape_kind === "rect" && obj.table_group && obj.table_cell) {
    return resolveTableCellShape(doc, obj);
  }

  return null;
}

/** Resolves a document point (mm) to an editable inline text target (text object or table cell). */
export function resolveUnifiedInlineTextTarget(
  doc: UnifiedDocument,
  point: { readonly x: number; readonly y: number },
  options?: { readonly editingGroupId?: string | null },
): UnifiedInlineTextResolution {
  if (!Number.isFinite(point.x) || !Number.isFinite(point.y)) return null;
  const editingGroupId = options?.editingGroupId ?? null;
  const reversed = [...doc.objects].reverse();

  const textHit = reversed.find(
    (o) =>
      o.type === "text" &&
      isEffectivelyVisible(doc, o) &&
      isObjectInEditingScope(doc, o, editingGroupId) &&
      pointInUnifiedObject(point, o),
  );
  if (textHit) {
    return resolveUnifiedInlineTargetByObjectId(doc, textHit.id);
  }

  const cellShape = reversed.find(
    (o) =>
      o.type === "shape" &&
      o.shape_kind === "rect" &&
      Boolean(o.table_group && o.table_cell) &&
      isEffectivelyVisible(doc, o) &&
      isObjectInEditingScope(doc, o, editingGroupId) &&
      pointInUnifiedObject(point, o),
  );
  if (cellShape) {
    return resolveTableCellShape(doc, cellShape);
  }

  return null;
}

/** Resolves the current selection to a single inline text target (for F2 / context menu). */
export function resolveUnifiedInlineTargetForSelection(
  doc: UnifiedDocument,
  selectedIds: readonly string[],
): UnifiedInlineTextResolution {
  if (selectedIds.length !== 1) return null;
  const id = selectedIds[0];
  if (!id) return null;
  const obj = doc.objects.find((o) => o.id === id);
  if (obj?.type !== "text") return null;
  return resolveUnifiedInlineTargetByObjectId(doc, id);
}

/** Reads the initial string content for an inline text target. */
export function getInlineTargetInitialText(
  doc: UnifiedDocument,
  target: UnifiedInlineTextTarget,
): string {
  if (target.kind === "text") {
    const obj = doc.objects.find((o) => o.id === target.objectId);
    return obj?.type === "text" ? obj.content : "";
  }
  return "";
}

/** Extracts bounding box and typography metadata needed to position & style the inline textarea. */
export function getInlineTargetBoxInfo(
  doc: UnifiedDocument,
  target: UnifiedInlineTextTarget,
): InlineEditorBoxInfo | null {
  if (target.kind === "text") {
    const obj = doc.objects.find((o) => o.id === target.objectId);
    if (obj?.type !== "text") return null;
    return {
      x_mm: obj.x_mm,
      y_mm: obj.y_mm,
      width_mm: obj.width_mm,
      height_mm: obj.height_mm,
      rotation_deg: obj.rotation_deg,
      font_family: obj.font_family,
      font_size_mm: obj.font_size_mm,
      line_height: obj.line_height,
      bold: obj.bold,
      italic: obj.italic,
      align: obj.align,
      wrap_text: obj.wrap_text,
      color: obj.color,
      invert_text: obj.invert_text,
      background_fill: obj.background_fill,
      background_color: obj.background_color,
    };
  }

  const shape = doc.objects.find((o) => o.id === target.shapeId);
  if (!shape) return null;
  const table = doc.table_groups.find((entry) => entry.id === target.tableGroupId);
  return {
    x_mm: shape.x_mm,
    y_mm: shape.y_mm,
    width_mm: shape.width_mm,
    height_mm: shape.height_mm,
    rotation_deg: shape.rotation_deg,
    font_family: "sans-serif",
    font_size_mm: table?.font_size_mm ?? 2.5,
    line_height: 1.15,
    bold: false,
    italic: false,
    align: "center",
    wrap_text: true,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
  };
}

/** Computes stage-container CSS coordinates for the inline `<textarea>` overlay. */
export function computeInlineEditorGeometry(
  box: Pick<
    InlineEditorBoxInfo,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "font_size_mm" | "rotation_deg"
  >,
  doc: Pick<UnifiedDocument, "canvas" | "mirror_output">,
  viewport: {
    readonly panX: number;
    readonly panY: number;
    readonly zoom: number;
    readonly pxPerMm: number;
  },
  options?: { readonly minWidthPx?: number; readonly minHeightPx?: number },
): InlineEditorGeometry {
  const minWidthPx = options?.minWidthPx ?? 48;
  const minHeightPx = options?.minHeightPx ?? 24;
  const factor = Math.max(0.1, viewport.pxPerMm * viewport.zoom);
  const visualLeftMm = doc.mirror_output
    ? doc.canvas.width_mm - (box.x_mm + box.width_mm)
    : box.x_mm;
  const cx = viewport.panX + (visualLeftMm + box.width_mm / 2) * factor;
  const cy = viewport.panY + (box.y_mm + box.height_mm / 2) * factor;
  const fontSizePx = Math.max(11, Math.round((box.font_size_mm || 3.5) * factor * 10) / 10);
  const padX = Math.max(8, Math.round(fontSizePx * 0.35));
  const padY = Math.max(4, Math.round(fontSizePx * 0.15));
  const width = Math.round(Math.max(minWidthPx, box.width_mm * factor) + padX);
  const height = Math.round(Math.max(minHeightPx, box.height_mm * factor) + padY);

  return {
    left: Math.round(cx - width / 2),
    top: Math.round(cy - height / 2),
    width,
    height,
    fontSizePx,
    rotationDeg: box.rotation_deg || 0,
  };
}

/** Computes typography & color styles for the inline `<textarea>` honoring color_mode and tape preview. */
export function computeInlineEditorStyle(
  box: Pick<
    InlineEditorBoxInfo,
    "font_family" | "color" | "invert_text" | "background_fill" | "background_color"
  >,
  colorMode: UnifiedColorMode,
  tapePreview: TapePreviewState | null,
): InlineEditorComputedStyle {
  const pal = overlayPalette(colorMode === "monochrome" ? tapePreview : null);
  const fontFamily = buildFontFamilyStack(box.font_family);

  if (colorMode === "monochrome") {
    const inverted = box.invert_text;
    const backgroundColor = inverted ? pal.inlineFg : pal.inlineBg;
    const color = inverted ? pal.inlineBg : pal.inlineFg;
    return {
      fontFamily,
      backgroundColor,
      color,
      caretColor: color,
      borderColor: pal.inlineBorder,
      boxShadow: pal.inlineShadow,
      isDarkSurface: Boolean(tapePreview?.darkSurface && !inverted),
    };
  }

  const backgroundColor = box.invert_text
    ? box.color || "#000000"
    : box.background_fill === "solid"
      ? box.background_color
      : "#FFFFFF";
  const color = box.invert_text ? "#FFFFFF" : box.color || "#000000";

  return {
    fontFamily,
    backgroundColor,
    color,
    caretColor: color,
    borderColor: pal.inlineBorder,
    boxShadow: pal.inlineShadow,
    isDarkSurface: box.invert_text,
  };
}

/** Normalizes line endings and validates text length before committing an inline edit. */
export function normalizeInlineTextValue(
  rawText: string,
):
  | { readonly ok: true; readonly value: string }
  | { readonly ok: false; readonly errorKey: "canvas.inlineText.tooLong" } {
  const normalized = rawText.replace(/\r\n?/g, "\n");
  if (normalized.length > UNIFIED_MAX_TEXT_CONTENT_LENGTH) {
    return { ok: false, errorKey: "canvas.inlineText.tooLong" };
  }
  return { ok: true, value: normalized };
}
