import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  createDefaultCropRect,
  createDefaultDateTimeOffset,
  MONO_BLACK,
  mapColorForMode,
  UNIFIED_MAX_OBJECT_COUNT,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedLineStyle,
  type UnifiedTableBorderSpec,
  type UnifiedTableBorderStyle,
  type UnifiedTableBorders,
  type UnifiedTableCell,
  type UnifiedTableCellBarcode,
  type UnifiedTableCellDateTime,
  type UnifiedTableCellImage,
  type UnifiedTableCellKind,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  defaultTableSpec,
  mergeCells,
  splitTableCells,
  tableCells,
} from "../../shared-mono/editor-layouts.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import {
  applyBorderPreset,
  computeTableDimensionsForGridChange,
  type MonoTableBorderRegion,
  type MonoTableGroup,
  matchingBorderPresetId,
  resolveTableBorders,
  setTableBorderRegion,
} from "../../shared-mono/editor-table-borders.ts";
import {
  defaultCellBarcode,
  defaultCellDateTime,
  type MonoTableCell,
  validateTableCellContent,
} from "../../shared-mono/editor-table-cell-content.ts";
import type { UnifiedEditorStoreApi, UnifiedMutationResult } from "../../store/index.ts";
import { DEFAULT_LAYOUT_BARCODE_TYPES, projectUnifiedToMonoSeed } from "./layout-engine.ts";
import type { LayoutBarcodeTypeOption } from "./layout-types.ts";

export interface TableWizardUploadResult {
  readonly assetId?: string | null;
  readonly inlineSource?: string | null;
}

export interface TableWizardDialogProps {
  readonly open: boolean;
  readonly store: UnifiedEditorStoreApi;
  /** `"auto"` edits `tableId` or selected table if present, else creates a new table. */
  readonly mode?: "auto" | "create" | "edit";
  readonly tableId?: string | null;
  readonly barcodeTypes?: readonly LayoutBarcodeTypeOption[];
  readonly adapter?: string;
  readonly marginContext?: MarginContextLike | null;
  /** Active display length unit (`mm` or `in`); defaults to persisted user preference. */
  readonly unit?: "mm" | "in";
  readonly dataFields?: readonly string[];
  readonly previewRow?: Readonly<Record<string, unknown>>;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onUploadImage?: (file: File) => Promise<TableWizardUploadResult>;
  readonly onClose: () => void;
  readonly onApplied?: (table: UnifiedTableGroup) => void;
  readonly onNotify?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export interface TableDraft {
  readonly existingId: string | null;
  readonly name: string;
  readonly rows: number;
  readonly columns: number;
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly font_size_mm: number;
  readonly line_width_mm: number;
  readonly line_style: UnifiedLineStyle;
  readonly line_color: string;
  readonly padding_mm: number;
  readonly borders: Record<MonoTableBorderRegion, UnifiedTableBorderSpec>;
  readonly lock_table_size: boolean;
  readonly lock_cell_size: boolean;
  readonly cells: UnifiedTableCell[];
}

const IMAGE_DATA_URL_RE = /^data:image\/(png|jpeg|webp);base64,/;

export function cellKeyOf(cell: Pick<UnifiedTableCellRef, "row" | "col">): string {
  return `${String(cell.row)}:${String(cell.col)}`;
}

function cloneCell(cell: UnifiedTableCell): UnifiedTableCell {
  return JSON.parse(JSON.stringify(cell)) as UnifiedTableCell;
}

function cloneDraft(draft: TableDraft): TableDraft {
  return JSON.parse(JSON.stringify(draft)) as TableDraft;
}

function normalizeColorForMode(color: string | undefined, mode: UnifiedColorMode): string {
  if (mode === "monochrome") return MONO_BLACK;
  return mapColorForMode(color || MONO_BLACK, mode);
}

function toMonoCell(cell: UnifiedTableCell): MonoTableCell {
  const out: MonoTableCell = {
    row: cell.row,
    col: cell.col,
    rowspan: cell.rowspan,
    colspan: cell.colspan,
    text: cell.text,
    kind: cell.kind ?? "text",
  };
  if (cell.kind === "barcode" && cell.barcode) {
    out.barcode = {
      symbology: cell.barcode.symbology,
      scale: cell.barcode.scale ?? 2,
      bar_height: cell.barcode.bar_height ?? 60,
      height: cell.barcode.bar_height ?? 60,
      include_text: Boolean(cell.barcode.include_text),
      size_mode: cell.barcode.size_mode ?? "px",
      ...(cell.barcode.narrow_bar_mm !== undefined
        ? { narrow_bar_mm: cell.barcode.narrow_bar_mm }
        : {}),
      ...(cell.barcode.bar_height_mm !== undefined
        ? { bar_height_mm: cell.barcode.bar_height_mm }
        : {}),
    };
  }
  if (cell.kind === "image" && cell.image) {
    out.image = {
      source: cell.image.inline_source ?? "",
      fit: cell.image.fit,
      mirror_x: cell.image.flip_x,
      mirror_y: cell.image.flip_y,
      transparent_bg: cell.image.transparent_bg,
      crop: {
        x: cell.image.crop_rect.x,
        y: cell.image.crop_rect.y,
        width: cell.image.crop_rect.w,
        height: cell.image.crop_rect.h,
      },
    };
    (out as unknown as Record<string, unknown>).__unifiedImage = JSON.parse(
      JSON.stringify(cell.image),
    );
  }
  if (cell.kind === "datetime" && cell.datetime) {
    out.datetime = JSON.parse(JSON.stringify(cell.datetime));
  }
  return out;
}

function fromMonoCell(mono: MonoTableCell): UnifiedTableCell {
  const kind: UnifiedTableCellKind =
    mono.kind === "barcode" || mono.kind === "image" || mono.kind === "datetime"
      ? mono.kind
      : "text";
  const out: UnifiedTableCell = {
    row: mono.row,
    col: mono.col,
    rowspan: mono.rowspan,
    colspan: mono.colspan,
    text: typeof mono.text === "string" ? mono.text : "",
    kind,
  };
  if (kind === "barcode" && mono.barcode) {
    const b = mono.barcode;
    out.barcode = {
      symbology: b.symbology || "CODE_128",
      size_mode: b.size_mode === "mm" ? "mm" : "px",
      scale: Number.isInteger(b.scale) ? b.scale : 2,
      bar_height: Number.isInteger(b.bar_height ?? b.height)
        ? (b.bar_height ?? b.height ?? 60)
        : 60,
      include_text: Boolean(b.include_text),
      options: {},
      ...(typeof b.narrow_bar_mm === "number" ? { narrow_bar_mm: b.narrow_bar_mm } : {}),
      ...(typeof b.bar_height_mm === "number" ? { bar_height_mm: b.bar_height_mm } : {}),
    };
  } else if (kind === "image") {
    const stashed = (mono as unknown as Record<string, unknown>).__unifiedImage as
      | UnifiedTableCellImage
      | undefined;
    if (stashed) {
      out.image = JSON.parse(JSON.stringify(stashed)) as UnifiedTableCellImage;
    } else if (mono.image) {
      out.image = {
        asset_id: null,
        inline_source:
          typeof mono.image.source === "string" && mono.image.source ? mono.image.source : null,
        inline_original:
          typeof mono.image.source_original === "string" && mono.image.source_original
            ? mono.image.source_original
            : null,
        fit: mono.image.fit ?? "contain",
        flip_x: Boolean(mono.image.mirror_x),
        flip_y: Boolean(mono.image.mirror_y),
        transparent_bg: Boolean(mono.image.transparent_bg),
        crop_rect: mono.image.crop
          ? {
              x: mono.image.crop.x,
              y: mono.image.crop.y,
              w: mono.image.crop.width,
              h: mono.image.crop.height,
            }
          : createDefaultCropRect(),
      };
    }
  } else if (kind === "datetime" && mono.datetime) {
    out.datetime = JSON.parse(JSON.stringify(mono.datetime)) as UnifiedTableCellDateTime;
  }
  return out;
}

function toMonoTable(draft: TableDraft): MonoTableGroup {
  return {
    id: draft.existingId ?? "draft_table",
    rows: draft.rows,
    columns: draft.columns,
    x_mm: draft.x_mm,
    y_mm: draft.y_mm,
    width_mm: draft.width_mm,
    height_mm: draft.height_mm,
    font_size_mm: draft.font_size_mm,
    line_width_mm: draft.line_width_mm,
    line_style: draft.line_style === "double" ? "solid" : draft.line_style,
    padding_mm: draft.padding_mm,
    borders: {
      outer: { style: draft.borders.outer.style, width_mm: draft.borders.outer.width_mm },
      inner_h: { style: draft.borders.inner_h.style, width_mm: draft.borders.inner_h.width_mm },
      inner_v: { style: draft.borders.inner_v.style, width_mm: draft.borders.inner_v.width_mm },
    },
    lock_table_size: draft.lock_table_size,
    lock_cell_size: draft.lock_cell_size,
    cells: draft.cells.map(toMonoCell),
  };
}

function normalizeResolvedBorders(
  source: Pick<UnifiedTableGroup, "line_width_mm" | "line_style" | "line_color" | "borders">,
  mode: UnifiedColorMode,
): Record<MonoTableBorderRegion, UnifiedTableBorderSpec> {
  const monoResolved = resolveTableBorders(source as unknown as MonoTableGroup);
  const fallbackColor = normalizeColorForMode(source.line_color, mode);
  const build = (region: MonoTableBorderRegion): UnifiedTableBorderSpec => ({
    style: monoResolved[region].style as UnifiedTableBorderStyle,
    width_mm: monoResolved[region].width_mm,
    color: normalizeColorForMode(source.borders?.[region]?.color ?? fallbackColor, mode),
  });
  return {
    outer: build("outer"),
    inner_h: build("inner_h"),
    inner_v: build("inner_v"),
  };
}

/** Creates a new `TableDraft` seeded via `shared-mono/editor-layouts.ts::defaultTableSpec`. */
export function createNewTableDraft(
  doc: UnifiedDocument,
  options: {
    readonly rows?: number;
    readonly columns?: number;
    readonly context?: MarginContextLike | null;
  } = {},
): TableDraft {
  const seedDoc = projectUnifiedToMonoSeed(doc);
  const spec = defaultTableSpec(seedDoc, {
    rows: options.rows ?? 3,
    columns: options.columns ?? 3,
    line_width_mm: 0.2,
    line_style: "solid",
    context: options.context ?? null,
  });
  const baseColor = normalizeColorForMode(MONO_BLACK, doc.color_mode);
  const lineWidthMm = spec.line_width_mm ?? 0.2;
  return {
    existingId: null,
    name: `表格 ${String(doc.table_groups.length + 1)}`,
    rows: spec.rows,
    columns: spec.columns,
    x_mm: Number(spec.x_mm.toFixed(2)),
    y_mm: Number(spec.y_mm.toFixed(2)),
    width_mm: Number(spec.width_mm.toFixed(2)),
    height_mm: Number(spec.height_mm.toFixed(2)),
    font_size_mm: spec.font_size_mm ?? 2.5,
    line_width_mm: lineWidthMm,
    line_style: (spec.line_style ?? "solid") as UnifiedLineStyle,
    line_color: baseColor,
    padding_mm: spec.padding_mm ?? 0.5,
    borders: {
      outer: { style: "solid", width_mm: lineWidthMm, color: baseColor },
      inner_h: { style: "solid", width_mm: lineWidthMm, color: baseColor },
      inner_v: { style: "solid", width_mm: lineWidthMm, color: baseColor },
    },
    lock_table_size: false,
    lock_cell_size: false,
    cells: spec.cells.map(fromMonoCell),
  };
}

/** Creates an editable `TableDraft` from an existing v3 `UnifiedTableGroup`. */
export function createEditTableDraft(doc: UnifiedDocument, table: UnifiedTableGroup): TableDraft {
  const lineColor = normalizeColorForMode(table.line_color, doc.color_mode);
  return {
    existingId: table.id,
    name: table.name ?? `表格 ${String(doc.table_groups.indexOf(table) + 1)}`,
    rows: table.rows,
    columns: table.columns,
    x_mm: Number(table.x_mm.toFixed(2)),
    y_mm: Number(table.y_mm.toFixed(2)),
    width_mm: Number(table.width_mm.toFixed(2)),
    height_mm: Number(table.height_mm.toFixed(2)),
    font_size_mm: table.font_size_mm,
    line_width_mm: table.line_width_mm,
    line_style: table.line_style,
    line_color: lineColor,
    padding_mm: table.padding_mm,
    borders: normalizeResolvedBorders(table, doc.color_mode),
    lock_table_size: Boolean(table.lock_table_size),
    lock_cell_size: Boolean(table.lock_cell_size),
    cells: table.cells.map(cloneCell),
  };
}

/** Resizes grid rows/cols reusing `computeTableDimensionsForGridChange` and `tableCells`. */
export function resizeTableDraftGrid(
  draft: TableDraft,
  nextRows: number,
  nextCols: number,
): TableDraft {
  if (
    !Number.isInteger(nextRows) ||
    !Number.isInteger(nextCols) ||
    nextRows < 1 ||
    nextRows > 20 ||
    nextCols < 1 ||
    nextCols > 20 ||
    nextRows * nextCols > 100
  ) {
    throw new Error(t("uTableWiz.err.gridRange"));
  }
  if (nextRows === draft.rows && nextCols === draft.columns) return draft;
  const mono = toMonoTable(draft);
  const nextDims = computeTableDimensionsForGridChange(mono, nextRows, nextCols);
  const nextMonoCells = tableCells(nextRows, nextCols, mono.cells);
  return {
    ...cloneDraft(draft),
    rows: nextRows,
    columns: nextCols,
    width_mm: Number(nextDims.width_mm.toFixed(2)),
    height_mm: Number(nextDims.height_mm.toFixed(2)),
    cells: nextMonoCells.map(fromMonoCell),
  };
}

/** Merges selected cells by delegating to `web/editor-layouts.js::mergeCells` with a `Set<string>`. */
export function mergeTableDraftCells(
  draft: TableDraft,
  selectedKeys: ReadonlySet<string>,
): { readonly draft: TableDraft; readonly mergedCell: UnifiedTableCell } {
  const mono = toMonoTable(draft);
  const mergedMono = mergeCells(mono, new Set(selectedKeys));
  const next: TableDraft = {
    ...cloneDraft(draft),
    cells: mono.cells.map(fromMonoCell),
  };
  return { draft: next, mergedCell: fromMonoCell(mergedMono) };
}

/** Splits selected cells by delegating to `web/editor-layouts.js::splitTableCells` with a `Set<string>`. */
export function splitTableDraftCells(
  draft: TableDraft,
  selectedKeys: ReadonlySet<string>,
): TableDraft {
  const mono = toMonoTable(draft);
  splitTableCells(mono, new Set(selectedKeys));
  return {
    ...cloneDraft(draft),
    cells: mono.cells.map(fromMonoCell),
  };
}

/** Applies one of the 6 border presets via `shared-mono/editor-table-borders.ts::applyBorderPreset`. */
export function applyTableDraftBorderPreset(
  draft: TableDraft,
  presetId: string,
  mode: UnifiedColorMode,
): TableDraft {
  const mono = toMonoTable(draft);
  applyBorderPreset(mono, presetId);
  const color = normalizeColorForMode(draft.line_color, mode);
  const nextBorders = resolveTableBorders(mono);
  return {
    ...cloneDraft(draft),
    line_width_mm: mono.line_width_mm ?? draft.line_width_mm,
    line_style: (mono.line_style ?? draft.line_style) as UnifiedLineStyle,
    borders: {
      outer: {
        style: nextBorders.outer.style as UnifiedTableBorderStyle,
        width_mm: nextBorders.outer.width_mm,
        color: normalizeColorForMode(draft.borders.outer.color ?? color, mode),
      },
      inner_h: {
        style: nextBorders.inner_h.style as UnifiedTableBorderStyle,
        width_mm: nextBorders.inner_h.width_mm,
        color: normalizeColorForMode(draft.borders.inner_h.color ?? color, mode),
      },
      inner_v: {
        style: nextBorders.inner_v.style as UnifiedTableBorderStyle,
        width_mm: nextBorders.inner_v.width_mm,
        color: normalizeColorForMode(draft.borders.inner_v.color ?? color, mode),
      },
    },
  };
}

/** Updates one border region via `shared-mono/editor-table-borders.ts::setTableBorderRegion`. */
export function updateTableDraftBorderRegion(
  draft: TableDraft,
  region: MonoTableBorderRegion,
  patch: Partial<UnifiedTableBorderSpec>,
  mode: UnifiedColorMode,
): TableDraft {
  const mono = toMonoTable(draft);
  if (patch.style !== undefined || patch.width_mm !== undefined) {
    setTableBorderRegion(mono, region, {
      ...(patch.style !== undefined ? { style: patch.style } : {}),
      ...(patch.width_mm !== undefined ? { width_mm: patch.width_mm } : {}),
    });
  }
  const resolved = resolveTableBorders(mono);
  const next = cloneDraft(draft);
  const nextBorders = {
    ...next.borders,
    [region]: {
      style: resolved[region].style as UnifiedTableBorderStyle,
      width_mm: resolved[region].width_mm,
      color: normalizeColorForMode(
        patch.color ?? next.borders[region].color ?? next.line_color,
        mode,
      ),
    },
  };
  return {
    ...next,
    line_width_mm: mono.line_width_mm ?? next.line_width_mm,
    line_style: (mono.line_style ?? next.line_style) as UnifiedLineStyle,
    borders: nextBorders,
  };
}

/** Updates overall line color across all 3 border regions. */
export function updateTableDraftLineColor(
  draft: TableDraft,
  hexColor: string,
  mode: UnifiedColorMode,
): TableDraft {
  const safe = normalizeColorForMode(hexColor, mode);
  const next = cloneDraft(draft);
  return {
    ...next,
    line_color: safe,
    borders: {
      outer: { ...next.borders.outer, color: safe },
      inner_h: { ...next.borders.inner_h, color: safe },
      inner_v: { ...next.borders.inner_v, color: safe },
    },
  };
}

export function getActiveTableBorderPresetId(draft: TableDraft): string | null {
  return matchingBorderPresetId({
    outer: { style: draft.borders.outer.style, width_mm: draft.borders.outer.width_mm },
    inner_h: { style: draft.borders.inner_h.style, width_mm: draft.borders.inner_h.width_mm },
    inner_v: { style: draft.borders.inner_v.style, width_mm: draft.borders.inner_v.width_mm },
  });
}

export function createDefaultCellPayloadForKind(
  cell: UnifiedTableCell,
  nextKind: UnifiedTableCellKind,
  barcodeTypes: readonly LayoutBarcodeTypeOption[] = DEFAULT_LAYOUT_BARCODE_TYPES,
  now = new Date(),
): UnifiedTableCell {
  const base: UnifiedTableCell = {
    row: cell.row,
    col: cell.col,
    rowspan: cell.rowspan,
    colspan: cell.colspan,
    text: cell.text,
    kind: nextKind,
  };
  if (nextKind === "barcode") {
    const sym = barcodeTypes[0]?.id || "CODE_128";
    const defBc = defaultCellBarcode(sym);
    const prev = cell.barcode;
    base.barcode = {
      symbology: prev?.symbology || defBc.symbology,
      size_mode: prev?.size_mode ?? "px",
      scale: prev?.scale ?? defBc.scale,
      bar_height: prev?.bar_height ?? defBc.bar_height,
      include_text: Boolean(prev?.include_text),
      options: prev?.options ? { ...prev.options } : {},
      ...(prev?.narrow_bar_mm !== undefined ? { narrow_bar_mm: prev.narrow_bar_mm } : {}),
      ...(prev?.bar_height_mm !== undefined ? { bar_height_mm: prev.bar_height_mm } : {}),
    };
    if (!base.text) base.text = "12345678";
  } else if (nextKind === "image") {
    base.image = cell.image
      ? (JSON.parse(JSON.stringify(cell.image)) as UnifiedTableCellImage)
      : {
          asset_id: null,
          inline_source: null,
          inline_original: null,
          fit: "contain",
          flip_x: false,
          flip_y: false,
          transparent_bg: false,
          crop_rect: createDefaultCropRect(),
        };
    base.text = "";
  } else if (nextKind === "datetime") {
    const defDt = defaultCellDateTime(now);
    base.datetime = cell.datetime
      ? (JSON.parse(JSON.stringify(cell.datetime)) as UnifiedTableCellDateTime)
      : {
          dt_format: defDt.dt_format ?? "YYYY-MM-DD",
          dt_update_mode: defDt.dt_update_mode ?? "at_print",
          dt_fixed_value: defDt.dt_fixed_value ?? "",
          dt_half_width: defDt.dt_half_width !== false,
          dt_offset: { ...createDefaultDateTimeOffset(), ...(defDt.dt_offset ?? {}) },
          dt_offset_field: defDt.dt_offset_field ?? "",
          dt_offset_field_unit: defDt.dt_offset_field_unit ?? "days",
          dt_offset_field_sign: defDt.dt_offset_field_sign ?? 1,
        };
    base.text = "";
  }
  return base;
}

export function estimateTableObjectCount(draft: TableDraft): number {
  let count = 0;
  for (const cell of draft.cells) {
    count += 1; // border rect
    if (
      cell.kind === "barcode" ||
      cell.kind === "image" ||
      cell.kind === "datetime" ||
      cell.text.length > 0
    ) {
      count += 1;
    }
  }
  return count;
}

export function validateTableDraft(draft: TableDraft, doc: UnifiedDocument): void {
  if (
    !Number.isInteger(draft.rows) ||
    !Number.isInteger(draft.columns) ||
    draft.rows < 1 ||
    draft.rows > 20 ||
    draft.columns < 1 ||
    draft.columns > 20 ||
    draft.rows * draft.columns > 100
  ) {
    throw new Error(t("uTableWiz.err.gridRange"));
  }
  if (
    !Number.isFinite(draft.width_mm) ||
    draft.width_mm < 1 ||
    draft.width_mm > 1000 ||
    !Number.isFinite(draft.height_mm) ||
    draft.height_mm < 1 ||
    draft.height_mm > 1000 ||
    !Number.isFinite(draft.font_size_mm) ||
    draft.font_size_mm < 0.5 ||
    draft.font_size_mm > 200 ||
    !Number.isFinite(draft.padding_mm) ||
    draft.padding_mm < 0 ||
    draft.padding_mm > 50
  ) {
    throw new Error(t("uTableWiz.err.sizeRange"));
  }

  for (const cell of draft.cells) {
    if (cell.kind === "image") {
      const img = cell.image;
      const hasAsset = typeof img?.asset_id === "string" && img.asset_id.length > 0;
      const hasInline =
        typeof img?.inline_source === "string" && IMAGE_DATA_URL_RE.test(img.inline_source);
      if (!hasAsset && !hasInline) {
        throw new Error(t("uTableWiz.err.imageRequired"));
      }
    } else if (cell.kind === "barcode" || cell.kind === "datetime") {
      validateTableCellContent(toMonoCell(cell));
    }
  }

  const otherObjectsCount = draft.existingId
    ? doc.objects.filter((o) => o.table_group !== draft.existingId).length
    : doc.objects.length;
  if (otherObjectsCount + estimateTableObjectCount(draft) > UNIFIED_MAX_OBJECT_COUNT) {
    throw new Error(t("uTableWiz.err.objectLimit"));
  }
}

function failTableTx(store: UnifiedEditorStoreApi, res: UnifiedMutationResult<unknown>): never {
  store.getState().cancelTransaction();
  if (!res.ok) throw new Error(translateUnifiedStoreError(res.code));
  throw new Error(t("uTableWiz.err.commitFailed"));
}

/**
 * Commits a `TableDraft` into `UnifiedEditorStore` inside ONE undoable transaction.
 * Supports creating a new table or editing an existing one in all 3 color modes,
 * preserving regional borders, merged cells, rich cell payloads, and size locks.
 */
export function commitTableDraftToStore(
  store: UnifiedEditorStoreApi,
  draft: TableDraft,
): UnifiedTableGroup {
  const baseDoc = store.getState().document;
  validateTableDraft(draft, baseDoc);

  const colorMode = baseDoc.color_mode;
  const lineColor =
    colorMode === "monochrome" ? undefined : normalizeColorForMode(draft.line_color, colorMode);

  if (draft.existingId) {
    const locked = baseDoc.objects.some((o) => o.table_group === draft.existingId && o.locked);
    if (locked) throw new Error(t("uTableWiz.err.locked"));
  }

  const beginRes = store
    .getState()
    .beginTransaction(draft.existingId ? "table_wizard_edit" : "table_wizard_create");
  if (!beginRes.ok) throw new Error(translateUnifiedStoreError(beginRes.code));

  try {
    let tableId: string;

    if (draft.existingId && baseDoc.table_groups.some((tbl) => tbl.id === draft.existingId)) {
      tableId = draft.existingId;
      // Temporarily unlock table/cell size locks while updating grid & merges.
      const unlockRes = store.getState().updateTable(tableId, {
        lock_table_size: false,
        lock_cell_size: false,
      });
      if (!unlockRes.ok) failTableTx(store, unlockRes);

      // Reset grid to 1x1 cells at target rows/columns so arbitrary merge changes replay cleanly.
      const resizeRes = store.getState().resizeTableGrid(tableId, draft.rows, draft.columns);
      if (!resizeRes.ok) failTableTx(store, resizeRes);

      const updateRes = store.getState().updateTable(tableId, {
        name: draft.name.trim() || undefined,
        x_mm: draft.x_mm,
        y_mm: draft.y_mm,
        width_mm: draft.width_mm,
        height_mm: draft.height_mm,
        font_size_mm: draft.font_size_mm,
        line_width_mm: draft.line_width_mm,
        line_style: draft.line_style,
        padding_mm: draft.padding_mm,
        ...(lineColor ? { line_color: lineColor } : { line_color: undefined }),
      });
      if (!updateRes.ok) failTableTx(store, updateRes);
    } else {
      const addRes = store.getState().addTable({
        name: draft.name.trim() || undefined,
        rows: draft.rows,
        columns: draft.columns,
        x_mm: draft.x_mm,
        y_mm: draft.y_mm,
        width_mm: draft.width_mm,
        height_mm: draft.height_mm,
        font_size_mm: draft.font_size_mm,
        line_width_mm: draft.line_width_mm,
        line_style: draft.line_style,
        padding_mm: draft.padding_mm,
        ...(lineColor ? { line_color: lineColor } : {}),
      });
      if (!addRes.ok) failTableTx(store, addRes);
      tableId = addRes.value.id;
    }

    // Apply regional borders (`outer`, `inner_h`, `inner_v`) cleanly in the active color mode.
    const regions: readonly MonoTableBorderRegion[] = ["outer", "inner_h", "inner_v"];
    const nextBorders: UnifiedTableBorders = {};
    for (const region of regions) {
      const spec = draft.borders[region];
      const regColor =
        colorMode === "monochrome"
          ? undefined
          : normalizeColorForMode(spec.color ?? lineColor, colorMode);
      const borderSpec: UnifiedTableBorderSpec = {
        style: spec.style,
        width_mm: spec.width_mm,
        ...(regColor ? { color: regColor } : {}),
      };
      nextBorders[region] = borderSpec;
      const bRes = store.getState().updateTableBorders(tableId, region, borderSpec);
      if (!bRes.ok) failTableTx(store, bRes);
    }

    // Replay merged spans onto the fresh grid.
    const spanned = draft.cells
      .filter((c) => c.rowspan > 1 || c.colspan > 1)
      .sort((a, b) => a.row - b.row || a.col - b.col);
    for (const cell of spanned) {
      const refs: UnifiedTableCellRef[] = [];
      for (let r = cell.row; r < cell.row + cell.rowspan; r += 1) {
        for (let c = cell.col; c < cell.col + cell.colspan; c += 1) {
          refs.push({ row: r, col: c });
        }
      }
      const mRes = store.getState().mergeTableCells(tableId, refs);
      if (!mRes.ok) failTableTx(store, mRes);
    }

    // Apply cell content & rich payload for every cell.
    for (const cell of draft.cells) {
      const kind: UnifiedTableCellKind = cell.kind ?? "text";
      const patch: Partial<Omit<UnifiedTableCell, "row" | "col" | "rowspan" | "colspan">> = {
        kind,
        text: cell.text,
        barcode:
          kind === "barcode" && cell.barcode
            ? (JSON.parse(JSON.stringify(cell.barcode)) as UnifiedTableCellBarcode)
            : undefined,
        image:
          kind === "image" && cell.image
            ? (JSON.parse(JSON.stringify(cell.image)) as UnifiedTableCellImage)
            : undefined,
        datetime:
          kind === "datetime" && cell.datetime
            ? (JSON.parse(JSON.stringify(cell.datetime)) as UnifiedTableCellDateTime)
            : undefined,
      };
      const cRes = store
        .getState()
        .updateTableCell(tableId, { row: cell.row, col: cell.col }, patch);
      if (!cRes.ok) failTableTx(store, cRes);
    }

    // Apply size locks last so locks never block grid/cell setup above.
    const lockRes = store.getState().updateTable(tableId, {
      lock_table_size: draft.lock_table_size,
      lock_cell_size: draft.lock_cell_size,
    });
    if (!lockRes.ok) failTableTx(store, lockRes);

    const commitRes = store.getState().commitTransaction();
    if (!commitRes.ok) throw new Error(translateUnifiedStoreError(commitRes.code));

    const finalTable = store.getState().document.table_groups.find((tbl) => tbl.id === tableId);
    if (!finalTable) throw new Error(t("uTableWiz.err.commitFailed"));
    return finalTable;
  } catch (error) {
    if (store.getState().transactionSnapshot !== null) {
      store.getState().cancelTransaction();
    }
    throw error;
  }
}
