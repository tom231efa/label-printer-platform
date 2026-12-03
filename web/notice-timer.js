// Shared 6-second auto-dismiss timer and notice source matching for floating notices.
export const NOTICE_AUTO_DISMISS_MS = 6000;

/**
 * Builds a canonical `operation:target` source key so a success notice only clears
 * a prior alert for the exact same operation and target. Returns `''` if either part is empty.
 */
export function noticeSource(operation, target) {
  const op = String(operation ?? '').trim().toLowerCase();
  const obj = String(target ?? '').trim();
  if (!op || !obj) return '';
  return `${op}:${obj}`;
}

/**
 * Extracts the canonical operation prefix (`operation` from `operation:target`).
 * Returns `''` when the key has no non-empty operation prefix.
 */
export function noticeOperation(sourceKey) {
  const raw = String(sourceKey ?? '').trim();
  const idx = raw.indexOf(':');
  return idx > 0 ? raw.slice(0, idx).toLowerCase() : '';
}

/**
 * Normalizes a single source string and/or a source list into a deduplicated array of non-empty keys.
 */
export function normalizeNoticeSources(source = '', sources = []) {
  const seen = new Set();
  const add = (val) => {
    const trimmed = String(val ?? '').trim();
    if (trimmed) seen.add(trimmed);
  };
  add(source);
  if (Array.isArray(sources)) {
    for (const item of sources) add(item);
  }
  return [...seen];
}

function collectAlertSources(alertLike) {
  const detailSources = Array.isArray(alertLike?.details)
    ? alertLike.details.map((row) => (row && typeof row === 'object' ? row.source : '')).filter(Boolean)
    : [];
  return normalizeNoticeSources(alertLike?.source, [
    ...(Array.isArray(alertLike?.sources) ? alertLike.sources : []),
    ...detailSources,
  ]);
}

function singleOperationOf(sources) {
  let op = '';
  for (const src of sources) {
    const next = noticeOperation(src);
    if (!next) return '';
    if (!op) op = next;
    else if (op !== next) return '';
  }
  return op;
}

function buildDetailBySource(alertLike, sources) {
  const map = new Map();
  const rows = Array.isArray(alertLike?.details) ? alertLike.details : [];
  for (const row of rows) {
    if (!row || typeof row !== 'object') continue;
    const rowSource = String(row.source ?? '').trim();
    if (rowSource) {
      map.set(rowSource, {
        title: String(row.title ?? '').trim() || rowSource,
        detail: String(row.detail ?? '').trim(),
        tone: row.tone === 'error' || row.tone === 'warn' ? row.tone : (alertLike?.tone === 'warn' ? 'warn' : 'error'),
        source: rowSource,
        blocked: Boolean(row.blocked),
      });
    } else if (sources.length === 1 && !map.has(sources[0])) {
      map.set(sources[0], {
        title: String(row.title ?? '').trim() || String(alertLike?.message ?? '').trim() || sources[0],
        detail: String(row.detail ?? '').trim(),
        tone: row.tone === 'error' || row.tone === 'warn' ? row.tone : (alertLike?.tone === 'warn' ? 'warn' : 'error'),
        source: sources[0],
        blocked: Boolean(row.blocked),
      });
    }
  }
  return map;
}

function applyBatchSummary(formatter, baseAlert, details, sources, fallbackMessage, fallbackTone, candidateAction) {
  let nextMessage = fallbackMessage;
  let nextTone = fallbackTone;
  let nextAction = candidateAction ?? null;

  if (typeof formatter === 'function') {
    const formatted = formatter(details, sources, baseAlert);
    if (typeof formatted === 'string' && formatted.trim()) {
      nextMessage = formatted.trim();
    } else if (formatted && typeof formatted === 'object') {
      if (typeof formatted.message === 'string' && formatted.message.trim()) {
        nextMessage = formatted.message.trim();
      }
      if (formatted.tone === 'error' || formatted.tone === 'warn') {
        nextTone = formatted.tone;
      }
      if (formatted.action !== undefined) {
        nextAction = formatted.action;
      } else if (formatted.keepAction === false) {
        nextAction = null;
      }
    }
  } else if (details.length) {
    if (details.some((row) => row?.tone === 'error')) nextTone = 'error';
    else if (details.some((row) => row?.tone === 'warn')) nextTone = 'warn';
  }

  return { message: nextMessage, tone: nextTone, action: nextAction };
}

/**
 * Single source of truth for reconciling an active error/warn alert against an incoming notice.
 * - `success` notices with explicit object source(s) (`source`, `sources`, `clearsSources`) remove only
 *   those objects from the active alert, recompute headline/tone/action/details, and clear only when empty.
 * - `error` / `warn` notices for the SAME operation merge by involved objects: untouched prior failed
 *   objects are preserved, newly failed or re-failed objects update/append their details, objects in
 *   `clearsSources` are removed, and summary/tone/action recompute from the merged set.
 * - `error` / `warn` notices for a DIFFERENT operation (or sourceless alerts) replace the active alert.
 * - Unrelated successes or `info` notices leave the active alert untouched.
 */
export function reconcileAlertOnNotice(alert, nextNotice = {}) {
  const nextTone = nextNotice?.tone;

  if (nextTone === 'error' || nextTone === 'warn') {
    const incomingSources = collectAlertSources(nextNotice);
    const incomingFailedSet = new Set(incomingSources);
    const incomingCleared = normalizeNoticeSources('', nextNotice.clearsSources).filter(
      (src) => !incomingFailedSet.has(src),
    );
    const incomingClearedSet = new Set(incomingCleared);
    const incomingDetailsRaw = Array.isArray(nextNotice.details) ? nextNotice.details : [];
    const incomingFormatter = typeof nextNotice.formatBatchSummary === 'function' ? nextNotice.formatBatchSummary : null;
    const incomingAlert = {
      message: String(nextNotice.message ?? '').trim(),
      tone: nextTone,
      action: nextNotice.action ?? null,
      source: incomingSources.length === 1 ? incomingSources[0] : '',
      sources: incomingSources,
      details: incomingDetailsRaw,
      formatBatchSummary: incomingFormatter,
    };

    if (!alert) {
      return { status: 'replaced', alert: incomingAlert };
    }

    const existingSources = collectAlertSources(alert);
    const existingOp = singleOperationOf(existingSources);
    const incomingOp = singleOperationOf([...incomingSources, ...incomingCleared]);
    if (!existingOp || !incomingOp || existingOp !== incomingOp) {
      return { status: 'replaced', alert: incomingAlert };
    }

    const existingDetailMap = buildDetailBySource(alert, existingSources);
    const incomingDetailMap = buildDetailBySource(incomingAlert, incomingSources);
    const mergedOrder = [];
    const mergedMap = new Map();
    let retainedCount = 0;

    for (const src of existingSources) {
      if (incomingClearedSet.has(src)) continue;
      if (incomingFailedSet.has(src)) {
        const prevRow = existingDetailMap.get(src);
        const nextRow = incomingDetailMap.get(src) || {
          source: src,
          title: prevRow?.title || incomingAlert.message || src,
          detail: prevRow ? incomingAlert.message : '',
          tone: nextTone,
          blocked: false,
        };
        mergedOrder.push(src);
        mergedMap.set(src, nextRow);
      } else {
        const prevRow = existingDetailMap.get(src) || {
          source: src,
          title: alert.message || src,
          detail: '',
          tone: alert.tone === 'warn' ? 'warn' : 'error',
          blocked: false,
        };
        mergedOrder.push(src);
        mergedMap.set(src, prevRow);
        retainedCount += 1;
      }
    }

    for (const src of incomingSources) {
      if (mergedMap.has(src)) continue;
      const nextRow = incomingDetailMap.get(src) || {
        source: src,
        title: incomingAlert.message || src,
        detail: '',
        tone: nextTone,
        blocked: false,
      };
      mergedOrder.push(src);
      mergedMap.set(src, nextRow);
    }

    if (!mergedOrder.length) {
      return { status: 'cleared', alert: null };
    }

    const mergedDetails = mergedOrder.map((src) => mergedMap.get(src));
    const formatter = incomingFormatter || (typeof alert.formatBatchSummary === 'function' ? alert.formatBatchSummary : null);

    if (retainedCount === 0 && incomingSources.length === mergedOrder.length) {
      return {
        status: 'updated',
        alert: {
          ...alert,
          message: incomingAlert.message || alert.message,
          tone: nextTone,
          action: incomingAlert.action,
          source: mergedOrder.length === 1 ? mergedOrder[0] : '',
          sources: mergedOrder,
          details: mergedDetails,
          formatBatchSummary: formatter,
        },
      };
    }

    const fallbackTone = mergedDetails.some((row) => row?.tone === 'error')
      ? 'error'
      : mergedDetails.some((row) => row?.tone === 'warn')
        ? 'warn'
        : nextTone;
    const candidateAction = incomingAlert.action ?? alert.action ?? null;
    const summary = applyBatchSummary(
      formatter,
      {
        ...alert,
        ...incomingAlert,
        action: candidateAction,
        sources: mergedOrder,
        details: mergedDetails,
      },
      mergedDetails,
      mergedOrder,
      incomingAlert.message || alert.message,
      fallbackTone,
      candidateAction,
    );

    return {
      status: 'updated',
      alert: {
        ...alert,
        message: summary.message,
        tone: summary.tone,
        action: summary.action,
        source: mergedOrder.length === 1 ? mergedOrder[0] : '',
        sources: mergedOrder,
        details: mergedDetails,
        formatBatchSummary: formatter,
      },
    };
  }

  if (!alert || nextTone !== 'success') {
    return { status: 'unchanged', alert };
  }
  const clearedSet = new Set(
    normalizeNoticeSources(nextNotice.source, [
      ...(Array.isArray(nextNotice.sources) ? nextNotice.sources : []),
      ...(Array.isArray(nextNotice.clearsSources) ? nextNotice.clearsSources : []),
    ]),
  );
  if (!clearedSet.size) {
    return { status: 'unchanged', alert };
  }
  const alertSources = collectAlertSources(alert);
  if (!alertSources.length) {
    return { status: 'unchanged', alert };
  }
  const remainingSources = alertSources.filter((src) => !clearedSet.has(src));
  if (remainingSources.length === alertSources.length) {
    return { status: 'unchanged', alert };
  }
  if (!remainingSources.length) {
    return { status: 'cleared', alert: null };
  }

  const remainingDetails = Array.isArray(alert.details)
    ? alert.details.filter((row) => {
        const rowSource = row && typeof row === 'object' ? String(row.source ?? '').trim() : '';
        return !rowSource || !clearedSet.has(rowSource);
      })
    : [];

  const summary = applyBatchSummary(
    alert.formatBatchSummary,
    alert,
    remainingDetails,
    remainingSources,
    alert.message,
    alert.tone,
    alert.action ?? null,
  );

  return {
    status: 'updated',
    alert: {
      ...alert,
      message: summary.message,
      tone: summary.tone,
      action: summary.action,
      source: remainingSources.length === 1 ? remainingSources[0] : '',
      sources: remainingSources,
      details: remainingDetails,
    },
  };
}

/**
 * Returns true only when a `success` notice completely clears the active alert's source(s).
 * Accepts either a single source string or an array of object sources.
 */
export function shouldClearAlert(alertSourceOrSources, nextTone, nextSource, nextClearsSources = []) {
  const alertSources = Array.isArray(alertSourceOrSources)
    ? normalizeNoticeSources('', alertSourceOrSources)
    : normalizeNoticeSources(alertSourceOrSources, []);
  if (!alertSources.length) return false;
  const result = reconcileAlertOnNotice(
    { source: alertSources.length === 1 ? alertSources[0] : '', sources: alertSources, details: [] },
    { tone: nextTone, source: nextSource, clearsSources: nextClearsSources },
  );
  return result.status === 'cleared';
}

/**
 * Manages a single auto-dismiss countdown that pauses on hover or keyboard focus
 * within the attached element, resumes with the remaining duration on leave/blur,
 * resets on new notices, and cleans up safely on hide/unmount.
 */
export function createAutoDismiss({
  durationMs = NOTICE_AUTO_DISMISS_MS,
  onDismiss = () => {},
  setTimer = null,
  clearTimer = null,
  now = null,
} = {}) {
  let timer = null;
  let active = false;
  let remainingMs = 0;
  let startedAt = 0;
  let hovered = false;
  let focused = false;

  const schedule = (fn, ms) => (setTimer || globalThis.setTimeout)(fn, ms);
  const cancel = (id) => (clearTimer || globalThis.clearTimeout)(id);
  const currentTime = () => (now ? now() : Date.now());

  function cancelPending() {
    if (timer !== null) {
      cancel(timer);
      timer = null;
    }
  }

  function arm() {
    if (!active || timer !== null || hovered || focused) return;
    if (remainingMs <= 0) {
      active = false;
      onDismiss();
      return;
    }
    startedAt = currentTime();
    timer = schedule(() => {
      timer = null;
      active = false;
      remainingMs = 0;
      onDismiss();
    }, remainingMs);
  }

  function pause() {
    if (!active || timer === null) return;
    const elapsed = Math.max(0, currentTime() - startedAt);
    remainingMs = Math.max(0, remainingMs - elapsed);
    cancelPending();
  }

  function resume() {
    if (!active || hovered || focused) return;
    arm();
  }

  function start(customDurationMs = durationMs) {
    cancelPending();
    active = true;
    remainingMs = Math.max(0, Number(customDurationMs) || 0);
    if (!hovered && !focused) arm();
  }

  function clear() {
    cancelPending();
    active = false;
    remainingMs = 0;
  }

  function resetInteraction() {
    hovered = false;
    focused = false;
  }

  function attach(element) {
    if (!element?.addEventListener) return () => {};
    const onEnter = () => {
      hovered = true;
      pause();
    };
    const onLeave = () => {
      hovered = false;
      resume();
    };
    const onFocusIn = () => {
      focused = true;
      pause();
    };
    const onFocusOut = (event) => {
      const nextTarget = event?.relatedTarget || null;
      if (nextTarget && element.contains?.(nextTarget)) return;
      focused = false;
      resume();
    };
    element.addEventListener('mouseenter', onEnter);
    element.addEventListener('mouseleave', onLeave);
    element.addEventListener('focusin', onFocusIn);
    element.addEventListener('focusout', onFocusOut);
    return () => {
      element.removeEventListener('mouseenter', onEnter);
      element.removeEventListener('mouseleave', onLeave);
      element.removeEventListener('focusin', onFocusIn);
      element.removeEventListener('focusout', onFocusOut);
    };
  }

  return { start, pause, resume, clear, resetInteraction, attach };
}
