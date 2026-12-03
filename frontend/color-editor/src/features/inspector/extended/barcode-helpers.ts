import { t } from "../../../i18n/index.ts";
import {
  colorContrastRatio,
  isTwoDimensionalSymbology,
  type UnifiedBarcodeObject,
  type UnifiedBarcodeOptionKey,
  type UnifiedBarcodeOptions,
  type UnifiedBarcodeSizeMode,
} from "../../../model/index.ts";
import {
  applyBarcodePropertyEdit,
  applySymbologySwitch,
  BARCODE_OPTION_KEYS,
  barcodeOptionsFor,
  quantizeBarcodeMetrics,
  visibleBarcodeFields,
} from "../../../shared-mono/editor-barcode.ts";
import { type CoreLengthUnit, formatDisplayLength } from "../core/index.ts";
import type { BarcodeCatalogItem, BarcodeCatalogOption } from "./extended-types.ts";

export interface BarcodeFieldValues {
  readonly content: string;
  readonly symbology: string;
  readonly size_mode: UnifiedBarcodeSizeMode;
  readonly scale: number;
  readonly bar_height: number;
  readonly narrow_bar_mm?: number;
  readonly bar_height_mm?: number;
  readonly include_text: boolean;
  readonly options: UnifiedBarcodeOptions;
}

export interface BarcodeOptionGroup {
  readonly group: string;
  readonly label: string;
  readonly items: readonly BarcodeCatalogItem[];
}

const NUMERIC_SELECT_KEYS = new Set<string>([
  "wide_ratio",
  "stacked_segments",
  "pdf417_ec_level",
  "maxicode_mode",
]);

const OPTIONAL_INT_KEYS = new Set<string>(["qr_version", "pdf417_cols", "pdf417_rows"]);

const LOW_CONTRAST_THRESHOLD = 4.5;

/** Flat view matching `web/editor-barcode.js` expectations (options spread at top level, `text`). */
function toFlatBarcodeView(values: BarcodeFieldValues): Record<string, unknown> {
  const flat: Record<string, unknown> = {
    symbology: values.symbology,
    text: values.content,
    size_mode: values.size_mode,
    scale: values.scale,
    bar_height: values.bar_height,
    include_text: values.include_text,
  };
  if (values.narrow_bar_mm !== undefined) flat.narrow_bar_mm = values.narrow_bar_mm;
  if (values.bar_height_mm !== undefined) flat.bar_height_mm = values.bar_height_mm;
  for (const key of BARCODE_OPTION_KEYS) {
    const val = values.options[key as UnifiedBarcodeOptionKey];
    if (val !== undefined) flat[key] = val;
  }
  return flat;
}

function fromFlatBarcodeView(flat: Record<string, unknown>, content: string): BarcodeFieldValues {
  const options: Record<string, unknown> = {};
  for (const key of BARCODE_OPTION_KEYS) {
    const val = flat[key];
    if (val !== undefined && val !== null && val !== "") {
      options[key] = val;
    }
  }
  const narrow = flat.narrow_bar_mm;
  const barHeightMm = flat.bar_height_mm;
  return {
    content,
    symbology: String(flat.symbology ?? "CODE_128"),
    size_mode: flat.size_mode === "mm" ? "mm" : "px",
    scale: Number.isFinite(Number(flat.scale)) ? Math.trunc(Number(flat.scale)) : 2,
    bar_height: Number.isFinite(Number(flat.bar_height)) ? Math.trunc(Number(flat.bar_height)) : 60,
    ...(narrow !== undefined && narrow !== null && narrow !== "" && Number.isFinite(Number(narrow))
      ? { narrow_bar_mm: Number(narrow) }
      : {}),
    ...(barHeightMm !== undefined &&
    barHeightMm !== null &&
    barHeightMm !== "" &&
    Number.isFinite(Number(barHeightMm))
      ? { bar_height_mm: Number(barHeightMm) }
      : {}),
    include_text: Boolean(flat.include_text),
    options: options as UnifiedBarcodeOptions,
  };
}

/** Groups catalog items by `group`/`group_label` for `<optgroup>` rendering. */
export function groupBarcodeCatalog(
  barcodeTypes: readonly BarcodeCatalogItem[],
  currentSymbology: string,
): readonly BarcodeOptionGroup[] {
  const map = new Map<string, { label: string; items: BarcodeCatalogItem[] }>();
  let hasCurrent = false;
  for (const item of barcodeTypes) {
    if (item.id === currentSymbology) hasCurrent = true;
    const key = item.group || (item.two_dimensional ? "2d" : "1d");
    const label =
      item.group_label ||
      (item.two_dimensional ? t("inspector.barcode.group2d") : t("inspector.barcode.group1d"));
    let entry = map.get(key);
    if (!entry) {
      entry = { label, items: [] };
      map.set(key, entry);
    }
    entry.items.push(item);
  }
  if (!hasCurrent && currentSymbology) {
    const fallbackGroup = map.get("1d") ?? { label: t("inspector.barcode.group1d"), items: [] };
    fallbackGroup.items.unshift({
      id: currentSymbology,
      name: currentSymbology,
      group: "1d",
      group_label: fallbackGroup.label,
    });
    map.set("1d", fallbackGroup);
  }
  return Array.from(map.entries()).map(([group, data]) => ({
    group,
    label: data.label,
    items: data.items,
  }));
}

export interface ResolvedBarcodeInspectorMeta {
  readonly spec: BarcodeCatalogItem | null;
  readonly twoDimensional: boolean;
  readonly supportsBarHeight: boolean;
  readonly supportsIncludeText: boolean;
  readonly narrowRange: readonly [number, number];
  readonly heightRange: readonly [number, number] | null;
  readonly barHeightTip: string;
  readonly visibleOptions: readonly BarcodeCatalogOption[];
}

/** Resolves symbology metadata and currently visible dynamic options using `shared-mono`. */
export function resolveBarcodeInspectorMeta(
  values: BarcodeFieldValues,
  barcodeTypes: readonly BarcodeCatalogItem[],
): ResolvedBarcodeInspectorMeta {
  const flat = toFlatBarcodeView(values);
  const meta = barcodeOptionsFor(values.symbology, barcodeTypes);
  const visibleSet = new Set(visibleBarcodeFields(flat as never, barcodeTypes));
  const spec = barcodeTypes.find((item) => item.id === values.symbology) ?? null;
  const catalogOpts = spec?.options ?? [];
  const visibleOptions = catalogOpts.filter((opt) => visibleSet.has(opt.key));

  return {
    spec,
    twoDimensional: meta.twoDimensional,
    supportsBarHeight: meta.supportsBarHeight,
    supportsIncludeText: meta.supportsIncludeText,
    narrowRange: meta.narrowRange,
    heightRange: meta.heightRange,
    barHeightTip: meta.barHeightTip,
    visibleOptions,
  };
}

/** Switches symbology and strips unsupported/out-of-range options via `applySymbologySwitch`. */
export function computeSymbologySwitchValues(
  values: BarcodeFieldValues,
  nextSymbology: string,
  barcodeTypes: readonly BarcodeCatalogItem[],
): BarcodeFieldValues {
  const prevWas2d = isTwoDimensionalSymbology(values.symbology, barcodeTypes);
  const nextIs2d = isTwoDimensionalSymbology(nextSymbology, barcodeTypes);
  const flat = toFlatBarcodeView(values);
  applySymbologySwitch(flat as never, nextSymbology, barcodeTypes);
  if (flat.size_mode !== "mm") {
    const curScale = Number(flat.scale);
    if (nextSymbology === "MAXICODE" && Number.isFinite(curScale) && curScale > 2) {
      flat.scale = 1;
    } else if (
      values.symbology === "MAXICODE" &&
      nextSymbology !== "MAXICODE" &&
      Number.isFinite(curScale) &&
      curScale <= 1
    ) {
      flat.scale = nextIs2d ? 3 : 2;
    } else if (prevWas2d && !nextIs2d && Number.isFinite(curScale) && curScale > 3) {
      flat.scale = 2;
    }
  }
  return fromFlatBarcodeView(flat, values.content);
}

/** Switches size mode (`px` / `mm`) and initializes mm defaults when switching to `mm`. */
export function computeSizeModeSwitchValues(
  values: BarcodeFieldValues,
  nextMode: UnifiedBarcodeSizeMode,
  dpi: number,
  barcodeTypes: readonly BarcodeCatalogItem[],
): BarcodeFieldValues {
  const flat = toFlatBarcodeView(values);
  applyBarcodePropertyEdit(flat as never, "size_mode", nextMode, {
    barcodeTypes,
    dpi,
  });
  return fromFlatBarcodeView(flat, values.content);
}

/** Updates one dynamic option key with proper numeric/optional-int coercion and MicroQR cleanup. */
export function computeOptionChangeValues(
  values: BarcodeFieldValues,
  opt: BarcodeCatalogOption,
  rawValue: string | number | boolean | undefined,
  dpi: number,
  barcodeTypes: readonly BarcodeCatalogItem[],
): BarcodeFieldValues {
  const flat = toFlatBarcodeView(values);
  let coerced: unknown = rawValue;

  if (opt.kind === "boolean") {
    coerced = Boolean(rawValue);
  } else if (opt.kind === "optional_number" || OPTIONAL_INT_KEYS.has(opt.key)) {
    if (rawValue === undefined || rawValue === null || rawValue === "") {
      coerced = null;
    } else {
      const n = Number(rawValue);
      coerced = Number.isFinite(n) ? Math.trunc(n) : null;
    }
  } else if (NUMERIC_SELECT_KEYS.has(opt.key) || opt.kind === "number") {
    if (rawValue === undefined || rawValue === null || rawValue === "") {
      coerced = undefined;
    } else {
      const n = Number(rawValue);
      coerced = Number.isFinite(n) ? n : undefined;
    }
  } else {
    coerced = rawValue === undefined || rawValue === null ? "" : String(rawValue);
  }

  if (coerced === undefined || coerced === "") {
    delete flat[opt.key];
  } else {
    applyBarcodePropertyEdit(flat as never, opt.key, coerced, {
      barcodeTypes,
      dpi,
    });
  }
  return fromFlatBarcodeView(flat, values.content);
}

/** Formats concise physical dimension summary in the active length unit without exposing DPI. */
export function formatBarcodeMetricsLabel(
  values: BarcodeFieldValues,
  dpi: number,
  barcodeTypes: readonly BarcodeCatalogItem[],
  unit: CoreLengthUnit = "mm",
): string {
  const flat = toFlatBarcodeView(values);
  const metrics = quantizeBarcodeMetrics(flat as never, dpi, barcodeTypes);
  const narrowMm = metrics.mode === "mm" ? metrics.actualNarrowMm : metrics.narrowMm;
  const heightRaw = metrics.mode === "mm" ? metrics.actualHeightMm : metrics.heightMm;
  const unitText = t(`uInsp.unit.${unit}`);
  const narrow = formatDisplayLength(narrowMm, unit);
  if (heightRaw !== null && heightRaw !== undefined) {
    return t("inspector.barcode.metricsBoth", {
      narrow,
      height: formatDisplayLength(heightRaw, unit),
      unit: unitText,
    });
  }
  return t("inspector.barcode.metricsNarrow", { narrow, unit: unitText });
}

/** Returns true when barcode ink has low contrast against white background in full-color mode. */
export function isLowContrastBarcodeColor(hexColor: string): boolean {
  const ratio = colorContrastRatio(hexColor, "#FFFFFF");
  return ratio !== null && ratio < LOW_CONTRAST_THRESHOLD;
}

/** Converts a `UnifiedBarcodeObject` into `BarcodeFieldValues`. */
export function barcodeObjectToFieldValues(obj: UnifiedBarcodeObject): BarcodeFieldValues {
  return {
    content: obj.content,
    symbology: obj.symbology,
    size_mode: obj.size_mode,
    scale: obj.scale,
    bar_height: obj.bar_height,
    narrow_bar_mm: obj.narrow_bar_mm,
    bar_height_mm: obj.bar_height_mm,
    include_text: obj.include_text,
    options: obj.options,
  };
}
