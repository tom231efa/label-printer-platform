import * as M from "../model/index.ts";
import { contentBox } from "../shared-mono/editor-page.ts";
import { DEFAULT_UNIFIED_FONT_FAMILY } from "./unified-fonts.ts";
import { generateUnifiedId } from "./unified-history.ts";
import { normalizeAutoFitDesignInDraft } from "./unified-text-autofit.ts";
import { measureUnifiedTextBoxMm, syncAutoTextObjectInDraft } from "./unified-text-sizing.ts";

const SQUARE_2D_SYMBOLOGIES = new Set([
  "QR_CODE",
  "MICRO_QR_CODE",
  "QR_CODE_MODEL_1",
  "DATA_MATRIX",
  "MAXICODE",
  "AZTEC",
]);

const DEFAULT_OBJECT_SIZES: Readonly<
  Record<
    string,
    {
      width_mm: number;
      height_mm: number;
      font_size_mm?: number;
      padding_mm?: number;
      keepAspect: boolean;
    }
  >
> = {
  text: { width_mm: 30, height_mm: 8, font_size_mm: 4, keepAspect: false },
  datetime: { width_mm: 30, height_mm: 8, font_size_mm: 3.5, keepAspect: false },
  symbol: { width_mm: 12, height_mm: 10, keepAspect: true },
  sticker: { width_mm: 16, height_mm: 16, keepAspect: true },
  rect: { width_mm: 30, height_mm: 8, keepAspect: false },
  ellipse: { width_mm: 30, height_mm: 8, keepAspect: false },
  line: { width_mm: 30, height_mm: 2, keepAspect: false },
  polygon: { width_mm: 16, height_mm: 16, keepAspect: true },
  arc: { width_mm: 16, height_mm: 16, keepAspect: true },
  barcode: { width_mm: 32, height_mm: 16, keepAspect: false },
  qrcode: { width_mm: 16, height_mm: 16, keepAspect: true },
  image: { width_mm: 45, height_mm: 30, keepAspect: true },
  table: { width_mm: 60, height_mm: 24, font_size_mm: 2.5, padding_mm: 0.5, keepAspect: false },
};

const clampNum = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round2 = (v: number): number => Math.round(v * 100) / 100;
const floorFontMm = (v: number): number => Math.max(0.5, Math.floor(v * 10 + 1e-9) / 10);

function estimateFirstLineEms(text: string): number {
  const first = text.split(/\r?\n/)[0] ?? "";
  let ems = 0;
  for (const ch of [...first]) ems += /[\u2e80-\uffff]/.test(ch) ? 1 : 0.6;
  return ems;
}

/**
 * Estimates a compact initial box for newly created text/datetime objects strictly from design
 * defaults (never substituting active data-merge rows, sequence indices, or live wall clock),
 * so initial font size and anchor are record-independent (Principle 1 & Should-Fix #1).
 */
function estimateInitialTextBoxMm(
  type: "text" | "datetime",
  ov: Record<string, unknown>,
  dpi: number,
  explicitWidthMm?: number,
  explicitHeightMm?: number,
): { readonly width_mm: number; readonly height_mm: number } {
  const boxMode = (
    typeof ov.text_box_mode === "string" ? ov.text_box_mode : "free_size"
  ) as M.UnifiedTextBoxMode;
  const fallbackFont =
    type === "datetime"
      ? (DEFAULT_OBJECT_SIZES.datetime?.font_size_mm ?? 3.5)
      : (DEFAULT_OBJECT_SIZES.text?.font_size_mm ?? 4);
  const fontSizeMm =
    typeof ov.font_size_mm === "number" && ov.font_size_mm > 0 ? ov.font_size_mm : fallbackFont;
  const common = defaultTextCommonFields(fontSizeMm, boxMode);
  const baseObj: M.UnifiedObjectBase = {
    id: "__measure__",
    type,
    name: M.UNIFIED_OBJECT_DEFAULT_NAMES[type],
    parent_id: null,
    x_mm: 0,
    y_mm: 0,
    width_mm: explicitWidthMm ?? 30,
    height_mm: explicitHeightMm ?? 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
  };
  const provisional: M.UnifiedTextObject | M.UnifiedDateTimeObject =
    type === "text"
      ? ({
          ...baseObj,
          type: "text",
          content: "标签文字",
          ...common,
          ...ov,
          width_mm: explicitWidthMm ?? 30,
          height_mm: explicitHeightMm ?? 8,
        } as M.UnifiedTextObject)
      : ({
          ...baseObj,
          type: "datetime",
          ...common,
          dt_format: "YYYY-MM-DD",
          dt_update_mode: "at_print",
          dt_fixed_value: "",
          dt_offset: M.createDefaultDateTimeOffset(),
          dt_offset_field: "",
          dt_offset_field_unit: "days",
          dt_offset_field_sign: 1,
          dt_half_width: true,
          ...ov,
          width_mm: explicitWidthMm ?? 30,
          height_mm: explicitHeightMm ?? 8,
        } as M.UnifiedDateTimeObject);
  const designSample =
    provisional.type === "datetime" ? provisional.dt_format : provisional.content;
  const measured = measureUnifiedTextBoxMm(provisional, dpi, { contentOverride: designSample });
  return {
    width_mm: explicitWidthMm ?? measured.widthMm,
    height_mm: explicitHeightMm ?? measured.heightMm,
  };
}

function uniqueSortedAnchors(
  values: readonly number[],
  lo: number,
  hi: number,
  firstPreferred?: number,
): number[] {
  const out: number[] = [];
  const push = (raw: number) => {
    if (!Number.isFinite(raw)) return;
    if (raw < lo - 1e-6 || raw > hi + 1e-6) return;
    const clamped = round2(clampNum(raw, lo, hi));
    if (!out.some((v) => Math.abs(v - clamped) < 0.05)) out.push(clamped);
  };
  for (const v of values) push(v);
  out.sort((a, b) => a - b);
  if (firstPreferred !== undefined && Number.isFinite(firstPreferred)) {
    const pref = round2(clampNum(firstPreferred, lo, hi));
    const idx = out.findIndex((v) => Math.abs(v - pref) < 0.05);
    if (idx > 0) {
      const [picked] = out.splice(idx, 1);
      if (picked !== undefined) out.unshift(picked);
    } else if (idx === -1 && pref >= lo - 1e-6 && pref <= hi + 1e-6) {
      out.unshift(pref);
    }
  }
  return out;
}

function resolveStaggeredOrigin(
  objects: readonly M.UnifiedObject[],
  rect: { x_mm: number; y_mm: number; width_mm: number; height_mm: number },
  box: { x_mm: number; y_mm: number; width_mm: number; height_mm: number },
): { x_mm: number; y_mm: number } {
  const visible = objects.filter((o) => o.visible);
  const maxX = box.x_mm + Math.max(0, box.width_mm - rect.width_mm);
  const maxY = box.y_mm + Math.max(0, box.height_mm - rect.height_mm);
  const startX = clampNum(rect.x_mm, box.x_mm, maxX);
  const startY = clampNum(rect.y_mm, box.y_mm, maxY);
  if (visible.length === 0) return { x_mm: startX, y_mm: startY };

  const minDist = (cx: number, cy: number) =>
    visible.reduce((best, o) => Math.min(best, Math.hypot(o.x_mm - cx, o.y_mm - cy)), Infinity);
  const overlapArea = (cx: number, cy: number) => {
    let total = 0;
    for (const o of visible) {
      const ox = Math.min(cx + rect.width_mm, o.x_mm + o.width_mm) - Math.max(cx, o.x_mm);
      const oy = Math.min(cy + rect.height_mm, o.y_mm + o.height_mm) - Math.max(cy, o.y_mm);
      if (ox > 0.1 && oy > 0.1) total += ox * oy;
    }
    return total;
  };
  const overlaps = (cx: number, cy: number) => overlapArea(cx, cy) > 0;

  if (minDist(startX, startY) >= 1.5 && !overlaps(startX, startY)) {
    return { x_mm: startX, y_mm: startY };
  }
  const spanX = Math.max(0, maxX - box.x_mm);
  const spanY = Math.max(0, maxY - box.y_mm);
  if (spanX <= 0.05 && spanY <= 0.05) return { x_mm: startX, y_mm: startY };

  // 1. Prefer clean placement immediately to the right on the starting row band.
  const sameRow = visible.filter(
    (o) => o.y_mm < startY + rect.height_mm - 0.1 && o.y_mm + o.height_mm > startY + 0.1,
  );
  if (sameRow.length > 0) {
    const rightX = round2(Math.max(...sameRow.map((o) => o.x_mm + o.width_mm)) + 2);
    if (rightX <= maxX + 1e-6 && minDist(rightX, startY) >= 1.5 && !overlaps(rightX, startY)) {
      return { x_mm: clampNum(rightX, box.x_mm, maxX), y_mm: startY };
    }
  }

  // 2. Scan spaced object-edge anchors first (preserving uniform 2 mm / 1.5 mm visual gaps),
  //    then fall back to a denser grid across the full content box if needed.
  const edgeYs: number[] = [startY, box.y_mm];
  const edgeXs: number[] = [startX, box.x_mm];
  for (const o of visible) {
    edgeYs.push(o.y_mm, o.y_mm + o.height_mm + 1.5);
    edgeXs.push(o.x_mm, o.x_mm + o.width_mm + 2);
  }
  const spacedYs = uniqueSortedAnchors(edgeYs, box.y_mm, maxY, startY);
  const spacedXs = uniqueSortedAnchors(edgeXs, box.x_mm, maxX, startX);
  for (const cy of spacedYs) {
    for (const cx of spacedXs) {
      if (!overlaps(cx, cy)) {
        return { x_mm: cx, y_mm: cy };
      }
    }
  }

  const gridYs: number[] = [...edgeYs, maxY];
  const gridXs: number[] = [...edgeXs, maxX];
  const stepY = Math.max(2, Math.min(4, rect.height_mm / 2));
  const stepX = Math.max(2, Math.min(4, rect.width_mm / 2));
  for (let y = box.y_mm; y <= maxY + 1e-6 && gridYs.length < 48; y += stepY) gridYs.push(y);
  for (let x = box.x_mm; x <= maxX + 1e-6 && gridXs.length < 48; x += stepX) gridXs.push(x);

  const yAnchors = uniqueSortedAnchors(gridYs, box.y_mm, maxY, startY);
  const xAnchors = uniqueSortedAnchors(gridXs, box.x_mm, maxX, startX);

  for (const cy of yAnchors) {
    for (const cx of xAnchors) {
      if (!overlaps(cx, cy)) {
        return { x_mm: cx, y_mm: cy };
      }
    }
  }

  // 3. Fallback when no zero-overlap slot fits anywhere: minimize overlap area, preferring staggered origins.
  let best = {
    x_mm: startX,
    y_mm: startY,
    area: overlapArea(startX, startY),
    dist: minDist(startX, startY),
  };
  const consider = (cx: number, cy: number) => {
    const area = overlapArea(cx, cy);
    const dist = minDist(cx, cy);
    const betterDistQual = dist >= 1.5 && best.dist < 1.5;
    const worseDistQual = dist < 1.5 && best.dist >= 1.5;
    if (worseDistQual) return;
    if (
      betterDistQual ||
      area < best.area - 0.05 ||
      (Math.abs(area - best.area) <= 0.05 && dist > best.dist + 0.05)
    ) {
      best = { x_mm: cx, y_mm: cy, area, dist };
    }
  };

  for (const cy of yAnchors) {
    for (const cx of xAnchors) consider(cx, cy);
  }
  for (let k = 1; k <= 24; k++) {
    const rawX = startX + k * 4;
    const rawY = startY + k * 2.5;
    const cx =
      spanX > 0.05
        ? round2(
            clampNum(
              rawX <= maxX ? rawX : box.x_mm + ((rawX - box.x_mm) % Math.max(4, spanX)),
              box.x_mm,
              maxX,
            ),
          )
        : startX;
    const cy =
      spanY > 0.05
        ? round2(
            clampNum(
              rawY <= maxY ? rawY : box.y_mm + ((rawY - box.y_mm) % Math.max(2.5, spanY)),
              box.y_mm,
              maxY,
            ),
          )
        : startY;
    consider(cx, cy);
  }
  return { x_mm: best.x_mm, y_mm: best.y_mm };
}

export function fitUnifiedBox(
  doc: Pick<M.UnifiedDocument, "canvas" | "objects">,
  kind: string,
  opts: {
    width_mm?: number;
    height_mm?: number;
    font_size_mm?: number;
    padding_mm?: number;
    rows?: number;
    columns?: number;
    keepAspect?: boolean;
    aspectRatio?: number;
    center?: boolean;
    stagger?: boolean;
    preferredX?: number;
    preferredY?: number;
    text?: string;
    compactTextSized?: boolean;
  } = {},
): {
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  font_size_mm?: number;
  padding_mm?: number;
} {
  const preset = DEFAULT_OBJECT_SIZES[kind] ?? { width_mm: 30, height_mm: 8, keepAspect: false };
  const inner = contentBox({
    width_mm: doc.canvas.width_mm,
    height_mm: doc.canvas.height_mm,
    dpi: doc.canvas.dpi,
    orientation: doc.canvas.orientation,
    margins_mm: doc.canvas.margins_mm,
  } as never);
  const box =
    inner.width_mm > 0 && inner.height_mm > 0
      ? inner
      : {
          x_mm: 0,
          y_mm: 0,
          width_mm: Math.max(0.5, doc.canvas.width_mm),
          height_mm: Math.max(0.5, doc.canvas.height_mm),
        };

  let reqW = opts.width_mm && opts.width_mm > 0 ? opts.width_mm : preset.width_mm;
  let reqH = opts.height_mm && opts.height_mm > 0 ? opts.height_mm : preset.height_mm;
  let keepAspect = opts.keepAspect ?? preset.keepAspect;
  if (opts.aspectRatio && opts.aspectRatio > 0) {
    keepAspect = true;
    if (reqW / reqH > opts.aspectRatio) reqW = reqH * opts.aspectRatio;
    else reqH = reqW / opts.aspectRatio;
  }

  let widthMm: number;
  let heightMm: number;
  let scale = 1;
  if (keepAspect) {
    scale = Math.min(1, box.width_mm / reqW, box.height_mm / reqH);
    widthMm = Math.max(0.2, Math.min(box.width_mm, reqW * scale));
    heightMm = Math.max(0.2, Math.min(box.height_mm, reqH * scale));
  } else {
    widthMm = Math.max(0.2, Math.min(reqW, box.width_mm));
    heightMm = Math.max(0.2, Math.min(reqH, box.height_mm));
  }

  const maxX = box.x_mm + Math.max(0, box.width_mm - widthMm);
  const maxY = box.y_mm + Math.max(0, box.height_mm - heightMm);
  let xMm: number;
  let yMm: number;
  if (opts.center) {
    xMm = box.x_mm + Math.max(0, (box.width_mm - widthMm) / 2);
    yMm = box.y_mm + Math.max(0, (box.height_mm - heightMm) / 2);
  } else {
    const baseX = opts.preferredX ?? Math.max(box.x_mm, Math.min(3, doc.canvas.width_mm / 10));
    const baseY = opts.preferredY ?? Math.max(box.y_mm, Math.min(3, doc.canvas.height_mm / 10));
    xMm = clampNum(baseX, box.x_mm, maxX);
    yMm = clampNum(baseY, box.y_mm, maxY);
    if (
      opts.preferredX === undefined &&
      opts.preferredY === undefined &&
      opts.stagger !== false &&
      kind !== "table"
    ) {
      const staged = resolveStaggeredOrigin(
        doc.objects,
        { x_mm: xMm, y_mm: yMm, width_mm: widthMm, height_mm: heightMm },
        box,
      );
      xMm = staged.x_mm;
      yMm = staged.y_mm;
    }
  }

  const result: {
    x_mm: number;
    y_mm: number;
    width_mm: number;
    height_mm: number;
    font_size_mm?: number;
    padding_mm?: number;
  } = {
    x_mm: xMm,
    y_mm: yMm,
    width_mm: widthMm,
    height_mm: heightMm,
  };
  const reqFont =
    opts.font_size_mm && opts.font_size_mm > 0 ? opts.font_size_mm : preset.font_size_mm;
  if (kind === "table") {
    const rows = Math.max(1, opts.rows ?? 3);
    const cols = Math.max(1, opts.columns ?? 3);
    const cellW = widthMm / cols;
    const cellH = heightMm / rows;
    const reqPad = opts.padding_mm ?? preset.padding_mm ?? 0.5;
    const pad = Math.max(0, round2(Math.min(reqPad, Math.max(0, Math.min(cellW, cellH) * 0.25))));
    const maxCellFont = (Math.max(0.2, cellH - pad * 2) - 0.1) / 1.1;
    result.padding_mm = pad;
    result.font_size_mm = reqFont
      ? Math.min(reqFont, floorFontMm(maxCellFont))
      : floorFontMm(maxCellFont);
  } else if (reqFont !== undefined) {
    const clippedByCanvas = widthMm < reqW - 1e-6 || heightMm < reqH - 1e-6;
    if (opts.compactTextSized && !clippedByCanvas) {
      result.font_size_mm = reqFont;
    } else {
      let candidate = keepAspect
        ? Math.min(reqFont * scale, (heightMm - 0.15) / 1.2)
        : Math.min(reqFont, (heightMm - 0.15) / 1.2);
      if (!keepAspect && opts.text?.trim()) {
        const ems = estimateFirstLineEms(opts.text);
        if (ems > 0) candidate = Math.min(candidate, (widthMm - 0.3) / ems);
      }
      result.font_size_mm = Math.min(reqFont, floorFontMm(candidate));
    }
  }
  return result;
}

function defaultBarcodeSizing(
  dpi: number,
  widthMm: number,
  heightMm: number,
  symbology: string,
  content: string,
) {
  return M.estimateInitialBarcodeSetup(symbology, content, dpi, {
    width_mm: Math.max(1, widthMm),
    height_mm: Math.max(1, heightMm),
  });
}

export interface CreateUnifiedObjectOptions {
  readonly id?: string;
  readonly idGenerator?: () => string;
  readonly parentId?: string | null;
  readonly stagger?: boolean;
  readonly center?: boolean;
  readonly preferredX?: number;
  readonly preferredY?: number;
  /** Set `false` to skip injected user default overrides for this creation call. */
  readonly applyUserDefaults?: boolean;
}

export type UnifiedFactoryDocView = Pick<
  M.UnifiedDocument,
  "canvas" | "color_mode" | "objects" | "groups" | "table_groups"
>;

function defaultTextCommonFields(
  fontSizeMm: number,
  boxMode: M.UnifiedTextBoxMode,
): M.UnifiedTextCommonFields {
  return {
    font_family: DEFAULT_UNIFIED_FONT_FAMILY,
    font_size_mm: fontSizeMm,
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
    text_box_mode: boxMode,
    wrap_text: false,
    fix_frame_size:
      boxMode === "clip" || boxMode === "fixed_frame" || boxMode === "fixed_frame_wrap",
    keep_aspect: true,
    drag_box: null,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: M.createDefaultUnifiedTextDeco(),
  };
}

/** Unified 9-type object factory sized to the canvas content box with unique ID generation. */
export function createUnifiedObject<T extends M.UnifiedObjectType>(
  type: T,
  doc: UnifiedFactoryDocView,
  overrides?: Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">>,
  options: CreateUnifiedObjectOptions = {},
): Extract<M.UnifiedObject, { type: T }> {
  const ov = (overrides ?? {}) as Record<string, unknown>;
  const sym = typeof ov.symbology === "string" ? ov.symbology : "CODE_128";
  const fitKind =
    type === "barcode" && SQUARE_2D_SYMBOLOGIES.has(sym)
      ? "qrcode"
      : type === "shape" && typeof ov.shape_kind === "string"
        ? ov.shape_kind
        : type === "frame"
          ? "rect"
          : type;

  const fitOpts: Parameters<typeof fitUnifiedBox>[2] = {
    stagger: options.stagger ?? type !== "frame",
    center: options.center ?? type === "frame",
    preferredX: options.preferredX,
    preferredY: options.preferredY,
    width_mm: typeof ov.width_mm === "number" ? ov.width_mm : undefined,
    height_mm: typeof ov.height_mm === "number" ? ov.height_mm : undefined,
    font_size_mm: typeof ov.font_size_mm === "number" ? ov.font_size_mm : undefined,
  };

  let initialBarcode: ReturnType<typeof defaultBarcodeSizing> | null = null;
  if (type === "barcode") {
    const content =
      typeof ov.content === "string" && ov.content.length > 0 ? ov.content : "12345678";
    const inner = contentBox({
      width_mm: doc.canvas.width_mm,
      height_mm: doc.canvas.height_mm,
      dpi: doc.canvas.dpi,
      orientation: doc.canvas.orientation,
      margins_mm: doc.canvas.margins_mm,
    } as never);
    const availW = inner.width_mm > 0 ? inner.width_mm : Math.max(1, doc.canvas.width_mm);
    const availH = inner.height_mm > 0 ? inner.height_mm : Math.max(1, doc.canvas.height_mm);
    initialBarcode = defaultBarcodeSizing(doc.canvas.dpi, availW, availH, sym, content);
    if (fitOpts.width_mm === undefined && fitOpts.height_mm === undefined) {
      fitOpts.width_mm = initialBarcode.width_mm;
      fitOpts.height_mm = initialBarcode.height_mm;
      fitOpts.keepAspect = M.isTwoDimensionalSymbology(sym);
    }
  } else if (type === "frame") {
    fitOpts.width_mm ??= Math.max(
      1,
      doc.canvas.width_mm - doc.canvas.margins_mm.left - doc.canvas.margins_mm.right,
    );
    fitOpts.height_mm ??= Math.max(
      1,
      doc.canvas.height_mm - doc.canvas.margins_mm.top - doc.canvas.margins_mm.bottom,
    );
  } else if (
    type === "image" &&
    typeof ov.natural_width === "number" &&
    typeof ov.natural_height === "number" &&
    ov.natural_width > 0 &&
    ov.natural_height > 0
  ) {
    fitOpts.aspectRatio = ov.natural_width / ov.natural_height;
  } else if (type === "text") {
    const content = typeof ov.content === "string" ? ov.content : "标签文字";
    fitOpts.text = content;
    if (fitOpts.width_mm === undefined || fitOpts.height_mm === undefined) {
      const compact = estimateInitialTextBoxMm(
        "text",
        ov,
        doc.canvas.dpi,
        fitOpts.width_mm,
        fitOpts.height_mm,
      );
      fitOpts.width_mm ??= compact.width_mm;
      fitOpts.height_mm ??= compact.height_mm;
      fitOpts.compactTextSized = true;
    }
  } else if (type === "datetime") {
    const sample = typeof ov.dt_format === "string" ? ov.dt_format : "YYYY-MM-DD";
    fitOpts.text = sample;
    if (fitOpts.width_mm === undefined || fitOpts.height_mm === undefined) {
      const compact = estimateInitialTextBoxMm(
        "datetime",
        ov,
        doc.canvas.dpi,
        fitOpts.width_mm,
        fitOpts.height_mm,
      );
      fitOpts.width_mm ??= compact.width_mm;
      fitOpts.height_mm ??= compact.height_mm;
      fitOpts.compactTextSized = true;
    }
  }

  const fit = fitUnifiedBox(doc, fitKind, fitOpts);
  const id =
    (typeof ov.id === "string" && ov.id) ||
    options.id ||
    options.idGenerator?.() ||
    generateUnifiedId(doc, type);

  const base: M.UnifiedObjectBase = {
    id,
    type,
    name: M.UNIFIED_OBJECT_DEFAULT_NAMES[type],
    parent_id: options.parentId ?? null,
    x_mm: fit.x_mm,
    y_mm: fit.y_mm,
    width_mm: fit.width_mm,
    height_mm: fit.height_mm,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
  };

  let created: M.UnifiedObject;
  switch (type) {
    case "text":
      created = {
        ...base,
        type: "text",
        content: "标签文字",
        ...defaultTextCommonFields(fit.font_size_mm ?? 4, "free_size"),
      };
      break;
    case "datetime":
      created = {
        ...base,
        type: "datetime",
        ...defaultTextCommonFields(fit.font_size_mm ?? 3.5, "free_size"),
        dt_format: "YYYY-MM-DD",
        dt_update_mode: "at_print",
        dt_fixed_value: "",
        dt_offset: M.createDefaultDateTimeOffset(),
        dt_offset_field: "",
        dt_offset_field_unit: "days",
        dt_offset_field_sign: 1,
        dt_half_width: true,
      };
      break;
    case "barcode": {
      const content =
        typeof ov.content === "string" && ov.content.length > 0 ? ov.content : "12345678";
      const bc =
        initialBarcode ??
        defaultBarcodeSizing(doc.canvas.dpi, fit.width_mm, fit.height_mm, sym, content);
      created = {
        ...base,
        type: "barcode",
        content,
        symbology: sym,
        size_mode: "px",
        scale: bc.scale,
        bar_height: bc.bar_height,
        include_text: bc.include_text,
        color: "#000000",
        options: {},
        partial_sequence: null,
      };
      break;
    }
    case "image":
      created = {
        ...base,
        type: "image",
        asset_id: null,
        inline_source: null,
        inline_original: null,
        natural_width: 0,
        natural_height: 0,
        fit: "contain",
        crop_rect: M.createDefaultCropRect(),
        trim_shape: "rectangle",
        transparent_bg: false,
        filter: M.createDefaultImageFilter(),
        bicolor_mode: "dither",
        image_settings: null,
      };
      break;
    case "shape":
      created = {
        ...base,
        type: "shape",
        shape_kind: "rect",
        radius_mm: 0,
        sides: 5,
        star: false,
        star_ratio: 50,
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 270,
        fill_color: "none",
        fill_pattern: "none",
        stroke_color: "#000000",
        stroke_width_mm: 0.25,
        line_style: "solid",
        dash: [],
      };
      break;
    case "line":
      created = {
        ...base,
        type: "line",
        stroke_color: "#000000",
        stroke_width_mm: 0.25,
        line_style: "solid",
        dash: [],
        start_cap: "none",
        end_cap: "none",
        cap_angle: 30,
        cap_length_mm: 2,
      };
      break;
    case "symbol":
      created = { ...base, type: "symbol", symbol_id: "check", color: "#000000" };
      break;
    case "sticker":
      created = { ...base, type: "sticker", sticker_id: "symbols-heart", palette_overrides: {} };
      break;
    case "frame":
      created = { ...base, type: "frame", frame_id: "single", stroke_mm: 0.4, color: "#000000" };
      break;
  }

  const merged = { ...created, ...ov, id, type } as Extract<M.UnifiedObject, { type: T }>;
  if (merged.type === "barcode") {
    merged.flip_x = false;
    merged.flip_y = false;
  } else if (M.isAutoFitActive(merged)) {
    normalizeAutoFitDesignInDraft(merged);
  } else if (
    (merged.type === "text" || merged.type === "datetime") &&
    (ov.width_mm === undefined || ov.height_mm === undefined)
  ) {
    syncAutoTextObjectInDraft(merged, doc.canvas.dpi, {
      skipWidth: ov.width_mm !== undefined,
      skipHeight: ov.height_mm !== undefined,
    });
  }
  return merged;
}
