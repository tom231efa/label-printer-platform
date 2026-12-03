// Epson persistent device settings (half-cut depth 0x1011 & auto power-off 0x1009).
// Importing this module touches no DOM so pure helpers are directly testable under Node.
import { command, confirmBox, esc, info, noticeSource, setFormError } from './ui.js';
import { setIssues } from './issues.js';

export const HALF_CUT_DEPTH_MIN = 1;
export const HALF_CUT_DEPTH_MAX = 7;

// Auto power-off option labels; exact wire-to-minutes mapping is unverified on real devices.
export const POWER_OFF_OPTIONS = Object.freeze([
  { value: 0, label: '关闭' },
  { value: 1, label: '5 分钟' },
  { value: 2, label: '15 分钟' },
  { value: 3, label: '60 分钟' },
]);

const HALF_CUT_DEPTH_TIP = '范围 1–7，保存于设备';
const POWER_OFF_TIP = '空闲自动关机，保存于设备';

function safeGuideUrl(value) {
  try {
    const url = new URL(value);
    return ['http:', 'https:'].includes(url.protocol) && !url.username && !url.password ? url.href : '';
  } catch {
    return '';
  }
}

/** Device settings capabilities declared by the server model table (never hardcoded by model name). */
export function deviceSettingsSupport(model) {
  const ds = model?.device_settings;
  if (!ds || typeof ds !== 'object') return null;
  const half_cut_depth = ds.half_cut_depth === true;
  const power_off = ds.power_off === true;
  if (!half_cut_depth && !power_off) return null;
  return {
    half_cut_depth,
    power_off,
    half_cut_depth_guide: typeof ds.half_cut_depth_guide === 'string' ? safeGuideUrl(ds.half_cut_depth_guide) : '',
    half_cut_test_print: half_cut_depth && ds.half_cut_test_print === true,
  };
}

export function hasDeviceSettings(model) {
  return deviceSettingsSupport(model) !== null;
}

function parseStrictInt(value) {
  if (typeof value === 'number') return Number.isInteger(value) ? value : null;
  if (typeof value === 'string' && /^\d+$/.test(value.trim())) return Number(value.trim());
  return null;
}

/** Device wire value (0..=6) -> UI level (1..=7). */
export function halfCutDepthToUi(deviceValue) {
  const n = parseStrictInt(deviceValue);
  if (n === null || n < 0 || n > HALF_CUT_DEPTH_MAX - 1) return null;
  return n + 1;
}

/** UI level (1..=7) -> device wire value (0..=6). */
export function halfCutDepthToDevice(uiValue) {
  const n = parseStrictInt(uiValue);
  if (n === null || n < HALF_CUT_DEPTH_MIN || n > HALF_CUT_DEPTH_MAX) return null;
  return n - 1;
}

/** Device wire value (0..=3) -> official label. */
export function powerOffLabel(deviceValue) {
  const n = parseStrictInt(deviceValue);
  if (n === null) return null;
  return POWER_OFF_OPTIONS.find((item) => item.value === n)?.label ?? null;
}

/** Parses/validates an auto power-off wire value (0..=3). */
export function powerOffToDevice(value) {
  const n = parseStrictInt(value);
  if (n === null || n < 0 || n >= POWER_OFF_OPTIONS.length) return null;
  return n;
}

/** Builds a minimal PUT payload containing only supported fields whose value changed from `loaded`. */
export function buildSettingsPatch(loaded, draft, support) {
  const patch = {};
  if (!loaded || !draft || !support) return patch;
  if (support.half_cut_depth && draft.half_cut_depth !== undefined && draft.half_cut_depth !== null) {
    const device = halfCutDepthToDevice(draft.half_cut_depth);
    if (device !== null && device !== loaded.half_cut_depth) patch.half_cut_depth = device;
  }
  if (support.power_off && draft.power_off !== undefined && draft.power_off !== null) {
    const device = powerOffToDevice(draft.power_off);
    if (device !== null && device !== loaded.power_off) patch.power_off = device;
  }
  return patch;
}

export function needsPowerOffConfirmation(patch) {
  return !!patch && Object.hasOwn(patch, 'power_off');
}

/** True when the model is not verified on real hardware (`proof !== 'device'`). */
export function needsUnverifiedModelConfirmation(modelOrProof) {
  const proof = typeof modelOrProof === 'string' ? modelOrProof : modelOrProof?.proof;
  return proof !== 'device';
}

/** Builds the final PUT body, attaching `confirm_unverified_model` only when confirmed for an unverified model. */
export function buildWritePayload(patch, confirmUnverified = false) {
  if (!patch || !Object.keys(patch).length) return {};
  return confirmUnverified ? { ...patch, confirm_unverified_model: true } : { ...patch };
}

export function formatReadbackItem(item) {
  if (!item || typeof item !== 'object') return '';
  if (item.item === 'half_cut_depth') {
    const ui = halfCutDepthToUi(item.value);
    return ui === null ? `半切深度设定 ${item.value}` : `半切深度设定 ${ui}`;
  }
  if (item.item === 'power_off') {
    const label = powerOffLabel(item.value);
    return label ? `自动关机 ${label}` : `自动关机 ${item.value}`;
  }
  return `${item.item} ${item.value}`;
}

export function formatReadbackSummary(updated) {
  if (!Array.isArray(updated) || !updated.length) return '';
  return updated.map(formatReadbackItem).filter(Boolean).join('；');
}

export function deviceSettingsReadPath(printerId) {
  return `/api/printers/${encodeURIComponent(printerId)}/device-settings/read`;
}

export function halfCutTestPath(printerId) {
  return `/api/printers/${encodeURIComponent(printerId)}/half-cut-test`;
}

export function describeSettingsReadState(result) {
  if (result?.cached && result?.busy) {
    return { status: '设备忙碌，显示上次结果', readOnly: true };
  }
  if (result?.cached) {
    return { status: '已显示上次结果', readOnly: false };
  }
  return { status: '已读取当前设置', readOnly: false };
}

export function mountDeviceSettingsDialog({ api, toast, onUpdated }) {
  const dialog = document.createElement('dialog');
  dialog.id = 'device-settings-dialog';
  dialog.className = 'form-dialog';
  dialog.setAttribute('aria-labelledby', 'device-settings-title');
  const depthOptions = Array.from({ length: HALF_CUT_DEPTH_MAX - HALF_CUT_DEPTH_MIN + 1 }, (_, i) => {
    const level = HALF_CUT_DEPTH_MIN + i;
    return `<option value="${level}">${level}</option>`;
  }).join('');
  const powerOptions = POWER_OFF_OPTIONS.map((opt) => `<option value="${opt.value}">${esc(opt.label)}</option>`).join('');
  dialog.innerHTML = `<form>
    <div class="dialog-head">
      <h2 id="device-settings-title">设备设置 ${info('空闲时读写设备内设置')}</h2>
      ${command({ icon: 'close', tipText: '关闭', attrs: 'data-ds-close' })}
    </div>
    <div class="status-row"><p class="sub" data-ds-status role="status"></p><span data-ds-issues class="issue-host"></span></div>
    <div data-ds-hcd-group>
      <label for="ds-half-cut-depth">半切深度设定 ${info(HALF_CUT_DEPTH_TIP)}</label>
      <div class="device-row">
        <select id="ds-half-cut-depth">${depthOptions}</select>
        ${command({ icon: 'printer', text: '试印', tipText: '打印半切测试', attrs: 'data-ds-hcd-test hidden' })}
      </div>
      <span class="sub" data-ds-hcd-current></span>
    </div>
    <div data-ds-po-group>
      <label for="ds-power-off">自动关机 ${info(POWER_OFF_TIP)}</label>
      <select id="ds-power-off">${powerOptions}</select>
      <span class="sub" data-ds-po-current></span>
    </div>
    <p class="form-message" data-ds-error role="alert"></p>
    <div class="form-actions">
      ${command({ icon: 'sync', text: '同步', tipText: '读取设备设置', attrs: 'data-ds-refresh' })}
      <button type="submit" class="primary" data-ds-save>保存</button>
    </div>
  </form>`;
  document.body.append(dialog);

  const $ = (selector) => dialog.querySelector(selector);
  let current = null, modelInfo = null, loadedProof = null, support = null, loaded = null, busy = false, readOnlyBusy = false, epoch = 0;

  const path = () => `/api/printers/${encodeURIComponent(current.id)}/device-settings`;
  const readPath = () => deviceSettingsReadPath(current.id);
  const draft = () => ({
    half_cut_depth: support?.half_cut_depth ? Number($('#ds-half-cut-depth').value) : null,
    power_off: support?.power_off ? Number($('#ds-power-off').value) : null,
  });

  function renderCurrentLabels() {
    const hcd = $('[data-ds-hcd-current]'), po = $('[data-ds-po-current]');
    if (support?.half_cut_depth) {
      const ui = loaded ? halfCutDepthToUi(loaded.half_cut_depth) : null;
      const guide = support.half_cut_depth_guide
        ? ` · <a class="link" href="${esc(support.half_cut_depth_guide)}" target="_blank" rel="noopener noreferrer">官方使用指南</a>`
        : '';
      hcd.innerHTML = ui === null ? `当前设置：—${guide}` : `当前设置：${ui}${guide}`;
    }
    if (support?.power_off) {
      const label = loaded ? powerOffLabel(loaded.power_off) : null;
      po.textContent = label === null ? '当前设置：—' : `当前设置：${label}`;
    }
  }

  function updateControls() {
    const hasPatch = loaded && Object.keys(buildSettingsPatch(loaded, draft(), support)).length > 0;
    $('#ds-half-cut-depth').disabled = busy || readOnlyBusy || !loaded || !support?.half_cut_depth;
    $('#ds-power-off').disabled = busy || readOnlyBusy || !loaded || !support?.power_off;
    $('[data-ds-hcd-test]').disabled = busy || readOnlyBusy || !support?.half_cut_test_print;
    $('[data-ds-save]').disabled = busy || readOnlyBusy || !hasPatch;
    $('[data-ds-refresh]').disabled = busy;
  }

  function updateStatus(text = '') {
    $('[data-ds-status]').textContent = text ? `${current.name} · ${text}` : current.name;
    setIssues($('[data-ds-issues]'), []);
  }

  async function read() {
    if (!current || !support) return;
    const version = ++epoch;
    busy = true;
    readOnlyBusy = false;
    loaded = null;
    loadedProof = null;
    setFormError($('[data-ds-error]'), '');
    updateStatus('读取中…');
    renderCurrentLabels();
    updateControls();
    try {
      const result = await api(readPath(), 'POST');
      if (version !== epoch) return;
      loadedProof = typeof result?.proof === 'string' ? result.proof : null;
      const values = result?.settings || {};
      loaded = {
        half_cut_depth: typeof values.half_cut_depth === 'number' ? values.half_cut_depth : null,
        power_off: typeof values.power_off === 'number' ? values.power_off : null,
      };
      if (support.half_cut_depth) {
        const ui = halfCutDepthToUi(loaded.half_cut_depth);
        if (ui !== null) $('#ds-half-cut-depth').value = String(ui);
      }
      if (support.power_off && powerOffToDevice(loaded.power_off) !== null) {
        $('#ds-power-off').value = String(loaded.power_off);
      }
      const state = describeSettingsReadState(result);
      readOnlyBusy = state.readOnly;
      updateStatus(state.status);
      renderCurrentLabels();
      if (!result?.cached) await onUpdated?.();
    } catch (error) {
      if (version === epoch) {
        updateStatus();
        setFormError($('[data-ds-error]'), error, { deviceName: current?.name || '' });
      }
    } finally {
      if (version === epoch) {
        busy = false;
        updateControls();
      }
    }
  }

  async function save() {
    if (busy || !loaded || !support) return;
    const patch = buildSettingsPatch(loaded, draft(), support);
    if (!Object.keys(patch).length) return;
    const unverified = needsUnverifiedModelConfirmation(loadedProof ?? modelInfo);
    if (unverified) {
      const ok = await confirmBox({
        title: `保存设备设置（${current.name}）？`,
        message: '修改将写入设备',
        confirm: '确认保存',
      });
      if (!ok) return;
    }
    if (needsPowerOffConfirmation(patch)) {
      const label = powerOffLabel(patch.power_off) || String(patch.power_off);
      const ok = await confirmBox({
        title: `修改自动关机（${current.name}）？`,
        message: `自动关机将设为“${label}”`,
        confirm: '确认保存',
      });
      if (!ok) return;
    }
    const payload = buildWritePayload(patch, unverified);
    const version = ++epoch;
    busy = true;
    setFormError($('[data-ds-error]'), '');
    updateStatus('写入中…');
    updateControls();
    try {
      const result = await api(path(), 'PUT', payload);
      if (version !== epoch) return;
      const updated = Array.isArray(result?.updated) ? result.updated : [];
      for (const item of updated) {
        if (item.item === 'half_cut_depth' && typeof item.value === 'number') {
          loaded.half_cut_depth = item.value;
          const ui = halfCutDepthToUi(item.value);
          if (ui !== null) $('#ds-half-cut-depth').value = String(ui);
        }
        if (item.item === 'power_off' && typeof item.value === 'number') {
          loaded.power_off = item.value;
          if (powerOffToDevice(item.value) !== null) $('#ds-power-off').value = String(item.value);
        }
      }
      const summary = formatReadbackSummary(updated);
      updateStatus(`已保存：${summary || '完成'}`);
      renderCurrentLabels();
      toast(`${current.name}：设置已保存`, { tone: 'success', source: noticeSource('device-settings', current.id) });
      await onUpdated?.();
    } catch (error) {
      if (version === epoch) {
        updateStatus();
        setFormError($('[data-ds-error]'), error, { deviceName: current?.name || '' });
      }
    } finally {
      if (version === epoch) {
        busy = false;
        updateControls();
      }
    }
  }

  async function testPrintHalfCut() {
    if (busy || !current || !support?.half_cut_test_print) return;
    const patch = loaded ? buildSettingsPatch(loaded, draft(), support) : {};
    if (Object.hasOwn(patch, 'half_cut_depth')) {
      const ok = await confirmBox({
        title: '半切深度尚未保存',
        message: '试印将按设备当前深度打印',
        confirm: '继续试印',
      });
      if (!ok) return;
    }
    const version = ++epoch;
    busy = true;
    setFormError($('[data-ds-error]'), '');
    updateStatus('提交试印中…');
    updateControls();
    try {
      await api(halfCutTestPath(current.id), 'POST', {});
      if (version !== epoch) return;
      updateStatus('已提交半切试印');
      toast(`${current.name}：已加入半切试印任务`, { tone: 'success', source: noticeSource('half-cut-test', current.id) });
      await onUpdated?.();
    } catch (error) {
      if (version === epoch) {
        updateStatus();
        setFormError($('[data-ds-error]'), error, { deviceName: current?.name || '' });
      }
    } finally {
      if (version === epoch) {
        busy = false;
        updateControls();
      }
    }
  }

  $('form').onsubmit = (event) => { event.preventDefault(); void save(); };
  $('#ds-half-cut-depth').onchange = updateControls;
  $('#ds-power-off').onchange = updateControls;
  $('[data-ds-hcd-test]').onclick = () => { void testPrintHalfCut(); };
  $('[data-ds-refresh]').onclick = () => { void read(); };
  dialog.addEventListener('click', (event) => {
    if (event.target.closest('[data-ds-close]')) dialog.close();
  });
  dialog.addEventListener('close', () => {
    epoch++;
    busy = false;
    readOnlyBusy = false;
    current = null;
    modelInfo = null;
    loadedProof = null;
    support = null;
    loaded = null;
  });

  return {
    async open(printer, model) {
      const cap = deviceSettingsSupport(model);
      if (!cap) return;
      current = printer;
      modelInfo = model;
      support = cap;
      $('[data-ds-hcd-group]').hidden = !cap.half_cut_depth;
      $('[data-ds-hcd-test]').hidden = !cap.half_cut_test_print;
      $('[data-ds-po-group]').hidden = !cap.power_off;
      dialog.showModal();
      await read();
    },
  };
}
