import { isNative } from './app-common.js';
import { cutModeArt } from './cut-mode-art.js';
import { esc } from './editor-model.js';
import { renderEpsonPrePrintCutToggle } from './epson-precut-ui.js';
import { createIssueController } from './issues.js';
import { describeLook, lookFrom, supplies, supplyArt } from './supply-art.js';
import { AUTO_SUPPLY_VALUE, LOADED_SUPPLY_VALUE, buildSupplyCatalog, defaultWidthFilter, effectiveSupplyProfile, formatWidthMm, resolveSupplySelection, supplyMismatchStatus } from './supply-select.js';
import { bindFoldState, command, foldAttrs, info, mountArtSelect, showMenu, switchRow, tip } from './ui.js';
import { createAutoDismiss, NOTICE_AUTO_DISMISS_MS } from './notice-timer.js';
import { CUT_STYLE_HINTS, CUT_STYLE_LABELS, adaptPrintSettings, applyCutUiToSettings, coordinatePrintSettings, cutUiCapabilities, cutUiFromSettings } from './print-coordination.js';
import {
  activeQlMedia, displayBrotherValue, isBrotherExtraAdapter, isOptionalSettingKey,
  qlContinuousMarginRangeMm, readTdrjMediaFile, renderFbplControls,
  renderQl2CustomRecordControl, renderQl2MediaControl, renderQlMarginControl,
  renderQlMediaControl, renderTdrjControls, syncPaperSizeFromEditor,
} from './print-settings-brother.js';
import {
  CONFIGURATION_SOURCES, CUT_MODES, PRINT_MODES, base64Bytes, createAutoConfigTracker,
  createPrintConfiguration, defaultPrintSettings, documentContentHints, jobName,
  normalizePrintSettings, printContentHints,
} from './print-configuration.js';
import {
  CUT_LABELS, FIELD_LABELS, FLAG_TIPS, MODE_LABELS, jobCutStatus, printProfile,
  printSettingConflicts, printSettingsSummary, recommendationDifferences, validatePrintSettings,
} from './print-settings-rules.js';
import { formatMarginMmDisplay } from './printer-linkage.js';

export {
  CONFIGURATION_SOURCES, CUT_MODES, PRINT_MODES, base64Bytes, createAutoConfigTracker,
  createPrintConfiguration, defaultPrintSettings, documentContentHints, jobCutStatus, jobName,
  normalizePrintSettings, printContentHints, printProfile, printSettingConflicts,
  printSettingsSummary, recommendationDifferences, validatePrintSettings,
};

/** Reusable by the editor and the quick-print form. It never submits a print job. */
export function mountPrintSettings({ container, api, onChange = () => {}, getContentHints = () => ({ bitmap_images: 0 }), prefix = 'ps' }) {
  let printer = null, capabilities = null, settings = null, requestId = 0, fingerprint = '', loading = null, loadError = '', muted = false, applied = null, showAppliedNotice = false, undoError = '', cutSelect = null, supplySelect = null, supplySelection = null, supplyCatalog = null, attachedConfigBox = null, detachConfigBox = null;
  let lastContentHints = JSON.stringify(printContentHints(getContentHints()));
  const issueCtrl = createIssueController();
  const configDismiss = createAutoDismiss({
    durationMs: NOTICE_AUTO_DISMISS_MS,
    onDismiss: () => { showAppliedNotice = false; configDismiss.resetInteraction(); renderConfiguration(); },
  });
  const clearApplied = () => { applied = null; showAppliedNotice = false; configDismiss.clear(); configDismiss.resetInteraction(); };
  bindFoldState(container);
  const id = (name) => `${prefix}-${name}`, $ = (name) => container.querySelector(`#${id(name)}`);
  const matchTracker = createAutoConfigTracker();
  const canUndoMatch = () => {
    const snap = matchTracker.peekUndo(printer?.id);
    return Boolean(
      configuration.status().canUndo
      && snap
      && JSON.stringify(supplySelection) === JSON.stringify(snap.afterSupplySelection),
    );
  };
  const clearMatchUndo = () => {
    matchTracker.invalidate();
    clearApplied();
    configuration.invalidate({ clearUndo: true });
  };
  if (typeof addEventListener === 'function') {
    const dismissIfHidden = () => {
      if (!container.isConnected || container.hidden || container.closest?.('[hidden]')) {
        clearMatchUndo();
      }
    };
    addEventListener('hashchange', dismissIfHidden);
    addEventListener('pagehide', () => { clearMatchUndo(); });
  }
  const paneActions = (tipText) => `<span class="pane-head-actions">${command({ icon: 'undo', tipText: '撤销匹配', attrs: `data-print-command="undo-configuration" id="${id('undo')}"${canUndoMatch() ? '' : ' hidden'}` })}${command({ icon: 'tune', text: '匹配耗材', tipText, attrs: `data-print-command="suggest" id="${id('suggest')}"` })}</span>`;
  const option = (value, label, selected) => `<option value="${esc(value)}" ${value === selected ? 'selected' : ''}>${esc(label)}</option>`;
  const display = (value, key) => {
    if (value === null || value === undefined) return '自动';
    if (typeof value === 'boolean') return value ? '开' : '关';
    const extra = displayBrotherValue(value, key, capabilities);
    if (extra !== null) return extra;
    if (key === 'mode') return capabilities?.modes.find((mode) => mode.id === value)?.label || (value === 'default' ? '自动' : value);
    if (key === 'cut_mode') return CUT_LABELS[value] || value;
    if (key === 'expected_media_type') return capabilities?.fields.expected_media_type?.values?.find((item) => item.value === value)?.label || value;
    if ((key === 'die_cut_width_offset' || key === 'die_cut_length_offset') && Number.isSafeInteger(value)) return value > 0 ? `+${value}` : String(value);
    return String(value);
  };
  const configurationContext = () => JSON.stringify([printer?.id, printer?.endpoint, printer?.adapter, printer?.model, printer?.media_width_mm, capabilities?.default_settings, capabilities?.fields, capabilities?.recommendations, capabilities?.material_constraints]);
  const configuration = createPrintConfiguration({ api, getPrinter: () => printer, getSettings: () => settings, getContentHints, getContext: configurationContext, setSettings: (value) => { settings = value; render(); notify({ source: 'config' }); }, onUpdate: () => renderConfiguration() });
  function notify(meta = { source: 'user' }) { if (!muted && settings) onChange(structuredClone(settings), meta); }
  function activeSupply(catalog = supplyCatalog) {
    if (!catalog) return null;
    if (supplySelection) {
      const resolved = resolveSupplySelection(supplySelection, catalog);
      if (resolved) return resolved;
      if (supplySelection.id === LOADED_SUPPLY_VALUE && (supplySelection.expectedMediaType != null || Number.isFinite(supplySelection.widthMm))) {
        return {
          value: LOADED_SUPPLY_VALUE,
          label: supplySelection.label || '已选耗材',
          isAuto: false,
          isLoaded: false,
          expectedMediaType: supplySelection.expectedMediaType ?? null,
          widthMm: supplySelection.widthMm ?? null,
          widthCode: null,
          kind: 'tape',
          look: null,
          spec: null,
          disabled: false,
        };
      }
    }
    if (settings?.expected_media_type != null) {
      const loadedOpt = catalog.options.find((item) => item.isLoaded && item.expectedMediaType === settings.expected_media_type);
      if (loadedOpt) return loadedOpt;
      const byCode = catalog.options.find((item) => !item.disabled && !item.isAuto && item.expectedMediaType === settings.expected_media_type);
      if (byCode) return byCode;
    }
    return catalog.options[0] || null;
  }
  const mismatchStatus = () => supplyMismatchStatus(activeSupply(), capabilities, printer);
  function numeric(key, label, nullable = false) {
    const field = capabilities.fields[key]; if (!field?.supported) return '';
    const isMargin = key === 'margin_mm';
    const minAttr = isMargin ? (formatMarginMmDisplay(field.min, field) || field.min) : field.min;
    const maxAttr = isMargin ? (formatMarginMmDisplay(field.max, field) || field.max) : field.max;
    const rawVal = settings[key] ?? (nullable ? null : (Number.isFinite(field.default) ? field.default : null));
    const valAttr = rawVal === null ? '' : (isMargin ? formatMarginMmDisplay(rawVal, field) : rawVal);
    return `<label${tip(field.note || '')}>${label}<input data-print-setting="${esc(key)}" type="number" min="${esc(minAttr)}" max="${esc(maxAttr)}" step="${esc(Number.isFinite(field.step) && field.step > 0 ? field.step : 'any')}" value="${esc(valAttr)}" ${nullable ? 'placeholder="默认"' : ''}></label>`;
  }
  // An option the device or the loaded tape does not support is not shown at all; its value is switched off
  // by adaptPrintSettings here and by the server when it resolves the settings.
  function flag(key, label) { const field = capabilities.fields[key]; return field?.supported ? switchRow({ label, checked: Boolean(settings[key]), tip: FLAG_TIPS[key] || '', attrs: `data-print-setting="${key}"` }) : ''; }
  function selectSupply(nextValue) {
    if (!settings || !capabilities?.native) return;
    const catalog = supplyCatalog || buildSupplyCatalog({ catalogue: supplies(), capabilities, printer });
    const opt = catalog.options.find((item) => item.value === nextValue);
    if (!opt || opt.disabled) return;
    if (opt.isAuto) {
      supplySelection = null;
      settings.expected_media_type = null;
    } else {
      supplySelection = {
        id: opt.value,
        adapter: catalog.adapter,
        printerId: printer?.id || '',
        expectedMediaType: opt.expectedMediaType,
        widthMm: opt.widthMm,
        matchedId: opt.matchedId || null,
        label: opt.label,
      };
      settings.expected_media_type = opt.expectedMediaType;
    }
    const result = coordinatePrintSettings(settings, capabilities, 'expected_media_type');
    settings = result.settings;
    undoError = '';
    settings.acknowledge_media_recommendations = false;
    clearMatchUndo();
    render();
    $('supply')?.focus?.();
    notify({ source: 'user', key: 'supply' });
  }
  function applyCutChange({ style, endCut }) {
    if (!settings || !capabilities?.native) return;
    const prevUi = cutUiFromSettings(settings, capabilities);
    const result = applyCutUiToSettings(settings, capabilities, {
      style: style ?? prevUi.style,
      endCut: endCut ?? prevUi.endCut,
      everyN: settings.cut_every_n,
    });
    settings = result.settings;
    undoError = '';
    settings.acknowledge_media_recommendations = false;
    clearMatchUndo();
    render();
    (style !== undefined ? $('cut-style') : container.querySelector('[data-cut-ui="end_cut"]'))?.focus?.();
    notify({ source: 'user', key: style !== undefined ? 'cut_mode' : 'end_cut' });
  }
  function syncIssues() {
    if (!$('issues')) return;
    if (!capabilities) {
      issueCtrl.set(loadError ? [{ text: loadError, severity: 'error' }] : []);
      return;
    }
    if (!capabilities.native) {
      issueCtrl.set((capabilities.warnings || []).map((text) => ({ text, severity: 'warn' })));
      return;
    }
    const items = [];
    for (const warning of [...(capabilities.warnings || []), ...(capabilities.loaded_media?.warnings || [])]) {
      items.push({ text: warning, severity: 'warn' });
    }
    const mismatch = mismatchStatus();
    if (mismatch.blockingError) {
      items.push({ text: mismatch.blockingError, severity: 'error', actions: [{ label: '改为自动', run: () => selectSupply(AUTO_SUPPLY_VALUE) }] });
    } else if (mismatch.colourWarning) {
      items.push({ text: mismatch.colourWarning, severity: 'warn' });
    }
    const differences = recommendationDifferences(settings, capabilities);
    const needsAck = Boolean(differences.length && capabilities.recommendations?.requires_ack_if_overridden);
    if (differences.length && needsAck) {
      items.push({
        text: `与耗材不符：${differences.map((item) => `${item.label}需 ${display(item.recommended, item.key)}`).join('；')}`,
        severity: !settings.acknowledge_media_recommendations ? 'error' : 'warn',
        actions: [{ label: '按耗材匹配', run: () => autoConfigure('device') }],
        confirm: {
          label: '确认按当前设置打印',
          checked: Boolean(settings.acknowledge_media_recommendations),
          onChange: (checked) => {
            settings.acknowledge_media_recommendations = checked;
            clearMatchUndo();
            refreshFeedback();
            notify({ source: 'user', key: 'acknowledge_media_recommendations' });
          },
        },
      });
    }
    try { validatePrintSettings(settings, capabilities, { requireAcknowledgement: !needsAck }); }
    catch (error) {
      const text = mismatch.blockingError
        ? error.message.replace('所选耗材与装载不符，请改自动', '').trim()
        : error.message;
      if (text) items.push({ text, severity: 'error', actions: [{ label: '自动修正', run: () => autoConfigure('current') }] });
    }
    const state = configuration.status(), textOf = (value) => typeof value === 'string' ? value : JSON.stringify(value);
    if (state.error) items.push({ text: state.error, severity: 'error' });
    if (undoError) items.push({ text: undoError, severity: 'error' });
    // An automatic configuration only reports what stopped it; its notes and adjustments stay silent.
    if (state.proposal && !state.proposal.apply_allowed) {
      const reasons = (state.proposal.unresolved || []).map(textOf);
      for (const text of reasons.length ? reasons : ['无法生成可用设置']) items.push({ text, severity: 'error' });
    }
    issueCtrl.set(items);
  }
  function render() {
    cutSelect?.destroy();
    cutSelect = null;
    supplySelect?.destroy();
    supplySelect = null;
    if (!printer || !isNative(printer)) { supplyCatalog = null; issueCtrl.set([]); container.hidden = true; container.replaceChildren(); return; }
    container.hidden = false;
    if (!capabilities) {
      supplyCatalog = null;
      container.innerHTML = `<div class="pane-head"><h3>打印设置 <span id="${id('issues')}" class="issue-host"></span></h3>${command({ icon: 'sync', text: '重新加载', attrs: 'data-print-command="reload"' })}</div>${loadError ? '' : '<p class="sub">加载中…</p>'}`;
      issueCtrl.attach($('issues')); syncIssues(); return;
    }
    if (!capabilities.native) {
      supplyCatalog = null;
      container.innerHTML = `<div class="pane-head"><h3>打印设置 <span id="${id('issues')}" class="issue-host"></span></h3></div><p class="sub">该设备无可调设置</p>`;
      issueCtrl.attach($('issues')); syncIssues(); return;
    }
    settings ||= { ...structuredClone(capabilities.default_settings), expected_media_type: null };
    const isQl = capabilities.adapter === 'brother_ql', isQl2 = capabilities.adapter === 'brother_ql2', isQlLike = isQl || isQl2, isFbpl = capabilities.adapter === 'brother_fbpl', isTdrj = capabilities.adapter === 'brother_tdrj';
    const maintNote = [
      capabilities.device_maintenance ? `${capabilities.device_maintenance.title}：${capabilities.device_maintenance.instructions}` : '',
      capabilities.persistent_settings_note || '',
    ].filter(Boolean).join('\n');
    if (isFbpl || isTdrj) {
      supplyCatalog = null;
      const body = isFbpl
        ? renderFbplControls({ capabilities, settings, prefix, foldAttrs, option, flag, numeric })
        : renderTdrjControls({ capabilities, settings, id, prefix, foldAttrs, option, flag, numeric, formatMargin: formatMarginMmDisplay });
      container.innerHTML = `<div class="pane-head"><h3>打印设置${maintNote ? ` ${info(maintNote)}` : ''} <span id="${id('issues')}" class="issue-host"></span></h3>${paneActions('匹配当前设备设置，可撤销')}</div>
        ${body}
        <div id="${id('configuration-result')}" hidden></div>`;
      issueCtrl.attach($('issues'));
      refreshFeedback(); renderConfiguration();
      return;
    }
    supplyCatalog = isQlLike ? null : buildSupplyCatalog({ catalogue: supplies(), capabilities, printer });
    const selectedSupply = activeSupply(supplyCatalog);
    const mediaValues = capabilities.fields.expected_media_type?.values || [];
    const supplyOptions = supplyCatalog ? supplyCatalog.options.slice() : [];
    let selectedSupplyValue = selectedSupply?.value ?? AUTO_SUPPLY_VALUE;
    if (!isQlLike && settings.expected_media_type !== null && !mediaValues.some((item) => item.value === settings.expected_media_type)) {
      selectedSupplyValue = `code:${settings.expected_media_type}`;
      supplyOptions.unshift({
        value: selectedSupplyValue,
        label: `代码 ${settings.expected_media_type}（不支持）`,
        art: supplyArt({ kind: 'tape', widthMm: supplyCatalog?.loadedWidthMm || 12, tape: null, text: null }, { width: 60 }),
        pinned: true,
      });
    }
    const hasSupplyControl = Boolean(!isQlLike && supplyOptions.length && (mediaValues.length || supplyCatalog?.hasCatalogue));
    const qlMediaControl = isQl ? renderQlMediaControl({ capabilities, settings, id }) : isQl2 ? renderQl2MediaControl({ capabilities, settings, id }) : '';
    const currentMode = settings.mode, modeOptions = [option('default', '自动', currentMode), ...capabilities.modes.filter((mode) => capabilities.fields.mode?.values?.includes(mode.id)).map((mode) => option(mode.id, mode.label, currentMode))];
    if (!['default', ...(capabilities.fields.mode?.values || [])].includes(currentMode)) modeOptions.unshift(option(currentMode, `${MODE_LABELS[currentMode] || currentMode}（不支持）`, currentMode));
    const showCutControls = capabilities.fields.cut_mode?.supported !== false;
    const cutUi = cutUiFromSettings(settings, capabilities);
    const cutCaps = cutUiCapabilities(capabilities, settings);
    const endSupport = cutCaps.endCutFor(cutUi.style);
    const cutOptions = cutCaps.styles.map((style) => ({
      value: style,
      label: CUT_STYLE_LABELS[style],
      hint: CUT_STYLE_HINTS[style],
      art: cutModeArt(style),
    }));
    if (!cutCaps.styles.includes(cutUi.style)) {
      cutOptions.unshift({
        value: cutUi.style,
        label: `${CUT_STYLE_LABELS[cutUi.style] || cutUi.style}（当前耗材不支持）`,
        hint: '',
        art: cutModeArt(cutUi.style),
      });
    }
    const loaded = capabilities.loaded_media, mediaName = loaded?.display_name || loaded?.media_name || loaded?.media_type_name || '';
    const look = lookFrom(loaded?.appearance);
    const activeLook = (selectedSupply && !selectedSupply.isAuto && selectedSupply.look) ? selectedSupply.look : look;
    const supplySummary = isQlLike
      ? [mediaName, Number.isFinite(loaded?.remaining_percent) ? `余量 ${Number(loaded.remaining_percent.toFixed(1))}%` : ''].filter(Boolean).join(' · ')
      : (selectedSupply && !selectedSupply.isAuto)
        ? (selectedSupply.look ? describeLook(selectedSupply.look) : [formatWidthMm(selectedSupply.widthMm), selectedSupply.label].filter(Boolean).join(' · '))
        : (look ? describeLook(look) : mediaName);
    const densityInput = numeric('density', FIELD_LABELS.density, true);
    const marginInput = isQlLike
      ? renderQlMarginControl({ capabilities, settings, media: activeQlMedia(capabilities, settings), formatMargin: formatMarginMmDisplay })
      : numeric('margin_mm', '设备边距 mm', true);
    const customRecordInput = isQl2 ? renderQl2CustomRecordControl({ capabilities, settings }) : '';
    const moreGridInputs = `${marginInput}${customRecordInput}`;
    const extraFlags = ['half_cut_error_detection', 'drop_stop'].map((key) => flag(key, FIELD_LABELS[key])).filter(Boolean).join('');
    const dieCutFields = capabilities.adapter === 'epson_labelworks'
      ? [['die_cut_width_offset', capabilities.fields.die_cut_width_offset], ['die_cut_length_offset', capabilities.fields.die_cut_length_offset]].filter(([, f]) => f?.supported)
      : [];
    const dieCutControlsHtml = dieCutFields.length
      ? `<div data-epson-die-cut-alignment><h4>${esc(dieCutFields[0][1].group || '模切标签对齐')}</h4><div class="pane-grid">${dieCutFields.map(([k, f]) => numeric(k, esc(f.label || FIELD_LABELS[k]))).join('')}</div></div>`
      : '';
    const endCutToggle = showCutControls && endSupport.canToggle
      ? switchRow({ labelHtml: `<span class="cut-end-art" aria-hidden="true">${cutModeArt(cutUi.endCut ? 'end_cut' : 'end_keep')}</span><span>结束后切断</span>`, checked: Boolean(cutUi.endCut), tip: '末张打完后全切；关闭则不切断', className: 'cut-end-toggle', attrs: 'data-cut-ui="end_cut"' })
      : '';
    const prePrintCutToggle = showCutControls ? renderEpsonPrePrintCutToggle(capabilities, settings) : '';
    const cutControlsHtml = showCutControls ? `<div class="cut-controls">
        <div class="cut-style-row">
          <div class="cut-style-field">
            <label class="art-select-label" id="${id('cut-style-label')}" for="${id('cut-style')}"${tip('按实际输出张数计算')}>切割方式</label>
            <div id="${id('cut-style-host')}"></div>
          </div>
          <span id="${id('interval')}" class="cut-interval-field" ${cutUi.style === 'interval' ? '' : 'hidden'}>${numeric('cut_every_n', '每 N 张')}</span>
        </div>
        ${endCutToggle}
        ${prePrintCutToggle}
      </div>` : '';
    container.innerHTML = `<div class="pane-head"><h3>打印设置${maintNote ? ` ${info(maintNote)}` : ''} <span id="${id('issues')}" class="issue-host"></span></h3>${paneActions('匹配当前耗材设置，可撤销')}</div>
      ${supplySummary || activeLook ? `<p class="sub supply-cell">${activeLook ? supplyArt(activeLook, { width: 60 }) : ''}${esc(supplySummary)}</p>` : ''}
      ${qlMediaControl}
      ${hasSupplyControl ? `<div class="supply-select-field"><div class="supply-label-row"><label class="art-select-label" id="${id('supply-label')}" for="${id('supply')}">耗材</label><span id="${id('media-info')}"></span></div><div id="${id('supply-host')}"></div></div>` : ''}
      <div class="pane-grid">
        <label>速度与品质 <span id="${id('mode-info')}"></span><select data-print-setting="mode">${modeOptions.join('')}</select></label>
        ${densityInput}
      </div>
      ${cutControlsHtml}
      ${extraFlags ? `<div class="pane-checks">${extraFlags}</div>` : ''}
      ${dieCutControlsHtml}
      <details class="more" ${foldAttrs(`${prefix}:more`)}><summary>${marginInput ? '边距与顺序' : '更多设置'}</summary>${moreGridInputs ? `<div class="pane-grid">${moreGridInputs}</div>` : ''}<div class="pane-checks">${flag('mirror', '镜像打印')}${flag('reverse_order', '逆序打印')}${flag('collate', '整套重复')}</div></details>
      <div id="${id('configuration-result')}" hidden></div>`;
    if ($('supply-host')) {
      supplySelect = mountArtSelect({
        host: $('supply-host'),
        id: id('supply'),
        labelId: id('supply-label'),
        className: 'supply-select',
        options: supplyOptions,
        value: selectedSupplyValue,
        filters: supplyCatalog.filters,
        defaultFilter: defaultWidthFilter(supplyCatalog, selectedSupply),
        filterLabel: '按宽度筛选',
        onChange: selectSupply,
      });
    }
    if ($('cut-style-host')) {
      cutSelect = mountArtSelect({
        host: $('cut-style-host'),
        id: id('cut-style'),
        labelId: id('cut-style-label'),
        options: cutOptions,
        value: cutUi.style,
        onChange: (nextStyle) => applyCutChange({ style: nextStyle }),
      });
    }
    issueCtrl.attach($('issues'));
    refreshFeedback(); renderConfiguration();
  }
  function renderConfiguration({ restartTimer = false } = {}) {
    const box = $('configuration-result');
    const state = configuration.status();
    const canUndo = canUndoMatch();
    if ($('suggest')) { $('suggest').classList.toggle('spinning', state.busy); $('suggest').disabled = state.busy; }
    if ($('undo')) { $('undo').hidden = !canUndo; $('undo').disabled = state.busy; }
    if (box) {
      if (attachedConfigBox !== box) { detachConfigBox?.(); attachedConfigBox = box; detachConfigBox = configDismiss.attach(box); }
      const showSuccess = Boolean(applied && canUndo && showAppliedNotice);
      const result = state.proposal || (showSuccess ? applied.proposal : null), parts = [];
      if (showSuccess) parts.push(`<div class="message success"><span>已匹配 ${applied.proposal.changes.length} 项设置</span><button type="button" class="link" data-print-command="undo-configuration">撤销</button></div>`);
      if (result && (state.proposal || showSuccess) && result.changes.length) {
        parts.push(`<ul class="ps-changes">${result.changes.map((item) => `<li${tip(item.reason || '')}><strong>${esc(FIELD_LABELS[item.field] || item.field)}</strong> ${esc(display(item.from, item.field))} → ${esc(display(item.to, item.field))}</li>`).join('')}</ul>`);
      }
      const wasHidden = box.hidden;
      box.hidden = !parts.length; box.innerHTML = parts.join('');
      if (showSuccess) {
        if (restartTimer) {
          if (wasHidden) configDismiss.resetInteraction();
          configDismiss.start(NOTICE_AUTO_DISMISS_MS);
        }
      } else {
        configDismiss.clear(); configDismiss.resetInteraction();
      }
    }
    syncIssues();
  }
  function refreshFeedback() {
    if (!capabilities?.native || !$('issues')) return;
    if ($('mode-info')) {
      let modeNote;
      try { const profile = effectiveSupplyProfile(printProfile(capabilities, settings), activeSupply()); modeNote = `${profile.feed_dpi} × ${profile.head_dpi} dpi（走纸 / 打印头）\n${(profile.limitations || []).join('\n')}`; }
      catch (error) { modeNote = error.message; }
      $('mode-info').innerHTML = info(modeNote);
    }
    if ($('media-info')) {
      const material = capabilities.fields.expected_media_type?.values?.find((item) => item.value === settings.expected_media_type);
      const limits = (material?.limitations || []).filter(Boolean);
      $('media-info').innerHTML = limits.length ? info(limits.join('\n')) : '';
    }
    if ($('interval')) $('interval').hidden = cutUiFromSettings(settings, capabilities).style !== 'interval';
    const intervalInput = container.querySelector('[data-print-setting="cut_every_n"]'); if (intervalInput && document.activeElement !== intervalInput) intervalInput.value = settings.cut_every_n ?? '';
    syncIssues();
  }
  /** Asks the server for a configuration from `source` and applies it when it is usable. Returns changed field labels, `[]` when no change, or `null` when stale/rejected. */
  async function autoConfigure(source) {
    if (!capabilities?.native) return null;
    const requestPrinterId = printer?.id || '';
    const requestContext = configurationContext();
    const token = matchTracker.begin(requestPrinterId, requestContext);
    const prevSupplySelection = supplySelection ? structuredClone(supplySelection) : null;
    const beforeSettings = settings ? structuredClone(settings) : null;
    const willClearSupply = source === 'device' && Boolean(prevSupplySelection);
    configuration.setSource(source); clearApplied(); undoError = '';
    const proposal = await configuration.generate();
    if (!matchTracker.isCurrent(token, printer?.id, configurationContext())) {
      return null;
    }
    if (!proposal?.apply_allowed) { renderConfiguration(); return null; }
    const extraSupplyChange = willClearSupply && !proposal.changes.some((item) => item.field === 'expected_media_type')
      ? [{ field: 'expected_media_type', from: prevSupplySelection.label || prevSupplySelection.expectedMediaType, to: null, reason: '按当前装载耗材匹配' }]
      : [];
    const displayChanges = [...proposal.changes, ...extraSupplyChange];
    let normalizedProposed = null;
    try { normalizedProposed = normalizePrintSettings(proposal.proposed_settings); } catch { /* handled by apply */ }
    const settingsChanged = Boolean(
      normalizedProposed && beforeSettings
      && JSON.stringify(normalizedProposed) !== JSON.stringify(beforeSettings),
    );
    const hasEffectiveChange = displayChanges.length > 0 && (willClearSupply || settingsChanged);
    if (!hasEffectiveChange) {
      configuration.invalidate({ clearUndo: false });
      matchTracker.commit(token, {
        printerId: requestPrinterId,
        contextKey: requestContext,
        hasChanges: false,
      });
      renderConfiguration();
      return [];
    }
    const nextSupplySelection = willClearSupply ? null : prevSupplySelection;
    const nextUndo = {
      printerId: requestPrinterId,
      beforeSupplySelection: prevSupplySelection,
      afterSupplySelection: nextSupplySelection ? structuredClone(nextSupplySelection) : null,
    };
    const committed = matchTracker.commit(token, {
      printerId: requestPrinterId,
      contextKey: requestContext,
      hasChanges: true,
      snapshot: nextUndo,
    });
    if (committed.stale) return null;
    if (willClearSupply) supplySelection = null;
    try {
      configuration.apply();
    } catch {
      supplySelection = prevSupplySelection;
      matchTracker.invalidate();
      return null;
    }
    applied = { proposal: { ...proposal, changes: displayChanges } };
    showAppliedNotice = true;
    renderConfiguration({ restartTimer: true });
    return displayChanges.map((item) => FIELD_LABELS[item.field] || item.field);
  }
  /** Fixes settings that conflict with the loaded tape. Does nothing while the settings are valid. */
  async function repair() {
    if (loading) { try { await loading; } catch { return []; } }
    if (!capabilities?.native || !settings) return [];
    if (mismatchStatus().blockingError) return [];
    try { validatePrintSettings(settings, capabilities); return []; } catch { return autoConfigure('current'); }
  }
  function applyControlEvent(event, dedupe = false) {
    const cutUiControl = event.target.closest?.('[data-cut-ui="end_cut"]');
    if (cutUiControl && settings) {
      if (dedupe && cutUiFromSettings(settings, capabilities).endCut === cutUiControl.checked) return;
      applyCutChange({ endCut: cutUiControl.checked });
      return;
    }
    const control = event.target.closest?.('[data-print-setting]'); if (!control || !settings) return;
    const key = control.dataset.printSetting;
    const parsed = control.type === 'checkbox' ? control.checked : control.type === 'number' ? (control.value === '' ? null : Number(control.value)) : control.value;
    if ((key === 'custom_record' && parsed === '') || ((key === 'die_cut_width_offset' || key === 'die_cut_length_offset') && parsed === null)) {
      if (dedupe && !Object.hasOwn(settings, key)) return;
      delete settings[key];
    } else {
      if (dedupe && Object.is(settings[key], parsed)) return;
      settings[key] = parsed;
    }
    // Options that exclude each other follow this change instead of producing an error to fix by hand.
    const result = coordinatePrintSettings(settings, capabilities, key);
    settings = result.settings; undoError = '';
    if (key !== 'acknowledge_media_recommendations') settings.acknowledge_media_recommendations = false;
    clearMatchUndo();
    const needsRerender = result.adjusted.length > 0 || ['media_code', 'media_sense', 'post_print', 'rfid_media', 'cut_mode', 'peeler'].includes(key);
    if (needsRerender) { render(); container.querySelector(`[data-print-setting="${key}"]`)?.focus(); }
    else refreshFeedback();
    notify({ source: 'user', key });
  }
  container.addEventListener('input', (event) => applyControlEvent(event, false));
  container.addEventListener('change', async (event) => {
    const fileInput = event.target.closest?.('[data-tdrj-media-file]');
    if (fileInput) {
      if (!settings || !fileInput.files?.[0]) return;
      try {
        settings.media_block_base64 = await readTdrjMediaFile(fileInput.files[0]);
        settings.media_code = 'raw'; undoError = ''; clearMatchUndo();
        render(); notify({ source: 'user', key: 'media_block_base64' });
      } catch (error) { undoError = error.message; syncIssues(); }
      return;
    }
    applyControlEvent(event, true);
  });
  container.addEventListener('click', (event) => {
    const button = event.target.closest('[data-print-command]'); if (!button || button.disabled) return;
    const command = button.dataset.printCommand;
    // Only the sources this model has rules for are offered.
    const offered = (source) => !Array.isArray(capabilities?.configuration_sources) || capabilities.configuration_sources.includes(source);
    if (command === 'suggest') showMenu(button, [
      { label: '按耗材匹配', hint: '匹配当前耗材与内容', run: () => autoConfigure('device') },
      ...(offered('driver_default') ? [{ label: '默认设置', hint: '机型出厂默认设置', run: () => autoConfigure('driver_default') }] : []),
      { label: '上次成功的设置', hint: capabilities?.last_used_settings ? (Number.isSafeInteger(capabilities.last_used_at) ? new Date(capabilities.last_used_at * 1000).toLocaleString('zh-CN', { hour12: false }) : '') : '无成功打印记录', disabled: !capabilities?.last_used_settings, run: () => autoConfigure('last_used') },
      { label: '仅修正冲突', hint: '保留当前其他设置', run: () => autoConfigure('current') },
    ]);
    if (command === 'undo-configuration') {
      if (!canUndoMatch()) {
        clearMatchUndo();
        undoError = '设置已变更，无法撤销';
        syncIssues();
        return;
      }
      const prevSupply = supplySelection;
      const prevUndo = matchTracker.takeUndo(printer?.id);
      if (!prevUndo) {
        clearMatchUndo();
        undoError = '设置已变更，无法撤销';
        syncIssues();
        return;
      }
      try {
        undoError = '';
        supplySelection = prevUndo.beforeSupplySelection ? structuredClone(prevUndo.beforeSupplySelection) : null;
        clearApplied();
        configuration.undo();
        renderConfiguration();
      } catch (error) { supplySelection = prevSupply; undoError = error.message; syncIssues(); }
    }
    if (command === 'reload') setPrinter(printer, true).catch(() => {});
  });
  async function setPrinter(value, force = false) {
    const oldPrinter = printer;
    printer = value;
    if (!value || !isNative(value)) { clearMatchUndo(); undoError = ''; requestId++; capabilities = null; supplyCatalog = null; supplySelection = null; fingerprint = ''; loading = null; render(); return null; }
    if (oldPrinter && oldPrinter.adapter !== value.adapter) {
      supplySelection = null;
      if (settings) settings.expected_media_type = null;
    }
    const next = JSON.stringify([value.id, value.endpoint, value.adapter, value.model, value.media_width_mm, value.last_seen, value.capabilities]);
    if (!force && next === fingerprint && (capabilities || loading)) return loading || capabilities;
    const contextBefore = configurationContext(), switched = !oldPrinter || oldPrinter.id !== value.id || oldPrinter.endpoint !== value.endpoint || oldPrinter.adapter !== value.adapter || oldPrinter.model !== value.model || oldPrinter.media_width_mm !== value.media_width_mm;
    const version = ++requestId; fingerprint = next; loadError = ''; undoError = '';
    if (switched) { clearMatchUndo(); capabilities = null; supplyCatalog = null; if (settings) settings.acknowledge_media_recommendations = false; render(); }
    loading = api(`/api/printers/${encodeURIComponent(value.id)}/print-capabilities`).then((result) => {
      if (version !== requestId) return null;
      capabilities = result;
      if (!settings) settings = { ...structuredClone(result.default_settings), expected_media_type: null };
      if ((supplySelection?.adapter && supplySelection.adapter !== result.adapter) || (oldPrinter?.adapter && oldPrinter.adapter !== result.adapter)) {
        supplySelection = null;
        settings.expected_media_type = null;
      } else if (supplySelection && supplySelection.printerId && supplySelection.printerId !== value.id) {
        if (supplySelection.id === LOADED_SUPPLY_VALUE) {
          if (supplySelection.matchedId) supplySelection = { ...supplySelection, id: supplySelection.matchedId, printerId: value.id };
          else { supplySelection = null; settings.expected_media_type = null; }
        } else {
          supplySelection = { ...supplySelection, printerId: value.id };
        }
      }
      const nextCatalog = result.native && !isBrotherExtraAdapter(result.adapter) ? buildSupplyCatalog({ catalogue: supplies(), capabilities: result, printer: value }) : null;
      if (supplySelection && nextCatalog) {
        const hit = resolveSupplySelection(supplySelection, nextCatalog);
        if (oldPrinter && oldPrinter.id !== value.id && (!hit || hit.disabled)) {
          supplySelection = null;
          settings.expected_media_type = null;
        }
      }
      supplyCatalog = nextCatalog;
      const changed = switched || configurationContext() !== contextBefore;
      if (changed) {
        // Settings chosen for another device or tape: keep what this one can take, drop the rest.
        const adapted = adaptPrintSettings(settings, result);
        settings = adapted.settings;
        settings.acknowledge_media_recommendations = false; clearMatchUndo();
      }
      if (changed || !$('issues')) { render(); if (changed) notify({ source: 'printer' }); }
      else { refreshFeedback(); renderConfiguration(); }
      return result;
    }).catch((error) => { if (version === requestId) { loadError = error.message; capabilities = null; supplyCatalog = null; clearMatchUndo(); render(); } throw error; }).finally(() => { if (version === requestId) loading = null; });
    return loading;
  }
  return {
    setPrinter, repair, autoConfigure,
    async ready() { if (loading) await loading; if (!capabilities?.native) throw new Error(loadError || '尚未获取设备状态，请先同步'); return capabilities; },
    value() {
      const blocking = mismatchStatus().blockingError;
      if (blocking) throw new Error(blocking);
      return validatePrintSettings(settings || {}, capabilities);
    },
    rawValue() {
      if (!settings) return null;
      return supplySelection
        ? { ...structuredClone(settings), supply_selection: structuredClone(supplySelection) }
        : structuredClone(settings);
    },
    profile() { return effectiveSupplyProfile(printProfile(capabilities, settings || {}), activeSupply()); },
    selectedSupply: () => activeSupply(),
    capability: () => capabilities,
    contentChanged() { const next = JSON.stringify(printContentHints(getContentHints())); if (next !== lastContentHints) { lastContentHints = next; clearMatchUndo(); } },
    restore(value) {
      if (!value) return;
      clearMatchUndo();
      const cloned = structuredClone(value);
      const restoredSupply = cloned.supply_selection && typeof cloned.supply_selection === 'object' ? cloned.supply_selection : null;
      delete cloned.supply_selection;
      const allowed = defaultPrintSettings();
      for (const key of Object.keys(cloned)) if (Object.hasOwn(allowed, key) || isOptionalSettingKey(key)) allowed[key] = cloned[key];
      allowed.acknowledge_media_recommendations = false;
      settings = allowed;
      supplySelection = restoredSupply;
      if (capabilities?.native) {
        if (supplySelection?.adapter && supplySelection.adapter !== capabilities.adapter) {
          supplySelection = null;
          settings.expected_media_type = null;
        }
        settings = adaptPrintSettings(settings, capabilities).settings;
        const cat = isBrotherExtraAdapter(capabilities.adapter) ? null : buildSupplyCatalog({ catalogue: supplies(), capabilities, printer });
        if (supplySelection && cat) {
          const hit = resolveSupplySelection(supplySelection, cat);
          if (!hit || hit.disabled) {
            supplySelection = null;
            settings.expected_media_type = null;
          } else if (hit.expectedMediaType !== null) {
            settings.expected_media_type = hit.expectedMediaType;
          }
        }
      }
      render();
    },
    syncSizeFromDocument(doc, profile) {
      if (!syncPaperSizeFromEditor(settings, capabilities, doc, profile)) return;
      clearMatchUndo();
      const wEl = container.querySelector('[data-print-setting="label_width_mm"]'), lEl = container.querySelector('[data-print-setting="label_length_mm"]');
      if (wEl && document.activeElement !== wEl && Number.isFinite(settings.label_width_mm)) wEl.value = String(settings.label_width_mm);
      if (lEl && document.activeElement !== lEl && Number.isFinite(settings.label_length_mm)) lEl.value = String(settings.label_length_mm);
      refreshFeedback();
    },
    setMirror(mirror) { if (settings && settings.mirror !== mirror) { settings.mirror = !!mirror; settings.acknowledge_media_recommendations = false; clearMatchUndo(); render(); } },
    setMarginMm(mm) {
      if (!settings) return;
      const next = mm === null || mm === undefined ? null : Number(mm);
      if (next !== null && !Number.isFinite(next)) return;
      const rawField = capabilities?.fields?.margin_mm;
      const field = ['brother_ql', 'brother_ql2'].includes(capabilities?.adapter)
        ? (qlContinuousMarginRangeMm(capabilities) || rawField)
        : rawField;
      const shown = next === null ? '' : formatMarginMmDisplay(next, field);
      const changed = (settings.margin_mm === null) !== (next === null) || (next !== null && Math.abs(settings.margin_mm - next) > 1e-4);
      const input = container.querySelector('[data-print-setting="margin_mm"]');
      if (changed) {
        settings.margin_mm = next; settings.acknowledge_media_recommendations = false; clearMatchUndo();
      }
      if (input && document.activeElement !== input && input.value !== shown) input.value = shown;
      if (changed) refreshFeedback();
    },
    setMuted(value) { muted = !!value; },
  };
}
