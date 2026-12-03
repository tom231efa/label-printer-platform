// Custom SVG-capable dropdown (listbox) with optional width/category filter bar, grouped options,
// disabled-item tooltips, keyboard navigation, and <dialog> top-layer mounting.
import { esc } from './editor-model.js';
import { icon } from './icons.js';

const tip = (text) => text ? ` data-tip="${esc(text)}"` : '';

let artSelectSeq = 0;
let activeArtSelect = null;
let artSelectDoc = null;
let hooks = { hideTooltip: () => {}, closeMenu: () => {} };

/** Registers tooltip and menu hooks from ui.js without introducing a circular import. */
export function configureArtSelectHooks({ hideTooltip, closeMenu } = {}) {
  if (typeof hideTooltip === 'function') hooks.hideTooltip = hideTooltip;
  if (typeof closeMenu === 'function') hooks.closeMenu = closeMenu;
}

/** Returns the open dropdown list element (or null) so tooltip logic can distinguish list items from page controls. */
export function getActiveArtSelectList() {
  return activeArtSelect?.list?.() || null;
}

/** Closes the currently open custom dropdown, if any. */
export function closeArtSelect({ restoreFocus = false } = {}) {
  const current = activeArtSelect;
  if (!current) return;
  activeArtSelect = null;
  current._close(restoreFocus);
}

/** Initializes global outside-click / Escape / resize / scroll / hashchange handlers for custom dropdowns. */
export function initArtSelects() {
  if (typeof document === 'undefined' || artSelectDoc === document) return;
  artSelectDoc = document;
  document.addEventListener('pointerdown', (event) => {
    if (activeArtSelect && !activeArtSelect._contains(event.target)) closeArtSelect();
  }, true);
  document.addEventListener('click', (event) => {
    if (activeArtSelect && !activeArtSelect._contains(event.target)) closeArtSelect();
  });
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || !activeArtSelect) return;
    event.preventDefault();
    event.stopPropagation();
    closeArtSelect({ restoreFocus: true });
  }, true);
  if (typeof addEventListener === 'function') {
    addEventListener('resize', () => closeArtSelect());
    addEventListener('hashchange', () => closeArtSelect());
    addEventListener('scroll', (event) => {
      if (!activeArtSelect) return;
      if (activeArtSelect._isListScroll(event.target)) return;
      closeArtSelect();
    }, true);
  }
}

/**
 * Pure viewport-clamped positioning for custom dropdown lists.
 * Right-aligns to the trigger when left-aligned placement would overflow the viewport's right edge,
 * and guarantees both left and right edges stay within `margin` px of the viewport.
 */
export function computeArtSelectPosition(triggerRect, listBox, viewport, { margin = 4, gap = 2, minWidth = 210 } = {}) {
  const viewW = Math.max(margin * 2 + 1, Number(viewport?.width) || 1024);
  const viewH = Math.max(margin * 2 + 1, Number(viewport?.height) || 768);
  const maxWidth = Math.max(0, viewW - margin * 2);
  const rectLeft = Number(triggerRect?.left) || 0;
  const rectRight = Number.isFinite(triggerRect?.right) ? triggerRect.right : rectLeft + (Number(triggerRect?.width) || 0);
  const rectTop = Number(triggerRect?.top) || 0;
  const rectBottom = Number.isFinite(triggerRect?.bottom) ? triggerRect.bottom : rectTop + (Number(triggerRect?.height) || 0);
  const rectWidth = Math.max(0, Number(triggerRect?.width) || (rectRight - rectLeft));
  const resolvedMinW = Math.min(maxWidth, Math.max(rectWidth, minWidth));
  const naturalW = Math.max(resolvedMinW, Number(listBox?.width) || resolvedMinW);
  const width = Math.min(maxWidth, naturalW);
  const height = Math.max(0, Number(listBox?.height) || 180);

  const maxLeft = Math.max(margin, viewW - width - margin);
  let left = rectLeft;
  if (left + width > viewW - margin) left = rectRight - width;
  left = Math.max(margin, Math.min(maxLeft, left));

  const below = rectBottom + gap;
  const spaceBelow = viewH - below - margin;
  const spaceAbove = rectTop - gap - margin;
  let top = below;
  if (height > spaceBelow && spaceAbove > spaceBelow) {
    top = rectTop - height - gap;
  }
  const maxTop = Math.max(margin, viewH - height - margin);
  top = Math.max(margin, Math.min(maxTop, top));

  return {
    left: Math.round(left),
    top: Math.round(top),
    minWidth: Math.round(resolvedMinW),
    maxWidth: Math.round(maxWidth),
  };
}

function placeArtSelectList(trigger, list) {
  const rect = trigger.getBoundingClientRect?.();
  if (!rect) return;
  const viewW = typeof innerWidth === 'number' ? innerWidth : 1024;
  const viewH = typeof innerHeight === 'number' ? innerHeight : 768;
  const minW = Math.min(Math.max(0, viewW - 8), Math.max(rect.width || 0, 210));
  list.style.left = '0px';
  list.style.top = '0px';
  list.style.minWidth = `${Math.round(minW)}px`;
  list.style.maxWidth = `${Math.round(Math.max(0, viewW - 8))}px`;
  const box = list.getBoundingClientRect?.() || { width: minW, height: 180 };
  const pos = computeArtSelectPosition(rect, box, { width: viewW, height: viewH });
  list.style.minWidth = `${pos.minWidth}px`;
  list.style.maxWidth = `${pos.maxWidth}px`;
  list.style.left = `${pos.left}px`;
  list.style.top = `${pos.top}px`;
}

/**
 * Mounts an accessible custom dropdown whose trigger and options can display inline SVG art.
 * Works both on normal pages and inside `<dialog>` modals (top layer).
 * Supports optional group headers (`opt.group`), disabled reason tooltips (`opt.tip`), and a
 * keyboard-operable top filter bar (`filters`, `defaultFilter`, `filterOption`).
 * Options: `{ value, label, art?, hint?, disabled?, group?, tip?, pinned?, filterKey? }`.
 */
export function mountArtSelect({
  host,
  id = '',
  labelId = '',
  label = '',
  options = [],
  value = '',
  disabled = false,
  tipText = '',
  className = '',
  filters = null,
  defaultFilter = '',
  filterOption = null,
  filterLabel = '筛选',
  onChange = () => {},
}) {
  initArtSelects();
  const seq = ++artSelectSeq;
  const triggerId = id || `art-select-${seq}`;
  const textId = `${triggerId}-text`;
  const listId = `${triggerId}-list`;
  const items = options.map((opt) => ({
    value: String(opt.value),
    label: String(opt.label ?? opt.value),
    triggerLabel: String(opt.triggerLabel ?? opt.label ?? opt.value),
    art: String(opt.art || ''),
    badgeHtml: String(opt.badgeHtml || ''),
    hint: String(opt.hint || ''),
    disabled: Boolean(opt.disabled),
    group: String(opt.group || ''),
    tip: String(opt.tip || ''),
    pinned: Boolean(opt.pinned),
    filterKey: opt.filterKey == null ? '' : String(opt.filterKey),
  }));
  const hasArt = items.some((opt) => Boolean(opt.art));
  const hasBadges = items.some((opt) => Boolean(opt.badgeHtml));
  const filterItems = Array.isArray(filters) && filters.length
    ? filters.map((f) => ({ value: String(f.value), label: String(f.label ?? f.value) }))
    : null;
  let currentValue = String(value);
  let currentFilter = '';
  let openState = false;
  let activeIndex = -1;
  let listEl = null;
  let optionsEl = null;
  let filterBarEl = null;
  let optionNodesByIdx = new Map();
  let dialogEl = null;
  let destroyed = false;
  let typeaheadBuf = '';
  let typeaheadTimer = null;

  const findOption = (val) => items.find((opt) => opt.value === val) || items[0] || { value: val, label: val, art: '', badgeHtml: '', hint: '', disabled: false };
  const matchesFilter = (opt, fv) => {
    if (!filterItems) return true;
    if (typeof filterOption === 'function') return Boolean(filterOption(opt, fv));
    if (opt.pinned || fv === 'all') return true;
    return opt.filterKey === fv;
  };
  const visibleEnabledIndices = () => items
    .map((opt, idx) => (!opt.disabled && matchesFilter(opt, currentFilter) ? idx : -1))
    .filter((idx) => idx >= 0);
  const anyEnabled = () => items.some((opt) => !opt.disabled);
  const findFilterButton = (fv) => [...(filterBarEl?.querySelectorAll?.('[data-art-filter]') || [])].find((btn) => btn.dataset.artFilter === fv) || null;

  const a11yLabel = labelId
    ? `aria-labelledby="${esc(labelId)} ${esc(textId)}"`
    : label ? `aria-label="${esc(label)}"` : '';
  const initial = findOption(currentValue);
  const wrapClass = className ? `art-select ${esc(className)}` : 'art-select';
  const artSlotHtml = hasArt ? `<span class="art-select-art" aria-hidden="true">${initial.art}</span>` : '';
  const badgeSlotHtml = hasBadges ? `<span class="art-select-badge">${initial.badgeHtml}</span>` : '';
  host.innerHTML = `<div class="${wrapClass}"><button type="button" id="${esc(triggerId)}" class="art-select-trigger" role="combobox" aria-haspopup="listbox" aria-expanded="false" aria-controls="${esc(listId)}" ${a11yLabel}${disabled ? ' disabled' : ''}${tip(tipText)}>${artSlotHtml}<span id="${esc(textId)}" class="art-select-text">${esc(initial.triggerLabel ?? initial.label)}</span>${badgeSlotHtml}<span class="art-select-caret" aria-hidden="true">${icon('chevronDown')}</span></button></div>`;
  const trigger = host.querySelector('.art-select-trigger');

  function syncTrigger() {
    const selected = findOption(currentValue);
    const artSlot = trigger.querySelector('.art-select-art');
    const textSlot = trigger.querySelector('.art-select-text');
    const badgeSlot = trigger.querySelector('.art-select-badge');
    if (artSlot) artSlot.innerHTML = selected.art;
    if (textSlot) textSlot.textContent = selected.triggerLabel ?? selected.label;
    if (badgeSlot) badgeSlot.innerHTML = selected.badgeHtml;
  }

  function setActiveIndex(index) {
    const enabled = visibleEnabledIndices();
    if (!enabled.length) {
      activeIndex = -1;
      trigger.removeAttribute('aria-activedescendant');
      for (const node of optionNodesByIdx.values()) node.classList?.remove('active');
      return;
    }
    activeIndex = enabled.includes(index) ? index : enabled[0];
    if (!listEl) return;
    for (const [idx, node] of optionNodesByIdx.entries()) {
      node.classList?.toggle('active', idx === activeIndex);
    }
    const activeNode = optionNodesByIdx.get(activeIndex);
    if (activeNode) {
      trigger.setAttribute('aria-activedescendant', activeNode.id);
      activeNode.scrollIntoView?.({ block: 'nearest' });
    }
  }

  function renderOptions() {
    if (!optionsEl) return;
    optionsEl.replaceChildren();
    optionNodesByIdx = new Map();
    let lastGroup = '';
    items.forEach((opt, idx) => {
      if (!matchesFilter(opt, currentFilter)) return;
      if (opt.group && opt.group !== lastGroup) {
        const heading = document.createElement('div');
        heading.className = 'art-select-group';
        heading.setAttribute('role', 'presentation');
        heading.textContent = opt.group;
        optionsEl.append(heading);
        lastGroup = opt.group;
      } else if (!opt.group) {
        lastGroup = '';
      }
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.id = `${listId}-opt-${idx}`;
      btn.className = opt.disabled ? 'art-select-option is-disabled' : 'art-select-option';
      btn.setAttribute('role', 'option');
      btn.setAttribute('aria-selected', opt.value === currentValue ? 'true' : 'false');
      btn.dataset.artValue = opt.value;
      btn.tabIndex = -1;
      if (opt.disabled) {
        btn.setAttribute('aria-disabled', 'true');
        if (!opt.tip) btn.disabled = true;
      }
      if (opt.tip) btn.dataset.tip = opt.tip;
      const optArt = hasArt ? `<span class="art-select-art" aria-hidden="true">${opt.art}</span>` : '';
      const optBadge = opt.badgeHtml ? `<span class="art-select-badge">${opt.badgeHtml}</span>` : '';
      btn.innerHTML = `${optArt}<span class="art-select-body"><span class="art-select-label">${esc(opt.label)}</span>${opt.hint ? `<small class="art-select-hint">${esc(opt.hint)}</small>` : ''}</span>${optBadge}`;
      btn.addEventListener('pointerdown', (event) => { event.preventDefault(); });
      btn.addEventListener('pointerenter', () => { if (!opt.disabled) setActiveIndex(idx); });
      btn.addEventListener('click', (event) => {
        event.stopPropagation();
        if (opt.disabled) return;
        commit(opt.value);
      });
      optionsEl.append(btn);
      optionNodesByIdx.set(idx, btn);
    });
    const enabled = visibleEnabledIndices();
    const selectedIdx = items.findIndex((opt, idx) => opt.value === currentValue && enabled.includes(idx));
    setActiveIndex(selectedIdx >= 0 ? selectedIdx : (enabled[0] ?? -1));
  }

  function syncFilterButtons() {
    if (!filterBarEl) return;
    for (const btn of filterBarEl.querySelectorAll?.('[data-art-filter]') || []) {
      const active = btn.dataset.artFilter === currentFilter;
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
      btn.tabIndex = active ? 0 : -1;
    }
  }

  function applyFilter(nextFilter, { focusFilter = false } = {}) {
    if (!filterItems) return;
    const target = filterItems.find((f) => f.value === String(nextFilter));
    if (!target) return;
    currentFilter = target.value;
    hooks.hideTooltip();
    syncFilterButtons();
    renderOptions();
    if (optionsEl) optionsEl.scrollTop = 0;
    if (listEl) placeArtSelectList(trigger, listEl);
    if (focusFilter) findFilterButton(currentFilter)?.focus?.();
  }

  function stepFilter(delta, { focusFilter = false } = {}) {
    if (!filterItems?.length) return;
    const pos = filterItems.findIndex((f) => f.value === currentFilter);
    const nextPos = pos < 0 ? 0 : (pos + delta + filterItems.length) % filterItems.length;
    applyFilter(filterItems[nextPos].value, { focusFilter });
  }

  function onDialogClose() {
    if (openState) closeArtSelect();
  }

  function teardownList(restoreFocus) {
    openState = false;
    activeIndex = -1;
    hooks.hideTooltip();
    trigger.setAttribute('aria-expanded', 'false');
    trigger.removeAttribute('aria-activedescendant');
    if (dialogEl) {
      dialogEl.removeEventListener?.('close', onDialogClose);
      dialogEl = null;
    }
    if (listEl) {
      listEl.remove();
      listEl = null;
      optionsEl = null;
      filterBarEl = null;
      optionNodesByIdx = new Map();
    }
    if (restoreFocus && trigger.isConnected !== false) trigger.focus?.();
  }

  function open() {
    if (destroyed || openState || trigger.disabled || trigger.matches?.(':disabled')) return false;
    if (!anyEnabled()) return false;
    hooks.closeMenu();
    closeArtSelect();
    hooks.hideTooltip();
    openState = true;
    activeArtSelect = controller;

    if (filterItems) {
      const requested = String(defaultFilter || '');
      currentFilter = filterItems.some((f) => f.value === requested) ? requested : filterItems[0].value;
    } else {
      currentFilter = '';
    }

    listEl = document.createElement('div');
    const listClasses = ['art-select-list'];
    if (filterItems) listClasses.push('art-select-has-filters');
    if (className) listClasses.push(`${className}-list`);
    listEl.className = listClasses.join(' ');
    listEl.tabIndex = -1;

    if (filterItems) {
      filterBarEl = document.createElement('div');
      filterBarEl.className = 'art-select-filters';
      filterBarEl.setAttribute('role', 'toolbar');
      filterBarEl.setAttribute('aria-label', filterLabel);
      filterItems.forEach((f) => {
        const fBtn = document.createElement('button');
        fBtn.type = 'button';
        fBtn.className = 'art-select-filter';
        fBtn.dataset.artFilter = f.value;
        fBtn.setAttribute('aria-pressed', f.value === currentFilter ? 'true' : 'false');
        fBtn.tabIndex = f.value === currentFilter ? 0 : -1;
        fBtn.textContent = f.label;
        fBtn.addEventListener('pointerdown', (event) => { event.preventDefault(); });
        fBtn.addEventListener('click', (event) => {
          event.stopPropagation();
          applyFilter(f.value, { focusFilter: false });
        });
        filterBarEl.append(fBtn);
      });
      filterBarEl.addEventListener('keydown', (event) => {
        if (event.key === 'ArrowRight') { event.preventDefault(); stepFilter(1, { focusFilter: true }); }
        else if (event.key === 'ArrowLeft') { event.preventDefault(); stepFilter(-1, { focusFilter: true }); }
        else if (event.key === 'Home') { event.preventDefault(); applyFilter(filterItems[0].value, { focusFilter: true }); }
        else if (event.key === 'End') { event.preventDefault(); applyFilter(filterItems.at(-1).value, { focusFilter: true }); }
        else if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          const btn = event.target.closest?.('[data-art-filter]');
          if (btn) applyFilter(btn.dataset.artFilter, { focusFilter: true });
        } else if (event.key === 'ArrowDown') {
          event.preventDefault();
          trigger.focus?.();
        } else if (event.key === 'Escape') {
          event.preventDefault();
          event.stopPropagation();
          close({ restoreFocus: true });
        } else if (event.key === 'Tab') {
          if (event.shiftKey) { event.preventDefault(); trigger.focus?.(); }
          else close({ restoreFocus: false });
        }
      });
      optionsEl = document.createElement('div');
      optionsEl.id = listId;
      optionsEl.className = 'art-select-options';
      optionsEl.setAttribute('role', 'listbox');
      if (labelId) optionsEl.setAttribute('aria-labelledby', labelId);
      else if (label) optionsEl.setAttribute('aria-label', label);
      listEl.append(filterBarEl, optionsEl);
      listEl.addEventListener('focusout', (event) => {
        if (!openState) return;
        const next = event.relatedTarget;
        if (next && controller._contains(next)) return;
        close({ restoreFocus: false });
      });
    } else {
      listEl.id = listId;
      listEl.setAttribute('role', 'listbox');
      if (labelId) listEl.setAttribute('aria-labelledby', labelId);
      else if (label) listEl.setAttribute('aria-label', label);
      optionsEl = listEl;
    }

    renderOptions();

    dialogEl = trigger.closest?.('dialog') || null;
    const parent = dialogEl || document.body;
    parent.append(listEl);
    if (dialogEl) dialogEl.addEventListener?.('close', onDialogClose, { once: true });

    trigger.setAttribute('aria-expanded', 'true');
    placeArtSelectList(trigger, listEl);
    return true;
  }

  function close({ restoreFocus = false } = {}) {
    if (!openState) return false;
    if (activeArtSelect === controller) activeArtSelect = null;
    teardownList(restoreFocus);
    return true;
  }

  function commit(nextValue) {
    const changed = nextValue !== currentValue;
    currentValue = nextValue;
    syncTrigger();
    close({ restoreFocus: true });
    if (changed) onChange(currentValue);
  }

  function move(delta) {
    const enabled = visibleEnabledIndices();
    if (!enabled.length) return;
    const pos = enabled.indexOf(activeIndex);
    const nextPos = pos < 0 ? 0 : Math.max(0, Math.min(enabled.length - 1, pos + delta));
    setActiveIndex(enabled[nextPos]);
  }

  function findMatchIndex(query, startPos, enabled) {
    const needle = query.toLocaleLowerCase();
    if (!needle || !enabled.length) return -1;
    for (let offset = 1; offset <= enabled.length; offset += 1) {
      const idx = enabled[(startPos + offset) % enabled.length];
      if (items[idx]?.label.toLocaleLowerCase().startsWith(needle)) return idx;
    }
    return -1;
  }

  function handleTypeahead(key) {
    const enabled = visibleEnabledIndices();
    if (!enabled.length) return;
    if (typeaheadTimer !== null) clearTimeout(typeaheadTimer);
    const sameRepeated = typeaheadBuf.length === 1 && typeaheadBuf.toLowerCase() === key.toLowerCase();
    const nextBuf = sameRepeated ? key : `${typeaheadBuf}${key}`;
    typeaheadBuf = nextBuf;
    typeaheadTimer = setTimeout(() => { typeaheadBuf = ''; typeaheadTimer = null; }, 600);
    const curIdx = openState ? activeIndex : items.findIndex((opt) => opt.value === currentValue);
    const curPos = enabled.indexOf(curIdx);
    const basePos = sameRepeated ? curPos : curPos - 1;
    let match = findMatchIndex(nextBuf, basePos, enabled);
    if (match < 0) match = findMatchIndex(key, curPos, enabled);
    if (match < 0) return;
    if (openState) setActiveIndex(match);
    else commit(items[match].value);
  }

  trigger.addEventListener('click', (event) => {
    event.stopPropagation();
    if (openState) close({ restoreFocus: true });
    else open();
  });

  trigger.addEventListener('keydown', (event) => {
    if (trigger.disabled || trigger.matches?.(':disabled')) return;
    const isChar = typeof event.key === 'string' && event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey && event.key.trim();
    if (!openState) {
      if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(event.key)) {
        event.preventDefault();
        open();
      } else if (isChar) {
        event.preventDefault();
        handleTypeahead(event.key);
      }
      return;
    }
    if (event.key === 'ArrowDown') { event.preventDefault(); move(1); }
    else if (event.key === 'ArrowUp') { event.preventDefault(); move(-1); }
    else if (event.key === 'PageDown') { event.preventDefault(); move(8); }
    else if (event.key === 'PageUp') { event.preventDefault(); move(-8); }
    else if (event.key === 'Home') { event.preventDefault(); const enabled = visibleEnabledIndices(); if (enabled.length) setActiveIndex(enabled[0]); }
    else if (event.key === 'End') { event.preventDefault(); const enabled = visibleEnabledIndices(); if (enabled.length) setActiveIndex(enabled.at(-1)); }
    else if (filterItems && event.key === 'ArrowRight') { event.preventDefault(); stepFilter(1, { focusFilter: false }); }
    else if (filterItems && event.key === 'ArrowLeft') { event.preventDefault(); stepFilter(-1, { focusFilter: false }); }
    else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      const active = items[activeIndex];
      if (active && !active.disabled) commit(active.value);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close({ restoreFocus: true });
    } else if (event.key === 'Tab') {
      if (filterItems && !event.shiftKey) {
        event.preventDefault();
        findFilterButton(currentFilter)?.focus?.();
      } else {
        close({ restoreFocus: false });
      }
    } else if (isChar) {
      event.preventDefault();
      handleTypeahead(event.key);
    }
  });

  trigger.addEventListener('focusout', (event) => {
    if (!openState) return;
    const next = event.relatedTarget;
    if (next && controller._contains(next)) return;
    close({ restoreFocus: false });
  });

  const controller = {
    open,
    close,
    isOpen: () => openState,
    value: () => currentValue,
    activeFilter: () => currentFilter,
    setFilter: (next) => applyFilter(next, { focusFilter: false }),
    setValue(next) {
      currentValue = String(next);
      syncTrigger();
      if (openState) {
        for (const node of optionNodesByIdx.values()) {
          node.setAttribute('aria-selected', node.dataset.artValue === currentValue ? 'true' : 'false');
        }
      }
    },
    setDisabled(flag) {
      trigger.disabled = Boolean(flag);
      if (trigger.disabled && openState) close({ restoreFocus: false });
    },
    destroy() {
      destroyed = true;
      if (typeaheadTimer !== null) { clearTimeout(typeaheadTimer); typeaheadTimer = null; }
      close({ restoreFocus: false });
    },
    trigger,
    list: () => listEl,
    _close: teardownList,
    _contains(node) {
      return Boolean((trigger && trigger.contains?.(node)) || (listEl && listEl.contains?.(node)));
    },
    _isListScroll(node) {
      return Boolean(listEl && (node === listEl || listEl.contains?.(node)));
    },
  };
  return controller;
}
