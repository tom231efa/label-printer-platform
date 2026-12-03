/**
 * Canonical label physical outline and zone geometry contract (`PrintProfile.label_shape` /
 * `UnifiedCanvasSpec.label_shape`) with pure parsing, validation, legacy fallback, and
 * device-vs-document precedence helpers.
 *
 * Pure module: no React or canvas library dependencies so canvas guides, status-bar validation,
 * print dialog, preview, and PNG/PDF export can all share a single source of truth.
 */

export * from "./label-shape-geometry.ts";

export const LABEL_SHAPE_KINDS = [
  "continuous",
  "rectangular",
  "rounded_rectangle",
  "round",
  "oval",
  "wristband",
  "price_tag",
  "glasses",
  "self_expiring",
  "flag",
  "folder",
  "tube",
  "self_laminating",
  "hang_tag",
  "notched",
] as const;
export type LabelShapeKind = (typeof LABEL_SHAPE_KINDS)[number];

export const SHAPE_AXES = ["feed", "cross"] as const;
export type ShapeAxis = (typeof SHAPE_AXES)[number];
export const SHAPE_EDGES = ["feed_start", "feed_end", "cross_start", "cross_end"] as const;
export type ShapeEdge = (typeof SHAPE_EDGES)[number];
export const FOLD_LINE_STYLES = ["fold", "perforation"] as const;
export type FoldLineStyle = (typeof FOLD_LINE_STYLES)[number];
export const KEEPOUT_ZONE_KINDS = [
  "no_print",
  "cutout",
  "rfid_inlay",
  "expiring_overlay",
  "clasp",
  "sensor_mark",
] as const;
export type KeepoutZoneKind = (typeof KEEPOUT_ZONE_KINDS)[number];
export const KEEPOUT_ENFORCEMENTS = ["mask", "warn"] as const;
export type KeepoutEnforcement = (typeof KEEPOUT_ENFORCEMENTS)[number];
export const MANUAL_CUT_LINE_SHAPES = [
  "rectangle",
  "rounded_rectangle",
  "circle",
  "triangle",
  "hexagon",
  "star",
  "line",
] as const;
export type ManualCutLineShape = (typeof MANUAL_CUT_LINE_SHAPES)[number];

export interface ShapeRect {
  feed_start_mm?: number;
  feed_end_mm?: number;
  cross_start_mm?: number;
  cross_end_mm?: number;
}
export interface ShapeCircle {
  feed_mm?: number;
  cross_mm?: number;
  diameter_mm: number;
}
export interface CenterHole {
  diameter_mm: number;
  feed_offset_mm?: number;
  cross_offset_mm?: number;
}
export interface LabelTails {
  leading_mm?: number;
  trailing_mm?: number;
  leading_width_mm?: number;
  trailing_width_mm?: number;
}
export interface FoldLine {
  position_axis: ShapeAxis;
  position_mm?: number;
  position_ratio?: number;
  style?: FoldLineStyle;
  invert_back_panel?: boolean;
}
export interface KeepoutZone {
  kind: KeepoutZoneKind;
  enforcement?: KeepoutEnforcement;
  rect?: ShapeRect;
  circle?: ShapeCircle;
  corner_radius_mm?: number;
}
export interface LaminateZone {
  region: ShapeRect;
  outside_printable?: boolean;
}
export interface FolderTabSpec {
  edge: ShapeEdge;
  span_mm?: number;
  depth_mm?: number;
  offset_mm?: number;
  corner_radius_mm?: number;
}
export interface ManualCutLinesSpec {
  supported: boolean;
  shapes?: ManualCutLineShape[];
  min_edge_inset_mm?: number;
}
export interface MultiColumnLayout {
  columns: number;
  cross_gap_mm: number;
}
export interface LabelShape {
  kind: LabelShapeKind;
  corner_radius_mm?: number;
  center_hole?: CenterHole;
  tails?: LabelTails;
  folds?: FoldLine[];
  keepout_zones?: KeepoutZone[];
  laminate_zone?: LaminateZone;
  tab?: FolderTabSpec;
  manual_cut_lines?: ManualCutLinesSpec;
  multi_column?: MultiColumnLayout;
}

/** Placed printable manual cut line on a continuous roll document (S-15). */
export interface ManualCutLineItem {
  id: string;
  shape: ManualCutLineShape;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  corner_radius_mm?: number;
  rotation_deg?: number;
  printable?: boolean;
}

export interface LabelShapeProfileLike {
  readonly adapter?: string | null;
  readonly label_shape?: unknown;
  readonly media_shape?: string | null;
  readonly center_hole_no_print_mm?: number | null;
  readonly length_offset_mm?: number | null;
  readonly upright_bitmap?: boolean | null;
}

const USER_SUPPLIED_ROLL_ADAPTERS: ReadonlySet<string> = new Set(["brother_tdrj", "brother_fbpl"]);

/** Returns true for adapters using user-supplied roll media where die-cut contour is not reported by hardware. */
export function isUserSuppliedRollAdapter(adapter?: string | null): boolean {
  return typeof adapter === "string" && USER_SUPPLIED_ROLL_ADAPTERS.has(adapter);
}

export interface LabelShapeValidationResult {
  readonly valid: boolean;
  readonly errors: readonly string[];
}

export interface EffectiveLabelShapeResult {
  readonly shape: LabelShape | null;
  readonly source: "device" | "document" | "none";
}

const KIND_SET: ReadonlySet<string> = new Set(LABEL_SHAPE_KINDS);
const AXIS_SET: ReadonlySet<string> = new Set(SHAPE_AXES);
const EDGE_SET: ReadonlySet<string> = new Set(SHAPE_EDGES);
const FOLD_STYLE_SET: ReadonlySet<string> = new Set(FOLD_LINE_STYLES);
const KEEPOUT_KIND_SET: ReadonlySet<string> = new Set(KEEPOUT_ZONE_KINDS);
const KEEPOUT_ENF_SET: ReadonlySet<string> = new Set(KEEPOUT_ENFORCEMENTS);
const CUT_SHAPE_SET: ReadonlySet<string> = new Set(MANUAL_CUT_LINE_SHAPES);

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isFin = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const isNonNeg = (v: unknown): v is number => isFin(v) && v >= 0;
const isPos = (v: unknown): v is number => isFin(v) && v > 0;

export function isLabelShapeKind(value: unknown): value is LabelShapeKind {
  return typeof value === "string" && KIND_SET.has(value);
}

function readOptNum(
  obj: Record<string, unknown>,
  key: string,
  check: (v: unknown) => v is number,
  path: string,
  errors: string[],
): number | undefined {
  const val = obj[key];
  if (val === undefined || val === null) return undefined;
  if (!check(val)) {
    errors.push(`${path}.${key}`);
    return undefined;
  }
  return val;
}

function parseShapeRect(
  raw: unknown,
  allowNegative: boolean,
  path: string,
  errors: string[],
): ShapeRect | null {
  if (!isObj(raw)) {
    errors.push(`${path}: must be an object`);
    return null;
  }
  const check = allowNegative ? isFin : isNonNeg;
  const out: ShapeRect = {};
  for (const key of ["feed_start_mm", "feed_end_mm", "cross_start_mm", "cross_end_mm"] as const) {
    const val = readOptNum(raw, key, check, path, errors);
    if (val !== undefined) out[key] = val;
  }
  if (
    out.feed_start_mm !== undefined &&
    out.feed_end_mm !== undefined &&
    out.feed_end_mm <= out.feed_start_mm
  ) {
    errors.push(`${path}: feed_end_mm must exceed feed_start_mm`);
  }
  if (
    out.cross_start_mm !== undefined &&
    out.cross_end_mm !== undefined &&
    out.cross_end_mm <= out.cross_start_mm
  ) {
    errors.push(`${path}: cross_end_mm must exceed cross_start_mm`);
  }
  return out;
}

function parseShapeCircle(raw: unknown, path: string, errors: string[]): ShapeCircle | null {
  if (!isObj(raw) || !isPos(raw.diameter_mm)) {
    errors.push(`${path}.diameter_mm`);
    return null;
  }
  const out: ShapeCircle = { diameter_mm: raw.diameter_mm };
  const feed = readOptNum(raw, "feed_mm", isNonNeg, path, errors);
  const cross = readOptNum(raw, "cross_mm", isNonNeg, path, errors);
  if (feed !== undefined) out.feed_mm = feed;
  if (cross !== undefined) out.cross_mm = cross;
  return out;
}

/** Validates and normalizes a raw `LabelShape` payload against the cross-layer contract. */
export function parseLabelShapeWithErrors(raw: unknown): {
  readonly shape: LabelShape | null;
  readonly errors: readonly string[];
} {
  const errors: string[] = [];
  if (!isObj(raw)) return { shape: null, errors: ["label_shape must be an object"] };
  if (!isLabelShapeKind(raw.kind)) return { shape: null, errors: ["kind: unknown LabelShapeKind"] };
  const shape: LabelShape = { kind: raw.kind };

  const cr = readOptNum(raw, "corner_radius_mm", isNonNeg, "label_shape", errors);
  if (cr !== undefined) shape.corner_radius_mm = cr;

  if (raw.center_hole != null) {
    if (!isObj(raw.center_hole) || !isPos(raw.center_hole.diameter_mm)) {
      errors.push("center_hole.diameter_mm");
    } else {
      const hole: CenterHole = { diameter_mm: raw.center_hole.diameter_mm };
      const fo = readOptNum(raw.center_hole, "feed_offset_mm", isFin, "center_hole", errors);
      const co = readOptNum(raw.center_hole, "cross_offset_mm", isFin, "center_hole", errors);
      if (fo !== undefined) hole.feed_offset_mm = fo;
      if (co !== undefined) hole.cross_offset_mm = co;
      shape.center_hole = hole;
    }
  }

  if (raw.tails != null) {
    if (!isObj(raw.tails)) errors.push("tails");
    else {
      const tails: LabelTails = {};
      const l = readOptNum(raw.tails, "leading_mm", isNonNeg, "tails", errors);
      const tr = readOptNum(raw.tails, "trailing_mm", isNonNeg, "tails", errors);
      const lw = readOptNum(raw.tails, "leading_width_mm", isPos, "tails", errors);
      const tw = readOptNum(raw.tails, "trailing_width_mm", isPos, "tails", errors);
      if (l !== undefined) tails.leading_mm = l;
      if (tr !== undefined) tails.trailing_mm = tr;
      if (lw !== undefined) tails.leading_width_mm = lw;
      if (tw !== undefined) tails.trailing_width_mm = tw;
      if (Object.keys(tails).length > 0) shape.tails = tails;
    }
  }

  if (raw.folds != null) {
    if (!Array.isArray(raw.folds)) errors.push("folds");
    else {
      const folds: FoldLine[] = [];
      for (const [i, item] of raw.folds.entries()) {
        const fp = `folds[${String(i)}]`;
        if (
          !isObj(item) ||
          typeof item.position_axis !== "string" ||
          !AXIS_SET.has(item.position_axis)
        ) {
          errors.push(`${fp}.position_axis`);
          continue;
        }
        const mm = readOptNum(item, "position_mm", isNonNeg, fp, errors);
        const ratio = readOptNum(
          item,
          "position_ratio",
          (v): v is number => isFin(v) && v >= 0 && v <= 1,
          fp,
          errors,
        );
        if (item.position_mm == null && item.position_ratio == null) {
          errors.push(`${fp}: missing position`);
          continue;
        }
        const fold: FoldLine = { position_axis: item.position_axis as ShapeAxis };
        if (mm !== undefined) fold.position_mm = mm;
        if (ratio !== undefined) fold.position_ratio = ratio;
        if (item.style != null) {
          if (typeof item.style === "string" && FOLD_STYLE_SET.has(item.style)) {
            fold.style = item.style as FoldLineStyle;
          } else errors.push(`${fp}.style`);
        }
        if (item.invert_back_panel != null) {
          if (typeof item.invert_back_panel === "boolean") {
            fold.invert_back_panel = item.invert_back_panel;
          } else errors.push(`${fp}.invert_back_panel`);
        }
        folds.push(fold);
      }
      if (folds.length > 0) shape.folds = folds;
    }
  }

  if (raw.keepout_zones != null) {
    if (!Array.isArray(raw.keepout_zones)) errors.push("keepout_zones");
    else {
      const zones: KeepoutZone[] = [];
      for (const [i, item] of raw.keepout_zones.entries()) {
        const zp = `keepout_zones[${String(i)}]`;
        if (!isObj(item) || typeof item.kind !== "string" || !KEEPOUT_KIND_SET.has(item.kind)) {
          errors.push(`${zp}.kind`);
          continue;
        }
        const hasRect = item.rect != null;
        const hasCircle = item.circle != null;
        if (hasRect === hasCircle) {
          errors.push(`${zp}: rect xor circle required`);
          continue;
        }
        const zone: KeepoutZone = { kind: item.kind as KeepoutZoneKind };
        if (item.enforcement != null) {
          if (typeof item.enforcement === "string" && KEEPOUT_ENF_SET.has(item.enforcement)) {
            zone.enforcement = item.enforcement as KeepoutEnforcement;
          } else errors.push(`${zp}.enforcement`);
        }
        if (hasRect) {
          const r = parseShapeRect(item.rect, false, `${zp}.rect`, errors);
          if (r) zone.rect = r;
        } else {
          const c = parseShapeCircle(item.circle, `${zp}.circle`, errors);
          if (c) zone.circle = c;
        }
        const zcr = readOptNum(item, "corner_radius_mm", isNonNeg, zp, errors);
        if (zcr !== undefined) zone.corner_radius_mm = zcr;
        zones.push(zone);
      }
      if (zones.length > 0) shape.keepout_zones = zones;
    }
  }

  if (raw.laminate_zone != null) {
    if (!isObj(raw.laminate_zone)) errors.push("laminate_zone");
    else if (
      raw.laminate_zone.outside_printable !== undefined &&
      typeof raw.laminate_zone.outside_printable !== "boolean"
    ) {
      errors.push("laminate_zone.outside_printable");
    } else {
      const outside = Boolean(raw.laminate_zone.outside_printable);
      const region = parseShapeRect(
        raw.laminate_zone.region,
        outside,
        "laminate_zone.region",
        errors,
      );
      if (region) shape.laminate_zone = outside ? { region, outside_printable: true } : { region };
    }
  }

  if (raw.tab != null) {
    if (!isObj(raw.tab) || typeof raw.tab.edge !== "string" || !EDGE_SET.has(raw.tab.edge)) {
      errors.push("tab.edge");
    } else {
      const tab: FolderTabSpec = { edge: raw.tab.edge as ShapeEdge };
      const span = readOptNum(raw.tab, "span_mm", isPos, "tab", errors);
      const depth = readOptNum(raw.tab, "depth_mm", isPos, "tab", errors);
      const off = readOptNum(raw.tab, "offset_mm", isNonNeg, "tab", errors);
      const tcr = readOptNum(raw.tab, "corner_radius_mm", isNonNeg, "tab", errors);
      if (span !== undefined) tab.span_mm = span;
      if (depth !== undefined) tab.depth_mm = depth;
      if (off !== undefined) tab.offset_mm = off;
      if (tcr !== undefined) tab.corner_radius_mm = tcr;
      shape.tab = tab;
    }
  }

  if (raw.manual_cut_lines != null) {
    if (!isObj(raw.manual_cut_lines) || typeof raw.manual_cut_lines.supported !== "boolean") {
      errors.push("manual_cut_lines.supported");
    } else {
      const spec: ManualCutLinesSpec = { supported: raw.manual_cut_lines.supported };
      if (raw.manual_cut_lines.shapes != null) {
        if (!Array.isArray(raw.manual_cut_lines.shapes)) errors.push("manual_cut_lines.shapes");
        else {
          const validShapes: ManualCutLineShape[] = [];
          for (const s of raw.manual_cut_lines.shapes) {
            if (typeof s === "string" && CUT_SHAPE_SET.has(s)) {
              validShapes.push(s as ManualCutLineShape);
            } else errors.push("manual_cut_lines.shapes");
          }
          if (validShapes.length > 0) spec.shapes = validShapes;
        }
      }
      const inset = readOptNum(
        raw.manual_cut_lines,
        "min_edge_inset_mm",
        isNonNeg,
        "manual_cut_lines",
        errors,
      );
      if (inset !== undefined) spec.min_edge_inset_mm = inset;
      shape.manual_cut_lines = spec;
    }
  }

  if (raw.multi_column != null) {
    if (
      !isObj(raw.multi_column) ||
      !isFin(raw.multi_column.columns) ||
      !Number.isInteger(raw.multi_column.columns) ||
      raw.multi_column.columns < 2 ||
      raw.multi_column.columns > 255 ||
      !isNonNeg(raw.multi_column.cross_gap_mm)
    ) {
      errors.push("multi_column");
    } else {
      shape.multi_column = {
        columns: raw.multi_column.columns,
        cross_gap_mm: raw.multi_column.cross_gap_mm,
      };
    }
  }

  return errors.length === 0 ? { shape, errors } : { shape: null, errors };
}

export function validateLabelShape(raw: unknown): LabelShapeValidationResult {
  const { errors } = parseLabelShapeWithErrors(raw);
  return { valid: errors.length === 0, errors };
}

export function parseLabelShape(raw: unknown): LabelShape | null {
  return parseLabelShapeWithErrors(raw).shape;
}

/**
 * Resolves a `LabelShape` from a backend `PrintProfile`, preferring `profile.label_shape`
 * and falling back to legacy `media_shape` (accepting `"rectangle"` alias) and
 * `center_hole_no_print_mm` when `label_shape` is absent.
 */
export function resolveProfileLabelShape(
  profile: LabelShapeProfileLike | null | undefined,
  adapter?: string | null,
): LabelShape | null {
  if (!profile) return null;
  if (profile.label_shape != null) {
    const parsed = parseLabelShape(profile.label_shape);
    if (parsed) return parsed;
  }
  const raw =
    typeof profile.media_shape === "string" ? profile.media_shape.trim().toLowerCase() : "";
  const normalized = raw === "rectangle" ? "rectangular" : raw;
  const holeDia = isPos(profile.center_hole_no_print_mm) ? profile.center_hole_no_print_mm : null;
  const effectiveAdapter = profile.adapter ?? adapter;
  if (
    isUserSuppliedRollAdapter(effectiveAdapter) &&
    normalized === "rectangular" &&
    holeDia === null
  ) {
    // On user-supplied roll printers (TD/RJ, FBPL), media_shape="rectangular" only marks die-cut
    // sensing; leave device shape unset so user-selected document label_shape takes effect.
    return null;
  }
  if (isLabelShapeKind(normalized)) {
    return holeDia !== null
      ? { kind: normalized, center_hole: { diameter_mm: holeDia } }
      : { kind: normalized };
  }
  return holeDia !== null ? { kind: "round", center_hole: { diameter_mm: holeDia } } : null;
}

/**
 * Precedence rule: loaded device supply shape wins whenever the active profile reports one;
 * otherwise (offline or profile without shape metadata) fall back to the shape saved on the document.
 */
export function resolveEffectiveLabelShape(params: {
  readonly profile?: LabelShapeProfileLike | null;
  readonly documentShape?: unknown;
  readonly adapter?: string | null;
}): EffectiveLabelShapeResult {
  const deviceShape = resolveProfileLabelShape(params.profile, params.adapter);
  if (deviceShape) return { shape: deviceShape, source: "device" };
  const docShape = parseLabelShape(params.documentShape);
  if (docShape) return { shape: docShape, source: "document" };
  return { shape: null, source: "none" };
}

const SHAPE_NUM_EPS = 1e-6;

function optNumEq(a: number | undefined, b: number | undefined): boolean {
  if (a === undefined && b === undefined) return true;
  if (a === undefined || b === undefined) return false;
  return Math.abs(a - b) <= SHAPE_NUM_EPS;
}

function shapeRectEq(a: ShapeRect | undefined, b: ShapeRect | undefined): boolean {
  if (!a && !b) return true;
  if (!a || !b) return false;
  return (
    optNumEq(a.feed_start_mm, b.feed_start_mm) &&
    optNumEq(a.feed_end_mm, b.feed_end_mm) &&
    optNumEq(a.cross_start_mm, b.cross_start_mm) &&
    optNumEq(a.cross_end_mm, b.cross_end_mm)
  );
}

function shapeCircleEq(a: ShapeCircle | undefined, b: ShapeCircle | undefined): boolean {
  if (!a && !b) return true;
  if (!a || !b) return false;
  return (
    optNumEq(a.diameter_mm, b.diameter_mm) &&
    optNumEq(a.feed_mm, b.feed_mm) &&
    optNumEq(a.cross_mm, b.cross_mm)
  );
}

function arrEq<T>(
  a: readonly T[] | undefined,
  b: readonly T[] | undefined,
  itemEq: (x: T, y: T) => boolean,
): boolean {
  const la = a?.length ?? 0;
  const lb = b?.length ?? 0;
  if (la !== lb) return false;
  if (la === 0) return true;
  return (a as readonly T[]).every((item, idx) => itemEq(item, (b as readonly T[])[idx] as T));
}

/**
 * Structural equality between two `LabelShape` values (or null/undefined).
 * Normalizes via `parseLabelShape` so omitted vs empty optional collections match cleanly.
 */
export function labelShapesEqual(
  rawA: LabelShape | null | undefined,
  rawB: LabelShape | null | undefined,
): boolean {
  const a = rawA == null ? null : parseLabelShape(rawA);
  const b = rawB == null ? null : parseLabelShape(rawB);
  if (a === b) return true;
  if (!a || !b) return false;
  if (a.kind !== b.kind || !optNumEq(a.corner_radius_mm, b.corner_radius_mm)) return false;
  if (Boolean(a.center_hole) !== Boolean(b.center_hole)) return false;
  if (
    a.center_hole &&
    b.center_hole &&
    (!optNumEq(a.center_hole.diameter_mm, b.center_hole.diameter_mm) ||
      !optNumEq(a.center_hole.feed_offset_mm, b.center_hole.feed_offset_mm) ||
      !optNumEq(a.center_hole.cross_offset_mm, b.center_hole.cross_offset_mm))
  ) {
    return false;
  }
  if (Boolean(a.tails) !== Boolean(b.tails)) return false;
  if (
    a.tails &&
    b.tails &&
    (!optNumEq(a.tails.leading_mm, b.tails.leading_mm) ||
      !optNumEq(a.tails.trailing_mm, b.tails.trailing_mm) ||
      !optNumEq(a.tails.leading_width_mm, b.tails.leading_width_mm) ||
      !optNumEq(a.tails.trailing_width_mm, b.tails.trailing_width_mm))
  ) {
    return false;
  }
  if (
    !arrEq(
      a.folds,
      b.folds,
      (x, y) =>
        x.position_axis === y.position_axis &&
        optNumEq(x.position_mm, y.position_mm) &&
        optNumEq(x.position_ratio, y.position_ratio) &&
        x.style === y.style &&
        Boolean(x.invert_back_panel) === Boolean(y.invert_back_panel),
    )
  ) {
    return false;
  }
  if (
    !arrEq(
      a.keepout_zones,
      b.keepout_zones,
      (x, y) =>
        x.kind === y.kind &&
        x.enforcement === y.enforcement &&
        shapeRectEq(x.rect, y.rect) &&
        shapeCircleEq(x.circle, y.circle) &&
        optNumEq(x.corner_radius_mm, y.corner_radius_mm),
    )
  ) {
    return false;
  }
  if (Boolean(a.laminate_zone) !== Boolean(b.laminate_zone)) return false;
  if (
    a.laminate_zone &&
    b.laminate_zone &&
    (Boolean(a.laminate_zone.outside_printable) !== Boolean(b.laminate_zone.outside_printable) ||
      !shapeRectEq(a.laminate_zone.region, b.laminate_zone.region))
  ) {
    return false;
  }
  if (Boolean(a.tab) !== Boolean(b.tab)) return false;
  if (
    a.tab &&
    b.tab &&
    (a.tab.edge !== b.tab.edge ||
      !optNumEq(a.tab.span_mm, b.tab.span_mm) ||
      !optNumEq(a.tab.depth_mm, b.tab.depth_mm) ||
      !optNumEq(a.tab.offset_mm, b.tab.offset_mm) ||
      !optNumEq(a.tab.corner_radius_mm, b.tab.corner_radius_mm))
  ) {
    return false;
  }
  if (Boolean(a.manual_cut_lines) !== Boolean(b.manual_cut_lines)) return false;
  if (
    a.manual_cut_lines &&
    b.manual_cut_lines &&
    (a.manual_cut_lines.supported !== b.manual_cut_lines.supported ||
      !optNumEq(a.manual_cut_lines.min_edge_inset_mm, b.manual_cut_lines.min_edge_inset_mm) ||
      !arrEq(a.manual_cut_lines.shapes, b.manual_cut_lines.shapes, (x, y) => x === y))
  ) {
    return false;
  }
  if (Boolean(a.multi_column) !== Boolean(b.multi_column)) return false;
  if (
    a.multi_column &&
    b.multi_column &&
    (a.multi_column.columns !== b.multi_column.columns ||
      !optNumEq(a.multi_column.cross_gap_mm, b.multi_column.cross_gap_mm))
  ) {
    return false;
  }
  return true;
}
