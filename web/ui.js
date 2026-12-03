// Shared interface pieces: tooltip, dialogs, menus, toast. Importing this file touches no DOM.
import { esc } from './editor-model.js';
import { icon } from './icons.js';
import { createNoticeDetailElement, resolveNoticeDetail } from './notice-details.js';
import { createAutoDismiss, NOTICE_AUTO_DISMISS_MS } from './notice-timer.js';
import { clearTransientToast, hideToast, noticeSource, reconcileAlertOnNotice, shouldClearAlert, toast } from './notice-toast.js';
import { closeArtSelect, computeArtSelectPosition, configureArtSelectHooks, getActiveArtSelectList, initArtSelects, mountArtSelect } from './art-select.js';

export { esc, icon, closeArtSelect, computeArtSelectPosition, initArtSelects, mountArtSelect, NOTICE_AUTO_DISMISS_MS, clearTransientToast, hideToast, noticeSource, reconcileAlertOnNotice, shouldClearAlert, toast };

/** Tooltip attribute. Icon-only controls carry their short name here; the text appears on hover, focus or tap. */
export const tip = (text) => text ? ` data-tip="${esc(text)}"` : '';
/** Small "i" marker for explanations that have no control of their own. */
export const info = (text) => `<button type="button" class="info"${tip(text)} aria-label="说明">${icon('info')}</button>`;
/** Ribbon / command bar button. `text` may be empty for icon-only buttons. */
export function command({ icon: name, text = '', tipText = '', attrs = '', className = '' }) {
  const label = text ? `<span>${esc(text)}</span>` : '';
  const aria = text ? '' : ` aria-label="${esc(tipText.split('\n')[0])}"`;
  return `<button type="button" class="cmd ${className}"${tip(tipText)}${aria} ${attrs}>${name ? icon(name) : ''}${label}</button>`;
}
/** Checkbox drawn as an icon button that stays pressed while checked. `name` is its tooltip and accessible name. */
export function iconCheck({ icon: name, name: label, attrs = '', checked = false, disabled = false }) {
  return `<label class="icon-check"${tip(label)}><input type="checkbox" aria-label="${esc(label)}" ${attrs}${checked ? ' checked' : ''}${disabled ? ' disabled' : ''}>${icon(name)}</label>`;
}
/**
 * Toggle switch row with label on the left and 36x18 sliding switch on the right.
 * Matches the shared switch contract (`role="switch"`, `aria-checked`, Space/Enter support).
 */
export function switchRow({
  id = '',
  name = '',
  label = '',
  labelHtml = '',
  checked = false,
  disabled = false,
  tip: tipText = '',
  attrs = '',
  className = '',
  labelAttrs = '',
} = {}) {
  const cls = className ? `switch-row ${esc(className)}` : 'switch-row';
  const wrapAttrs = labelAttrs ? ` ${labelAttrs.trim()}` : '';
  const idAttr = id ? ` id="${esc(id)}"` : '';
  const nameAttr = name ? ` name="${esc(name)}"` : '';
  const extraAttrs = attrs ? ` ${attrs.trim()}` : '';
  const checkedAttr = checked ? ' checked' : '';
  const disabledAttr = disabled ? ' disabled' : '';
  const body = labelHtml || esc(label);
  return `<label class="${cls}"${tip(tipText)}${wrapAttrs}><span class="switch-row-label">${body}</span><input type="checkbox" role="switch" aria-checked="${checked ? 'true' : 'false'}"${idAttr}${nameAttr}${extraAttrs}${checkedAttr}${disabledAttr}></label>`;
}
/**
 * Row of icon buttons that behaves as one radio group.
 * Items: `{ value, name, icon?, text? }`; `text` replaces the icon for values such as units.
 */
export function choiceGroup({ group, name, value = '', items, attrs = '', inputAttrs = '' }) {
  const item = (entry) => `<label class="choice-item"${tip(entry.name)}><input type="radio" name="${esc(group)}" value="${esc(entry.value)}" aria-label="${esc(entry.name)}" ${inputAttrs}${String(entry.value) === String(value) ? ' checked' : ''}>${entry.icon ? icon(entry.icon) : `<span>${esc(entry.text)}</span>`}</label>`;
  return `<div class="choice" role="radiogroup" aria-label="${esc(name)}" ${attrs}>${items.map(item).join('')}</div>`;
}
/** Updates a choice group in place: checked value, disabled state and per-value names. */
export function syncChoice(group, { value, disabled, names } = {}) {
  for (const input of group?.querySelectorAll?.('input[type=radio]') || []) {
    if (value !== undefined) input.checked = input.value === String(value);
    if (disabled !== undefined) input.disabled = Boolean(disabled);
    const label = names?.[input.value];
    if (label) { input.setAttribute('aria-label', label); input.parentElement.dataset.tip = label; }
  }
}
/** Pane field labelled by an icon; the unit, if any, stays as text after the value. */
export function iconField({ icon: name, name: label, control, unit = '' }) {
  return `<label class="icon-field"${tip(label)}>${icon(name)}${control}${unit ? `<span class="field-unit">${esc(unit)}</span>` : ''}</label>`;
}

let tooltip = null, tipTarget = null, tipTimer = 0;
function placeTooltip() {
  if (!tipTarget?.isConnected) { hideTooltip(); return; }
  const rect = tipTarget.getBoundingClientRect(), box = tooltip.getBoundingClientRect(), gap = 8;
  let top = rect.bottom + gap;
  if (top + box.height > innerHeight - 4) top = Math.max(4, rect.top - gap - box.height);
  const left = Math.max(4, Math.min(innerWidth - box.width - 4, rect.left + rect.width / 2 - box.width / 2));
  tooltip.style.left = `${Math.round(left)}px`;
  tooltip.style.top = `${Math.round(top)}px`;
}
function showTooltip(target) {
  tipTarget = target;
  tooltip.textContent = target.dataset.tip;
  tooltip.hidden = false;
  target.setAttribute('aria-describedby', 'tooltip');
  placeTooltip();
}
function hideTooltip() {
  clearTimeout(tipTimer);
  tipTarget?.removeAttribute('aria-describedby');
  tipTarget = null;
  if (tooltip) tooltip.hidden = true;
}
// A focused drop-down may have its list open, and the list would cover the tooltip or be covered by it.
function holdsFocusedSelect(target) {
  const active = document.activeElement;
  const isSelect = active?.tagName === 'SELECT' || active?.getAttribute?.('aria-expanded') === 'true';
  return isSelect && (target === active || target.contains(active));
}
function scheduleTooltip(event, delay, { pointer = true } = {}) {
  const target = event.target.closest?.('[data-tip]');
  if (target === tipTarget) return;
  hideTooltip();
  const openList = getActiveArtSelectList();
  const inOpenArtList = Boolean(openList?.contains?.(target));
  if (!target || !target.dataset.tip || (openList && !inOpenArtList) || (pointer && holdsFocusedSelect(target))) return;
  tipTimer = setTimeout(() => showTooltip(target), delay);
}
const CLOSE_CONTROL_SEL = '[data-close-dialog], [data-rec-close], [data-batch-close], [data-ds-close], [data-sched-close], [data-export-close], [data-crop-close]';

function isHiddenInTree(el, stopAt = null) {
  let cur = el;
  while (cur && cur !== stopAt) {
    if (cur.hidden) return true;
    cur = cur.parentElement;
  }
  return false;
}

/** True when a control is a header "i" marker or dialog close button that must not steal initial focus. */
export function isDialogCloseOrInfo(el) {
  if (!el) return false;
  if (el.classList?.contains('info')) return true;
  if (el.matches?.(CLOSE_CONTROL_SEL)) return true;
  if (el.tagName === 'BUTTON' && el.closest?.('.dialog-head, .dialog-heading')) return true;
  return el.tagName === 'BUTTON' && el.getAttribute?.('aria-label') === '关闭';
}

/**
 * Picks a sensible initial focus target when a `<dialog>` opens:
 * prefers the first visible enabled editable field, otherwise falls back to the dialog container itself
 * so opening a dialog never focuses the top-right `×` button and pops a "关闭" tooltip.
 */
export function pickDialogInitialFocus(dialog) {
  if (!dialog) return null;
  const fields = dialog.querySelectorAll?.('input, select, textarea') || [];
  for (const field of fields) {
    if (field.disabled || field.type === 'hidden') continue;
    if (isHiddenInTree(field, dialog)) continue;
    return field;
  }
  if (dialog.getAttribute?.('tabindex') == null) dialog.tabIndex = -1;
  return dialog;
}

let switchesDoc = null;
/** Keeps `aria-checked` synced and supports Enter key toggling on `input[type=checkbox][role=switch]`. */
export function initSwitches() {
  if (typeof document === 'undefined' || switchesDoc === document) return;
  switchesDoc = document;
  const syncSwitch = (event) => {
    const target = event.target;
    if (target?.tagName === 'INPUT' && target.type === 'checkbox' && target.getAttribute?.('role') === 'switch') {
      target.setAttribute('aria-checked', String(Boolean(target.checked)));
    }
  };
  document.addEventListener('change', syncSwitch, true);
  document.addEventListener('input', syncSwitch, true);
  document.addEventListener('keydown', (event) => {
    const target = event.target;
    if (event.key !== 'Enter' || target?.tagName !== 'INPUT' || target.type !== 'checkbox') return;
    if (target.getAttribute?.('role') !== 'switch' || target.disabled) return;
    event.preventDefault();
    target.click();
  });
}

/** Call once after the page has loaded. */
export function initTooltips() {
  initSwitches();
  if (tooltip) return;
  tooltip = document.createElement('div');
  tooltip.id = 'tooltip'; tooltip.className = 'tooltip'; tooltip.setAttribute('role', 'tooltip'); tooltip.hidden = true;
  document.body.append(tooltip);
  document.addEventListener('mouseover', (event) => scheduleTooltip(event, 350));
  // Keyboard focus only: a dialog focusing its first button must not pop a tooltip.
  // A click also leaves :focus-visible on a drop-down, so the last input device decides.
  let byPointer = false;
  let lastOpenDialog = null;
  let suppressFocusTipUntil = 0;
  document.addEventListener('focusin', (event) => {
    if (Date.now() < suppressFocusTipUntil) return;
    if (!byPointer && event.target.matches?.(':focus-visible')) scheduleTooltip(event, 0, { pointer: false });
  });
  document.addEventListener('mouseout', (event) => { if (tipTarget && !tipTarget.contains(event.relatedTarget)) hideTooltip(); else if (!tipTarget) clearTimeout(tipTimer); });
  document.addEventListener('focusout', hideTooltip);
  document.addEventListener('keydown', (event) => { byPointer = false; if (event.key === 'Escape' || (event.target.tagName === 'SELECT' && event.key !== 'Tab')) hideTooltip(); }, true);
  document.addEventListener('pointerdown', (event) => { byPointer = true; if (!event.target.closest?.('.info')) hideTooltip(); }, true);
  addEventListener('scroll', hideTooltip, true);
  // A dialog opened with showModal() sits in the top layer; move the tooltip into it.
  new MutationObserver(() => {
    const open = [...document.querySelectorAll('dialog[open]')].at(-1) || null;
    const openedNew = Boolean(open && open !== lastOpenDialog);
    lastOpenDialog = open;
    if (openedNew) {
      const openList = getActiveArtSelectList();
      if (openList && !open.contains(openList)) closeArtSelect();
      if (openMenu && !open.contains(openMenu)) closeMenu();
      hideTooltip();
      suppressFocusTipUntil = Date.now() + 150;
    }
    const host = open || document.body;
    if (tooltip.parentElement !== host) host.append(tooltip);
    // showModal() focuses the first control; skip "i" and header close buttons so opening never flashes a "关闭" tip.
    if (open && (!open.contains(document.activeElement) || isDialogCloseOrInfo(document.activeElement))) {
      suppressFocusTipUntil = Date.now() + 150;
      hideTooltip();
      pickDialogInitialFocus(open)?.focus?.({ preventScroll: true });
    }
  }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'] });
}

function dialogShell(title, body, buttons) {
  const dialog = document.createElement('dialog');
  dialog.className = 'ask-dialog';
  dialog.innerHTML = `<form method="dialog"><h2>${esc(title)}</h2>${body}<div class="form-actions">${buttons}</div></form>`;
  document.body.append(dialog);
  return dialog;
}
/** Promise-based replacement for window.confirm. */
export function confirmBox({ title, message = '', confirm = '确定', cancel = '取消', danger = false }) {
  return new Promise((resolve) => {
    const dialog = dialogShell(title, message ? `<p>${esc(message)}</p>` : '',
      `<button type="button" value="no" data-ask-cancel>${esc(cancel)}</button><button type="submit" value="yes" class="${danger ? 'primary danger-fill' : 'primary'}">${esc(confirm)}</button>`);
    dialog.addEventListener('click', (event) => { if (event.target.closest('[data-ask-cancel]')) dialog.close('no'); });
    dialog.addEventListener('close', () => { dialog.remove(); resolve(dialog.returnValue === 'yes'); });
    dialog.showModal();
  });
}
/** Shows a value the user may copy, such as a link. */
export function copyBox({ title, message = '', value }) {
  return new Promise((resolve) => {
    const dialog = dialogShell(title, `${message ? `<p>${esc(message)}</p>` : ''}<input readonly value="${esc(value)}">`, '<button value="ok" class="primary">关闭</button>');
    dialog.addEventListener('close', () => { dialog.remove(); resolve(); });
    dialog.showModal();
    dialog.querySelector('input').select();
  });
}

let openMenu = null, openSubmenu = null;
function closeSubmenu() {
  if (!openSubmenu) return;
  openSubmenu.trigger?.setAttribute('aria-expanded', 'false');
  openSubmenu.remove();
  openSubmenu = null;
}
export function closeMenu() {
  closeSubmenu();
  openMenu?.remove();
  openMenu = null;
}
/** Computes viewport-clamped menu coordinates for an element rect, pointer { x, y }, or submenu trigger rect. */
export function computeMenuPosition(anchorRect, box, viewport, { kind = 'anchor', gap = 2, margin = 4 } = {}) {
  const maxLeft = Math.max(margin, viewport.width - box.width - margin);
  const maxTop = Math.max(margin, viewport.height - box.height - margin);
  let left, top;
  if (kind === 'point') {
    left = anchorRect.x + box.width + margin > viewport.width ? anchorRect.x - box.width : anchorRect.x;
    top = anchorRect.y + box.height + margin > viewport.height ? anchorRect.y - box.height : anchorRect.y;
  } else if (kind === 'submenu') {
    left = anchorRect.right - gap + box.width + margin > viewport.width ? anchorRect.left - box.width + gap : anchorRect.right - gap;
    top = anchorRect.top - margin;
  } else {
    left = anchorRect.left;
    top = anchorRect.bottom + box.height + margin > viewport.height ? anchorRect.top - box.height - gap : anchorRect.bottom + gap;
  }
  return {
    left: Math.round(Math.max(margin, Math.min(maxLeft, left))),
    top: Math.round(Math.max(margin, Math.min(maxTop, top))),
  };
}
function isElementAnchor(anchor) {
  return typeof Element !== 'undefined' ? anchor instanceof Element : typeof anchor?.getBoundingClientRect === 'function';
}
function menuButtons(menu) {
  return [...menu.querySelectorAll('button:not(:disabled)')];
}
function buildMenuElement(items, { grid = false, onOpenSubmenu = null } = {}) {
  const menu = document.createElement('div');
  menu.className = grid ? 'menu menu-grid' : 'menu';
  menu.setAttribute('role', 'menu');
  menu.tabIndex = -1;
  const hasIcons = !grid && items.some((item) => item !== '-' && item.icon);
  for (const item of items) {
    if (item === '-') { menu.append(document.createElement('hr')); continue; }
    const button = document.createElement('button');
    const hasChildren = Array.isArray(item.children);
    button.type = 'button';
    button.setAttribute('role', 'menuitem');
    button.disabled = !!item.disabled;
    if (item.danger) button.className = 'danger';
    if (hasChildren) {
      button.setAttribute('aria-haspopup', 'menu');
      button.setAttribute('aria-expanded', 'false');
    }
    const lead = item.icon ? icon(item.icon) : (hasIcons ? '<span class="menu-icon-slot" aria-hidden="true"></span>' : '');
    const shortcut = item.shortcut ? `<kbd class="menu-shortcut">${esc(item.shortcut)}</kbd>` : '';
    const arrow = hasChildren ? icon('chevronRight', 'menu-arrow') : '';
    button.innerHTML = `${lead}<span class="menu-label">${esc(item.label)}${item.hint ? `<small>${esc(item.hint)}</small>` : ''}</span>${shortcut}${arrow}`;
    if (item.tip) button.dataset.tip = item.tip;
    if (hasChildren) {
      button.onclick = (event) => { event.stopPropagation(); if (!button.disabled) onOpenSubmenu?.(button, item.children, { focusFirst: true }); };
      button.addEventListener('pointerenter', () => { if (!button.disabled) onOpenSubmenu?.(button, item.children, { focusFirst: false }); });
      button.addEventListener('keydown', (event) => {
        if ((event.key === 'ArrowRight' || event.key === 'Enter' || event.key === ' ') && !button.disabled) {
          event.preventDefault(); event.stopPropagation();
          onOpenSubmenu?.(button, item.children, { focusFirst: true });
        }
      });
    } else {
      button.onclick = () => { closeMenu(); item.run(); };
      if (onOpenSubmenu) button.addEventListener('pointerenter', closeSubmenu);
    }
    menu.append(button);
  }
  menu.addEventListener('contextmenu', (event) => event.preventDefault());
  return menu;
}
function attachMenuNavigation(menu, { onClose, isSubmenu = false } = {}) {
  menu.addEventListener('keydown', (event) => {
    const buttons = menuButtons(menu), index = buttons.indexOf(document.activeElement);
    if (event.key === 'Escape' || (isSubmenu && event.key === 'ArrowLeft')) {
      event.preventDefault(); event.stopPropagation();
      onClose();
      return;
    }
    if (!buttons.length) return;
    if (event.key === 'ArrowDown') { event.preventDefault(); buttons[(index + 1) % buttons.length]?.focus(); }
    if (event.key === 'ArrowUp') { event.preventDefault(); buttons[index <= 0 ? buttons.length - 1 : index - 1]?.focus(); }
    if (event.key === 'Home') { event.preventDefault(); buttons[0]?.focus(); }
    if (event.key === 'End') { event.preventDefault(); buttons.at(-1)?.focus(); }
  });
}
/**
 * Drop-down or context menu anchored to a button element or viewport point `{ x, y, returnFocus?, host? }`.
 * Items: `{ label, hint?, shortcut?, icon?, tip?, danger?, disabled?, run?, children? }` or `'-'`.
 * A grid of plain characters is shown when `grid` is true.
 */
export function showMenu(anchor, items, { grid = false } = {}) {
  const elementAnchor = isElementAnchor(anchor);
  const reopen = elementAnchor && openMenu?.anchor === anchor;
  closeMenu();
  if (reopen) return;
  const host = elementAnchor ? (anchor.closest('dialog[open]') || document.body) : (anchor?.host || document.body);
  const returnFocus = elementAnchor ? anchor : anchor?.returnFocus || null;
  function openChild(trigger, children, { focusFirst = false } = {}) {
    if (openSubmenu?.trigger === trigger) {
      if (focusFirst) (menuButtons(openSubmenu)[0] || openSubmenu).focus();
      return;
    }
    closeSubmenu();
    const sub = buildMenuElement(children);
    sub.trigger = trigger;
    host.append(sub);
    const pos = computeMenuPosition(trigger.getBoundingClientRect(), sub.getBoundingClientRect(), { width: innerWidth, height: innerHeight }, { kind: 'submenu' });
    sub.style.left = `${pos.left}px`;
    sub.style.top = `${pos.top}px`;
    trigger.setAttribute('aria-expanded', 'true');
    openSubmenu = sub;
    attachMenuNavigation(sub, { isSubmenu: true, onClose: () => { closeSubmenu(); trigger.focus(); } });
    if (focusFirst) (menuButtons(sub)[0] || sub).focus();
  }
  const menu = buildMenuElement(items, { grid, onOpenSubmenu: openChild });
  menu.anchor = elementAnchor ? anchor : null;
  host.append(menu);
  const box = menu.getBoundingClientRect();
  const pos = computeMenuPosition(
    elementAnchor ? anchor.getBoundingClientRect() : { x: Number(anchor?.x) || 0, y: Number(anchor?.y) || 0 },
    box,
    { width: innerWidth, height: innerHeight },
    { kind: elementAnchor ? 'anchor' : 'point' },
  );
  menu.style.left = `${pos.left}px`;
  menu.style.top = `${pos.top}px`;
  openMenu = menu;
  (menuButtons(menu)[0] || menu).focus();
  attachMenuNavigation(menu, { onClose: () => { closeMenu(); returnFocus?.focus?.(); } });
}
export function initMenus() {
  // Pointer for the mouse, click for buttons activated from the keyboard.
  for (const type of ['pointerdown', 'click']) {
    document.addEventListener(type, (event) => {
      if (!openMenu) return;
      const inMenu = openMenu.contains(event.target) || Boolean(openSubmenu?.contains(event.target));
      const inAnchor = Boolean(openMenu.anchor?.contains(event.target));
      if (!inMenu && !inAnchor) closeMenu();
    });
  }
  addEventListener('scroll', (event) => {
    if (!openMenu) return;
    const target = event.target;
    if (target === openMenu || target === openSubmenu) return;
    if (typeof Node !== 'undefined' && target instanceof Node && (openMenu.contains(target) || openSubmenu?.contains(target))) return;
    closeMenu();
  }, true);
  addEventListener('resize', closeMenu);
  addEventListener('hashchange', closeMenu);
}

const AUTO_DISMISS_TONES = new Set(['success', 'info']);
const EXPANDABLE_TONES = new Set(['error', 'warn']);
const messageTimers = new WeakMap();
const activeMessageEntries = new Set();
let nextNoticeDetailSeq = 0;

function extractMessageAndMeta(textOrError, errorOpt = null) {
  const errObj = errorOpt || (textOrError instanceof Error ? textOrError : null);
  const message = typeof textOrError === 'string'
    ? textOrError
    : textOrError instanceof Error
      ? (textOrError.message || '')
      : String(textOrError ?? '');
  return { message, errObj };
}

function clearElement(element) {
  if (typeof element.replaceChildren === 'function') element.replaceChildren();
  else element.textContent = '';
}

function renderNoticeBody(element, message, { actions = [], resolvedDetail = null } = {}) {
  if (typeof element.append !== 'function' || typeof document === 'undefined' || !element.classList) {
    element.textContent = message;
    return;
  }
  if (!resolvedDetail) {
    element.classList.remove('is-expandable', 'is-expanded');
    const body = document.createElement('span');
    body.textContent = message;
    element.append(body);
    for (const action of actions) {
      const button = document.createElement('button');
      button.type = 'button'; button.className = 'link'; button.textContent = action.label; button.onclick = action.run;
      element.append(button);
    }
    return;
  }
  element.classList.add('is-expandable');
  element.classList.remove('is-expanded');
  const detailId = `notice-detail-${++nextNoticeDetailSeq}`;
  const head = document.createElement('div');
  head.className = 'notice-head';
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'notice-toggle';
  toggle.setAttribute('aria-expanded', 'false');
  toggle.setAttribute('aria-controls', detailId);
  const summary = document.createElement('span');
  summary.className = 'notice-summary';
  summary.textContent = message;
  const chevron = document.createElement('span');
  chevron.className = 'notice-chevron';
  chevron.setAttribute('aria-hidden', 'true');
  chevron.innerHTML = icon('chevronDown');
  toggle.append(summary, chevron);
  head.append(toggle);
  if (actions.length) {
    const actionWrap = document.createElement('div');
    actionWrap.className = 'notice-actions';
    for (const action of actions) {
      const button = document.createElement('button');
      button.type = 'button'; button.className = 'link'; button.textContent = action.label;
      button.onclick = (event) => { event?.stopPropagation?.(); action.run(); };
      actionWrap.append(button);
    }
    head.append(actionWrap);
  }
  const detailEl = createNoticeDetailElement(resolvedDetail, detailId);
  let expanded = false;
  toggle.onclick = () => {
    expanded = !expanded;
    toggle.setAttribute('aria-expanded', String(expanded));
    detailEl.hidden = !expanded;
    element.classList.toggle('is-expanded', expanded);
  };
  element.append(head, detailEl);
}

function clearMessageTimer(element) {
  const entry = messageTimers.get(element);
  if (!entry) return;
  entry.controller.clear();
  entry.controller.resetInteraction();
  activeMessageEntries.delete(entry);
}

function cleanupHiddenMessages() {
  for (const entry of [...activeMessageEntries]) {
    const el = entry.element;
    if (!el || el.hidden || el.isConnected === false || el.closest?.('[hidden]')) {
      clearMessageTimer(el);
    }
  }
}

if (typeof addEventListener === 'function') {
  addEventListener('hashchange', cleanupHiddenMessages);
  addEventListener('pagehide', () => {
    for (const entry of [...activeMessageEntries]) clearMessageTimer(entry.element);
  });
}

/** Inline message bar. Empty text hides it. `actions` are { label, run } buttons. */
export function setMessage(element, textOrError, { tone = 'error', actions = [], onDismiss = null, error = null, detail = undefined, context = null } = {}) {
  if (!element) return;
  const { message, errObj } = extractMessageAndMeta(textOrError, error);
  const wasHidden = element.hidden;
  clearElement(element);
  element.hidden = !message;
  if (!message) {
    element.classList?.remove('is-expandable', 'is-expanded');
    clearMessageTimer(element);
    return;
  }
  element.className = `message ${tone}`;
  const resolvedDetail = EXPANDABLE_TONES.has(tone)
    ? resolveNoticeDetail(message, {
      category: errObj?.category,
      http: errObj?.http,
      occurredAt: errObj?.occurredAt,
      ...context,
      detail,
    })
    : null;
  renderNoticeBody(element, message, { actions, resolvedDetail });
  if (!AUTO_DISMISS_TONES.has(tone)) {
    clearMessageTimer(element);
    return;
  }
  let entry = messageTimers.get(element);
  if (!entry) {
    const controller = createAutoDismiss({
      durationMs: NOTICE_AUTO_DISMISS_MS,
      onDismiss: () => {
        activeMessageEntries.delete(entry);
        controller.resetInteraction();
        clearElement(element);
        element.hidden = true;
        entry.onDismiss?.();
      },
    });
    controller.attach(element);
    entry = { element, controller, onDismiss: null, dialogBound: null };
    messageTimers.set(element, entry);
  }
  entry.onDismiss = onDismiss;
  const dlg = element.closest?.('dialog');
  if (dlg && entry.dialogBound !== dlg) {
    entry.dialogBound = dlg;
    dlg.addEventListener?.('close', () => clearMessageTimer(element));
  }
  if (wasHidden) entry.controller.resetInteraction();
  activeMessageEntries.add(entry);
  entry.controller.start(NOTICE_AUTO_DISMISS_MS);
}

/** Form/dialog error box helper. Expands user-friendly details when available; non-clickable otherwise. */
export function setFormError(element, textOrError, context = null) {
  if (!element) return;
  const { message, errObj } = extractMessageAndMeta(textOrError, null);
  clearElement(element);
  if (!message) {
    element.classList?.remove('has-error', 'is-expandable', 'is-expanded');
    return;
  }
  element.classList?.add('has-error');
  const resolvedDetail = resolveNoticeDetail(message, {
    category: errObj?.category,
    http: errObj?.http,
    occurredAt: errObj?.occurredAt,
    ...(context && typeof context === 'object' ? context : {}),
  });
  renderNoticeBody(element, message, { resolvedDetail });
}

// --- Persistent collapsible (<details>) state ---

const FOLD_STORAGE_PREFIX = 'lp.ui.fold.';
const foldMemory = new Map();

/** Clears in-memory fold cache (used by tests simulating a full page reload). */
export function resetFoldStateCache() {
  foldMemory.clear();
}

/** Reads a persisted <details> open state from memory or localStorage; defaults to `fallback`. */
export function readFoldState(key, fallback = false) {
  if (!key) return Boolean(fallback);
  if (foldMemory.has(key)) return foldMemory.get(key);
  try {
    const raw = globalThis.localStorage?.getItem(`${FOLD_STORAGE_PREFIX}${key}`);
    if (raw === '1' || raw === '0') {
      const value = raw === '1';
      foldMemory.set(key, value);
      return value;
    }
  } catch { /* storage unavailable or restricted */ }
  return Boolean(fallback);
}

/** Writes a <details> open state to memory and localStorage without ever throwing. */
export function writeFoldState(key, open) {
  if (!key) return;
  const value = Boolean(open);
  foldMemory.set(key, value);
  try {
    globalThis.localStorage?.setItem(`${FOLD_STORAGE_PREFIX}${key}`, value ? '1' : '0');
  } catch { /* storage unavailable or quota exceeded */ }
}

/** HTML attribute snippet carrying the persistent fold key and `open` when expanded. */
export function foldAttrs(key, fallback = false) {
  return `data-fold-key="${esc(key)}"${readFoldState(key, fallback) ? ' open' : ''}`;
}

/**
 * Synchronizes every `<details data-fold-key="...">` inside `container` with persisted state
 * and records subsequent user toggles (delegated in capture phase so innerHTML rebuilds work).
 */
export function bindFoldState(container) {
  const sync = () => {
    for (const details of container?.querySelectorAll?.('details[data-fold-key]') || []) {
      const key = details.dataset?.foldKey || details.getAttribute?.('data-fold-key');
      if (!key) continue;
      const open = readFoldState(key, Boolean(details.open));
      if (Boolean(details.open) !== open) details.open = open;
    }
  };
  if (container && !container._foldStateBound) {
    container._foldStateBound = true;
    container.addEventListener('toggle', (event) => {
      const target = event.target;
      if (!target || target.tagName !== 'DETAILS') return;
      const key = target.dataset?.foldKey || target.getAttribute?.('data-fold-key');
      if (key) writeFoldState(key, target.open);
    }, true);
  }
  sync();
  return sync;
}

configureArtSelectHooks({ hideTooltip, closeMenu });
