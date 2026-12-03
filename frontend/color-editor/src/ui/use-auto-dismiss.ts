import { type FocusEvent, useCallback, useEffect, useRef } from "react";

/** Unified auto-dismiss duration for transient success and info notices (6 s). */
export const NOTICE_AUTO_DISMISS_MS = 6000;

export interface UseAutoDismissOptions {
  /** Whether auto-dismiss is active for the current notice (true only for success/info). */
  readonly active: boolean;
  /** Changing value resets the countdown (e.g., message text or notice ID). */
  readonly resetKey?: string | number | null;
  /** Countdown duration in milliseconds (defaults to 6000 ms). */
  readonly durationMs?: number;
  /** Called once when the countdown elapses. */
  readonly onDismiss?: () => void;
}

export interface AutoDismissHandlers {
  readonly onMouseEnter: () => void;
  readonly onMouseLeave: () => void;
  readonly onFocus: () => void;
  readonly onBlur: (event: FocusEvent<HTMLElement>) => void;
}

/**
 * Shared auto-dismiss hook for transient React notices:
 * - Fires `onDismiss` after `durationMs` (default 6000 ms) while `active` is true.
 * - Resets the countdown whenever `resetKey` or `durationMs` changes.
 * - Pauses on mouse hover or keyboard focus inside the notice, resuming with the
 *   remaining duration once the pointer leaves and focus exits the notice container.
 * - Clears any pending timer on deactivation or unmount.
 */
export function useAutoDismiss({
  active,
  resetKey = null,
  durationMs = NOTICE_AUTO_DISMISS_MS,
  onDismiss,
}: UseAutoDismissOptions): AutoDismissHandlers {
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const activeRef = useRef(false);
  const remainingRef = useRef(0);
  const startedAtRef = useRef(0);
  const hoveredRef = useRef(false);
  const focusedRef = useRef(false);

  const cancelPending = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const arm = useCallback(() => {
    if (!activeRef.current || timerRef.current !== null) return;
    if (hoveredRef.current || focusedRef.current) return;
    if (remainingRef.current <= 0) {
      activeRef.current = false;
      onDismissRef.current?.();
      return;
    }
    startedAtRef.current = Date.now();
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      activeRef.current = false;
      remainingRef.current = 0;
      onDismissRef.current?.();
    }, remainingRef.current);
  }, []);

  const pause = useCallback(() => {
    if (!activeRef.current || timerRef.current === null) return;
    const elapsed = Math.max(0, Date.now() - startedAtRef.current);
    remainingRef.current = Math.max(0, remainingRef.current - elapsed);
    cancelPending();
  }, [cancelPending]);

  const resume = useCallback(() => {
    if (!activeRef.current || hoveredRef.current || focusedRef.current) return;
    arm();
  }, [arm]);

  const lastResetKeyRef = useRef<string | number | null>(resetKey);

  useEffect(() => {
    lastResetKeyRef.current = resetKey;
    cancelPending();
    if (!active) {
      activeRef.current = false;
      remainingRef.current = 0;
      hoveredRef.current = false;
      focusedRef.current = false;
      return;
    }
    activeRef.current = true;
    remainingRef.current = Math.max(0, durationMs);
    arm();
    return () => {
      cancelPending();
      activeRef.current = false;
    };
  }, [active, resetKey, durationMs, arm, cancelPending]);

  const onMouseEnter = useCallback(() => {
    hoveredRef.current = true;
    pause();
  }, [pause]);

  const onMouseLeave = useCallback(() => {
    hoveredRef.current = false;
    resume();
  }, [resume]);

  const onFocus = useCallback(() => {
    focusedRef.current = true;
    pause();
  }, [pause]);

  const onBlur = useCallback(
    (event: FocusEvent<HTMLElement>) => {
      const next = event.relatedTarget as Node | null;
      if (next && event.currentTarget.contains(next)) return;
      focusedRef.current = false;
      resume();
    },
    [resume],
  );

  return { onMouseEnter, onMouseLeave, onFocus, onBlur };
}
