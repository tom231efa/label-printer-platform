import { translateUnifiedStoreError as translateUnifiedStoreErrorI18n } from "../../../i18n/index.ts";
import type {
  UnifiedDateTimeObject,
  UnifiedLineObject,
  UnifiedShapeObject,
  UnifiedTextObject,
} from "../../../model/index.ts";
import {
  mmToUnit,
  unitDecimals,
  unitInputStep,
  unitToMm,
} from "../../../shared-mono/editor-page.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../../shared-mono/index.ts";
import type {
  UnifiedEditorStoreApi,
  UnifiedMediaCatalogModel,
  UnifiedStoreErrorCode,
} from "../../../store/index.ts";

export type CoreLengthUnit = "mm" | "in";
export type CoreFontSizeUnit = "mm" | "pt";

export const PT_PER_INCH = 72;
export const MM_PER_INCH_EXACT = 25.4;
export const MM_PER_PT = MM_PER_INCH_EXACT / PT_PER_INCH;

export interface CoreDeviceSupplyContext {
  readonly deviceName?: string;
  readonly supplySummary?: string;
  readonly printableMeta?: string;
  readonly adapter?: string;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly loadedWidthMm?: number | null;
  readonly mediaCatalog?: UnifiedMediaCatalogModel | null;
  readonly onSelectMedia?: (optionId: string) => void;
  readonly onOpenSupplyPicker?: () => void;
  readonly onSyncPaperFromDevice?: () => void;
  readonly onSyncDeviceMarginMm?: (marginMm: number | null) => void;
}

export interface CoreUploadedImageResult {
  readonly assetId: string;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
}

export interface CoreFontOption {
  readonly family: string;
  readonly label: string;
}

export type CoreLocalFontsStatus = "idle" | "loading" | "loaded" | "denied" | "unsupported";

export interface CoreFontActions {
  readonly localFonts?: readonly CoreFontOption[];
  readonly localFontsStatus?: CoreLocalFontsStatus;
  readonly onSelectFont?: (family: string) => void;
  readonly onUploadFont?: () => void;
  readonly onOpenFontManager?: () => void;
  readonly onRequestLocalFonts?: () => void;
  readonly onUploadLocalFontToPlatform?: (family: string) => void;
}

export interface CoreInspectorHostCallbacks {
  readonly deviceContext?: CoreDeviceSupplyContext;
  readonly dataFields?: readonly string[];
  readonly previewRow?: Readonly<Record<string, unknown>>;
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly referenceNow?: Date;
  readonly barcodeTypes?: readonly { readonly id: string }[];
  readonly onOpenBackgroundPanel?: () => void;
  readonly onOpenPageFramePanel?: () => void;
  readonly onOpenCropModal?: (objectId: string) => void;
  readonly onUploadImage?: (file: File) => Promise<CoreUploadedImageResult>;
  readonly onRestoreOriginalImage?: (objectId: string) => void;
  readonly onCreateLinkedBarcode?: (objectId: string) => void;
  readonly onFitToPrintArea?: (objectId: string) => void;
  readonly onSaveObjectAsDefault?: (
    object: UnifiedTextObject | UnifiedDateTimeObject | UnifiedShapeObject | UnifiedLineObject,
  ) => void;
  readonly onResetObjectDefaults?: (objectType: "text" | "datetime" | "shape" | "line") => void;
  readonly onNotice?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export interface CorePanelBaseProps extends CoreInspectorHostCallbacks {
  readonly store: UnifiedEditorStoreApi;
  readonly unit?: CoreLengthUnit;
  readonly onUnitChange?: (unit: CoreLengthUnit) => void;
}

export interface CoreLineEndpoints {
  readonly x1_mm: number;
  readonly y1_mm: number;
  readonly x2_mm: number;
  readonly y2_mm: number;
}

/** Backend-aligned monochrome 1-bit image settings bounds (matches src/editor_store_unified.rs & src/imaging.rs). */
export const MONO_IMAGE_BOUNDS = Object.freeze({
  threshold: { min: 0, max: 255, step: 1 },
  brightness: { min: -1, max: 1, step: 0.05 },
  contrast: { min: 0.1, max: 3, step: 0.1 },
  gamma: { min: 0.2, max: 4, step: 0.1 },
  sharpen: { min: 0, max: 2, step: 0.1 },
  adaptive_window: { min: 3, max: 101, step: 2 },
  adaptive_k: { min: 0, max: 1, step: 0.05 },
});

export function mmToPt(mm: number): number {
  return mm / MM_PER_PT;
}

export function ptToMm(pt: number): number {
  return pt * MM_PER_PT;
}

export function displayLength(mm: number, unit: CoreLengthUnit): number {
  return mmToUnit(mm, unit);
}

export function parseDisplayLengthToMm(value: number, unit: CoreLengthUnit): number {
  return Number(unitToMm(value, unit).toFixed(3));
}

export function lengthStep(unit: CoreLengthUnit, fine = false): number {
  return unitInputStep(unit, fine);
}

export function lengthDecimals(unit: CoreLengthUnit): number {
  return unitDecimals(unit);
}

export { formatDisplayLength, formatUnitizedMmText } from "../../../model/index.ts";

export function translateUnifiedStoreError(code: UnifiedStoreErrorCode): string {
  return translateUnifiedStoreErrorI18n(code);
}

function normalizeAngleDeg(deg: number): number {
  if (!Number.isFinite(deg)) return 0;
  let a = ((((deg + 180) % 360) + 360) % 360) - 180;
  if (a <= -180) a += 360;
  return Number(a.toFixed(2));
}

/** Computes world-space endpoints (mm) from v3 box-center line geometry. */
export function getCoreLineEndpoints(
  line: Pick<
    UnifiedLineObject,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg" | "flip_x"
  >,
): CoreLineEndpoints {
  const cx = line.x_mm + line.width_mm / 2;
  const cy = line.y_mm + line.height_mm / 2;
  const halfLen = line.width_mm / 2;
  const rad = (line.rotation_deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dir = line.flip_x ? -1 : 1;
  return {
    x1_mm: Number((cx - dir * halfLen * cos).toFixed(2)),
    y1_mm: Number((cy - dir * halfLen * sin).toFixed(2)),
    x2_mm: Number((cx + dir * halfLen * cos).toFixed(2)),
    y2_mm: Number((cy + dir * halfLen * sin).toFixed(2)),
  };
}

/** Converts world-space endpoints back to canonical v3 box-center line geometry. */
export function linePatchFromEndpoints(
  ep: CoreLineEndpoints,
  base: Pick<UnifiedLineObject, "stroke_width_mm" | "height_mm">,
): Pick<
  UnifiedLineObject,
  "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg" | "flip_x" | "flip_y"
> {
  const dx = ep.x2_mm - ep.x1_mm;
  const dy = ep.y2_mm - ep.y1_mm;
  const dist = Math.hypot(dx, dy);
  const width_mm = Number(Math.max(0.5, dist).toFixed(3));
  const height_mm = Number(Math.max(2, base.height_mm, base.stroke_width_mm * 2).toFixed(3));
  const cx = (ep.x1_mm + ep.x2_mm) / 2;
  const cy = (ep.y1_mm + ep.y2_mm) / 2;
  const rotation_deg = dist > 1e-6 ? normalizeAngleDeg((Math.atan2(dy, dx) * 180) / Math.PI) : 0;
  return {
    x_mm: Number((cx - width_mm / 2).toFixed(3)),
    y_mm: Number((cy - height_mm / 2).toFixed(3)),
    width_mm,
    height_mm,
    rotation_deg,
    flip_x: false,
    flip_y: false,
  };
}

/** Computes a line patch keeping center fixed when editing length or angle. */
export function linePatchFromLengthAndAngle(
  line: Pick<UnifiedLineObject, "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg">,
  nextLengthMm: number,
  nextAngleDeg: number,
): Pick<UnifiedLineObject, "x_mm" | "y_mm" | "width_mm" | "rotation_deg"> {
  const cx = line.x_mm + line.width_mm / 2;
  const cy = line.y_mm + line.height_mm / 2;
  const width_mm = Number(Math.max(0.5, nextLengthMm).toFixed(3));
  return {
    x_mm: Number((cx - width_mm / 2).toFixed(3)),
    y_mm: Number((cy - line.height_mm / 2).toFixed(3)),
    width_mm,
    rotation_deg: normalizeAngleDeg(nextAngleDeg),
  };
}
