import { useEffect, useState } from "react";
import { isEffectivelyVisible, type UnifiedDocument } from "../model/index.ts";

export type LiveDateTimePrecision = "second" | "minute" | "hour" | "day";

const PRECISION_RANK: Readonly<Record<LiveDateTimePrecision, number>> = {
  second: 0,
  minute: 1,
  hour: 2,
  day: 3,
};

// Mirrors `web/editor-datetime.js` TOKEN_RE so escaped `[literal]` segments never trigger ticks.
const DATETIME_TOKEN_RE = /\[([^\]]*)\]|YYYY|YY|MM|M|DD|D|HH|H|hh|h|mm|m|ss|s|dddd|ddd|AA|A|a/g;

const SECOND_TOKENS = new Set(["ss", "s"]);
const MINUTE_TOKENS = new Set(["mm", "m"]);
const HOUR_TOKENS = new Set(["HH", "H", "hh", "h", "AA", "A", "a"]);
const DAY_TOKENS = new Set(["YYYY", "YY", "MM", "M", "DD", "D", "dddd", "ddd"]);

const MAX_TIMER_SLICE_MS = 60 * 60 * 1000;

/**
 * Determines the finest live refresh precision required by a datetime format pattern.
 * Escaped literal brackets (`[...]`) are ignored; returns `null` when no date/time tokens appear.
 */
export function resolveDateTimeFormatPrecision(format: string): LiveDateTimePrecision | null {
  const effective = format.length > 0 ? format : "YYYY-MM-DD";
  let best: LiveDateTimePrecision | null = null;
  const pick = (candidate: LiveDateTimePrecision): void => {
    if (best === null || PRECISION_RANK[candidate] < PRECISION_RANK[best]) {
      best = candidate;
    }
  };

  DATETIME_TOKEN_RE.lastIndex = 0;
  let match = DATETIME_TOKEN_RE.exec(effective);
  while (match !== null) {
    if (match[1] === undefined) {
      const tok = match[0];
      if (SECOND_TOKENS.has(tok)) {
        pick("second");
        return "second";
      }
      if (MINUTE_TOKENS.has(tok)) pick("minute");
      else if (HOUR_TOKENS.has(tok)) pick("hour");
      else if (DAY_TOKENS.has(tok)) pick("day");
    }
    match = DATETIME_TOKEN_RE.exec(effective);
  }
  return best;
}

/**
 * Resolves the finest refresh precision needed across all visible `at_print` datetime objects
 * in `doc`. Returns `null` when no live timer is needed.
 */
export function resolveDocumentLiveDateTimePrecision(
  doc: UnifiedDocument,
): LiveDateTimePrecision | null {
  let best: LiveDateTimePrecision | null = null;
  for (const obj of doc.objects) {
    if (obj.type !== "datetime") continue;
    if (obj.dt_update_mode !== "at_print") continue;
    if (!isEffectivelyVisible(doc, obj)) continue;
    const prec = resolveDateTimeFormatPrecision(obj.dt_format);
    if (!prec) continue;
    if (best === null || PRECISION_RANK[prec] < PRECISION_RANK[best]) {
      best = prec;
      if (best === "second") return "second";
    }
  }
  return best;
}

/**
 * Computes the millisecond delay from `now` to the next wall-clock boundary for `precision`,
 * adding a tiny positive cushion so `setTimeout` never wakes just before the tick flips.
 */
export function computeDelayToNextPrecisionBoundaryMs(
  now: Date,
  precision: LiveDateTimePrecision,
): number {
  const ms = now.getMilliseconds();
  const sec = now.getSeconds();
  const min = now.getMinutes();

  if (precision === "second") {
    return Math.max(50, 1000 - ms + 15);
  }
  if (precision === "minute") {
    return Math.max(50, (60 - sec) * 1000 - ms + 25);
  }
  if (precision === "hour") {
    return Math.max(50, ((60 - min) * 60 - sec) * 1000 - ms + 50);
  }
  const nextMidnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 0, 50);
  const delta = nextMidnight.getTime() - now.getTime();
  return Math.max(50, Math.min(MAX_TIMER_SLICE_MS, delta));
}

/**
 * Provides a reactive `Date` tick synchronized to the finest visible `at_print` datetime object
 * in `doc`. Schedules zero timers when no such object exists and never mutates store state.
 */
export function useLiveDateTimeClock(
  doc: UnifiedDocument,
  options: { readonly enabled?: boolean } = {},
): Date | undefined {
  const enabled = options.enabled ?? true;
  const precision = enabled ? resolveDocumentLiveDateTimePrecision(doc) : null;
  const [liveNow, setLiveNow] = useState<Date | undefined>(() =>
    precision ? new Date() : undefined,
  );

  useEffect(() => {
    if (!precision) {
      setLiveNow(undefined);
      return;
    }

    let timerId: ReturnType<typeof setTimeout> | null = null;
    let disposed = false;

    const scheduleNext = (reference: Date): void => {
      if (disposed) return;
      if (timerId !== null) clearTimeout(timerId);
      const delay = computeDelayToNextPrecisionBoundaryMs(reference, precision);
      timerId = setTimeout(() => {
        if (disposed) return;
        const next = new Date();
        setLiveNow(next);
        scheduleNext(next);
      }, delay);
    };

    const initial = new Date();
    setLiveNow(initial);
    scheduleNext(initial);

    const handleVisibilityChange = (): void => {
      if (disposed) return;
      if (typeof document !== "undefined" && document.visibilityState === "visible") {
        const refreshed = new Date();
        setLiveNow(refreshed);
        scheduleNext(refreshed);
      }
    };
    if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
      document.addEventListener("visibilitychange", handleVisibilityChange);
    }

    return () => {
      disposed = true;
      if (timerId !== null) clearTimeout(timerId);
      if (typeof document !== "undefined" && typeof document.removeEventListener === "function") {
        document.removeEventListener("visibilitychange", handleVisibilityChange);
      }
    };
  }, [precision]);

  return precision ? liveNow : undefined;
}
