import * as V2 from "./schema.ts";
import * as S from "./unified-schema.ts";
import type { UnifiedValidationErrorCode } from "./unified-validate.ts";
import {
  hasControlChars,
  IDENTIFIER_RE,
  isFiniteNumber,
  isOneOf,
  isRecord,
} from "./validation-objects.ts";

export type Rec = Record<string, unknown>;
export type ErrFn = (
  code: UnifiedValidationErrorCode,
  path: string,
  params?: Record<string, string | number | boolean>,
) => void;

const MAX_TARGET_EDGE = 20_000;
const MAX_TARGET_PIXELS = 16_000_000;
const MAX_SEQ_CHARS = 255;
const IMAGE_DATA_URL_RE = /^data:image\/(png|jpeg|webp);base64,/;
const RMQR_SIZE_RE = /^R((11|13)x27|(7|9|11|13|15|17)x(43|59|77|99|139))$/;
const NW7_GUARDS = new Set(["A", "B", "C", "D", "T", "N", "*", "E"]);
const DM_SHAPES = ["auto", "square", "rectangle"] as const;

export const inNum = (v: unknown, lo: number, hi: number, gt = false): v is number =>
  isFiniteNumber(v) && (gt ? v > lo : v >= lo) && v <= hi;

export const inInt = (v: unknown, lo: number, hi: number): v is number =>
  Number.isInteger(v) && (v as number) >= lo && (v as number) <= hi;

export const isSafeAsset = (s: unknown): s is string =>
  typeof s === "string" && IDENTIFIER_RE.test(s) && s !== "." && !s.includes("..");

export const isDataImg = (s: unknown): s is string =>
  typeof s === "string" && IMAGE_DATA_URL_RE.test(s);

export const isSymbologyId = (s: unknown): s is string =>
  typeof s === "string" && s.length <= 64 && IDENTIFIER_RE.test(s);

export function isValidLocalDateTime(value: string): boolean {
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2}))?)?$/.exec(value.trim());
  if (!m) return false;
  const [yr, mo, dy] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const [hr, mn, sc] = [m[4] ? Number(m[4]) : 0, m[5] ? Number(m[5]) : 0, m[6] ? Number(m[6]) : 0];
  if (mo < 1 || mo > 12 || hr > 23 || mn > 59 || sc > 59) return false;
  const leap = (yr % 4 === 0 && yr % 100 !== 0) || yr % 400 === 0;
  const maxD = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][mo - 1] ?? 0;
  return dy >= 1 && dy <= maxD;
}

export function validateMonoImageSettings(ms: Rec, p: string, err: ErrFn): void {
  const chk = (cond: boolean, key: string) => {
    if (!cond) err("IMAGE_SETTINGS_INVALID", `${p}.${key}`);
  };
  if (ms.algorithm !== undefined)
    chk(isOneOf(S.UNIFIED_MONO_IMAGE_ALGORITHMS, ms.algorithm), "algorithm");
  if (ms.fit !== undefined) chk(isOneOf(V2.IMAGE_FIT_MODES, ms.fit), "fit");
  if (ms.threshold !== undefined) chk(inInt(ms.threshold, 0, 255), "threshold");
  if (ms.brightness !== undefined) chk(inNum(ms.brightness, -1, 1), "brightness");
  if (ms.contrast !== undefined) chk(inNum(ms.contrast, 0.1, 3), "contrast");
  if (ms.gamma !== undefined) chk(inNum(ms.gamma, 0.2, 4), "gamma");
  if (ms.sharpen !== undefined) chk(inNum(ms.sharpen, 0, 2), "sharpen");
  if (ms.adaptive_window !== undefined) {
    chk(
      inInt(ms.adaptive_window, 3, 101) && (ms.adaptive_window as number) % 2 === 1,
      "adaptive_window",
    );
  }
  if (ms.adaptive_k !== undefined) chk(inNum(ms.adaptive_k, 0, 1), "adaptive_k");
  if (ms.invert !== undefined) chk(typeof ms.invert === "boolean", "invert");
  if (ms.auto_contrast !== undefined) chk(typeof ms.auto_contrast === "boolean", "auto_contrast");

  let tw: number | null = null;
  let th: number | null = null;
  if (ms.target_width !== undefined && ms.target_width !== null) {
    if (inInt(ms.target_width, 1, MAX_TARGET_EDGE)) tw = ms.target_width;
    else err("IMAGE_SETTINGS_INVALID", `${p}.target_width`);
  }
  if (ms.target_height !== undefined && ms.target_height !== null) {
    if (inInt(ms.target_height, 1, MAX_TARGET_EDGE)) th = ms.target_height;
    else err("IMAGE_SETTINGS_INVALID", `${p}.target_height`);
  }
  if (tw !== null && th !== null && tw * th > MAX_TARGET_PIXELS) {
    err("IMAGE_SETTINGS_INVALID", p);
  }
}

function validateNumericSeqFields(m: Rec, p: string, err: ErrFn): void {
  const chk = (cond: boolean, key: string) => {
    if (!cond) err("SEQUENCE_INVALID", `${p}.${key}`);
  };
  chk(S.UNIFIED_SEQUENCE_RADICES.includes(m.radix as 8 | 10 | 16), "radix");
  chk(inInt(m.start, -999_999_999, 999_999_999), "start");
  chk(typeof m.start_text === "string" && m.start_text.length <= 18, "start_text");
  chk(inInt(m.step, -999_999, 999_999), "step");
  chk(inInt(m.repeat, 1, 10_000), "repeat");
  chk(inInt(m.digits, 0, 16), "digits");
  chk(typeof m.zero_fill === "boolean", "zero_fill");
  chk(typeof m.thousand_sep === "boolean", "thousand_sep");
  chk(typeof m.limit === "string" && m.limit.length <= 32, "limit");
  chk(typeof m.format === "string" && m.format.length <= MAX_SEQ_CHARS, "format");
}

export function validateSequenceSpec(raw: unknown, err: ErrFn): void {
  if (!isRecord(raw)) {
    err("SEQUENCE_INVALID", "sequence");
    return;
  }
  const chk = (cond: boolean, key: string) => {
    if (!cond) err("SEQUENCE_INVALID", `sequence.${key}`);
  };
  chk(typeof raw.enabled === "boolean", "enabled");
  chk(typeof raw.field === "string" && raw.field.length <= 50, "field");
  chk(isOneOf(S.UNIFIED_SEQUENCE_MODES, raw.mode), "mode");
  validateNumericSeqFields(raw, "sequence", err);
  chk(typeof raw.prefix === "string" && raw.prefix.length <= 500, "prefix");
  chk(typeof raw.suffix === "string" && raw.suffix.length <= 500, "suffix");
  chk(typeof raw.alpha_start === "string" && raw.alpha_start.length <= 32, "alpha_start");
  chk(
    typeof raw.substring_template === "string" && raw.substring_template.length <= 500,
    "substring_template",
  );
  chk(inInt(raw.substring_start, 0, 500), "substring_start");
  chk(inInt(raw.substring_length, 1, 500), "substring_length");
  chk(isOneOf(S.UNIFIED_SEQUENCE_SUBSTRING_KINDS, raw.substring_kind), "substring_kind");
  chk(
    Number.isSafeInteger(raw.continue_offset) && (raw.continue_offset as number) >= 0,
    "continue_offset",
  );
  chk(typeof raw.reset_after_print === "boolean", "reset_after_print");
  chk(typeof raw.reset_per_record === "boolean", "reset_per_record");

  if (!Array.isArray(raw.segments) || raw.segments.length < 1 || raw.segments.length > 4) {
    err("SEQUENCE_INVALID", "sequence.segments");
    return;
  }
  for (const [i, item] of raw.segments.entries()) {
    const sp = `sequence.segments[${String(i)}]`;
    if (!isRecord(item)) {
      err("SEQUENCE_INVALID", sp);
      continue;
    }
    const schk = (cond: boolean, key: string) => {
      if (!cond) err("SEQUENCE_INVALID", `${sp}.${key}`);
    };
    if (item.kind === "string") {
      schk(typeof item.text === "string" && item.text.length <= MAX_SEQ_CHARS, "text");
    } else if (item.kind === "newline") {
      // No inner fields required.
    } else if (item.kind === "alphabetic") {
      schk(typeof item.alpha_start === "string" && item.alpha_start.length <= 32, "alpha_start");
      schk(inInt(item.step, -999_999, 999_999), "step");
      schk(inInt(item.repeat, 1, 10_000), "repeat");
      schk(typeof item.limit === "string" && item.limit.length <= 32, "limit");
    } else if (item.kind === "numeric") {
      validateNumericSeqFields(item, sp, err);
    } else {
      err("SEQUENCE_INVALID", `${sp}.kind`);
    }
  }
}

export function validateBarcodeOptionsObj(sym: string, raw: unknown, p: string, err: ErrFn): void {
  if (!isRecord(raw)) {
    err("BARCODE_INVALID", p);
    return;
  }
  const chk = (cond: boolean, key: string) => {
    if (!cond) err("BARCODE_INVALID", `${p}.${key}`);
  };
  const mp = sym === "MICRO_PDF_417";
  for (const k of ["check_digit", "prepend_ai01", "pdf417_compact"] as const) {
    if (raw[k] !== undefined) chk(typeof raw[k] === "boolean", k);
  }
  if (raw.charset !== undefined)
    chk(typeof raw.charset === "string" && raw.charset.length <= 32, "charset");
  for (const k of ["maxicode_postal", "maxicode_country", "maxicode_service"] as const) {
    if (raw[k] !== undefined) chk(typeof raw[k] === "string" && raw[k].length <= 16, k);
  }
  if (raw.pdf417_cols !== undefined) chk(inInt(raw.pdf417_cols, 1, mp ? 4 : 30), "pdf417_cols");
  if (raw.pdf417_rows !== undefined)
    chk(inInt(raw.pdf417_rows, mp ? 4 : 3, mp ? 44 : 90), "pdf417_rows");
  if (raw.pdf417_ec_level !== undefined) chk(inInt(raw.pdf417_ec_level, 0, 8), "pdf417_ec_level");
  if (raw.maxicode_mode !== undefined) chk(inInt(raw.maxicode_mode, 2, 5), "maxicode_mode");
  if (raw.wide_ratio !== undefined) {
    chk(
      isFiniteNumber(raw.wide_ratio) &&
        [2, 2.5, 3].some((n) => Math.abs((raw.wide_ratio as number) - n) < 1e-9),
      "wide_ratio",
    );
  }
  for (const g of ["nw7_start_code", "nw7_stop_code"] as const) {
    const v = raw[g];
    if (v !== undefined && v !== "")
      chk(typeof v === "string" && NW7_GUARDS.has(v.toUpperCase()), g);
  }
  if (raw.stacked_segments !== undefined) {
    chk(
      inInt(raw.stacked_segments, 2, 20) && (raw.stacked_segments as number) % 2 === 0,
      "stacked_segments",
    );
  }
  const qrEc =
    typeof raw.qr_ec_level === "string" && raw.qr_ec_level.length > 0 ? raw.qr_ec_level : null;
  if (raw.qr_ec_level !== undefined && raw.qr_ec_level !== "") {
    const ok =
      sym === "RMQR_CODE"
        ? ["M", "H"]
        : sym === "MICRO_QR_CODE"
          ? ["L", "M", "Q"]
          : ["L", "M", "Q", "H"];
    chk(qrEc !== null && ok.includes(qrEc), "qr_ec_level");
  }
  if (raw.qr_version !== undefined) {
    const maxV = sym === "MICRO_QR_CODE" ? 4 : sym === "QR_CODE_MODEL_1" ? 14 : 40;
    const badMicro =
      sym === "MICRO_QR_CODE" &&
      qrEc !== null &&
      (raw.qr_version === 1 || ((raw.qr_version as number) < 4 && qrEc === "Q"));
    chk(inInt(raw.qr_version, 1, maxV) && !badMicro, "qr_version");
  }
  if (raw.rmqr_size !== undefined && raw.rmqr_size !== "") {
    chk(typeof raw.rmqr_size === "string" && RMQR_SIZE_RE.test(raw.rmqr_size), "rmqr_size");
  }
  if (raw.dm_shape !== undefined && raw.dm_shape !== "") {
    chk(isOneOf(DM_SHAPES, raw.dm_shape), "dm_shape");
  }
  if (!mp && inInt(raw.pdf417_cols, 1, 30) && inInt(raw.pdf417_rows, 3, 90)) {
    chk(raw.pdf417_cols * raw.pdf417_rows <= 928, "pdf417_rows");
  }
}

export function validateTableCellBarcode(raw: unknown, cp: string, err: ErrFn): void {
  const bp = `${cp}.barcode`;
  if (!isRecord(raw) || !isSymbologyId(raw.symbology)) {
    err("TABLE_CELL_INVALID", bp);
    return;
  }
  const sym = raw.symbology;
  const chk = (cond: boolean, key: string) => {
    if (!cond) err("TABLE_CELL_INVALID", `${bp}.${key}`);
  };
  if (raw.size_mode !== undefined)
    chk(isOneOf(S.UNIFIED_BARCODE_SIZE_MODES, raw.size_mode), "size_mode");
  if (raw.scale !== undefined) chk(inInt(raw.scale, 1, 8), "scale");
  if (raw.bar_height !== undefined) chk(inInt(raw.bar_height, 8, 1000), "bar_height");
  const minNb = sym === "MAXICODE" ? 0.5 : 0.1;
  if (raw.narrow_bar_mm !== undefined) chk(inNum(raw.narrow_bar_mm, minNb, 25), "narrow_bar_mm");
  if (raw.bar_height_mm !== undefined) chk(inNum(raw.bar_height_mm, 1, 1000), "bar_height_mm");
  if (raw.include_text !== undefined) chk(typeof raw.include_text === "boolean", "include_text");

  if (raw.size_mode === "mm") {
    chk(raw.narrow_bar_mm !== undefined, "narrow_bar_mm");
  } else {
    chk(raw.scale !== undefined, "scale");
    chk(raw.bar_height !== undefined, "bar_height");
  }
  if (raw.options !== undefined) {
    validateBarcodeOptionsObj(sym, raw.options, `${bp}.options`, err);
  }
}

export function validateTableCellImage(
  raw: unknown,
  cp: string,
  err: ErrFn,
  checkCrop: (v: unknown, path: string) => void,
): void {
  const ip = `${cp}.image`;
  if (!isRecord(raw)) {
    err("TABLE_CELL_INVALID", ip);
    return;
  }
  const hasAsset = isSafeAsset(raw.asset_id);
  const hasInline = isDataImg(raw.inline_source);
  if (raw.asset_id != null && !hasAsset) err("TABLE_CELL_INVALID", `${ip}.asset_id`);
  if (raw.inline_source != null && !hasInline) err("TABLE_CELL_INVALID", `${ip}.inline_source`);
  if (raw.inline_original != null && !isDataImg(raw.inline_original)) {
    err("TABLE_CELL_INVALID", `${ip}.inline_original`);
  }
  if (!hasAsset && !hasInline) err("TABLE_CELL_INVALID", ip);
  if (!isOneOf(V2.IMAGE_FIT_MODES, raw.fit)) err("TABLE_CELL_INVALID", `${ip}.fit`);
  for (const flag of ["flip_x", "flip_y", "transparent_bg"] as const) {
    if (typeof raw[flag] !== "boolean") err("TABLE_CELL_INVALID", `${ip}.${flag}`);
  }
  checkCrop(raw.crop_rect, `${ip}.crop_rect`);
}

export function isValidGuideId(id: unknown): id is string {
  return typeof id === "string" && id.length > 0 && id.length <= 128 && !hasControlChars(id);
}
