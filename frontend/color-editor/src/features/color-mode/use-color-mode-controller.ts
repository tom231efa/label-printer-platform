import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  type ColorDowngradeOptions,
  compareColorModes,
  type UnifiedColorMode,
  type UnifiedDocument,
} from "../../model/index.ts";
import type {
  ColorDowngradeTrigger,
  PendingColorDowngrade as StorePendingColorDowngrade,
  UnifiedEditorStoreApi,
} from "../../store/index.ts";
import {
  buildDowngradeSummaryItems,
  evaluateColorCompatibility,
  evaluateColorModeSwitch,
  evaluateDeviceOrSupplySwitch,
  resolveDeviceColorMode,
  resolveDowngradeOptions,
} from "./device-capability.ts";
import type {
  ColorCompatibilityResult,
  ColorModeApplyRequest,
  ColorModeApplyResult,
  ColorModeChangeAction,
  ColorModeDowngradeTarget,
  ColorModeNotificationKind,
  ColorModeSwitchTrigger,
  ColorModeTransitionOutcome,
  DeviceSupplyColorTarget,
  DeviceSwitchRequestOptions,
  PendingColorDowngrade,
} from "./types.ts";

export interface UseColorModeControllerParams {
  /**
   * Unified editor store used as the single source of truth for `pendingColorDowngrade`.
   * When omitted (e.g. standalone component tests), falls back to local state + `onApplyModeChange`.
   */
  readonly store?: UnifiedEditorStoreApi;
  /** Current unified document (v3). */
  readonly document: UnifiedDocument;
  /** Currently active device/supply target (used to compute live compatibility warnings). */
  readonly activeTarget?: DeviceSupplyColorTarget | null;
  /** Optional extra downgrade analysis options (e.g. grayscaleImageIds or custom sticker resolver). */
  readonly downgradeOptions?: ColorDowngradeOptions;
  /**
   * Commits a color mode transition to the document store in a single undoable transaction.
   * Optional when `store` is supplied; used in standalone mode when `store` is omitted.
   */
  readonly onApplyModeChange?: (request: ColorModeApplyRequest) => ColorModeApplyResult;
  /** Optional toast callback for concise completion feedback. */
  readonly onNotify?: (message: string, kind: ColorModeNotificationKind) => void;
}

export interface ColorModeController {
  readonly currentMode: UnifiedColorMode;
  readonly pendingDowngrade: PendingColorDowngrade | null;
  readonly compatibility: ColorCompatibilityResult;
  /** Requests a manual color mode change (from the top bar or Design tab). */
  readonly requestColorMode: (targetMode: UnifiedColorMode) => ColorModeTransitionOutcome;
  /** Requests a device, supply, or print-target change using the exact same downgrade flow. */
  readonly requestDeviceOrSupplyChange: (
    target: DeviceSupplyColorTarget | null,
    options?: DeviceSwitchRequestOptions,
  ) => ColorModeTransitionOutcome;
  /** Confirms a pending downgrade using the "转换" (convert colors) strategy. */
  readonly confirmConvert: () => ColorModeTransitionOutcome;
  /** Confirms a pending downgrade using the "删除彩色元素" (remove color elements) strategy. */
  readonly confirmRemoveColorElements: () => ColorModeTransitionOutcome;
  /** Cancels a pending downgrade without altering the document's `color_mode`. */
  readonly cancelDowngrade: () => void;
  /** Silently dismisses a pending downgrade without committing target callbacks (e.g. leaving view). */
  readonly dismissDowngrade: () => void;
}

interface PendingTargetBinding {
  readonly forStorePending: StorePendingColorDowngrade;
  readonly trigger: ColorModeSwitchTrigger;
  readonly target?: DeviceSupplyColorTarget | null;
  readonly onCommitTarget?: () => void;
  readonly onCancelTarget?: () => void;
}

const NOOP_SUBSCRIBE = () => () => {};

function toStoreTrigger(trigger: ColorModeSwitchTrigger): ColorDowngradeTrigger {
  if (
    trigger === "device" ||
    trigger === "template" ||
    trigger === "draft" ||
    trigger === "import"
  ) {
    return "device_change";
  }
  if (trigger === "supply") return "supply_change";
  return trigger;
}

function fromStoreTrigger(trigger: ColorDowngradeTrigger): ColorModeSwitchTrigger {
  if (trigger === "device_change") return "device";
  if (trigger === "supply_change") return "supply";
  return trigger;
}

function projectStorePending(
  storePending: StorePendingColorDowngrade | null,
  binding: PendingTargetBinding | null,
): PendingColorDowngrade | null {
  if (!storePending) return null;
  const matchedBinding = binding?.forStorePending === storePending ? binding : null;
  return {
    trigger: matchedBinding?.trigger ?? fromStoreTrigger(storePending.trigger),
    fromMode: storePending.fromMode,
    toMode: storePending.targetMode as ColorModeDowngradeTarget,
    impact: storePending.impact,
    summaryItems: buildDowngradeSummaryItems(storePending.impact),
    targetLabel: storePending.deviceName ?? undefined,
    target: matchedBinding?.target,
    onCommitTarget: matchedBinding?.onCommitTarget,
    onCancelTarget: matchedBinding?.onCancelTarget,
  };
}

function isApplyFailure(
  result: ColorModeApplyResult,
): result is { readonly ok: false; readonly errorMessage?: string } {
  return result !== undefined && result.ok === false;
}

export function useColorModeController({
  store,
  document,
  activeTarget = null,
  downgradeOptions,
  onApplyModeChange,
  onNotify,
}: UseColorModeControllerParams): ColorModeController {
  // Fallback local state only used when `store` is omitted in standalone unit tests.
  const [fallbackPending, setFallbackPending] = useState<PendingColorDowngrade | null>(null);
  const storePending = useSyncExternalStore(
    store ? store.subscribe : NOOP_SUBSCRIBE,
    () => (store ? store.getState().pendingColorDowngrade : null),
    () => (store ? store.getState().pendingColorDowngrade : null),
  );

  // Non-serializable target callbacks bound to the active store pending downgrade reference.
  const bindingRef = useRef<PendingTargetBinding | null>(null);

  // Keep latest references so callbacks remain stable and always inspect current state.
  const storeRef = useRef(store);
  storeRef.current = store;
  const documentRef = useRef(document);
  documentRef.current = document;
  const downgradeOptionsRef = useRef(downgradeOptions);
  downgradeOptionsRef.current = downgradeOptions;
  const onApplyRef = useRef(onApplyModeChange);
  onApplyRef.current = onApplyModeChange;
  const onNotifyRef = useRef(onNotify);
  onNotifyRef.current = onNotify;
  const fallbackPendingRef = useRef(fallbackPending);
  fallbackPendingRef.current = fallbackPending;

  const updateFallbackPending = useCallback((next: PendingColorDowngrade | null) => {
    fallbackPendingRef.current = next;
    setFallbackPending(next);
  }, []);

  // Drop stale target callbacks whenever store pending downgrade clears or changes externally.
  if (store && bindingRef.current && bindingRef.current.forStorePending !== storePending) {
    bindingRef.current = null;
  }

  const pendingDowngrade = useMemo(
    () => (store ? projectStorePending(storePending, bindingRef.current) : fallbackPending),
    [store, storePending, fallbackPending],
  );

  // Auto-dismiss a stale pending dialog if the document's color_mode changed externally.
  useEffect(() => {
    const activeStore = storeRef.current;
    if (activeStore) {
      const current = activeStore.getState().pendingColorDowngrade;
      if (current && compareColorModes(document.color_mode, current.targetMode) !== "downgrade") {
        bindingRef.current = null;
        activeStore.getState().dismissPendingColorDowngrade();
      }
      return;
    }
    const current = fallbackPendingRef.current;
    if (current && compareColorModes(document.color_mode, current.toMode) !== "downgrade") {
      updateFallbackPending(null);
    }
  }, [document.color_mode, updateFallbackPending]);

  const compatibility = useMemo(
    () => evaluateColorCompatibility(document.color_mode, activeTarget),
    [document.color_mode, activeTarget],
  );

  const emitActionToast = useCallback((action: ColorModeChangeAction, zeroImpact: boolean) => {
    if (zeroImpact) return;
    if (action === "convert") {
      onNotifyRef.current?.(t("colorMode.toast.converted"), "ok");
    } else if (action === "remove_color_elements") {
      onNotifyRef.current?.(t("colorMode.toast.removed"), "ok");
    }
  }, []);

  const executeFallbackApply = useCallback(
    (
      action: ColorModeChangeAction,
      request: Omit<ColorModeApplyRequest, "action" | "downgradeOptions">,
      zeroImpact: boolean,
      onCommitTarget?: () => void,
    ): ColorModeTransitionOutcome => {
      const resolvedOptions = resolveDowngradeOptions(downgradeOptionsRef.current);
      const result = onApplyRef.current?.({
        ...request,
        action,
        downgradeOptions: resolvedOptions,
      });
      if (isApplyFailure(result)) {
        if (result.errorMessage) {
          onNotifyRef.current?.(result.errorMessage, "error");
        }
        return { status: "failed", errorMessage: result.errorMessage };
      }
      onCommitTarget?.();
      emitActionToast(action, zeroImpact);
      return {
        status: "applied",
        action,
        fromMode: request.fromMode,
        toMode: request.toMode,
        zeroImpact,
      };
    },
    [emitActionToast],
  );

  const requestColorMode = useCallback(
    (targetMode: UnifiedColorMode): ColorModeTransitionOutcome => {
      const activeStore = storeRef.current;
      if (activeStore) {
        const fromMode = activeStore.getState().document.color_mode;
        const resolvedOptions = resolveDowngradeOptions(downgradeOptionsRef.current);
        bindingRef.current = null;
        const res = activeStore.getState().requestColorModeChange(targetMode, {
          trigger: "manual",
          downgradeOptions: resolvedOptions,
        });
        if (!res.ok) {
          const errorMessage = translateUnifiedStoreError(res.code);
          onNotifyRef.current?.(errorMessage, "error");
          return { status: "failed", errorMessage };
        }
        if (res.value.status === "unchanged") {
          return { status: "noop" };
        }
        if (res.value.status === "applied") {
          const action: ColorModeChangeAction =
            res.value.impact.transition === "upgrade" ? "upgrade" : "convert";
          return { status: "applied", action, fromMode, toMode: targetMode, zeroImpact: true };
        }
        const pending = projectStorePending(activeStore.getState().pendingColorDowngrade, null);
        if (!pending) return { status: "noop" };
        return { status: "confirmation_required", pending };
      }

      const evaluated = evaluateColorModeSwitch(documentRef.current, targetMode, {
        trigger: "manual",
        downgradeOptions: downgradeOptionsRef.current,
      });
      if (evaluated.decision === "noop") {
        updateFallbackPending(null);
        return { status: "noop" };
      }
      if (evaluated.decision === "apply_direct") {
        updateFallbackPending(null);
        return executeFallbackApply(
          evaluated.action,
          {
            fromMode: evaluated.fromMode,
            toMode: evaluated.toMode,
            trigger: "manual",
            impact: evaluated.impact,
          },
          evaluated.zeroImpact,
        );
      }
      updateFallbackPending(evaluated.pending);
      return { status: "confirmation_required", pending: evaluated.pending };
    },
    [executeFallbackApply, updateFallbackPending],
  );

  const requestDeviceOrSupplyChange = useCallback(
    (
      target: DeviceSupplyColorTarget | null,
      options: DeviceSwitchRequestOptions = {},
    ): ColorModeTransitionOutcome => {
      const trigger = options.trigger ?? "device";
      const activeStore = storeRef.current;
      if (activeStore) {
        const doc = activeStore.getState().document;
        const targetMode = resolveDeviceColorMode(target);
        const transition = compareColorModes(doc.color_mode, targetMode);
        if (transition === "same" || (transition === "upgrade" && !options.autoUpgrade)) {
          bindingRef.current = null;
          activeStore.getState().dismissPendingColorDowngrade();
          activeStore.getState().clearColorCapabilityMismatch();
          options.onCommitTarget?.();
          return { status: "compatible", targetMode };
        }

        const resolvedOptions = resolveDowngradeOptions(downgradeOptionsRef.current);
        const res = activeStore.getState().requestColorModeChange(targetMode, {
          trigger: toStoreTrigger(trigger),
          downgradeOptions: resolvedOptions,
          deviceId: target?.id ?? null,
          deviceName: target?.name ?? null,
        });
        if (!res.ok) {
          const errorMessage = translateUnifiedStoreError(res.code);
          onNotifyRef.current?.(errorMessage, "error");
          return { status: "failed", errorMessage };
        }
        if (res.value.status === "unchanged") {
          bindingRef.current = null;
          options.onCommitTarget?.();
          return { status: "compatible", targetMode };
        }
        if (res.value.status === "applied") {
          bindingRef.current = null;
          options.onCommitTarget?.();
          const action: ColorModeChangeAction =
            res.value.impact.transition === "upgrade" ? "upgrade" : "convert";
          return {
            status: "applied",
            action,
            fromMode: doc.color_mode,
            toMode: targetMode,
            zeroImpact: true,
          };
        }
        const currentStorePending = activeStore.getState().pendingColorDowngrade;
        if (!currentStorePending) return { status: "compatible", targetMode };
        bindingRef.current = {
          forStorePending: currentStorePending,
          trigger,
          target,
          onCommitTarget: options.onCommitTarget,
          onCancelTarget: options.onCancelTarget,
        };
        const pending = projectStorePending(currentStorePending, bindingRef.current);
        if (!pending) return { status: "compatible", targetMode };
        return { status: "confirmation_required", pending };
      }

      const evaluated = evaluateDeviceOrSupplySwitch(documentRef.current, target, {
        trigger,
        autoUpgrade: options.autoUpgrade,
        downgradeOptions: downgradeOptionsRef.current,
        onCommitTarget: options.onCommitTarget,
        onCancelTarget: options.onCancelTarget,
      });
      if (evaluated.decision === "compatible") {
        updateFallbackPending(null);
        options.onCommitTarget?.();
        return { status: "compatible", targetMode: evaluated.targetMode };
      }
      if (evaluated.decision === "apply_direct") {
        updateFallbackPending(null);
        return executeFallbackApply(
          evaluated.action,
          {
            fromMode: evaluated.fromMode,
            toMode: evaluated.toMode,
            trigger,
            impact: evaluated.impact,
          },
          evaluated.zeroImpact,
          options.onCommitTarget,
        );
      }
      updateFallbackPending(evaluated.pending);
      return { status: "confirmation_required", pending: evaluated.pending };
    },
    [executeFallbackApply, updateFallbackPending],
  );

  const confirmPending = useCallback(
    (action: "convert" | "remove_color_elements"): ColorModeTransitionOutcome => {
      const activeStore = storeRef.current;
      if (activeStore) {
        const current = activeStore.getState().pendingColorDowngrade;
        if (!current) return { status: "noop" };
        const matchedBinding =
          bindingRef.current?.forStorePending === current ? bindingRef.current : null;
        const fromMode = activeStore.getState().document.color_mode;
        if (compareColorModes(fromMode, current.targetMode) !== "downgrade") {
          bindingRef.current = null;
          activeStore.getState().dismissPendingColorDowngrade();
          matchedBinding?.onCommitTarget?.();
          return { status: "noop" };
        }
        const storeAction = action === "remove_color_elements" ? "remove" : "convert";
        const res = activeStore
          .getState()
          .confirmColorModeDowngrade(
            storeAction,
            resolveDowngradeOptions(downgradeOptionsRef.current),
          );
        if (!res.ok) {
          const errorMessage = translateUnifiedStoreError(res.code);
          onNotifyRef.current?.(errorMessage, "error");
          return { status: "failed", errorMessage };
        }
        bindingRef.current = null;
        matchedBinding?.onCommitTarget?.();
        emitActionToast(action, false);
        return {
          status: "applied",
          action,
          fromMode,
          toMode: current.targetMode,
          zeroImpact: false,
        };
      }

      const pending = fallbackPendingRef.current;
      if (!pending) return { status: "noop" };
      if (compareColorModes(documentRef.current.color_mode, pending.toMode) !== "downgrade") {
        updateFallbackPending(null);
        pending.onCommitTarget?.();
        return { status: "noop" };
      }
      const outcome = executeFallbackApply(
        action,
        {
          fromMode: documentRef.current.color_mode,
          toMode: pending.toMode,
          trigger: pending.trigger,
          impact: pending.impact,
        },
        false,
        pending.onCommitTarget,
      );
      if (outcome.status !== "failed") {
        updateFallbackPending(null);
      }
      return outcome;
    },
    [emitActionToast, executeFallbackApply, updateFallbackPending],
  );

  const confirmConvert = useCallback(() => confirmPending("convert"), [confirmPending]);

  const confirmRemoveColorElements = useCallback(
    () => confirmPending("remove_color_elements"),
    [confirmPending],
  );

  const cancelDowngrade = useCallback(() => {
    const activeStore = storeRef.current;
    if (activeStore) {
      const current = activeStore.getState().pendingColorDowngrade;
      if (!current) return;
      const matchedBinding =
        bindingRef.current?.forStorePending === current ? bindingRef.current : null;
      const effectiveTrigger = matchedBinding?.trigger ?? fromStoreTrigger(current.trigger);
      bindingRef.current = null;
      activeStore.getState().cancelColorModeDowngrade();
      // Notify cancellation first so device-switch handlers mark `downgradeDeclined` before
      // committing the device selection (prevents re-prompting on follow-up supply hydration).
      matchedBinding?.onCancelTarget?.();
      if (effectiveTrigger === "device" || effectiveTrigger === "supply") {
        matchedBinding?.onCommitTarget?.();
      }
      return;
    }

    const pending = fallbackPendingRef.current;
    if (!pending) return;
    updateFallbackPending(null);
    pending.onCancelTarget?.();
    if (pending.trigger === "device" || pending.trigger === "supply") {
      pending.onCommitTarget?.();
    }
  }, [updateFallbackPending]);

  const dismissDowngrade = useCallback(() => {
    bindingRef.current = null;
    const activeStore = storeRef.current;
    if (activeStore) {
      activeStore.getState().dismissPendingColorDowngrade();
      return;
    }
    updateFallbackPending(null);
  }, [updateFallbackPending]);

  return {
    currentMode: document.color_mode,
    pendingDowngrade,
    compatibility,
    requestColorMode,
    requestDeviceOrSupplyChange,
    confirmConvert,
    confirmRemoveColorElements,
    cancelDowngrade,
    dismissDowngrade,
  };
}
