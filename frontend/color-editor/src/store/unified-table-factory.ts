import * as M from "../model/index.ts";
import { generateUnifiedId } from "./unified-history.ts";
import {
  createUnifiedObject,
  fitUnifiedBox,
  type UnifiedFactoryDocView,
} from "./unified-object-factory.ts";

export interface CreateUnifiedTableOptions {
  readonly id?: string;
  readonly name?: string;
  readonly rows?: number;
  readonly columns?: number;
  readonly line_width_mm?: number;
  readonly line_style?: M.UnifiedLineStyle;
  readonly line_color?: string;
  readonly padding_mm?: number;
  readonly font_size_mm?: number;
  readonly x_mm?: number;
  readonly y_mm?: number;
  readonly width_mm?: number;
  readonly height_mm?: number;
  readonly parent_id?: string | null;
}

function resolveRepresentativeBorder(table: M.UnifiedTableGroup): {
  readonly strokeW: number;
  readonly strokeStyle: M.UnifiedLineStyle;
  readonly strokeColor: string;
} {
  const fallbackStyle: M.UnifiedTableBorderStyle =
    table.line_style === "double" ? "solid" : table.line_style;
  const resolvedRegions: readonly M.UnifiedTableBorderSpec[] | null = table.borders
    ? (["outer", "inner_h", "inner_v"] as const).map((reg) => {
        const spec = table.borders?.[reg];
        const color = spec?.color ?? table.line_color;
        return {
          style: spec?.style ?? fallbackStyle,
          width_mm: spec?.width_mm ?? table.line_width_mm,
          ...(color ? { color } : {}),
        };
      })
    : null;
  const rep = resolvedRegions?.find((b) => b.style !== "none");
  return {
    strokeW: rep?.width_mm ?? table.line_width_mm,
    strokeStyle: (rep && rep.style !== "none" ? rep.style : table.line_style) as M.UnifiedLineStyle,
    strokeColor: rep?.color ?? table.line_color ?? "#000000",
  };
}

function cloneDefinedBarcodeOptions(
  options: M.UnifiedBarcodeOptions | undefined,
): M.UnifiedBarcodeOptions {
  const out: Record<string, unknown> = {};
  if (!options) return out as M.UnifiedBarcodeOptions;
  for (const [k, v] of Object.entries(options)) {
    if (v !== undefined && v !== null && v !== "") out[k] = v;
  }
  return out as M.UnifiedBarcodeOptions;
}

export function buildUnifiedTableObjects(
  doc: UnifiedFactoryDocView,
  table: M.UnifiedTableGroup,
  usedIds: Set<string>,
  parentId: string | null = null,
  visible = true,
  locked = false,
): M.UnifiedObject[] {
  const nextId = (prefix: string): string => {
    const id = generateUnifiedId(usedIds, prefix);
    usedIds.add(id);
    return id;
  };
  const { strokeW, strokeStyle, strokeColor } = resolveRepresentativeBorder(table);
  const colX = (i: number) =>
    i === table.columns
      ? table.x_mm + table.width_mm
      : table.x_mm + (table.width_mm * i) / table.columns;
  const rowY = (i: number) =>
    i === table.rows
      ? table.y_mm + table.height_mm
      : table.y_mm + (table.height_mm * i) / table.rows;

  const out: M.UnifiedObject[] = [];
  for (const cell of table.cells) {
    const x0 = colX(cell.col);
    const x1 = colX(cell.col + cell.colspan);
    const y0 = rowY(cell.row);
    const y1 = rowY(cell.row + cell.rowspan);
    const cellW = Math.max(0.2, x1 - x0);
    const cellH = Math.max(0.2, y1 - y0);
    const cellRef: M.UnifiedTableCellRef = { row: cell.row, col: cell.col };

    out.push(
      createUnifiedObject(
        "shape",
        doc,
        {
          id: nextId("tcell"),
          parent_id: parentId,
          table_group: table.id,
          table_cell: cellRef,
          x_mm: x0,
          y_mm: y0,
          width_mm: cellW,
          height_mm: cellH,
          shape_kind: "rect",
          fill_color: "none",
          fill_pattern: "none",
          stroke_color: strokeColor,
          stroke_width_mm: strokeW,
          line_style: strokeStyle,
          visible,
          locked,
        },
        { stagger: false },
      ),
    );

    const padX = Math.min(table.padding_mm, Math.max(0, (cellW - 0.2) / 2));
    const padY = Math.min(table.padding_mm, Math.max(0, (cellH - 0.2) / 2));
    const inner = {
      parent_id: parentId,
      table_group: table.id,
      table_cell: cellRef,
      x_mm: x0 + padX,
      y_mm: y0 + padY,
      width_mm: Math.max(0.2, cellW - padX * 2),
      height_mm: Math.max(0.2, cellH - padY * 2),
      visible,
      locked,
    };

    if (cell.kind === "barcode" && cell.barcode) {
      const bc = cell.barcode;
      out.push(
        createUnifiedObject(
          "barcode",
          doc,
          {
            id: nextId("tbc"),
            ...inner,
            content: cell.text,
            symbology: bc.symbology,
            size_mode: bc.size_mode ?? "px",
            scale: bc.scale ?? 2,
            bar_height: bc.bar_height ?? 60,
            ...(bc.narrow_bar_mm !== undefined ? { narrow_bar_mm: bc.narrow_bar_mm } : {}),
            ...(bc.bar_height_mm !== undefined ? { bar_height_mm: bc.bar_height_mm } : {}),
            include_text: Boolean(bc.include_text),
            options: cloneDefinedBarcodeOptions(bc.options),
          },
          { stagger: false },
        ),
      );
    } else if (cell.kind === "image" && cell.image) {
      const img = cell.image;
      const assetId = img.asset_id || null;
      out.push(
        createUnifiedObject(
          "image",
          doc,
          {
            id: nextId("timg"),
            ...inner,
            asset_id: assetId,
            inline_source: img.inline_source || null,
            inline_original: img.inline_original || null,
            natural_width: assetId ? 1 : 0,
            natural_height: assetId ? 1 : 0,
            fit: img.fit ?? "contain",
            flip_x: Boolean(img.flip_x),
            flip_y: Boolean(img.flip_y),
            transparent_bg: Boolean(img.transparent_bg),
            crop_rect: img.crop_rect ? { ...img.crop_rect } : M.createDefaultCropRect(),
          },
          { stagger: false },
        ),
      );
    } else if (cell.kind === "datetime" && cell.datetime) {
      const dt = cell.datetime;
      out.push(
        createUnifiedObject(
          "datetime",
          doc,
          {
            id: nextId("tdt"),
            ...inner,
            dt_format: dt.dt_format || "YYYY-MM-DD",
            dt_update_mode: dt.dt_update_mode ?? "at_print",
            dt_fixed_value: dt.dt_fixed_value ?? "",
            dt_half_width: dt.dt_half_width !== false,
            dt_offset: { ...M.createDefaultDateTimeOffset(), ...dt.dt_offset },
            dt_offset_field: dt.dt_offset_field ?? "",
            dt_offset_field_unit: dt.dt_offset_field_unit ?? "days",
            dt_offset_field_sign: dt.dt_offset_field_sign === -1 ? -1 : 1,
            font_size_mm: table.font_size_mm,
            line_height: 1.1,
            align: "center",
            valign: "middle",
            text_box_mode: "fixed_frame",
            fix_frame_size: true,
          },
          { stagger: false },
        ),
      );
    } else if ((cell.kind ?? "text") === "text" && cell.text.length > 0) {
      out.push(
        createUnifiedObject(
          "text",
          doc,
          {
            id: nextId("ttxt"),
            ...inner,
            content: cell.text,
            font_size_mm: table.font_size_mm,
            line_height: 1.1,
            align: "center",
            valign: "middle",
            text_box_mode: "clip",
            fix_frame_size: true,
          },
          { stagger: false },
        ),
      );
    }
  }
  return out;
}

export function createUnifiedTable(
  doc: UnifiedFactoryDocView,
  options: CreateUnifiedTableOptions = {},
): { table: M.UnifiedTableGroup; objects: M.UnifiedObject[] } {
  const rows = Math.max(1, Math.min(20, Math.trunc(options.rows ?? 3)));
  const columns = Math.max(1, Math.min(20, Math.trunc(options.columns ?? 3)));
  const fit = fitUnifiedBox(doc, "table", {
    rows,
    columns,
    padding_mm: options.padding_mm ?? 0.5,
    center: true,
    width_mm: options.width_mm,
    height_mm: options.height_mm,
    font_size_mm: options.font_size_mm,
  });

  const usedIds = new Set<string>([
    ...doc.objects.map((o) => o.id),
    ...doc.groups.map((g) => g.id),
    ...doc.table_groups.map((t) => t.id),
  ]);
  const tableId = options.id ?? generateUnifiedId(usedIds, "table");
  usedIds.add(tableId);

  const cells: M.UnifiedTableCell[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < columns; c++) {
      cells.push({ row: r, col: c, rowspan: 1, colspan: 1, text: "", kind: "text" });
    }
  }

  const table: M.UnifiedTableGroup = {
    id: tableId,
    name: options.name?.trim() || `表格 ${String(doc.table_groups.length + 1)}`,
    rows,
    columns,
    x_mm: options.x_mm ?? fit.x_mm,
    y_mm: options.y_mm ?? fit.y_mm,
    width_mm: options.width_mm ?? fit.width_mm,
    height_mm: options.height_mm ?? fit.height_mm,
    font_size_mm: options.font_size_mm ?? fit.font_size_mm ?? 2.5,
    line_width_mm: options.line_width_mm ?? 0.2,
    line_style: options.line_style ?? "solid",
    ...(options.line_color ? { line_color: options.line_color } : {}),
    padding_mm: options.padding_mm ?? fit.padding_mm ?? 0.5,
    collapsed: false,
    cells,
  };
  return {
    table,
    objects: buildUnifiedTableObjects(doc, table, usedIds, options.parent_id ?? null),
  };
}

export function rebuildUnifiedTableInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
): void {
  const existing = draft.objects.filter((o) => o.table_group === table.id);
  const firstIdx = draft.objects.findIndex((o) => o.table_group === table.id);
  const parentId = existing[0]?.parent_id ?? null;
  const visible = existing.length > 0 ? existing.some((o) => o.visible) : true;
  const locked = existing.length > 0 ? existing.every((o) => o.locked) : false;
  const remaining = draft.objects.filter((o) => o.table_group !== table.id);
  const usedIds = new Set<string>([
    ...remaining.map((o) => o.id),
    ...draft.groups.map((g) => g.id),
    ...draft.table_groups.map((t) => t.id),
  ]);
  const editLockedCells = new Set<string>();
  for (const o of existing) {
    if (
      o.table_cell &&
      o.edit_locked &&
      (o.type === "text" || o.type === "barcode" || o.type === "datetime")
    ) {
      editLockedCells.add(`${String(o.table_cell.row)}:${String(o.table_cell.col)}`);
    }
  }
  const rebuilt = buildUnifiedTableObjects(draft, table, usedIds, parentId, visible, locked);
  if (editLockedCells.size > 0) {
    for (const o of rebuilt) {
      if (
        o.table_cell &&
        (o.type === "text" || o.type === "barcode" || o.type === "datetime") &&
        editLockedCells.has(`${String(o.table_cell.row)}:${String(o.table_cell.col)}`)
      ) {
        o.edit_locked = true;
      }
    }
  }
  const insertAt = firstIdx === -1 ? remaining.length : Math.min(firstIdx, remaining.length);
  draft.objects = [...remaining.slice(0, insertAt), ...rebuilt, ...remaining.slice(insertAt)];
  if (draft.groups.length > 0) {
    draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
  }
}
