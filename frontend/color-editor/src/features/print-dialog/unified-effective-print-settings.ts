/**
 * Single source of truth for effective print/output visual settings derived from
 * `(document page settings, print draft/quick settings, device & capabilities)` (Principle 1).
 *
 * Mirror execution contract (applied strictly ONCE, matching canvas in landscape & portrait):
 * - Native devices whose backend protocol supports `fields.mirror` (Brother PT, Epson LW,
 *   Brother QL/QL2, Brother TD-RJ, Brother FBPL): backend handles mirroring (`backendMirror: true`,
 *   `bitmapMirror: false`) so hardware commands (PT `ESC i M` bit 7, FBPL `DIRECTION d,1`),
 *   transfer-tape validation (`TR=1`), and Epson pre-cut leading-blank detection stay accurate.
 *   For rotated portrait bitmaps (`!upright_bitmap && portrait`), `compensatePortraitRotationForBackendMirror`
 *   is `true` so the submitted landscape bitmap is rotated 180° (mono `-90° -> +90°`) or `-90°`
 *   (bicolor `+90° -> -90°`) before backend horizontal `FlipX`, yielding an exact 0-pixel match to
 *   the horizontally mirrored portrait canvas.
 * - Non-mirroring devices (`brother_vc500w`, `ipp`, `raw_tcp`, PT FLe/PVC where
 *   `fields.mirror.supported === false`) and local-only renders (PNG/PDF export, local mismatch
 *   preview, monochrome before/after compare): frontend bitmap applies mirror once
 *   (`backendMirror: false`, `bitmapMirror: true`).
 */
import { mapPrintPrefModeToBackend } from "../../host/printer-sync.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { isNativePrinter } from "./unified-mono-adapters.ts";
import { isBicolorPrintActive, isVc500wAdapter } from "./unified-print-diagnostics.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

export interface ResolveEffectivePrintSettingsInput {
  readonly doc: UnifiedDocument;
  readonly draft?: Partial<UnifiedPrintDraftSettings> | null;
  readonly printer?: UnifiedPrintPrinter | null;
  readonly capabilities?: UnifiedPrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  /**
   * True when rendering purely on the frontend without passing through backend `/api/print/preview`
   * or a native printer encoder (e.g. local mismatch preview, mono compare pair, PNG/PDF export).
   */
  readonly forceBitmapMirror?: boolean;
  /**
   * True when multi-tile splitting is enabled. Mirroring is a full-page transform that MUST run
   * before tile slicing and blank-tile checks, so tiling always mirrors the full frontend bitmap
   * and disables per-tile backend mirror (`backendMirror: false`, `bitmapMirror: true`).
   */
  readonly tiled?: boolean;
}

export interface ResolvedEffectivePrintSettings {
  /** Single effective mirror boolean merged from document + draft settings. */
  readonly mirror: boolean;
  /** Whether the target device's native protocol supports `settings.mirror`. */
  readonly backendSupportsMirror: boolean;
  /** Whether mirroring is executed by the backend protocol (`true`) rather than the frontend bitmap. */
  readonly backendHandlesMirror: boolean;
  /** Exact `settings.mirror` boolean to send to the backend. */
  readonly backendMirror: boolean;
  /** Exact `targetSpec.mirrorOutput` boolean to apply during frontend Canvas2D rendering. */
  readonly bitmapMirror: boolean;
  /**
   * True when a portrait document is rotated to tape-feed landscape for a backend that applies
   * horizontal `FlipX`: requires rotating the pre-mirror landscape bitmap by 180° (mono `-90° -> +90°`)
   * or `-90°` (bicolor `+90° -> -90°`) so `FlipX` produces the mirrored portrait canvas.
   */
  readonly compensatePortraitRotationForBackendMirror: boolean;
  /** Effective device feed margin in mm (`null` when unsupported or non-native). */
  readonly marginMm: number | null;
  /** Effective 180° rotation option (TD-RJ / FBPL only). */
  readonly rotate180: boolean;
  /** Effective backend mode string. */
  readonly mode: string;
  /** Effective cut mode string. */
  readonly cutMode: string;
  /** Effective half-cut toggle. */
  readonly halfCut: boolean;
  /** Effective VC-500W brightness (`-3..3`). */
  readonly brightness: number;
  /** Effective VC-500W RGB color balance (`[-3..3, -3..3, -3..3]`). */
  readonly colorBalance: readonly [number, number, number];
  /** Effective bicolor Floyd-Steinberg dithering toggle. */
  readonly bicolorDither: boolean;
}

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

function clampBalance(value: unknown): readonly [number, number, number] {
  if (!Array.isArray(value) || value.length !== 3) return [0, 0, 0];
  return [clampInt(value[0], -3, 3, 0), clampInt(value[1], -3, 3, 0), clampInt(value[2], -3, 3, 0)];
}

export function resolveEffectivePrintSettings(
  input: ResolveEffectivePrintSettingsInput,
): ResolvedEffectivePrintSettings {
  const { doc, draft, printer = null, capabilities = null, profile = null } = input;
  const isNative = Boolean(capabilities?.native && (!printer || isNativePrinter(printer)));
  const vc500w = isVc500wAdapter(printer, capabilities);
  const bicolorActive = isBicolorPrintActive(doc, printer, capabilities);
  const fields = capabilities?.fields ?? {};

  const backendSupportsMirror = Boolean(isNative && !vc500w && fields.mirror?.supported);

  // Single effective mirror value:
  // - On devices that support backend mirror, `draft.mirror` is kept bidirectionally bound to
  //   `doc.mirror_output`; if `draft` omits `mirror`, fall back directly to `doc.mirror_output`.
  // - On devices without backend mirror (VC-500W, IPP, PT FLe/PVC), `doc.mirror_output` is the
  //   sole source so page mirror still takes effect via the bitmap pipeline.
  const mirror = backendSupportsMirror
    ? draft?.mirror !== undefined
      ? Boolean(draft.mirror)
      : Boolean(doc.mirror_output)
    : Boolean(doc.mirror_output);

  const backendHandlesMirror =
    !input.forceBitmapMirror && !input.tiled && backendSupportsMirror && mirror;
  const backendMirror = backendHandlesMirror;
  const bitmapMirror = mirror && !backendHandlesMirror;

  const isPortrait = doc.canvas.orientation === "portrait";
  const portraitRotatedForNative = Boolean(
    isNative &&
      isPortrait &&
      ((doc.color_mode === "monochrome" && profile && !profile.upright_bitmap) || bicolorActive),
  );
  const compensatePortraitRotationForBackendMirror =
    backendHandlesMirror && portraitRotatedForNative;

  const marginMm =
    isNative && !vc500w && typeof draft?.margin_mm === "number" && Number.isFinite(draft.margin_mm)
      ? draft.margin_mm
      : null;

  const rotate180 = Boolean(isNative && fields.rotate_180?.supported && draft?.rotate_180);

  const mode = vc500w
    ? mapPrintPrefModeToBackend(draft?.mode || doc.print_prefs?.mode || "vivid")
    : draft?.mode || "default";

  const cutMode = vc500w
    ? "each_label"
    : draft?.cut_mode ||
      (bicolorActive && doc.print_prefs?.cut_mode === "none" ? "none" : "each_label");

  const halfCut = vc500w
    ? typeof draft?.half_cut === "boolean"
      ? draft.half_cut
      : doc.print_prefs?.cut_mode === "half"
    : Boolean(fields.half_cut?.supported && draft?.half_cut);

  const brightness = vc500w
    ? clampInt(draft?.brightness ?? doc.print_prefs?.brightness ?? 0, -3, 3, 0)
    : 0;

  const colorBalance = vc500w
    ? clampBalance(draft?.color_balance ?? doc.print_prefs?.color_balance ?? [0, 0, 0])
    : ([0, 0, 0] as const);

  const bicolorDither = Boolean(bicolorActive && draft?.bicolor_dither);

  return {
    mirror,
    backendSupportsMirror,
    backendHandlesMirror,
    backendMirror,
    bitmapMirror,
    compensatePortraitRotationForBackendMirror,
    marginMm,
    rotate180,
    mode,
    cutMode,
    halfCut,
    brightness,
    colorBalance,
    bicolorDither,
  };
}

/** Clamps a feed margin in mm to the active capability & profile bounds (`null` when fixed/unsupported). */
export function clampEffectiveFieldMarginMm(
  capabilities:
    | {
        readonly adapter?: string;
        readonly fields?: {
          readonly margin_mm?: {
            readonly supported?: boolean;
            readonly adjustable?: boolean;
            readonly min?: number;
            readonly max?: number;
            readonly continuous_min?: number;
            readonly continuous_max?: number;
          };
        };
      }
    | null
    | undefined,
  mm: number | null | undefined,
  profile?: PrintModeProfile | null,
): number | null {
  const field = capabilities?.fields?.margin_mm;
  if (typeof mm !== "number" || !Number.isFinite(mm)) return null;
  const contOverride =
    profile?.media_shape === "continuous" &&
    typeof field?.continuous_max === "number" &&
    Number.isFinite(field.continuous_max) &&
    field.continuous_max > (field.continuous_min ?? 0);
  if (!contOverride && (!field?.supported || field.adjustable === false)) return null;
  if (
    profile &&
    ((typeof profile.min_margin_dots === "number" &&
      typeof profile.max_margin_dots === "number" &&
      profile.min_margin_dots === profile.max_margin_dots) ||
      ((capabilities?.adapter === "brother_ql" || capabilities?.adapter === "brother_ql2") &&
        profile.media_shape !== "continuous" &&
        profile.label_length_mm != null))
  ) {
    return null;
  }
  const rawMin = contOverride ? field?.continuous_min : field?.min;
  const rawMax = contOverride ? field?.continuous_max : field?.max;
  const min = typeof rawMin === "number" && Number.isFinite(rawMin) ? rawMin : 0;
  const max = typeof rawMax === "number" && Number.isFinite(rawMax) ? rawMax : 127;
  return Math.min(max, Math.max(min, mm));
}

/** Clones a unified document resized to a pool variant's printable cross height and checks overflow. */
export function cloneUnifiedDocWithCrossHeight(
  doc: UnifiedDocument,
  profile: PrintModeProfile,
): { readonly doc: UnifiedDocument; readonly overflow: boolean } {
  const cloned: UnifiedDocument = JSON.parse(JSON.stringify(doc)) as UnifiedDocument;
  const crossHeightMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
  if (cloned.canvas.orientation === "portrait") {
    cloned.canvas.width_mm = crossHeightMm;
  } else {
    cloned.canvas.height_mm = crossHeightMm;
  }
  cloned.canvas.dpi = profile.head_dpi;
  let overflow = false;
  for (const obj of cloned.objects) {
    if (obj.visible === false) continue;
    if (
      obj.x_mm < -0.05 ||
      obj.y_mm < -0.05 ||
      obj.x_mm + obj.width_mm > cloned.canvas.width_mm + 0.05 ||
      obj.y_mm + obj.height_mm > cloned.canvas.height_mm + 0.05
    ) {
      overflow = true;
      break;
    }
  }
  return { doc: cloned, overflow };
}
