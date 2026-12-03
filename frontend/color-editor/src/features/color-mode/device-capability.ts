import { getSticker } from "../../assets/catalog.ts";
import {
  analyzeDowngradeImpact,
  COLOR_MODE_RANK,
  type ColorDowngradeOptions,
  type ColorModeTransformResult,
  compareColorModes,
  convertDocumentToColorMode,
  type DowngradeImpactCategory,
  type DowngradeImpactReport,
  removeColorElementsForMode,
  type UnifiedColorMode,
  type UnifiedDocument,
} from "../../model/index.ts";
import type {
  ColorCompatibilityResult,
  ColorModeChangeAction,
  ColorModeDowngradeTarget,
  ColorModeSwitchTrigger,
  DeviceSupplyColorTarget,
  DowngradeSummaryItem,
  PendingColorDowngrade,
} from "./types.ts";

/** Deterministic display order for affected content categories in the downgrade dialog. */
export const DOWNGRADE_CATEGORY_ORDER: readonly DowngradeImpactCategory[] = [
  "sticker",
  "background_image",
  "background_pattern",
  "background_color",
  "page_frame",
  "image",
  "text",
  "datetime",
  "barcode",
  "shape",
  "line",
  "symbol",
  "frame",
  "table",
] as const;

export const DOWNGRADE_CATEGORY_LABEL_KEYS: Readonly<Record<DowngradeImpactCategory, string>> = {
  sticker: "colorMode.impact.sticker",
  background_image: "colorMode.impact.background_image",
  background_pattern: "colorMode.impact.background_pattern",
  background_color: "colorMode.impact.background_color",
  page_frame: "colorMode.impact.page_frame",
  image: "colorMode.impact.image",
  text: "colorMode.impact.text",
  datetime: "colorMode.impact.datetime",
  barcode: "colorMode.impact.barcode",
  shape: "colorMode.impact.shape",
  line: "colorMode.impact.line",
  symbol: "colorMode.impact.symbol",
  frame: "colorMode.impact.frame",
  table: "colorMode.impact.table",
};

function minColorMode(a: UnifiedColorMode, b: UnifiedColorMode): UnifiedColorMode {
  return COLOR_MODE_RANK[a] <= COLOR_MODE_RANK[b] ? a : b;
}

/**
 * Resolves the effective maximum `UnifiedColorMode` supported by a device and its installed supply.
 * Mirrors §5.1 and `web/editor-routing.js`:
 * - Unselected or unknown devices default to `monochrome`.
 * - Bicolor devices with a mono roll (`dk_2205_mono`) or an unconfirmed 62 mm roll resolve to `monochrome`.
 * - When `supplyColorMode` is also provided, the lower capability between device and supply wins.
 */
export function resolveDeviceColorMode(
  target: DeviceSupplyColorTarget | null | undefined,
): UnifiedColorMode {
  if (!target) return "monochrome";
  if (target.colorMode) return target.colorMode;

  let baseMode: UnifiedColorMode;
  switch (target.colorCapability) {
    case "full_color_rgb24":
      baseMode = target.rollMediaKind === "dk_2205_mono" ? "monochrome" : "full_color";
      break;
    case "bicolor_black_red":
      if (
        target.rollMediaKind === "dk_2205_mono" ||
        (target.rollMediaConfirmable === true && target.rollMediaKind !== "dk_2251_bicolor")
      ) {
        baseMode = "monochrome";
      } else {
        baseMode = "bicolor_black_red";
      }
      break;
    default:
      baseMode = "monochrome";
      break;
  }

  if (target.supplyColorMode) {
    return minColorMode(baseMode, target.supplyColorMode);
  }
  return baseMode;
}

/** Auto-determines the initial color mode for a newly created unified document (§5.1). */
export function resolveColorModeForNewDocument(
  target: DeviceSupplyColorTarget | null | undefined,
): UnifiedColorMode {
  return resolveDeviceColorMode(target);
}

/**
 * Checks whether a document's color mode fits within the active device/supply capability.
 * When the document requires more colors than the target supports, returns a concise issue
 * entry for the status bar `!` drawer and top-bar switcher.
 */
export function evaluateColorCompatibility(
  documentMode: UnifiedColorMode,
  target: DeviceSupplyColorTarget | null | undefined,
): ColorCompatibilityResult {
  if (!target) {
    return {
      compatible: true,
      documentMode,
      targetMode: null,
      issue: null,
    };
  }
  const targetMode = resolveDeviceColorMode(target);
  const exceeds = compareColorModes(documentMode, targetMode) === "downgrade";
  if (!exceeds) {
    return {
      compatible: true,
      documentMode,
      targetMode,
      issue: null,
    };
  }
  return {
    compatible: false,
    documentMode,
    targetMode,
    issue: {
      code: "color_exceeds_supply",
      severity: "warning",
      messageKey: "colorMode.issue.exceedsSupply",
      documentMode,
      targetMode,
      targetName: target.name,
    },
  };
}

/** Built-in sticker palette resolver used when callers do not supply a custom lookup. */
export function defaultStickerDefaultPalette(
  stickerId: string,
): Readonly<Record<string, string>> | undefined {
  return getSticker(stickerId)?.palette;
}

/** Merges caller downgrade options with the built-in sticker default palette resolver. */
export function resolveDowngradeOptions(options?: ColorDowngradeOptions): ColorDowngradeOptions {
  return {
    grayscaleImageIds: options?.grayscaleImageIds,
    bicolorSafeImageIds: options?.bicolorSafeImageIds,
    stickerDefaultPalette: options?.stickerDefaultPalette ?? defaultStickerDefaultPalette,
  };
}

/** Extracts deterministically ordered non-zero category rows from a downgrade impact report. */
export function buildDowngradeSummaryItems(
  impact: DowngradeImpactReport,
): readonly DowngradeSummaryItem[] {
  const items: DowngradeSummaryItem[] = [];
  for (const category of DOWNGRADE_CATEGORY_ORDER) {
    const count = impact.countsByCategory[category] ?? 0;
    if (count > 0) {
      items.push({
        category,
        labelKey: DOWNGRADE_CATEGORY_LABEL_KEYS[category],
        count,
      });
    }
  }
  return items;
}

/**
 * Pure helper delegating directly to `model/color-rules.ts` to produce the next `UnifiedDocument`.
 * Store adapters may call this directly inside a single undo transaction.
 */
export function applyColorModeTransition(
  document: UnifiedDocument,
  targetMode: UnifiedColorMode,
  action: ColorModeChangeAction,
  options?: ColorDowngradeOptions,
): ColorModeTransformResult {
  const resolved = resolveDowngradeOptions(options);
  if (action === "remove_color_elements") {
    return removeColorElementsForMode(document, targetMode, resolved);
  }
  return convertDocumentToColorMode(document, targetMode, resolved);
}

export type EvaluatedModeSwitch =
  | { readonly decision: "noop" }
  | {
      readonly decision: "apply_direct";
      readonly action: "upgrade" | "convert";
      readonly fromMode: UnifiedColorMode;
      readonly toMode: UnifiedColorMode;
      readonly impact: DowngradeImpactReport;
      readonly zeroImpact: boolean;
    }
  | {
      readonly decision: "confirm_downgrade";
      readonly pending: PendingColorDowngrade;
    };

/**
 * Evaluates a color mode switch request against `model/color-rules.ts::analyzeDowngradeImpact`.
 * - Same mode -> noop.
 * - Upgrade -> apply_direct without confirmation.
 * - Downgrade with 0 affected items -> apply_direct (zero-impact short-circuit).
 * - Downgrade with > 0 affected items -> confirm_downgrade with summary items.
 */
export function evaluateColorModeSwitch(
  document: UnifiedDocument,
  targetMode: UnifiedColorMode,
  params: {
    readonly trigger?: ColorModeSwitchTrigger;
    readonly downgradeOptions?: ColorDowngradeOptions;
    readonly targetLabel?: string;
    readonly target?: DeviceSupplyColorTarget | null;
    readonly onCommitTarget?: () => void;
    readonly onCancelTarget?: () => void;
  } = {},
): EvaluatedModeSwitch {
  const fromMode = document.color_mode;
  const transition = compareColorModes(fromMode, targetMode);
  if (transition === "same") {
    return { decision: "noop" };
  }

  const resolvedOptions = resolveDowngradeOptions(params.downgradeOptions);
  const impact = analyzeDowngradeImpact(document, targetMode, resolvedOptions);

  if (transition === "upgrade") {
    return {
      decision: "apply_direct",
      action: "upgrade",
      fromMode,
      toMode: targetMode,
      impact,
      zeroImpact: true,
    };
  }

  if (!impact.requiresConfirmation) {
    return {
      decision: "apply_direct",
      action: "convert",
      fromMode,
      toMode: targetMode,
      impact,
      zeroImpact: true,
    };
  }

  const downgradeTarget = targetMode as ColorModeDowngradeTarget;
  return {
    decision: "confirm_downgrade",
    pending: {
      trigger: params.trigger ?? "manual",
      fromMode,
      toMode: downgradeTarget,
      impact,
      summaryItems: buildDowngradeSummaryItems(impact),
      targetLabel: params.targetLabel,
      target: params.target,
      onCommitTarget: params.onCommitTarget,
      onCancelTarget: params.onCancelTarget,
    },
  };
}

export type EvaluatedDeviceSupplySwitch =
  | { readonly decision: "compatible"; readonly targetMode: UnifiedColorMode }
  | {
      readonly decision: "apply_direct";
      readonly action: "upgrade" | "convert";
      readonly fromMode: UnifiedColorMode;
      readonly toMode: UnifiedColorMode;
      readonly impact: DowngradeImpactReport;
      readonly zeroImpact: boolean;
    }
  | {
      readonly decision: "confirm_downgrade";
      readonly pending: PendingColorDowngrade;
    };

/**
 * Evaluates switching to another device or supply.
 * - If the target supports equal or greater color capability than the document:
 *   returns `compatible` (or `apply_direct` upgrade if `autoUpgrade` is true).
 * - If the target supports lower color capability: runs the exact same downgrade check as manual switch.
 */
export function evaluateDeviceOrSupplySwitch(
  document: UnifiedDocument,
  target: DeviceSupplyColorTarget | null | undefined,
  params: {
    readonly trigger?: Exclude<ColorModeSwitchTrigger, "manual">;
    readonly autoUpgrade?: boolean;
    readonly downgradeOptions?: ColorDowngradeOptions;
    readonly onCommitTarget?: () => void;
    readonly onCancelTarget?: () => void;
  } = {},
): EvaluatedDeviceSupplySwitch {
  const targetMode = resolveDeviceColorMode(target);
  const transition = compareColorModes(document.color_mode, targetMode);

  if (transition === "same") {
    return { decision: "compatible", targetMode };
  }
  if (transition === "upgrade" && !params.autoUpgrade) {
    return { decision: "compatible", targetMode };
  }

  const evaluated = evaluateColorModeSwitch(document, targetMode, {
    trigger: params.trigger ?? "device",
    downgradeOptions: params.downgradeOptions,
    targetLabel: target?.name,
    target,
    onCommitTarget: params.onCommitTarget,
    onCancelTarget: params.onCancelTarget,
  });

  if (evaluated.decision === "noop") {
    return { decision: "compatible", targetMode };
  }
  return evaluated;
}
