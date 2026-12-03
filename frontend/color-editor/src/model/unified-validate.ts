import { BICOLOR_BLACK, BICOLOR_WHITE, normalizeHexColor } from "./color-ops.ts";
import { isColorAllowedInMode } from "./color-rules.ts";
import { isIdentityFilter } from "./filters.ts";
import * as V2 from "./schema.ts";
import { validateGroupTree } from "./unified-groups.ts";
import * as S from "./unified-schema.ts";
import {
  inInt,
  inNum,
  isDataImg,
  isSafeAsset,
  isSymbologyId,
  isValidGuideId,
  isValidLocalDateTime,
  type Rec,
  validateBarcodeOptionsObj,
  validateMonoImageSettings,
  validateSequenceSpec,
  validateTableCellBarcode,
  validateTableCellImage,
} from "./unified-validate-helpers.ts";
import type { ValidationIssue } from "./validation.ts";
import {
  hasControlChars,
  IDENTIFIER_RE,
  isFiniteNumber,
  isOneOf,
  isRecord,
  validateCropRect,
  validateImageFilter,
} from "./validation-objects.ts";

export type UnifiedValidationErrorCode =
  | "DOC_NOT_OBJECT"
  | "SCHEMA_VERSION_UNSUPPORTED"
  | "COLOR_MODE_INVALID"
  | "CANVAS_INVALID"
  | "CANVAS_SIZE_OUT_OF_RANGE"
  | "CANVAS_DPI_INVALID"
  | "CANVAS_PIXEL_BUDGET_EXCEEDED"
  | "CANVAS_MARGIN_EXCEEDS_SIZE"
  | "BACKGROUND_INVALID"
  | "BACKGROUND_NOT_ALLOWED_IN_MODE"
  | "PAGE_FRAME_INVALID"
  | "GROUPS_INVALID"
  | "GROUP_TREE_INVALID"
  | "OBJECTS_NOT_ARRAY"
  | "OBJECTS_COUNT_EXCEEDED"
  | "OBJECT_NOT_OBJECT"
  | "OBJECT_ID_INVALID"
  | "OBJECT_ID_DUPLICATE"
  | "OBJECT_TYPE_UNKNOWN"
  | "OBJECT_GEOMETRY_INVALID"
  | "OBJECT_ROTATION_OUT_OF_RANGE"
  | "OBJECT_OPACITY_OUT_OF_RANGE"
  | "OBJECT_OPACITY_NOT_ALLOWED_IN_MODE"
  | "OBJECT_INVALID"
  | "TEXT_CONTENT_TOO_LONG"
  | "TEXT_INVALID"
  | "TEXT_DECO_NOT_ALLOWED_IN_MODE"
  | "DATETIME_INVALID"
  | "BARCODE_INVALID"
  | "BARCODE_FLIP_UNSUPPORTED"
  | "IMAGE_SOURCE_INVALID"
  | "IMAGE_DIMENSIONS_INVALID"
  | "IMAGE_FILTER_NOT_ALLOWED_IN_MODE"
  | "IMAGE_INVALID"
  | "SHAPE_INVALID"
  | "LINE_INVALID"
  | "SYMBOL_INVALID"
  | "STICKER_INVALID"
  | "FRAME_INVALID"
  | "TABLE_GROUPS_INVALID"
  | "TABLE_CELL_INVALID"
  | "IMAGE_SETTINGS_INVALID"
  | "SEQUENCE_INVALID"
  | "GUIDES_INVALID"
  | "GUIDE_REGIONS_INVALID"
  | "PRINT_PREFS_INVALID"
  | "COLOR_INVALID"
  | "COLOR_NOT_ALLOWED_IN_MODE";

export interface UnifiedValidationIssue {
  code: UnifiedValidationErrorCode;
  path: string;
  params?: Record<string, string | number | boolean>;
}

export interface UnifiedValidationResult {
  valid: boolean;
  issues: UnifiedValidationIssue[];
}

type Code = UnifiedValidationErrorCode;
type Params = Record<string, string | number | boolean>;

const MAX_EDGE_DOTS = 20_000;
const MAX_PIXEL_BUDGET = 16_000_000;
const MAX_ASSET_PX = 16_384;
const SPEC_RE = /^([a-zA-Z0-9_,]+)(\?)?:([bnisce])(?:\(([^)]*)\))?$/;
const SYMBOL_ID_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const TABLE_REGIONS = ["outer", "inner_h", "inner_v"] as const;

const ENUMS: Record<string, readonly string[]> = {
  orient: S.UNIFIED_ORIENTATIONS,
  lenMode: S.UNIFIED_LENGTH_MODES,
  mediaSelMode: S.UNIFIED_MEDIA_SELECTION_MODES,
  margin: V2.MARGIN_PRESETS,
  fit: V2.IMAGE_FIT_MODES,
  trim: V2.TRIM_SHAPES,
  bicolorImg: V2.BICOLOR_IMAGE_MODES,
  align: S.UNIFIED_TEXT_ALIGNS,
  valign: S.UNIFIED_TEXT_VALIGNS,
  baseline: S.UNIFIED_TEXT_BASELINES,
  tpath: S.UNIFIED_TEXT_PATHS,
  tbox: S.UNIFIED_TEXT_BOX_MODES,
  tbg: S.UNIFIED_TEXT_BG_FILLS,
  meff: S.UNIFIED_MONO_TEXT_EFFECTS,
  dtUpd: S.UNIFIED_DATETIME_UPDATE_MODES,
  dtUnit: S.UNIFIED_DATETIME_OFFSET_UNITS,
  bcSize: S.UNIFIED_BARCODE_SIZE_MODES,
  shape: S.UNIFIED_SHAPE_KINDS,
  arc: S.UNIFIED_ARC_KINDS,
  fill: S.UNIFIED_FILL_PATTERNS,
  line: S.UNIFIED_LINE_STYLES,
  cap: S.UNIFIED_LINE_CAPS,
  frame: S.UNIFIED_MONO_FRAME_IDS,
  tBorder: S.UNIFIED_TABLE_BORDER_STYLES,
  tCell: S.UNIFIED_TABLE_CELL_KINDS,
  printMode: V2.VC500W_PRINT_MODES,
};

const SPECS = {
  canvas:
    "type_id:s(128,nc) orientation:e(orient) length_mode:e(lenMode) margin_preset:e(margin) margin_uniform:b bleed_mm:n(0,5)",
  margins: "top,right,bottom,left:n(0,500)",
  pattern:
    "pattern_id:s(128,id) scale:n(0.1,10) rotation_deg:n(-360,360) primary_color,secondary_color:c",
  pageFrame:
    "frame_id:s(128,id) inset_mm:n(0,50) stroke_scale:n(0.1,10) primary_color,secondary_color:c",
  text: "font_family:s(200,req) bold,italic,underline,double_underline,strike,double_strike,vertical,wrap_text,fix_frame_size,keep_aspect,thousand_sep,invert_text:b mono_shadow,auto_fit?:b align:e(align) valign:e(valign) baseline:e(baseline) text_path:e(tpath) text_box_mode:e(tbox) background_fill:e(tbg) mono_effect:e(meff) font_size_mm:n(0,200,gt) line_height:n(0.5,5) letter_spacing_mm:n(-50,200) text_scale_x,text_scale_y:n(0.1,4) arc_radius_mm:n(0,1000,gt) outline_width_mm:n(0.1,2) mono_shadow_x_mm,mono_shadow_y_mm?:n(-20,20) color:c",
  dragBox:
    "max_font_size_mm?:n(0.5,200) max_text_width_mm?:n(1,1000) max_char_spacing_mm?:n(0,50) variable_length?:b",
  autoFitAnchor: "x_mm,y_mm:n(-10000,10000)",
  deco: "stroke_width_mm,shadow_blur_mm:n(0,20) shadow_opacity:n(0,1) shadow_offset_x_mm,shadow_offset_y_mm:n(-100,100)",
  dt: "dt_format:s(120,req) dt_update_mode:e(dtUpd) dt_offset_field_unit:e(dtUnit) dt_half_width:b dt_offset_field:s(500)",
  dtOff: "years,months,weeks,days,hours,minutes:i(-9999,9999)",
  bcPart: "enabled:b start:i(0,1000) length:i(1,1000) field:s(50)",
  img: "fit:e(fit) trim_shape:e(trim) bicolor_mode:e(bicolorImg) transparent_bg:b",
  shape:
    "shape_kind:e(shape) arc_kind:e(arc) fill_pattern:e(fill) line_style:e(line) sides:i(3,60) star:b legacy_star_stroke?:b radius_mm:n(0,200) radius_y_mm?:n(0,200) star_ratio:n(0,100) start_angle,end_angle:n(-360,720) pattern_spacing_mm?:n(0.4,20) stroke_width_mm:n(0,50) pattern_color?:c",
  line: "stroke_width_mm:n(0,50,gt) cap_angle:n(1,80) cap_length_mm:n(0.1,8) line_style:e(line) start_cap,end_cap:e(cap) stroke_color:c",
  frame: "frame_id:e(frame) stroke_mm:n(0.1,3) corner_mm?:n(0.5,20) color:c",
  group: `id:s(128,id) name:s(${S.UNIFIED_MAX_OBJECT_NAME_LENGTH},nc) collapsed,visible,locked:b`,
  objBase: `name:s(${S.UNIFIED_MAX_OBJECT_NAME_LENGTH},nc) flip_x,flip_y,visible,locked:b edit_locked?:b`,
  objGeom: "x_mm,y_mm:n(-10000,10000) width_mm,height_mm:n(0,10000,gt)",
  table: `name?:s(${S.UNIFIED_MAX_OBJECT_NAME_LENGTH},nc) x_mm,y_mm:n(-10000,10000) width_mm,height_mm:n(0,10000,gt) line_width_mm:n(0.05,10) font_size_mm:n(0.5,200) padding_mm:n(0,50) line_style:e(line) line_color?:c lock_table_size,lock_cell_size,collapsed?:b`,
  tBorder: "style:e(tBorder) width_mm:n(0.05,10) color?:c",
  region: `x_mm,y_mm:n(-10000,10000) width_mm,height_mm:n(0,10000,gt) name?:s(${S.UNIFIED_MAX_OBJECT_NAME_LENGTH},nc)`,
} as const;

const jp = (p: string, k?: string): string => (k ? (p ? `${p}.${k}` : k) : p);

class Validator {
  readonly issues: UnifiedValidationIssue[] = [];
  mode: S.UnifiedColorMode = "monochrome";
  readonly errFn = (code: Code, path: string, params?: Params): void => {
    this.err(code, path, params);
  };
  err(code: Code, path: string, params?: Params): void {
    this.issues.push(params ? { code, path, params } : { code, path });
  }
  ok(cond: boolean, code: Code, path: string, params?: Params): void {
    if (!cond) this.err(code, path, params);
  }
  rec(v: unknown, code: Code, path: string): Rec | null {
    if (isRecord(v)) return v;
    this.err(code, path);
    return null;
  }
  scope(code: Code, p: string): (cond: boolean, k?: string, params?: Params) => void {
    return (cond, k, params) => {
      if (!cond) this.err(code, jp(p, k), params);
    };
  }

  eachRec(
    raw: unknown,
    p: string,
    code: Code,
    max: number,
    fn: (o: Rec, ip: string) => void,
  ): void {
    if (!Array.isArray(raw) || raw.length > max) {
      this.err(code, p);
      return;
    }
    for (const [i, item] of raw.entries()) {
      const ip = `${p}[${String(i)}]`;
      const o = this.rec(item, code, ip);
      if (o) fn(o, ip);
    }
  }

  spec(o: Rec, p: string, code: Code, dsl: string): void {
    for (const tok of dsl.trim().split(/\s+/)) {
      const m = SPEC_RE.exec(tok);
      if (!m) throw new Error(`Invalid validator spec token: ${tok}`);
      const keys = m[1]?.split(",") ?? [];
      const opt = m[2] === "?";
      const kind = m[3];
      const args = m[4] ? m[4].split(",") : [];
      for (const k of keys) {
        const v = o[k];
        if (opt && v === undefined) continue;
        const fp = jp(p, k);
        if (kind === "b") this.ok(typeof v === "boolean", code, fp);
        else if (kind === "c") this.color(v, fp);
        else if (kind === "e") {
          const list = ENUMS[args[0] ?? ""];
          if (!list) throw new Error(`Unknown enum in spec: ${args[0] ?? ""}`);
          this.ok(isOneOf(list, v), code, fp);
        } else if (kind === "n")
          this.ok(inNum(v, Number(args[0]), Number(args[1]), args[2] === "gt"), code, fp);
        else if (kind === "i") this.ok(inInt(v, Number(args[0]), Number(args[1])), code, fp);
        else {
          const fl = args[1];
          const valid =
            typeof v === "string" &&
            v.length <= Number(args[0]) &&
            (fl !== "req" || (v.trim().length > 0 && !hasControlChars(v))) &&
            (fl !== "nc" || !hasControlChars(v)) &&
            (fl !== "id" || IDENTIFIER_RE.test(v));
          this.ok(valid, code, fp);
        }
      }
    }
  }

  color(
    v: unknown,
    path: string,
    mode = this.mode,
    opts: { allowNone?: boolean; barcode?: boolean; whiteOnly?: boolean } = {},
  ): void {
    if (opts.allowNone && v === "none") return;
    const hex = typeof v === "string" ? normalizeHexColor(v) : null;
    if (hex?.length !== 7) {
      this.err("COLOR_INVALID", path);
      return;
    }
    const bad =
      (opts.whiteOnly && hex !== BICOLOR_WHITE) ||
      (opts.barcode && mode !== "full_color" && hex !== BICOLOR_BLACK) ||
      !isColorAllowedInMode(hex, mode);
    if (bad) this.err("COLOR_NOT_ALLOWED_IN_MODE", path, { color: hex, mode });
  }

  crop(v: unknown, path: string): void {
    const tmp: ValidationIssue[] = [];
    validateCropRect(v, path, tmp);
    this.ok(tmp.length === 0, "IMAGE_INVALID", path);
  }

  filter(v: unknown, path: string): void {
    const tmp: ValidationIssue[] = [];
    validateImageFilter(v, path, tmp);
    if (tmp.length > 0) this.err("IMAGE_INVALID", path);
    else if (this.mode !== "full_color" && !isIdentityFilter(v as V2.ImageFilterSpec))
      this.err("IMAGE_FILTER_NOT_ALLOWED_IN_MODE", path, { mode: this.mode });
  }

  dash(v: unknown, path: string, code: Code): void {
    if (!Array.isArray(v) || v.length > S.UNIFIED_MAX_DASH_SEGMENTS) {
      this.err(code, path);
      return;
    }
    for (const [i, seg] of v.entries())
      this.ok(isFiniteNumber(seg) && seg >= 0, code, `${path}[${String(i)}]`);
  }

  canvas(raw: unknown): void {
    const o = this.rec(raw, "CANVAS_INVALID", "canvas");
    if (!o) return;
    const sizeOk = inNum(o.width_mm, 1, 1000) && inNum(o.height_mm, 1, 1000);
    const dpiOk = inNum(o.dpi, 72, 1200);
    this.ok(sizeOk, "CANVAS_SIZE_OUT_OF_RANGE", "canvas");
    this.ok(dpiOk, "CANVAS_DPI_INVALID", "canvas.dpi");
    if (sizeOk && dpiOk) {
      const pxW = Math.ceil(((o.width_mm as number) * (o.dpi as number)) / 25.4);
      const pxH = Math.ceil(((o.height_mm as number) * (o.dpi as number)) / 25.4);
      this.ok(
        pxW <= MAX_EDGE_DOTS && pxH <= MAX_EDGE_DOTS && pxW * pxH <= MAX_PIXEL_BUDGET,
        "CANVAS_PIXEL_BUDGET_EXCEEDED",
        "canvas",
      );
    }
    this.spec(o, "canvas", "CANVAS_INVALID", SPECS.canvas);
    const m = this.rec(o.margins_mm, "CANVAS_INVALID", "canvas.margins_mm");
    if (!m) return;
    this.spec(m, "canvas.margins_mm", "CANVAS_INVALID", SPECS.margins);
    if (sizeOk && [m.top, m.right, m.bottom, m.left].every((x) => inNum(x, 0, 500))) {
      this.ok(
        (m.left as number) + (m.right as number) < (o.width_mm as number) &&
          (m.top as number) + (m.bottom as number) < (o.height_mm as number),
        "CANVAS_MARGIN_EXCEEDS_SIZE",
        "canvas.margins_mm",
      );
    }
    if (o.media_selection !== undefined) {
      this.mediaSelection(o.media_selection);
    }
  }

  mediaSelection(raw: unknown): void {
    const p = "canvas.media_selection";
    const ms = this.rec(raw, "CANVAS_INVALID", p);
    if (!ms) return;
    this.spec(
      ms,
      p,
      "CANVAS_INVALID",
      "mode:e(mediaSelMode) adapter?:s(64,nc) media_id?:s(128,nc) label?:s(128,nc) kind?:s(64,nc) custom?:b",
    );
    if (ms.width_mm !== undefined && ms.width_mm !== null) {
      this.ok(inNum(ms.width_mm, 0, 1000, true), "CANVAS_INVALID", `${p}.width_mm`);
    }
    if (ms.length_mm !== undefined && ms.length_mm !== null) {
      this.ok(inNum(ms.length_mm, 0, 1000, true), "CANVAS_INVALID", `${p}.length_mm`);
    }
    if (ms.media_type !== undefined && ms.media_type !== null) {
      this.ok(inInt(ms.media_type, 0, 255), "CANVAS_INVALID", `${p}.media_type`);
    }
    if (ms.media_code !== undefined && ms.media_code !== null) {
      this.ok(
        typeof ms.media_code === "string" &&
          ms.media_code.length <= 64 &&
          !hasControlChars(ms.media_code),
        "CANVAS_INVALID",
        `${p}.media_code`,
      );
    }
  }

  background(raw: unknown): void {
    const bg = this.rec(raw, "BACKGROUND_INVALID", "background");
    if (!bg) return;
    if (bg.kind === "color") {
      this.color(bg.color, "background.color", this.mode, {
        whiteOnly: this.mode === "monochrome",
      });
    } else if (bg.kind === "pattern") {
      this.ok(this.mode !== "monochrome", "BACKGROUND_NOT_ALLOWED_IN_MODE", "background.kind", {
        mode: this.mode,
      });
      this.spec(bg, "background", "BACKGROUND_INVALID", SPECS.pattern);
    } else if (bg.kind === "image") {
      this.ok(this.mode === "full_color", "BACKGROUND_NOT_ALLOWED_IN_MODE", "background.kind", {
        mode: this.mode,
      });
      this.ok(isSafeAsset(bg.asset_id), "IMAGE_SOURCE_INVALID", "background.asset_id");
      this.spec(bg, "background", "IMAGE_INVALID", "fit:e(fit)");
      this.spec(bg, "background", "OBJECT_OPACITY_OUT_OF_RANGE", "opacity:n(0,1)");
      this.crop(bg.crop_rect, "background.crop_rect");
      this.filter(bg.filter, "background.filter");
    } else this.err("BACKGROUND_INVALID", "background.kind");
  }

  pageFrame(raw: unknown): void {
    if (raw === null) return;
    const f = this.rec(raw, "PAGE_FRAME_INVALID", "page_frame");
    if (f) this.spec(f, "page_frame", "PAGE_FRAME_INVALID", SPECS.pageFrame);
  }

  textCommon(o: Rec, p: string): void {
    const chk = this.scope("TEXT_INVALID", p);
    this.spec(o, p, "TEXT_INVALID", SPECS.text);
    chk(
      isFiniteNumber(o.arc_degrees) &&
        Math.abs(o.arc_degrees) >= 1 &&
        Math.abs(o.arc_degrees) <= 330,
      "arc_degrees",
    );
    if (o.drag_box != null) {
      const db = this.rec(o.drag_box, "TEXT_INVALID", `${p}.drag_box`);
      if (db) this.spec(db, `${p}.drag_box`, "TEXT_INVALID", SPECS.dragBox);
    }
    if (o.auto_fit_anchor != null) {
      const anchor = this.rec(o.auto_fit_anchor, "TEXT_INVALID", `${p}.auto_fit_anchor`);
      if (anchor) this.spec(anchor, `${p}.auto_fit_anchor`, "TEXT_INVALID", SPECS.autoFitAnchor);
    }
    this.color(
      o.background_color,
      `${p}.background_color`,
      o.background_fill === "solid" ? this.mode : "full_color",
    );
    const deco = this.rec(o.color_deco, "TEXT_INVALID", `${p}.color_deco`);
    if (!deco || !isOneOf(V2.TEXT_DECO_STYLES, deco.style)) {
      if (deco) this.err("TEXT_INVALID", `${p}.color_deco.style`);
      return;
    }
    const hasOut = deco.style === "outline" || deco.style === "shadow_outline";
    const hasShd = deco.style === "shadow" || deco.style === "shadow_outline";
    this.ok(
      !(this.mode === "monochrome" && deco.style !== "none") &&
        !(this.mode === "bicolor_black_red" && hasShd),
      "TEXT_DECO_NOT_ALLOWED_IN_MODE",
      `${p}.color_deco.style`,
      { mode: this.mode },
    );
    this.spec(deco, `${p}.color_deco`, "TEXT_INVALID", SPECS.deco);
    this.color(
      deco.stroke_color,
      `${p}.color_deco.stroke_color`,
      hasOut ? this.mode : "full_color",
    );
    this.color(
      deco.shadow_color,
      `${p}.color_deco.shadow_color`,
      hasShd ? this.mode : "full_color",
    );
  }

  dateTimeFields(o: Rec, p: string): void {
    const chk = this.scope("DATETIME_INVALID", p);
    this.spec(o, p, "DATETIME_INVALID", SPECS.dt);
    chk(
      typeof o.dt_fixed_value === "string" &&
        (o.dt_fixed_value === "" || isValidLocalDateTime(o.dt_fixed_value)),
      "dt_fixed_value",
    );
    chk(o.dt_offset_field_sign === 1 || o.dt_offset_field_sign === -1, "dt_offset_field_sign");
    const off = this.rec(o.dt_offset, "DATETIME_INVALID", `${p}.dt_offset`);
    if (off) this.spec(off, `${p}.dt_offset`, "DATETIME_INVALID", SPECS.dtOff);
  }

  typedObject(o: Rec, p: string): void {
    switch (o.type) {
      case "text":
        if (typeof o.content !== "string") this.err("TEXT_INVALID", `${p}.content`);
        else if (o.content.length > S.UNIFIED_MAX_TEXT_CONTENT_LENGTH)
          this.err("TEXT_CONTENT_TOO_LONG", `${p}.content`);
        this.textCommon(o, p);
        break;
      case "datetime":
        this.textCommon(o, p);
        this.dateTimeFields(o, p);
        break;
      case "barcode": {
        this.ok(o.flip_x !== true && o.flip_y !== true, "BARCODE_FLIP_UNSUPPORTED", p);
        this.ok(isSymbologyId(o.symbology), "BARCODE_INVALID", `${p}.symbology`);
        const sym = typeof o.symbology === "string" ? o.symbology : "";
        const dsl = `content:s(${S.UNIFIED_MAX_TEXT_CONTENT_LENGTH}) size_mode:e(bcSize) scale:i(1,8) bar_height:i(8,1000) narrow_bar_mm?:n(${sym === "MAXICODE" ? 0.5 : 0.1},25) bar_height_mm?:n(1,1000) include_text:b`;
        this.spec(o, p, "BARCODE_INVALID", dsl);
        this.color(o.color, `${p}.color`, this.mode, { barcode: true });
        validateBarcodeOptionsObj(sym, o.options, `${p}.options`, this.errFn);
        if (o.partial_sequence != null) {
          const ps = this.rec(o.partial_sequence, "BARCODE_INVALID", `${p}.partial_sequence`);
          if (ps) this.spec(ps, `${p}.partial_sequence`, "BARCODE_INVALID", SPECS.bcPart);
        }
        break;
      }
      case "image": {
        const hasAsset = isSafeAsset(o.asset_id);
        const hasInline = isDataImg(o.inline_source);
        const src = this.scope("IMAGE_SOURCE_INVALID", p);
        src(o.asset_id === null || hasAsset, "asset_id");
        src(o.inline_source == null || hasInline, "inline_source");
        src(o.inline_original == null || isDataImg(o.inline_original), "inline_original");
        src(hasAsset || hasInline);
        const dimDsl = `natural_width,natural_height:i(${hasAsset ? 1 : 0},${MAX_ASSET_PX})`;
        this.spec(o, p, "IMAGE_DIMENSIONS_INVALID", dimDsl);
        this.spec(o, p, "IMAGE_INVALID", SPECS.img);
        this.crop(o.crop_rect, `${p}.crop_rect`);
        this.filter(o.filter, `${p}.filter`);
        if (o.image_settings != null) {
          const ms = this.rec(o.image_settings, "IMAGE_SETTINGS_INVALID", `${p}.image_settings`);
          if (ms) validateMonoImageSettings(ms, `${p}.image_settings`, this.errFn);
        }
        break;
      }
      case "shape":
        this.spec(o, p, "SHAPE_INVALID", SPECS.shape);
        this.color(o.fill_color, `${p}.fill_color`, this.mode, { allowNone: true });
        if (o.pattern_bg !== undefined && o.pattern_bg !== "transparent" && o.pattern_bg !== "none")
          this.color(o.pattern_bg, `${p}.pattern_bg`);
        this.color(
          o.stroke_color,
          `${p}.stroke_color`,
          isFiniteNumber(o.stroke_width_mm) && o.stroke_width_mm > 0 ? this.mode : "full_color",
          { allowNone: true },
        );
        this.dash(o.dash, `${p}.dash`, "SHAPE_INVALID");
        break;
      case "line":
        this.spec(o, p, "LINE_INVALID", SPECS.line);
        this.dash(o.dash, `${p}.dash`, "LINE_INVALID");
        break;
      case "symbol":
        this.ok(
          typeof o.symbol_id === "string" &&
            o.symbol_id.length <= 64 &&
            SYMBOL_ID_RE.test(o.symbol_id),
          "SYMBOL_INVALID",
          `${p}.symbol_id`,
        );
        this.color(o.color, `${p}.color`);
        break;
      case "sticker": {
        this.spec(o, p, "STICKER_INVALID", "sticker_id:s(128,id)");
        const pal = this.rec(o.palette_overrides, "STICKER_INVALID", `${p}.palette_overrides`);
        if (pal) {
          const entries = Object.entries(pal);
          const minSlots = this.mode === "monochrome" ? 1 : 0;
          this.ok(
            entries.length >= minSlots && entries.length <= S.UNIFIED_MAX_STICKER_PALETTE_SLOTS,
            "STICKER_INVALID",
            `${p}.palette_overrides`,
          );
          for (const [slot, c] of entries) {
            if (slot.trim().length === 0 || hasControlChars(slot))
              this.err("STICKER_INVALID", `${p}.palette_overrides.${slot}`);
            else this.color(c, `${p}.palette_overrides.${slot}`);
          }
        }
        break;
      }
      case "frame":
        this.spec(o, p, "FRAME_INVALID", SPECS.frame);
        break;
    }
  }

  groups(raw: unknown): S.UnifiedGroupNode[] {
    const out: S.UnifiedGroupNode[] = [];
    this.eachRec(raw, "groups", "GROUPS_INVALID", S.UNIFIED_MAX_GROUP_COUNT, (g, p) => {
      this.spec(g, p, "GROUPS_INVALID", SPECS.group);
      if (g.parent_id !== null) this.spec(g, p, "GROUPS_INVALID", "parent_id:s(128,id)");
      out.push(g as unknown as S.UnifiedGroupNode);
    });
    return out;
  }

  objects(raw: unknown, groupIds: ReadonlySet<string>): S.UnifiedObject[] {
    if (!Array.isArray(raw)) {
      this.err("OBJECTS_NOT_ARRAY", "objects");
      return [];
    }
    this.ok(raw.length <= S.UNIFIED_MAX_OBJECT_COUNT, "OBJECTS_COUNT_EXCEEDED", "objects");
    const seen = new Set<string>();
    const out: S.UnifiedObject[] = [];
    for (const [i, rawItem] of raw.entries()) {
      const p = `objects[${String(i)}]`;
      const o = this.rec(rawItem, "OBJECT_NOT_OBJECT", p);
      if (!o) continue;
      if (typeof o.id !== "string" || !IDENTIFIER_RE.test(o.id))
        this.err("OBJECT_ID_INVALID", `${p}.id`);
      else if (seen.has(o.id) || groupIds.has(o.id))
        this.err("OBJECT_ID_DUPLICATE", `${p}.id`, { id: o.id });
      else seen.add(o.id);
      this.spec(o, p, "OBJECT_INVALID", SPECS.objBase);
      if (o.parent_id !== null) this.spec(o, p, "GROUP_TREE_INVALID", "parent_id:s(128,id)");
      this.spec(o, p, "OBJECT_GEOMETRY_INVALID", SPECS.objGeom);
      this.spec(o, p, "OBJECT_ROTATION_OUT_OF_RANGE", "rotation_deg:n(-360,360)");
      if (!inNum(o.opacity, 0, 1)) this.err("OBJECT_OPACITY_OUT_OF_RANGE", `${p}.opacity`);
      else if (this.mode !== "full_color" && o.opacity !== 1)
        this.err("OBJECT_OPACITY_NOT_ALLOWED_IN_MODE", `${p}.opacity`, { mode: this.mode });
      if (o.link_id != null) this.spec(o, p, "OBJECT_INVALID", "link_id:s(128,req)");
      if (o.table_group != null) this.spec(o, p, "OBJECT_INVALID", "table_group:s(128,id)");
      if (o.table_cell != null)
        this.ok(
          isRecord(o.table_cell) &&
            inInt(o.table_cell.row, 0, 100) &&
            inInt(o.table_cell.col, 0, 100),
          "OBJECT_INVALID",
          `${p}.table_cell`,
        );
      if (!isOneOf(S.UNIFIED_OBJECT_TYPES, o.type)) {
        this.err("OBJECT_TYPE_UNKNOWN", `${p}.type`);
        continue;
      }
      this.typedObject(o, p);
      out.push(o as unknown as S.UnifiedObject);
    }
    return out;
  }

  tableGroups(raw: unknown): void {
    const seen = new Set<string>();
    this.eachRec(
      raw,
      "table_groups",
      "TABLE_GROUPS_INVALID",
      S.UNIFIED_MAX_TABLE_GROUP_COUNT,
      (t, p) => {
        if (typeof t.id !== "string" || !IDENTIFIER_RE.test(t.id) || seen.has(t.id))
          this.err("TABLE_GROUPS_INVALID", `${p}.id`);
        else seen.add(t.id);
        if (!inInt(t.rows, 1, 20) || !inInt(t.columns, 1, 20) || t.rows * t.columns > 100) {
          this.err("TABLE_GROUPS_INVALID", `${p}.rows`);
          return;
        }
        const [rows, cols] = [t.rows, t.columns];
        this.spec(t, p, "TABLE_GROUPS_INVALID", SPECS.table);
        if (t.borders != null) {
          const b = this.rec(t.borders, "TABLE_GROUPS_INVALID", `${p}.borders`);
          if (b) {
            for (const [reg, spec] of Object.entries(b)) {
              if (!isOneOf(TABLE_REGIONS, reg) || !isRecord(spec))
                this.err("TABLE_GROUPS_INVALID", `${p}.borders.${reg}`);
              else this.spec(spec, `${p}.borders.${reg}`, "TABLE_GROUPS_INVALID", SPECS.tBorder);
            }
          }
        }
        const occ = new Set<string>();
        this.eachRec(t.cells, `${p}.cells`, "TABLE_CELL_INVALID", 100, (cell, cp) => {
          const ok =
            inInt(cell.row, 0, rows - 1) &&
            inInt(cell.col, 0, cols - 1) &&
            inInt(cell.rowspan, 1, rows - cell.row) &&
            inInt(cell.colspan, 1, cols - cell.col) &&
            typeof cell.text === "string" &&
            cell.text.length <= S.UNIFIED_MAX_TEXT_CONTENT_LENGTH;
          if (!ok) {
            this.err("TABLE_CELL_INVALID", cp);
            return;
          }
          this.spec(cell, cp, "TABLE_CELL_INVALID", "kind?:e(tCell)");
          if (cell.kind === "datetime") {
            const dt = this.rec(cell.datetime, "TABLE_CELL_INVALID", `${cp}.datetime`);
            if (dt) this.dateTimeFields(dt, `${cp}.datetime`);
          } else if (cell.kind === "barcode") {
            validateTableCellBarcode(cell.barcode, cp, this.errFn);
          } else if (cell.kind === "image") {
            validateTableCellImage(cell.image, cp, this.errFn, (v, fp) => this.crop(v, fp));
          }
          for (
            let r = cell.row as number;
            r < (cell.row as number) + (cell.rowspan as number);
            r++
          ) {
            for (
              let c = cell.col as number;
              c < (cell.col as number) + (cell.colspan as number);
              c++
            ) {
              const k = `${String(r)}:${String(c)}`;
              if (occ.has(k)) this.err("TABLE_CELL_INVALID", cp);
              occ.add(k);
            }
          }
        });
        if (Array.isArray(t.cells))
          this.ok(occ.size === rows * cols, "TABLE_CELL_INVALID", `${p}.cells`);
      },
    );
  }

  extras(doc: Rec): void {
    const ms = this.rec(doc.image_settings, "IMAGE_SETTINGS_INVALID", "image_settings");
    if (ms) validateMonoImageSettings(ms, "image_settings", this.errFn);
    validateSequenceSpec(doc.sequence, this.errFn);
    this.spec(doc, "", "GUIDES_INVALID", "guides_locked:b");
    const gIds = new Set<string>();
    this.eachRec(doc.guides, "guides", "GUIDES_INVALID", S.UNIFIED_MAX_GUIDES_COUNT, (g, gp) => {
      const ok =
        isValidGuideId(g.id) &&
        !gIds.has(g.id) &&
        (g.axis === "x" || g.axis === "y") &&
        inNum(g.pos_mm, 0, 1000);
      if (ok) gIds.add(g.id as string);
      else this.err("GUIDES_INVALID", gp);
    });
    const maxReg = S.UNIFIED_MAX_GUIDE_REGIONS_COUNT;
    this.eachRec(doc.guide_regions, "guide_regions", "GUIDE_REGIONS_INVALID", maxReg, (r, rp) =>
      this.spec(r, rp, "GUIDE_REGIONS_INVALID", SPECS.region),
    );
    this.spec(doc, "", "OBJECT_INVALID", "mirror_output:b");
    const prefs = this.rec(doc.print_prefs, "PRINT_PREFS_INVALID", "print_prefs");
    if (!prefs) return;
    const cuts = {
      bicolor_black_red: ["full", "none"] as const,
      full_color: ["full", "half"] as const,
      monochrome: V2.COLOR_PRINT_CUT_MODES,
    }[this.mode];
    this.spec(prefs, "print_prefs", "PRINT_PREFS_INVALID", "mode:e(printMode) brightness:i(-3,3)");
    this.ok(isOneOf(cuts, prefs.cut_mode), "PRINT_PREFS_INVALID", "print_prefs.cut_mode");
    const cb = prefs.color_balance;
    const cbOk = Array.isArray(cb) && cb.length === 3 && cb.every((x) => inInt(x, -3, 3));
    this.ok(cbOk, "PRINT_PREFS_INVALID", "print_prefs.color_balance");
  }
}

export function validateUnifiedDocument(doc: unknown): UnifiedValidationResult {
  const v = new Validator();
  if (!isRecord(doc)) {
    v.err("DOC_NOT_OBJECT", "");
    return { valid: false, issues: v.issues };
  }
  const sv = S.UNIFIED_DOCUMENT_SCHEMA_VERSION;
  if (doc.schema_version !== sv)
    v.err("SCHEMA_VERSION_UNSUPPORTED", "schema_version", { expected: sv });
  if (isOneOf(S.UNIFIED_COLOR_MODES, doc.color_mode)) v.mode = doc.color_mode;
  else v.err("COLOR_MODE_INVALID", "color_mode");
  v.canvas(doc.canvas);
  v.background(doc.background);
  v.pageFrame(doc.page_frame);
  const groups = v.groups(doc.groups);
  const groupIds = new Set(
    groups.map((g) => g.id).filter((id): id is string => typeof id === "string"),
  );
  const objects = v.objects(doc.objects, groupIds);
  if (Array.isArray(doc.groups) && Array.isArray(doc.objects)) {
    for (const gv of validateGroupTree(groups, objects))
      v.err("GROUP_TREE_INVALID", gv.groupId ? `groups.${gv.groupId}` : "groups", {
        reason: gv.code,
      });
  }
  v.tableGroups(doc.table_groups);
  v.extras(doc);
  return { valid: v.issues.length === 0, issues: v.issues };
}

export function assertValidUnifiedDocument(doc: unknown): asserts doc is S.UnifiedDocument {
  const r = validateUnifiedDocument(doc);
  if (!r.valid)
    throw new Error(
      `Invalid UnifiedDocument: ${r.issues.map((i) => `${i.code}@${i.path}`).join(", ")}`,
    );
}

export function extractUnifiedAssetReferences(doc: S.UnifiedDocument): string[] {
  const refs = new Set<string>();
  const add = (id: string | null | undefined) => {
    if (id) refs.add(id);
  };
  if (doc.background.kind === "image") add(doc.background.asset_id);
  for (const obj of doc.objects) if (obj.type === "image") add(obj.asset_id);
  for (const t of doc.table_groups)
    for (const c of t.cells) if (c.kind === "image") add(c.image?.asset_id);
  return [...refs].sort();
}
