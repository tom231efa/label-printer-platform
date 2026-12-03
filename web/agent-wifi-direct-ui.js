// Wi-Fi Direct modal dialogs and API actions for the Agents section.
// Passwords are never echoed, persisted to browser storage, logged, or kept in DOM after submit.
import { agentModelsForTransport } from './agent-helpers.js';
import {
  MAX_WIFI_PASSPHRASE_LEN,
  MIN_WIFI_PASSPHRASE_LEN,
  buildDisconnectPayload,
  buildScanPayload,
  buildSetCredentialPayload,
  clearCredentialPath,
  clearPasswordConfirmCopy,
  validateWifiPassphrase,
} from './agent-wifi-direct.js';
import { command, confirmBox, esc, noticeSource, setFormError } from './ui.js';

function wifiModelOptionsHtml(wifiModels, selectedKey = '', includePlaceholder = false) {
  const makers = [...new Set(wifiModels.map((m) => m.manufacturer).filter(Boolean))];
  const option = (m) => {
    const val = `${m.adapter}/${m.model}`;
    return `<option value="${esc(val)}"${val === selectedKey ? ' selected' : ''}>${esc(m.manufacturer)} ${esc(m.model)}</option>`;
  };
  const head = includePlaceholder ? `<option value=""${selectedKey ? '' : ' selected'}>选择机型</option>` : '';
  return head + makers
    .map((maker) => `<optgroup label="${esc(maker)}">${wifiModels.filter((m) => m.manufacturer === maker).map(option).join('')}</optgroup>`)
    .join('');
}

function splitModelKey(value) {
  const [adapter, ...rest] = String(value || '').split('/');
  const model = rest.join('/');
  return adapter && model ? { adapter, model } : { adapter: '', model: '' };
}

function clearInputValue(input) {
  if (input) input.value = '';
}

/** Mounts Wi-Fi Direct modals and API orchestration for the Agents section. */
export function mountAgentWifiDirect({ api, toast, refresh, reloadAgents, onDialogError, onStateChange }) {
  const scanningAgents = new Set();
  const addingKeys = new Set();

  function addingKey(agentId, deviceKey) {
    return `${agentId}\0${deviceKey}`;
  }

  function resetCache() {
    scanningAgents.clear();
    addingKeys.clear();
  }

  function isScanning(agentId) {
    return scanningAgents.has(agentId);
  }

  function isAdding(agentId, deviceKey) {
    return Boolean(agentId && deviceKey) && addingKeys.has(addingKey(agentId, deviceKey));
  }

  function openPasswordDialog({
    agentId,
    deviceKey,
    ssid = '',
    bssid = '',
    label = '',
    adapter = '',
    model = '',
    isEdit = false,
    isAuthFailed = false,
    allModels = [],
  }) {
    const wifiModels = agentModelsForTransport(allModels, 'wifi_direct');
    const hasModel = Boolean(adapter && model);
    const title = isEdit ? '修改连接密码' : '输入连接密码';
    const subDialog = document.createElement('dialog');
    subDialog.className = 'form-dialog';
    const modelFieldHtml = hasModel
      ? ''
      : `<label for="wifi-pw-model">机型</label><select id="wifi-pw-model" required>${wifiModelOptionsHtml(wifiModels, '', true)}</select>`;
    const facts = [];
    if (hasModel) facts.push(`<dt>机型</dt><dd>${esc(label || model)}</dd>`);
    if (ssid) facts.push(`<dt>无线网络</dt><dd class="mono">${esc(ssid)}</dd>`);
    const factsHtml = facts.length ? `<dl class="facts agent-edit-facts">${facts.join('')}</dl>` : '';

    subDialog.innerHTML = `<form id="wifi-pw-form">
      <div class="dialog-head"><h2>${esc(title)}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-subdialog' })}</div>
      ${factsHtml}
      ${modelFieldHtml}
      <label for="wifi-pw-input">密码</label>
      <input id="wifi-pw-input" type="password" autocomplete="new-password" spellcheck="false" minlength="${MIN_WIFI_PASSPHRASE_LEN}" maxlength="${MAX_WIFI_PASSPHRASE_LEN}" required>
      <div id="wifi-pw-error" class="form-message" role="alert"></div>
      <div class="form-actions"><button type="button" data-close-subdialog>取消</button><button class="primary" type="submit">连接</button></div>
    </form>`;
    document.body.append(subDialog);

    const pwInput = subDialog.querySelector('#wifi-pw-input');
    const modelSelect = subDialog.querySelector('#wifi-pw-model');
    const errEl = subDialog.querySelector('#wifi-pw-error');
    if (isAuthFailed) setFormError(errEl, '连接密码错误', { deviceName: label });

    subDialog.addEventListener('click', (event) => {
      if (event.target.closest('[data-close-subdialog]')) subDialog.close();
    });
    subDialog.addEventListener('close', () => {
      clearInputValue(pwInput);
      subDialog.remove();
    });

    subDialog.querySelector('#wifi-pw-form').onsubmit = async (event) => {
      event.preventDefault();
      const btn = event.submitter || subDialog.querySelector('button[type=submit]');
      const password = pwInput.value;
      clearInputValue(pwInput);
      setFormError(errEl, '');

      const pwCheck = validateWifiPassphrase(password, { required: true });
      if (!pwCheck.ok) {
        setFormError(errEl, pwCheck.error);
        pwInput.focus();
        return;
      }
      const chosen = hasModel ? { adapter, model } : splitModelKey(modelSelect?.value);
      if (!hasModel && (!chosen.adapter || !chosen.model)) {
        setFormError(errEl, '请选择设备型号');
        modelSelect?.focus();
        return;
      }

      if (btn) btn.disabled = true;
      try {
        const body = buildSetCredentialPayload({
          device_key: deviceKey,
          ssid,
          bssid,
          password,
          adapter: chosen.adapter,
          model: chosen.model,
          verify: true,
        });
        await api(`/api/agents/${encodeURIComponent(agentId)}/wifi-direct/credential`, 'POST', body);
        subDialog.close();
        toast('已保存并连接', { tone: 'success', source: noticeSource('wifi-credential', `${agentId}/${deviceKey}`) });
        await refresh();
      } catch (error) {
        setFormError(errEl, error, { deviceName: label });
        pwInput.focus();
      } finally {
        clearInputValue(pwInput);
        if (btn) btn.disabled = false;
      }
    };

    subDialog.showModal();
    pwInput.focus();
  }

  async function quickAdd({
    agentId,
    deviceKey,
    ssid = '',
    bssid = '',
    adapter = '',
    model = '',
  }) {
    if (!agentId || !deviceKey) return false;
    const busyKey = addingKey(agentId, deviceKey);
    if (addingKeys.has(busyKey)) return false;
    addingKeys.add(busyKey);
    onStateChange?.();
    onDialogError?.('');
    try {
      const body = buildSetCredentialPayload({
        device_key: deviceKey,
        ssid,
        bssid,
        adapter,
        model,
        verify: true,
      });
      await api(`/api/agents/${encodeURIComponent(agentId)}/wifi-direct/credential`, 'POST', body);
      toast('设备已添加', { tone: 'success', source: noticeSource('wifi-credential', `${agentId}/${deviceKey}`) });
      await refresh();
      return true;
    } catch (error) {
      await reloadAgents?.().catch(() => {});
      onDialogError?.(error.message);
      return false;
    } finally {
      addingKeys.delete(busyKey);
      onStateChange?.();
    }
  }

  async function scan(agentId) {
    if (!agentId || scanningAgents.has(agentId)) return;
    scanningAgents.add(agentId);
    onStateChange?.();
    onDialogError?.('');
    try {
      await api(
        `/api/agents/${encodeURIComponent(agentId)}/wifi-direct/scan`,
        'POST',
        buildScanPayload({ include_unrecognized: false }),
      );
      toast('扫描完成', { tone: 'success', source: noticeSource('wifi-scan', agentId) });
      await refresh();
    } catch (error) {
      await reloadAgents?.().catch(() => {});
      onDialogError?.(error.message);
    } finally {
      scanningAgents.delete(agentId);
      onStateChange?.();
    }
  }

  async function clearCredential(agentId, deviceKey, label) {
    if (!agentId || !deviceKey) return false;
    if (!await confirmBox(clearPasswordConfirmCopy(label))) return false;
    onDialogError?.('');
    try {
      await api(clearCredentialPath(agentId, deviceKey), 'DELETE');
      toast('已清除密码', { tone: 'success', source: noticeSource('wifi-credential', `${agentId}/${deviceKey}`) });
      await refresh();
      return true;
    } catch (error) {
      onDialogError?.(error.message);
      return false;
    }
  }

  async function disconnect(agentId, deviceKey) {
    if (!agentId) return false;
    onDialogError?.('');
    try {
      await api(
        `/api/agents/${encodeURIComponent(agentId)}/wifi-direct/disconnect`,
        'POST',
        buildDisconnectPayload({ device_key: deviceKey }),
      );
      toast('已断开连接', { tone: 'success', source: noticeSource('wifi-disconnect', `${agentId}/${deviceKey || 'active'}`) });
      await refresh();
      return true;
    } catch (error) {
      onDialogError?.(error.message);
      return false;
    }
  }

  return {
    resetCache,
    isScanning,
    isAdding,
    openPasswordDialog,
    quickAdd,
    scan,
    clearCredential,
    disconnect,
  };
}
