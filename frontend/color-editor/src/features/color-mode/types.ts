import type {
  ColorDowngradeOptions,
  DowngradeImpactCategory,
  DowngradeImpactReport,
  UnifiedColorMode,
} from "../../model/index.ts";
import type { ColorCapabilityKind, RollMediaKind } from "../../store/index.ts";

/** Source that initiated a color mode transition check. */
export type ColorModeSwitchTrigger =
  | "manual"
  | "device"
  | "supply"
  | "print"
  | "template"
  | "draft"
  | "import";

/** Target modes reachable via a downgrade (monochrome or black-red). */
export type ColorModeDowngradeTarget = Exclude<UnifiedColorMode, "full_color">;

/** Action applied to the document when committing a color mode change. */
export type ColorModeChangeAction = "upgrade" | "convert" | "remove_color_elements";

/** Toast notification severity emitted by the controller. */
export type ColorModeNotificationKind = "info" | "ok" | "error";

/**
 * Device and/or supply description used to infer maximum printable color capability.
 * Structurally compatible with `PrinterSummaryProjection` from `store/index.ts`.
 */
export interface DeviceSupplyColorTarget {
  readonly id?: string | null;
  readonly name?: string;
  readonly colorCapability?: ColorCapabilityKind | null;
  readonly rollMediaKind?: RollMediaKind | null;
  readonly rollMediaConfirmable?: boolean;
  /** Optional explicit color ceiling of the installed supply (e.g. mono tape in bicolor device). */
  readonly supplyColorMode?: UnifiedColorMode | null;
  /** Optional pre-resolved target color mode (takes precedence when explicitly provided). */
  readonly colorMode?: UnifiedColorMode | null;
}

/** Issue surfaced in the status bar `!` drawer and top-bar switcher when doc exceeds supply. */
export interface ColorCompatibilityIssue {
  readonly code: "color_exceeds_supply";
  readonly severity: "warning";
  readonly messageKey: "colorMode.issue.exceedsSupply";
  readonly documentMode: UnifiedColorMode;
  readonly targetMode: UnifiedColorMode;
  readonly targetName?: string;
}

export interface ColorCompatibilityResult {
  readonly compatible: boolean;
  readonly documentMode: UnifiedColorMode;
  readonly targetMode: UnifiedColorMode | null;
  readonly issue: ColorCompatibilityIssue | null;
}

/** One category count row displayed in the downgrade confirmation summary list. */
export interface DowngradeSummaryItem {
  readonly category: DowngradeImpactCategory;
  readonly labelKey: string;
  readonly count: number;
}

/** Pending downgrade awaiting explicit user choice (convert / remove / cancel). */
export interface PendingColorDowngrade {
  readonly trigger: ColorModeSwitchTrigger;
  readonly fromMode: UnifiedColorMode;
  readonly toMode: ColorModeDowngradeTarget;
  readonly impact: DowngradeImpactReport;
  readonly summaryItems: readonly DowngradeSummaryItem[];
  readonly targetLabel?: string;
  readonly target?: DeviceSupplyColorTarget | null;
  readonly onCommitTarget?: () => void;
  readonly onCancelTarget?: () => void;
}

/** Payload passed to the document/store adapter to commit a color mode transition in one undo step. */
export interface ColorModeApplyRequest {
  readonly action: ColorModeChangeAction;
  readonly fromMode: UnifiedColorMode;
  readonly toMode: UnifiedColorMode;
  readonly trigger: ColorModeSwitchTrigger;
  readonly impact: DowngradeImpactReport;
  readonly downgradeOptions: ColorDowngradeOptions;
}

export type ColorModeApplyResult =
  | undefined
  | { readonly ok: true }
  | { readonly ok: false; readonly errorMessage?: string };

export interface DeviceSwitchRequestOptions {
  readonly trigger?: Exclude<ColorModeSwitchTrigger, "manual">;
  /**
   * When true, switching to a higher-capability device/supply silently upgrades the document
   * (useful for pristine empty documents). Defaults to false so existing artwork keeps its mode.
   */
  readonly autoUpgrade?: boolean;
  /** Commits the device/supply selection (also invoked on cancel for device/supply triggers). */
  readonly onCommitTarget?: () => void;
  /** Optional callback invoked when the user cancels the confirmation dialog. */
  readonly onCancelTarget?: () => void;
}

export type ColorModeTransitionOutcome =
  | { readonly status: "noop" }
  | { readonly status: "compatible"; readonly targetMode: UnifiedColorMode }
  | {
      readonly status: "applied";
      readonly action: ColorModeChangeAction;
      readonly fromMode: UnifiedColorMode;
      readonly toMode: UnifiedColorMode;
      readonly zeroImpact: boolean;
    }
  | {
      readonly status: "confirmation_required";
      readonly pending: PendingColorDowngrade;
    }
  | { readonly status: "failed"; readonly errorMessage?: string };
