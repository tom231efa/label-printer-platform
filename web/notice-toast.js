// Global floating toast controller with severity-aware persistence, node reuse, expandable details, and route cleanup.
import { icon } from './icons.js';
import {
  createAutoDismiss,
  NOTICE_AUTO_DISMISS_MS,
  normalizeNoticeSources,
  noticeSource,
  reconcileAlertOnNotice,
  shouldClearAlert,
} from './notice-timer.js';

export { noticeSource, reconcileAlertOnNotice, shouldClearAlert };

let attachedToastEl = null;
let detachToastEl = null;
let alertSlotEl = null;
let transientSlotEl = null;
let renderedAlertKey = '';
let renderedTransientKey = '';
let nextToastId = 0;
let nextDetailId = 0;
let boundAddListener = null;
let alertItem = null;
let transientItem = null;

function normalizeToastTone(raw) {
  const val = String(raw || '').trim().toLowerCase();
  if (val === 'error') return 'error';
  if (val === 'warn' || val === 'warning') return 'warn';
  if (val === 'ok' || val === 'success') return 'success';
  return 'info';
}

function normalizeToastDetails(raw) {
  if (!Array.isArray(raw) || !raw.length) return [];
  const out = [];
  for (const entry of raw) {
    if (typeof entry === 'string') {
      const title = entry.trim();
      if (title) out.push({ title, detail: '', tone: '', source: '', blocked: false });
    } else if (entry && typeof entry === 'object') {
      const title = String(entry.title ?? '').trim();
      const detail = String(entry.detail ?? '').trim();
      const tone = entry.tone === 'error' || entry.tone === 'warn' ? entry.tone : '';
      const source = typeof entry.source === 'string' ? entry.source.trim() : '';
      const blocked = Boolean(entry.blocked);
      if (title || detail) {
        out.push({ title: title || detail, detail: title ? detail : '', tone, source, blocked });
      }
    }
  }
  return out;
}

function parseToastArgs(actionOrOptions, extraOptions) {
  let action = null;
  let opts = {};
  if (actionOrOptions && typeof actionOrOptions === 'object') {
    if (typeof actionOrOptions.run === 'function' && actionOrOptions.label) {
      action = actionOrOptions;
      if (extraOptions && typeof extraOptions === 'object') opts = extraOptions;
    } else {
      opts = actionOrOptions;
      if (opts.action && typeof opts.action.run === 'function' && opts.action.label) {
        action = opts.action;
      }
    }
  } else if (extraOptions && typeof extraOptions === 'object') {
    opts = extraOptions;
    if (opts.action && typeof opts.action.run === 'function' && opts.action.label) {
      action = opts.action;
    }
  }
  const tone = normalizeToastTone(opts.tone ?? opts.kind);
  const source = typeof opts.source === 'string' ? opts.source.trim() : '';
  const details = normalizeToastDetails(opts.details);
  const sources = normalizeNoticeSources(source, [
    ...(Array.isArray(opts.sources) ? opts.sources : []),
    ...details.map((d) => d.source).filter(Boolean),
  ]);
  const clearsSources = normalizeNoticeSources('', opts.clearsSources);
  const formatBatchSummary = typeof opts.formatBatchSummary === 'function' ? opts.formatBatchSummary : null;
  return { action, tone, source, sources, clearsSources, details, formatBatchSummary };
}

function toastBox() {
  return typeof document !== 'undefined' ? document.getElementById('toast') : null;
}

const toastDismiss = createAutoDismiss({
  durationMs: NOTICE_AUTO_DISMISS_MS,
  onDismiss: () => {
    transientItem = null;
    toastDismiss.resetInteraction();
    renderToast();
  },
});

function ensureGlobalListeners() {
  if (typeof addEventListener === 'function' && boundAddListener !== addEventListener) {
    boundAddListener = addEventListener;
    addEventListener('hashchange', clearTransientToast);
    addEventListener('pagehide', hideToast);
  }
}

function createActionButton(action, onTriggered) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'link';
  button.textContent = action.label;
  button.onclick = () => {
    onTriggered();
    action.run();
  };
  return button;
}

function createCloseButton(onClose) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'toast-close';
  button.setAttribute('aria-label', '关闭');
  button.setAttribute('data-tip', '关闭');
  button.innerHTML = icon('close');
  button.onclick = onClose;
  return button;
}

function dismissAlertItem() {
  alertItem = null;
  renderToast();
}

function dismissTransientItem() {
  transientItem = null;
  toastDismiss.clear();
  toastDismiss.resetInteraction();
  renderToast();
}

function renderDetailRows(list, details) {
  list.replaceChildren();
  for (const row of details) {
    const li = document.createElement('li');
    li.className = row.tone ? `toast-detail-item is-${row.tone}` : 'toast-detail-item';
    const titleEl = document.createElement('strong');
    titleEl.textContent = row.title;
    li.append(titleEl);
    if (row.detail) {
      const descEl = document.createElement('span');
      descEl.textContent = row.detail;
      li.append(descEl);
    }
    list.append(li);
  }
}

function buildToastDetailList(details, detailId) {
  const detailEl = document.createElement('div');
  detailEl.id = detailId;
  detailEl.className = 'toast-detail';
  detailEl.hidden = true;
  const list = document.createElement('ul');
  list.className = 'toast-detail-list';
  renderDetailRows(list, details);
  detailEl.append(list);
  return detailEl;
}

function updateToastSlotInPlace(slot, item, { persistent }) {
  const expanded = slot.classList.contains('is-expanded');
  slot.className = `toast-entry toast-slot-${persistent ? 'alert' : 'transient'} toast-${item.tone}${expanded ? ' is-expanded' : ''}`;
  slot.setAttribute('role', persistent ? 'alert' : 'status');
  const summaryEl = slot.querySelector('.toast-summary') || slot.querySelector('.toast-text');
  if (summaryEl) summaryEl.textContent = item.message;
  const listEl = slot.querySelector('.toast-detail-list');
  if (listEl) {
    renderDetailRows(listEl, persistent ? item.details : []);
  }
  const existingAction = slot.querySelector('.link');
  if (item.action) {
    if (existingAction) {
      existingAction.textContent = item.action.label;
      existingAction.onclick = () => {
        (persistent ? dismissAlertItem : dismissTransientItem)();
        item.action.run();
      };
    } else {
      const head = slot.querySelector('.toast-head');
      if (head) {
        const btn = createActionButton(item.action, persistent ? dismissAlertItem : dismissTransientItem);
        const closeBtn = head.querySelector('.toast-close');
        if (closeBtn && typeof head.insertBefore === 'function') head.insertBefore(btn, closeBtn);
        else head.append(btn);
      }
    }
  } else if (existingAction) {
    existingAction.remove();
  }
}

function populateToastSlot(slot, item, { persistent }) {
  slot.replaceChildren();
  slot.classList.remove('is-expanded');
  const head = document.createElement('div');
  head.className = 'toast-head';
  const details = persistent ? item.details : [];
  let detailEl = null;

  if (details.length > 0) {
    const detailId = `toast-detail-${++nextDetailId}`;
    const toggle = document.createElement('button');
    toggle.type = 'button';
    toggle.className = 'toast-toggle';
    toggle.setAttribute('aria-expanded', 'false');
    toggle.setAttribute('aria-controls', detailId);

    const summary = document.createElement('span');
    summary.className = 'toast-summary';
    summary.textContent = item.message;

    const chevron = document.createElement('span');
    chevron.className = 'toast-chevron';
    chevron.setAttribute('aria-hidden', 'true');
    chevron.innerHTML = icon('chevronDown');

    toggle.append(summary, chevron);
    head.append(toggle);
    detailEl = buildToastDetailList(details, detailId);

    let expanded = false;
    toggle.onclick = () => {
      expanded = !expanded;
      toggle.setAttribute('aria-expanded', String(expanded));
      detailEl.hidden = !expanded;
      slot.classList.toggle('is-expanded', expanded);
    };
  } else {
    const textEl = document.createElement('span');
    textEl.className = 'toast-text';
    textEl.textContent = item.message;
    head.append(textEl);
  }

  if (item.action) {
    head.append(createActionButton(item.action, persistent ? dismissAlertItem : dismissTransientItem));
  }
  if (persistent) {
    head.append(createCloseButton(dismissAlertItem));
  }
  slot.append(head);
  if (detailEl) slot.append(detailEl);
}

function ensureToastHost(box) {
  if (attachedToastEl !== box) {
    detachToastEl?.();
    attachedToastEl = box;
    detachToastEl = toastDismiss.attach(box);
    alertSlotEl = null;
    transientSlotEl = null;
    renderedAlertKey = '';
    renderedTransientKey = '';
  }
  if (!alertSlotEl || alertSlotEl.parentElement !== box || !transientSlotEl || transientSlotEl.parentElement !== box) {
    alertSlotEl = document.createElement('div');
    alertSlotEl.className = 'toast-entry toast-slot-alert';
    alertSlotEl.setAttribute('role', 'alert');
    alertSlotEl.hidden = true;

    transientSlotEl = document.createElement('div');
    transientSlotEl.className = 'toast-entry toast-slot-transient';
    transientSlotEl.setAttribute('role', 'status');
    transientSlotEl.hidden = true;

    box.replaceChildren(alertSlotEl, transientSlotEl);
    renderedAlertKey = '';
    renderedTransientKey = '';
  }
}

function syncSlot(slot, item, renderedKey, { persistent }) {
  const nextKey = item ? `${item.id}:${item.revision || 0}` : '';
  if (renderedKey === nextKey) return renderedKey;
  if (!item) {
    slot.replaceChildren();
    slot.classList.remove('is-expanded');
    slot.hidden = true;
    return '';
  }
  const prevId = renderedKey ? renderedKey.split(':')[0] : '';
  if (prevId && prevId === String(item.id)) {
    const hadDetails = Boolean(slot.querySelector('.toast-detail-list'));
    const hasDetails = persistent && item.details.length > 0;
    if (hadDetails === hasDetails) {
      updateToastSlotInPlace(slot, item, { persistent });
      slot.hidden = false;
      return nextKey;
    }
  }
  slot.className = `toast-entry toast-slot-${persistent ? 'alert' : 'transient'} toast-${item.tone}`;
  slot.setAttribute('role', persistent ? 'alert' : 'status');
  populateToastSlot(slot, item, { persistent });
  slot.hidden = false;
  return nextKey;
}

function renderToast() {
  const box = toastBox();
  if (!box) return;
  ensureToastHost(box);
  renderedAlertKey = syncSlot(alertSlotEl, alertItem, renderedAlertKey, { persistent: true });
  renderedTransientKey = syncSlot(transientSlotEl, transientItem, renderedTransientKey, { persistent: false });

  if (!alertItem && !transientItem) {
    box.hidden = true;
    box.className = 'toast';
    box.setAttribute('role', 'status');
    box.setAttribute('aria-live', 'polite');
    return;
  }
  box.className = 'toast toast-stack';
  box.setAttribute('role', alertItem ? 'alert' : 'status');
  box.setAttribute('aria-live', alertItem ? 'assertive' : 'polite');
  box.hidden = false;
}

/** Clears transient success/info toasts on route changes while keeping unread error/warning alerts. */
export function clearTransientToast() {
  if (!transientItem) return;
  transientItem = null;
  toastDismiss.clear();
  toastDismiss.resetInteraction();
  renderToast();
}

/** Hides all global toasts and clears any pending dismiss timer. */
export function hideToast() {
  alertItem = null;
  transientItem = null;
  toastDismiss.clear();
  toastDismiss.resetInteraction();
  const box = toastBox();
  if (box) {
    if (alertSlotEl && alertSlotEl.parentElement === box) {
      alertSlotEl.replaceChildren();
      alertSlotEl.hidden = true;
    }
    if (transientSlotEl && transientSlotEl.parentElement === box) {
      transientSlotEl.replaceChildren();
      transientSlotEl.hidden = true;
    }
    renderedAlertKey = '';
    renderedTransientKey = '';
    box.hidden = true;
    box.className = 'toast';
    box.setAttribute('role', 'status');
    box.setAttribute('aria-live', 'polite');
  }
}

ensureGlobalListeners();

/**
 * Shows a floating notice.
 * - `success` / `info` auto-dismiss after 6 s (pausing on hover/focus) and clear on route change.
 * - `error` / `warn` stay until dismissed by the user or reconciled by matching-object `success` notices,
 *   use `role="alert"`, include a close icon button, support optional expandable `details`,
 *   and keep their DOM nodes intact so focus never drops when unrelated transient notices come and go
 *   or when batch failure counts update in place.
 */
export function toast(message, actionOrOptions = null, extraOptions = null) {
  ensureGlobalListeners();
  const box = toastBox();
  if (!box) return;
  const text = String(message ?? '').trim();
  if (!text) return;
  const { action, tone, source, sources, clearsSources, details, formatBatchSummary } = parseToastArgs(
    actionOrOptions,
    extraOptions,
  );
  const isAlert = tone === 'error' || tone === 'warn';
  if (isAlert) {
    const incomingAlert = {
      message: text,
      tone,
      action,
      source: sources.length === 1 ? sources[0] : '',
      sources,
      clearsSources,
      details,
      formatBatchSummary,
    };
    const reconciled = reconcileAlertOnNotice(alertItem, incomingAlert);
    if (reconciled.status === 'cleared') {
      alertItem = null;
    } else if (reconciled.status === 'updated' && reconciled.alert && alertItem) {
      alertItem = {
        ...reconciled.alert,
        id: alertItem.id,
        revision: (alertItem.revision || 0) + 1,
      };
    } else if (reconciled.alert) {
      alertItem = {
        id: ++nextToastId,
        revision: 0,
        ...reconciled.alert,
      };
    }
    renderToast();
    return;
  }
  if (alertItem) {
    const reconciled = reconcileAlertOnNotice(alertItem, { tone, source, sources, clearsSources });
    if (reconciled.status === 'cleared') {
      alertItem = null;
    } else if (reconciled.status === 'updated' && reconciled.alert) {
      alertItem = {
        ...reconciled.alert,
        id: alertItem.id,
        revision: (alertItem.revision || 0) + 1,
      };
    }
  }
  const hadTransient = Boolean(transientItem);
  transientItem = { id: ++nextToastId, revision: 0, message: text, tone, action, source, sources, details: [] };
  if (!hadTransient || box.hidden) toastDismiss.resetInteraction();
  renderToast();
  toastDismiss.start(NOTICE_AUTO_DISMISS_MS);
}
