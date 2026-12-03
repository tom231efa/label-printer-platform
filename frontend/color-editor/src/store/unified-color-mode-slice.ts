import type { StateCreator } from "zustand/vanilla";
import {
  analyzeDowngradeImpact,
  type ColorDowngradeOptions,
  type ColorModeTransformResult,
  convertDocumentToColorMode,
  type DowngradeImpactReport,
  removeColorElementsForMode,
  type UnifiedColorMode,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  commitValidatedUnifiedDocument,
  type UnifiedMutationResult,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";

export type ColorCapabilityKind =
  | "monochrome_1bit"
  | "bicolor_black_red"
  | "full_color_rgb24"
  | "unknown";

export type RollMediaKind = "unknown" | "dk_2251_bicolor" | "dk_2205_mono";

export interface PrinterSummaryProjection {
  readonly id: string;
  readonly name: string;
  readonly model?: string;
  readonly colorCapability: ColorCapabilityKind;
  readonly online: boolean;
  readonly mediaWidthMm?: number | null;
  readonly mediaRemainPercent?: number | null;
  readonly mediaRemainInches?: number | null;
  readonly lowMediaWarning?: boolean;
  readonly mediaType?: string | null;
  readonly rollMediaKind?: RollMediaKind;
  readonly rollMediaConfirmable?: boolean;
  readonly busy?: boolean;
  readonly agentBusy?: boolean;
  readonly dynamicGeometry?: boolean;
}

export type ColorDowngradeTrigger = "manual" | "device_change" | "supply_change" | "print";
export type ColorDowngradeAction = "convert" | "remove";

export interface PendingColorDowngrade {
  readonly fromMode: UnifiedColorMode;
  readonly targetMode: UnifiedColorMode;
  readonly trigger: ColorDowngradeTrigger;
  readonly impact: DowngradeImpactReport;
  readonly downgradeOptions?: ColorDowngradeOptions;
  readonly deviceId: string | null;
  readonly deviceName: string | null;
}

export interface ColorCapabilityMismatch {
  readonly documentMode: UnifiedColorMode;
  readonly deviceMaxMode: UnifiedColorMode;
  readonly deviceId: string | null;
  readonly deviceName: string | null;
}

export interface RequestColorModeChangeOptions {
  readonly trigger?: ColorDowngradeTrigger;
  readonly downgradeOptions?: ColorDowngradeOptions;
  readonly deviceId?: string | null;
  readonly deviceName?: string | null;
}

export type ColorModeRequestResult =
  | { readonly status: "unchanged"; readonly impact: DowngradeImpactReport }
  | {
      readonly status: "applied";
      readonly impact: DowngradeImpactReport;
      readonly transform: ColorModeTransformResult;
    }
  | { readonly status: "confirmation_required"; readonly impact: DowngradeImpactReport };

export interface UnifiedColorModeSliceState {
  readonly pendingColorDowngrade: PendingColorDowngrade | null;
  readonly colorCapabilityMismatch: ColorCapabilityMismatch | null;
}

export interface UnifiedColorModeSliceActions {
  analyzeColorModeChange: (
    targetMode: UnifiedColorMode,
    options?: ColorDowngradeOptions,
  ) => DowngradeImpactReport;
  requestColorModeChange: (
    targetMode: UnifiedColorMode,
    options?: RequestColorModeChangeOptions,
  ) => UnifiedMutationResult<ColorModeRequestResult>;
  confirmColorModeDowngrade: (
    action: ColorDowngradeAction,
    fallbackDowngradeOptions?: ColorDowngradeOptions,
  ) => UnifiedMutationResult<ColorModeTransformResult>;
  cancelColorModeDowngrade: () => void;
  dismissPendingColorDowngrade: () => void;
  applyColorModeChange: (
    targetMode: UnifiedColorMode,
    action?: ColorDowngradeAction,
    downgradeOptions?: ColorDowngradeOptions,
  ) => UnifiedMutationResult<ColorModeTransformResult>;
  clearColorCapabilityMismatch: () => void;
}

export type UnifiedColorModeSlice = UnifiedColorModeSliceState & UnifiedColorModeSliceActions;

export const DEFAULT_UNIFIED_COLOR_MODE_STATE: UnifiedColorModeSliceState = {
  pendingColorDowngrade: null,
  colorCapabilityMismatch: null,
};

export const createUnifiedColorModeSlice: StateCreator<
  UnifiedEditorStore,
  [],
  [],
  UnifiedColorModeSlice
> = (set, get) => {
  function commitTransformInSingleTransaction(
    targetMode: UnifiedColorMode,
    action: ColorDowngradeAction,
    downgradeOptions?: ColorDowngradeOptions,
  ): UnifiedMutationResult<ColorModeTransformResult> {
    const state = get();
    const transform =
      action === "remove"
        ? removeColorElementsForMode(state.document, targetMode, downgradeOptions)
        : convertDocumentToColorMode(state.document, targetMode, downgradeOptions);

    const validation = validateUnifiedDocument(transform.document);
    if (!validation.valid) {
      return unifiedFail(validation.issues[0]?.code ?? "VALIDATION_FAILED", validation.issues);
    }

    const hadOuterTx = state.transactionSnapshot !== null;
    if (!hadOuterTx) {
      const begun = state.beginTransaction(`color_mode_${action}`);
      if (!begun.ok) return begun;
    }

    const committed = commitValidatedUnifiedDocument(
      get,
      set,
      transform.document,
      transform,
      true,
      { editingTextId: null },
    );

    if (!committed.ok) {
      if (!hadOuterTx) get().cancelTransaction();
      return committed;
    }

    set({
      pendingColorDowngrade: null,
      colorCapabilityMismatch: null,
    });

    if (!hadOuterTx) {
      const done = get().commitTransaction();
      if (!done.ok) return done;
    }

    return unifiedOk(transform);
  }

  return {
    ...DEFAULT_UNIFIED_COLOR_MODE_STATE,

    analyzeColorModeChange(targetMode, options) {
      return analyzeDowngradeImpact(get().document, targetMode, options);
    },

    requestColorModeChange(targetMode, options) {
      const state = get();
      const impact = analyzeDowngradeImpact(state.document, targetMode, options?.downgradeOptions);

      if (impact.transition === "same") {
        set({ pendingColorDowngrade: null, colorCapabilityMismatch: null });
        return unifiedOk({ status: "unchanged", impact });
      }

      if (impact.transition === "upgrade" || !impact.requiresConfirmation) {
        const applied = commitTransformInSingleTransaction(
          targetMode,
          "convert",
          options?.downgradeOptions,
        );
        if (!applied.ok) return applied;
        return unifiedOk({ status: "applied", impact, transform: applied.value });
      }

      set({
        pendingColorDowngrade: {
          fromMode: state.document.color_mode,
          targetMode,
          trigger: options?.trigger ?? "manual",
          impact,
          downgradeOptions: options?.downgradeOptions,
          deviceId: options?.deviceId ?? null,
          deviceName: options?.deviceName ?? null,
        },
      });
      return unifiedOk({ status: "confirmation_required", impact });
    },

    confirmColorModeDowngrade(action, fallbackDowngradeOptions) {
      const pending = get().pendingColorDowngrade;
      if (pending === null) {
        return unifiedFail("NO_PENDING_COLOR_DOWNGRADE");
      }
      return commitTransformInSingleTransaction(
        pending.targetMode,
        action,
        pending.downgradeOptions ?? fallbackDowngradeOptions,
      );
    },

    cancelColorModeDowngrade() {
      const state = get();
      const pending = state.pendingColorDowngrade;
      if (pending === null) return;

      if (pending.trigger === "device_change" || pending.trigger === "supply_change") {
        set({
          pendingColorDowngrade: null,
          colorCapabilityMismatch: {
            documentMode: state.document.color_mode,
            deviceMaxMode: pending.targetMode,
            deviceId: pending.deviceId,
            deviceName: pending.deviceName,
          },
        });
        return;
      }

      set({ pendingColorDowngrade: null });
    },

    dismissPendingColorDowngrade() {
      if (get().pendingColorDowngrade === null) return;
      set({ pendingColorDowngrade: null });
    },

    applyColorModeChange(targetMode, action = "convert", downgradeOptions) {
      return commitTransformInSingleTransaction(targetMode, action, downgradeOptions);
    },

    clearColorCapabilityMismatch() {
      if (get().colorCapabilityMismatch === null) return;
      set({ colorCapabilityMismatch: null });
    },
  };
};
