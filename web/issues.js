// Collapsible issue trigger and popover: renders nothing when empty, shows an exclamation icon with
// count when issues exist, and expands a list on click. Importing this module touches no DOM.
import { esc } from './editor-model.js';
import { icon } from './icons.js';
import { renderNoticeDetailHtml, resolveNoticeDetail } from './notice-details.js';
import { switchRow, tip } from './ui.js';

/** Normalizes strings or issue objects into a deduplicated, severity-ordered list. */
export function normalizeIssues(items = []) {
  const result = [];
  const indexByKey = new Map();
  for (const raw of Array.isArray(items) ? items : []) {
    const item = typeof raw === 'string'
      ? { text: raw.trim(), severity: 'warn', actions: [], confirm: null, code: '', category: '', action: '', deviceName: '', deviceState: '', occurredAt: null, detail: undefined }
      : raw && typeof raw === 'object'
        ? {
          text: String(raw.text ?? '').trim(),
          severity: raw.severity === 'error' ? 'error' : 'warn',
          actions: Array.isArray(raw.actions) ? raw.actions.filter((a) => a && a.label && typeof a.run === 'function') : [],
          confirm: raw.confirm && typeof raw.confirm === 'object' && raw.confirm.label
            ? {
              label: String(raw.confirm.label),
              checked: Boolean(raw.confirm.checked),
              onChange: typeof raw.confirm.onChange === 'function' ? raw.confirm.onChange : null,
            }
            : null,
          code: raw.code ? String(raw.code) : '',
          category: raw.category ? String(raw.category) : '',
          action: raw.action ? String(raw.action) : '',
          deviceName: raw.deviceName ? String(raw.deviceName) : '',
          deviceState: raw.deviceState ? String(raw.deviceState) : '',
          occurredAt: raw.occurredAt ?? null,
          detail: raw.detail,
        }
        : null;
    if (!item || !item.text) continue;
    const key = `${item.severity}\0${item.text}`;
    if (indexByKey.has(key)) {
      const existing = result[indexByKey.get(key)];
      if (!existing.confirm && item.confirm) existing.confirm = item.confirm;
      if (!existing.actions.length && item.actions.length) existing.actions = item.actions;
      if (!existing.code && item.code) existing.code = item.code;
      if (!existing.category && item.category) existing.category = item.category;
      if (!existing.action && item.action) existing.action = item.action;
      if (!existing.deviceName && item.deviceName) existing.deviceName = item.deviceName;
      if (!existing.deviceState && item.deviceState) existing.deviceState = item.deviceState;
      continue;
    }
    indexByKey.set(key, result.length);
    result.push(item);
  }
  // Blocking errors appear before warnings.
  return result.sort((a, b) => (a.severity === b.severity ? 0 : a.severity === 'error' ? -1 : 1));
}

/** Computes count, tone, confirmation requirement and accessible label for a list of issues. */
export function summarizeIssues(items = []) {
  const normalized = normalizeIssues(items);
  const errorCount = normalized.filter((item) => item.severity === 'error').length;
  const warnCount = normalized.length - errorCount;
  const tone = errorCount > 0 ? 'error' : normalized.length > 0 ? 'warn' : '';
  const hasConfirm = normalized.some((item) => item.confirm && !item.confirm.checked);
  const hasAnyConfirm = normalized.some((item) => Boolean(item.confirm));
  const ariaLabel = normalized.length ? `${normalized.length} 个问题` : '';
  return { items: normalized, count: normalized.length, errorCount, warnCount, tone, hasConfirm, hasAnyConfirm, ariaLabel };
}

/**
 * Pure state machine for an issue widget: tracks open/closed state and auto-opens once when
 * an unconfirmed required item appears.
 */
export function createIssueState() {
  let summary = summarizeIssues([]);
  let open = false;
  let autoOpenedKey = '';

  function unconfirmedKey(current) {
    return current.items
      .filter((item) => item.confirm && !item.confirm.checked)
      .map((item) => `${item.text}\0${item.confirm.label}`)
      .join('\n');
  }

  return {
    update(items) {
      summary = summarizeIssues(items);
      if (!summary.count) {
        open = false;
        autoOpenedKey = '';
      } else {
        const key = unconfirmedKey(summary);
        if (key && key !== autoOpenedKey) {
          open = true;
          autoOpenedKey = key;
        } else if (!key) {
          autoOpenedKey = '';
        }
      }
      return this.snapshot();
    },
    toggle() {
      if (!summary.count) return false;
      open = !open;
      return open;
    },
    openPanel() {
      if (!summary.count) return false;
      open = true;
      return true;
    },
    close() {
      open = false;
      return false;
    },
    snapshot() {
      return { ...summary, open };
    },
  };
}

/** Renders the trigger button HTML, or an empty string when there are no issues. */
export function renderIssueTriggerHtml(state, { panelId = '' } = {}) {
  if (!state || !state.count) return '';
  const iconName = state.tone === 'error' ? 'alertCircle' : 'warning';
  const controls = panelId ? ` aria-controls="${esc(panelId)}"` : '';
  return `<button type="button" class="issue-trigger ${esc(state.tone)}" aria-expanded="${state.open ? 'true' : 'false'}" aria-haspopup="dialog"${controls}${tip(state.ariaLabel)} aria-label="${esc(state.ariaLabel)}">${icon(iconName)}<span class="issue-count">${state.count}</span></button>`;
}

/** Renders the issue list HTML inside the popover. */
export function renderIssueListHtml(state, expandedKeys = null) {
  if (!state || !state.count) return '';
  const rows = state.items.map((item, idx) => {
    const iconName = item.severity === 'error' ? 'alertCircle' : 'warning';
    const actions = item.actions.length
      ? `<div class="issue-actions">${item.actions.map((action, aIdx) => `<button type="button" class="link" data-issue-action="${idx}:${aIdx}">${esc(action.label)}</button>`).join('')}</div>`
      : '';
    const confirm = item.confirm
      ? switchRow({ label: item.confirm.label, checked: Boolean(item.confirm.checked), className: 'issue-confirm', attrs: `data-issue-confirm="${idx}"` })
      : '';
    const detail = resolveNoticeDetail(item.text, {
      category: item.category,
      code: item.code,
      action: item.action,
      deviceName: item.deviceName,
      deviceState: item.deviceState,
      occurredAt: item.occurredAt,
      detail: item.detail,
    });
    const itemKey = `${item.severity}\0${item.text}`;
    const isOpen = Boolean(detail && expandedKeys?.has(itemKey));
    const headHtml = detail
      ? `<button type="button" class="issue-toggle" data-issue-toggle="${idx}" aria-expanded="${isOpen ? 'true' : 'false'}"><span class="issue-text">${esc(item.text)}</span><span class="notice-chevron" aria-hidden="true">${icon('chevronDown')}</span></button><div class="notice-detail" ${isOpen ? '' : 'hidden'}>${renderNoticeDetailHtml(detail)}</div>`
      : `<span class="issue-text">${esc(item.text)}</span>`;
    return `<li class="issue-item ${esc(item.severity)}"><span class="issue-glyph" aria-hidden="true">${icon(iconName)}</span><div class="issue-body">${headHtml}${confirm}${actions}</div></li>`;
  }).join('');
  return `<ul class="issue-list">${rows}</ul>`;
}

// --- DOM controller and popover manager ---

let nextPanelSeq = 0;
let activeController = null;
let listenersReady = false;

function placePopover(trigger, popover) {
  const rect = trigger.getBoundingClientRect();
  const box = popover.getBoundingClientRect();
  const gap = 6;
  const maxLeft = Math.max(8, innerWidth - box.width - 8);
  let left = rect.left;
  if (left + box.width > innerWidth - 8) left = rect.right - box.width;
  left = Math.max(8, Math.min(maxLeft, left));
  let top = rect.bottom + gap;
  if (top + box.height > innerHeight - 8) top = Math.max(8, rect.top - gap - box.height);
  popover.style.left = `${Math.round(left)}px`;
  popover.style.top = `${Math.round(top)}px`;
}

function closeActive({ restoreFocus = false } = {}) {
  const ctrl = activeController;
  if (!ctrl) return;
  activeController = null;
  ctrl._closeFromManager(restoreFocus);
}

/** Initializes global outside-click / Escape / resize handlers for issue popovers. */
export function initIssuePopovers() {
  if (listenersReady || typeof document === 'undefined') return;
  listenersReady = true;
  document.addEventListener('pointerdown', (event) => {
    if (!activeController) return;
    if (activeController._contains(event.target)) return;
    closeActive();
  }, true);
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && activeController) {
      event.preventDefault();
      event.stopPropagation();
      closeActive({ restoreFocus: true });
    }
  }, true);
  addEventListener('resize', () => closeActive());
  addEventListener('hashchange', () => closeActive());
}

/**
 * Creates a reusable issue widget controller that can be attached to any host element
 * (and re-attached cleanly if the parent re-renders its innerHTML).
 */
export function createIssueController() {
  const machine = createIssueState();
  const panelId = `issue-panel-${++nextPanelSeq}`;
  let host = null;
  let trigger = null;
  let popover = null;
  const expandedKeys = new Set();

  function removePopover() {
    if (popover) {
      popover.remove();
      popover = null;
    }
    if (activeController === controller) activeController = null;
  }

  function syncPopover(snap) {
    if (!snap.open || !snap.count || !trigger?.isConnected) {
      removePopover();
      return;
    }
    if (activeController && activeController !== controller) closeActive();
    activeController = controller;
    if (!popover) {
      popover = document.createElement('div');
      popover.id = panelId;
      popover.className = 'issue-popover';
      popover.setAttribute('role', 'dialog');
      popover.setAttribute('aria-label', snap.ariaLabel);
      popover.tabIndex = -1;
      popover.addEventListener('click', (event) => {
        const toggleBtn = event.target.closest('[data-issue-toggle]');
        if (toggleBtn) {
          const idx = Number(toggleBtn.dataset.issueToggle);
          const item = machine.snapshot().items[idx];
          if (!item) return;
          const key = `${item.severity}\0${item.text}`;
          const nextOpen = !expandedKeys.has(key);
          if (nextOpen) expandedKeys.add(key);
          else expandedKeys.delete(key);
          // Update the existing toggle button and its detail panel in place so keyboard focus
          // stays on the active row button for subsequent Enter/Space toggles.
          const detailEl = toggleBtn.nextElementSibling;
          if (detailEl?.classList?.contains('notice-detail')) {
            toggleBtn.setAttribute('aria-expanded', nextOpen ? 'true' : 'false');
            detailEl.hidden = !nextOpen;
          } else {
            popover.innerHTML = renderIssueListHtml(machine.snapshot(), expandedKeys);
            const restored = popover.querySelector(`[data-issue-toggle="${idx}"]`);
            if (restored) restored.focus();
          }
          if (trigger?.isConnected) placePopover(trigger, popover);
          return;
        }
        const btn = event.target.closest('[data-issue-action]');
        if (!btn) return;
        const [iIdx, aIdx] = btn.dataset.issueAction.split(':').map(Number);
        const action = machine.snapshot().items[iIdx]?.actions[aIdx];
        if (!action) return;
        controller.close();
        action.run();
      });
      popover.addEventListener('change', (event) => {
        const box = event.target.closest('[data-issue-confirm]');
        if (!box) return;
        const idx = Number(box.dataset.issueConfirm);
        const confirm = machine.snapshot().items[idx]?.confirm;
        if (confirm?.onChange) confirm.onChange(box.checked);
      });
    }
    popover.setAttribute('aria-label', snap.ariaLabel);
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    let restoreSelector = '';
    if (active && popover.contains(active)) {
      const toggleVal = active.getAttribute?.('data-issue-toggle');
      const actionVal = active.getAttribute?.('data-issue-action');
      const confirmVal = active.getAttribute?.('data-issue-confirm');
      if (toggleVal !== null && toggleVal !== undefined) restoreSelector = `[data-issue-toggle="${toggleVal}"]`;
      else if (actionVal !== null && actionVal !== undefined) restoreSelector = `[data-issue-action="${actionVal}"]`;
      else if (confirmVal !== null && confirmVal !== undefined) restoreSelector = `[data-issue-confirm="${confirmVal}"]`;
    }
    popover.innerHTML = renderIssueListHtml(snap, expandedKeys);
    if (restoreSelector) {
      const restored = popover.querySelector(restoreSelector);
      if (restored) restored.focus();
    }
    const dialog = trigger.closest('dialog');
    const parent = dialog || document.body;
    if (popover.parentElement !== parent) {
      parent.append(popover);
      if (dialog) dialog.addEventListener('close', () => controller.close(), { once: true });
    }
    // Defer placement when inside a dialog that is about to open on the same tick.
    const rect = trigger.getBoundingClientRect();
    if (rect.width === 0 && rect.height === 0) {
      requestAnimationFrame(() => {
        if (popover && trigger?.isConnected) placePopover(trigger, popover);
      });
    } else {
      placePopover(trigger, popover);
    }
  }

  function paint() {
    if (!host) return;
    const snap = machine.snapshot();
    if (!snap.count) {
      removePopover();
      host.replaceChildren();
      host.hidden = true;
      trigger = null;
      return;
    }
    host.hidden = false;
    host.innerHTML = renderIssueTriggerHtml(snap, { panelId });
    trigger = host.querySelector('.issue-trigger');
    if (trigger) {
      trigger.onclick = (event) => {
        event.stopPropagation();
        const isOpen = machine.toggle();
        trigger.setAttribute('aria-expanded', String(isOpen));
        syncPopover(machine.snapshot());
      };
    }
    syncPopover(snap);
  }

  const controller = {
    attach(element) {
      initIssuePopovers();
      host = element;
      paint();
      return controller;
    },
    set(items) {
      machine.update(items);
      paint();
      return machine.snapshot();
    },
    close() {
      machine.close();
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
      removePopover();
    },
    snapshot: () => machine.snapshot(),
    _contains(node) {
      return Boolean((trigger && trigger.contains(node)) || (popover && popover.contains(node)));
    },
    _closeFromManager(restoreFocus) {
      machine.close();
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
      if (popover) {
        popover.remove();
        popover = null;
      }
      if (restoreFocus && trigger?.isConnected) trigger.focus();
    },
  };
  return controller;
}

const hostControllers = new WeakMap();

/** Updates an issue host element directly (creates and reuses its controller automatically). */
export function setIssues(element, items = []) {
  if (!element) return summarizeIssues([]);
  let ctrl = hostControllers.get(element);
  if (!ctrl) {
    ctrl = createIssueController();
    hostControllers.set(element, ctrl);
  }
  ctrl.attach(element);
  return ctrl.set(items);
}
