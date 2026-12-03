/**
 * Single source of truth for deriving document-owned print draft settings from
 * `(current document, printer, device capabilities, active profile)` (R3D Principle 2 / B1).
 *
 * Every output setting persisted inside `UnifiedDocument` is derived here so opening a template,
 * restoring a draft, creating a new document, switching documents, or undo/redo always updates
 * both the quick-settings inspector and the print dialog without stale session values winning.
 */
import { mapPrintPrefModeToBackend } from "../../host/printer-sync.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import { type PrintModeProfile, printSettingsBrother } from "../../shared-mono/index.ts";
import {
  computeSyncedDeviceMarginMm,
  isFollowingLoadedMedia,
  isMonoNativeEditingActive,
  projectUnifiedCanvasToMonoDoc,
} from "../../store/index.ts";
import { toMonoCapabilities } from "./unified-mono-adapters.ts";
import { isBicolorPrintActive, resolveActiveProfile } from "./unified-print-diagnostics.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

function clampColorBalance(value: unknown): readonly [number, number, number] {
  if (!Array.isArray(value) || value.length !== 3) return [0, 0, 0];
  return [clampInt(value[0], -3, 3, 0), clampInt(value[1], -3, 3, 0), clampInt(value[2], -3, 3, 0)];
}

export interface DeriveDocumentPrintDraftOptions {
  readonly profile?: PrintModeProfile | null;
  readonly currentDraft?: Partial<UnifiedPrintDraftSettings> | null;
  /**
   * When true, keeps an existing non-`"none"` bicolor `cut_mode` (such as `"after_job"` or
   * `"every_n"`) while staying on the same document whose `print_prefs.cut_mode` remained `"full"`.
   */
  readonly preserveNonNoneBicolorCutMode?: boolean;
  /** When false, skips syncing `margin_mm` and FBPL/TD-RJ custom label dimensions from canvas. */
  readonly syncCanvasGeometry?: boolean;
}

/**
 * Derives every print-draft field owned by `doc` for `(printer, capabilities)`.
 *
 * Inventory of document-owned fields:
 * - `brother_vc500w`: `doc.print_prefs.{mode, cut_mode, brightness, color_balance}`, `mirror: false`
 * - `bicolor_black_red` (QL/QL2): `doc.print_prefs.cut_mode` (`"none"` vs cutter default)
 * - All adapters with backend mirror support: `doc.mirror_output`
 * - Adjustable-margin monochrome native adapters (PT / QL / QL2 / TD-RJ): `doc.canvas.margins_mm`
 * - Custom-size FBPL / TD-RJ (`media_code === "custom"`): `doc.canvas.{width_mm, height_mm}`
 * - Non-native adapters: `doc.mirror_output` + `doc.print_prefs` for full-color / bicolor docs
 */
export function deriveDocumentPrintDraftPatch(
  doc: UnifiedDocument,
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  options: DeriveDocumentPrintDraftOptions = {},
): Partial<UnifiedPrintDraftSettings> {
  if (!capabilities?.native) {
    const patch: Partial<UnifiedPrintDraftSettings> = {
      mirror: Boolean(doc.mirror_output),
    };
    if (doc.color_mode === "full_color") {
      patch.mode = mapPrintPrefModeToBackend(doc.print_prefs?.mode ?? "vivid");
      patch.cut_mode = "each_label";
      patch.half_cut = doc.print_prefs?.cut_mode === "half";
      patch.brightness = clampInt(doc.print_prefs?.brightness ?? 0, -3, 3, 0);
      patch.color_balance = clampColorBalance(doc.print_prefs?.color_balance ?? [0, 0, 0]);
    } else if (doc.color_mode === "bicolor_black_red") {
      patch.cut_mode = doc.print_prefs?.cut_mode === "none" ? "none" : "each_label";
    }
    return patch;
  }

  if (capabilities.adapter === "brother_vc500w") {
    const modeValues = Array.isArray(capabilities.fields?.mode?.values)
      ? capabilities.fields.mode.values.filter((v): v is string => typeof v === "string")
      : ["vivid", "standard"];
    const prefMode = mapPrintPrefModeToBackend(doc.print_prefs?.mode ?? "vivid");
    const mode = modeValues.includes(prefMode) ? prefMode : (modeValues[0] ?? "vivid");
    return {
      mode,
      cut_mode: "each_label",
      half_cut: doc.print_prefs?.cut_mode === "half",
      mirror: false,
      brightness: clampInt(doc.print_prefs?.brightness ?? 0, -3, 3, 0),
      color_balance: clampColorBalance(doc.print_prefs?.color_balance ?? [0, 0, 0]),
    };
  }

  const patch: Partial<UnifiedPrintDraftSettings> = {};
  const supportsBackendMirror = Boolean(capabilities.fields?.mirror?.supported);
  patch.mirror = supportsBackendMirror
    ? typeof doc.mirror_output === "boolean"
      ? doc.mirror_output
      : Boolean(capabilities.default_settings?.mirror)
    : false;

  if (isBicolorPrintActive(doc, printer, capabilities)) {
    if (capabilities.fields?.cut_mode?.supported === false) {
      patch.cut_mode = "none";
    } else if (doc.print_prefs?.cut_mode === "none") {
      patch.cut_mode = "none";
    } else {
      const currentCut = options.currentDraft?.cut_mode;
      if (options.preserveNonNoneBicolorCutMode && currentCut && currentCut !== "none") {
        patch.cut_mode = currentCut;
      } else {
        const defaultCut = capabilities.default_settings?.cut_mode;
        patch.cut_mode =
          typeof defaultCut === "string" && defaultCut.length > 0 && defaultCut !== "none"
            ? defaultCut
            : "each_label";
      }
    }
  }

  if (options.syncCanvasGeometry !== false) {
    const monoCaps = toMonoCapabilities(capabilities);
    const activeProfile =
      options.profile !== undefined
        ? options.profile
        : options.currentDraft
          ? resolveActiveProfile(capabilities, options.currentDraft as UnifiedPrintDraftSettings)
          : null;

    if (
      activeProfile &&
      isMonoNativeEditingActive({
        colorMode: doc.color_mode,
        capabilities: monoCaps,
        profile: activeProfile,
      })
    ) {
      const syncedMargin = computeSyncedDeviceMarginMm(doc, monoCaps, activeProfile);
      if (syncedMargin !== null) {
        patch.margin_mm = syncedMargin;
      }
    }

    const mediaCode = options.currentDraft?.media_code ?? capabilities.default_settings?.media_code;
    const isCustomSizeAdapter =
      capabilities.adapter === "brother_fbpl" ||
      (capabilities.adapter === "brother_tdrj" && mediaCode === "custom");

    if (activeProfile && isCustomSizeAdapter && isFollowingLoadedMedia(doc)) {
      try {
        const scratch: Record<string, unknown> = {
          ...(options.currentDraft ?? {}),
          ...(typeof mediaCode === "string" ? { media_code: mediaCode } : {}),
        };
        const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
        if (
          printSettingsBrother.syncPaperSizeFromEditor(
            scratch as never,
            monoCaps,
            monoDoc,
            activeProfile,
          )
        ) {
          if (
            typeof scratch.label_width_mm === "number" &&
            Number.isFinite(scratch.label_width_mm)
          ) {
            patch.label_width_mm = scratch.label_width_mm;
          }
          if (
            typeof scratch.label_length_mm === "number" &&
            Number.isFinite(scratch.label_length_mm)
          ) {
            patch.label_length_mm = scratch.label_length_mm;
          }
        }
      } catch {
        // Ignore partial capability shapes during custom-dimension derivation.
      }
    }
  }

  return patch;
}

/**
 * Canonical signature of every document-owned print setting so hooks only re-derive draft fields
 * when the document's own persisted output settings change (not on local dialog edits).
 */
export function documentPrintSettingsKey(doc: UnifiedDocument): string {
  const p = doc.print_prefs;
  const c = doc.canvas;
  const m = c.margins_mm;
  return [
    doc.color_mode,
    String(Boolean(doc.mirror_output)),
    p.mode,
    p.cut_mode,
    String(p.brightness),
    p.color_balance.join(","),
    String(c.width_mm),
    String(c.height_mm),
    c.orientation,
    `${m.top},${m.right},${m.bottom},${m.left}`,
    c.media_selection?.mode ?? "",
  ].join("|");
}

function fieldValueEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a === "number" && typeof b === "number") {
    return Math.abs(a - b) <= 1e-4;
  }
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((v, idx) => v === b[idx]);
  }
  return false;
}

/**
 * Applies all document-owned print settings onto `draft`. Returns `draft` unchanged when every
 * derived field already matches so React state updates stay minimal.
 */
export function applyDocumentPrintSettingsToDraft(
  draft: UnifiedPrintDraftSettings,
  doc: UnifiedDocument,
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  options: Omit<DeriveDocumentPrintDraftOptions, "currentDraft"> = {},
): UnifiedPrintDraftSettings {
  const patch = deriveDocumentPrintDraftPatch(doc, printer, capabilities, {
    ...options,
    currentDraft: draft,
  });
  let changed = false;
  for (const key of Object.keys(patch) as (keyof UnifiedPrintDraftSettings)[]) {
    if (!fieldValueEqual(draft[key], patch[key])) {
      changed = true;
      break;
    }
  }
  if (!changed) return draft;
  return { ...draft, ...patch };
}
