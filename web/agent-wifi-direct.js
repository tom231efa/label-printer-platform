// Pure Wi-Fi Direct helpers: host/credential status mapping, selection-aware action filtering,
// passphrase validation, API request builders, and dialog HTML fragments (zero DOM dependency).
import {
  deviceKeyFromEndpoint,
  transportFromEndpoint,
} from './agent-helpers.js';
import { command, esc, tip } from './ui.js';

export const MIN_WIFI_PASSPHRASE_LEN = 8;
export const MAX_WIFI_PASSPHRASE_LEN = 63;

const HOST_STATUS_MAP = Object.freeze({
  ready: { canScan: true, canConnect: true, tone: 'good', notice: '', scanTip: '扫描无线直连' },
  location_permission_denied: {
    canScan: false,
    canConnect: true,
    tone: 'warn',
    notice: '位置权限关闭，开启后可自动发现',
    scanTip: '需开启系统位置权限',
  },
  wireless_uplink_disabled: {
    canScan: false,
    canConnect: false,
    tone: 'muted',
    notice: '仅无线上网，直连已关闭',
    scanTip: '仅无线上网已关闭',
  },
  uplink_unknown: {
    canScan: false,
    canConnect: false,
    tone: 'warn',
    notice: '无法确认联网方式',
    scanTip: '无法确认联网方式',
  },
  no_dedicated_nic: { canScan: false, canConnect: false, tone: 'muted', notice: '直连需独立无线网卡', scanTip: '直连需独立无线网卡' },
  user_wifi_busy: { canScan: false, canConnect: false, tone: 'warn', notice: '无线网卡已被占用', scanTip: '无线网卡已被占用' },
  permission_denied: { canScan: false, canConnect: false, tone: 'warn', notice: '代理缺少网络权限', scanTip: '代理缺少网络权限' },
  nm_unavailable: { canScan: false, canConnect: false, tone: 'muted', notice: '当前系统不支持无线直连', scanTip: '当前系统不支持无线直连' },
  unsupported: { canScan: false, canConnect: false, tone: 'muted', notice: '当前系统不支持无线直连', scanTip: '当前系统不支持无线直连' },
});

const CREDENTIAL_STATE_MAP = Object.freeze({
  not_required: { badgeText: '免密直连', badgeTone: 'good', needsPassword: false, autoDefault: false, hasSavedPassword: false, canClearPassword: false },
  factory_default_available: { badgeText: '自动连接', badgeTone: '', needsPassword: false, autoDefault: true, hasSavedPassword: false, canClearPassword: false },
  configured: { badgeText: '已设密码', badgeTone: 'good', needsPassword: false, autoDefault: false, hasSavedPassword: true, canClearPassword: true },
  auth_failed: { badgeText: '连接密码错误', badgeTone: 'bad', needsPassword: true, autoDefault: false, hasSavedPassword: false, canClearPassword: false },
  required: { badgeText: '待输入密码', badgeTone: 'warn', needsPassword: true, autoDefault: false, hasSavedPassword: false, canClearPassword: false },
});

/** Returns true when an agent advertises or supports Wi-Fi Direct. */
export function agentSupportsWifiDirect(agent) {
  if (!agent) return false;
  if (Array.isArray(agent.features) && agent.features.includes('wifi_direct')) return true;
  if (agent.wifi_direct_status != null) return true;
  return Array.isArray(agent.transports) && agent.transports.includes('wifi_direct');
}

/** Returns true when the live session negotiated Wi-Fi Direct and accepts control APIs. */
export function agentCanCallWifiDirectApi(agent) {
  return Boolean(
    agent?.online &&
    Array.isArray(agent.features) &&
    agent.features.includes('wifi_direct'),
  );
}

/**
 * Returns true only when the platform payload explicitly reports a known selection list
 * (`selection_unknown === false` and `Array.isArray(selected_devices)`).
 * Missing or null selection fields are treated as unknown (fail closed).
 */
export function isAgentSelectionKnown(agent) {
  return Boolean(
    agent &&
    agent.selection_unknown === false &&
    Array.isArray(agent.selected_devices),
  );
}

/**
 * Returns true when the agent currently has a known selection containing at least one
 * Wi-Fi Direct device. Missing or unknown selection info fails closed (`false`) so
 * historical printers never expose a scan button.
 */
export function agentHasSelectedWifiDevice(agent) {
  if (!isAgentSelectionKnown(agent)) return false;
  return agent.selected_devices.some((item) => item?.transport === 'wifi_direct');
}

/**
 * Returns true only when the agent reports a known selection containing `deviceKey`
 * for Wi-Fi Direct. Missing or unknown selection info fails closed (`false`).
 */
export function isWifiDeviceSelectedOnAgent(agent, deviceKey) {
  if (!isAgentSelectionKnown(agent) || !deviceKey) return false;
  const target = String(deviceKey).trim().toLowerCase();
  if (!target) return false;
  return agent.selected_devices.some(
    (item) => item?.transport === 'wifi_direct'
      && String(item.device_key || '').trim().toLowerCase() === target,
  );
}

/** Extracts `device_key` when `endpoint` is an `agent://{id}/wifi_direct/{device_key}` URI. */
export function wifiDirectDeviceKeyFromEndpoint(endpoint) {
  return transportFromEndpoint(endpoint) === 'wifi_direct'
    ? deviceKeyFromEndpoint(endpoint)
    : '';
}

/** Maps host-level `wifi_direct_status` to concise Chinese hints (<= 15 chars) and capability flags. */
export function wifiDirectHostStatusInfo(status, { online = true, supported = true } = {}) {
  if (!supported) {
    return { status: null, supported: false, canScan: false, canConnect: false, tone: 'muted', notice: '', scanTip: '' };
  }
  if (!online) {
    return { status: status || null, supported: true, canScan: false, canConnect: false, tone: 'muted', notice: '', scanTip: '代理离线' };
  }
  const entry = status && Object.hasOwn(HOST_STATUS_MAP, status) ? HOST_STATUS_MAP[status] : null;
  if (entry) return { status, supported: true, ...entry };
  return { status: status || null, supported: true, canScan: false, canConnect: false, tone: 'muted', notice: '', scanTip: '当前不可扫描' };
}

/** Maps a Wi-Fi Direct device's `wifi_direct` runtime metadata to concise status and action flags. */
export function wifiDirectCredentialInfo(meta) {
  const raw = meta?.credential_state || '';
  const state = Object.hasOwn(CREDENTIAL_STATE_MAP, raw) ? raw : 'required';
  const base = CREDENTIAL_STATE_MAP[state];
  const connected = Boolean(meta?.connected);
  const openSecurity = meta?.security === 'open' || state === 'not_required';
  return {
    state,
    ...base,
    connected,
    canQuickAdd: state === 'not_required' || state === 'factory_default_available',
    canDisconnect: connected,
    canEditPassword: state === 'auth_failed' ? true : !openSecurity,
  };
}

/** Validates a Wi-Fi passphrase without logging or echoing its characters. */
export function validateWifiPassphrase(password, { required = true } = {}) {
  const text = typeof password === 'string' ? password : '';
  if (!text) {
    return required ? { ok: false, error: '请输入设备连接密码' } : { ok: true, error: '' };
  }
  if (text.length < MIN_WIFI_PASSPHRASE_LEN || text.length > MAX_WIFI_PASSPHRASE_LEN) {
    return { ok: false, error: '密码需为 8 至 63 位' };
  }
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    if (code < 0x20 || code > 0x7e) return { ok: false, error: '密码需为 8 至 63 位' };
  }
  return { ok: true, error: '' };
}

/** Builds the exact JSON payload for `POST /api/agents/{id}/wifi-direct/credential`. */
export function buildSetCredentialPayload({
  device_key = '',
  ssid = '',
  bssid = '',
  password = '',
  adapter = '',
  model = '',
  verify = true,
} = {}) {
  const payload = { verify: Boolean(verify) };
  const pw = typeof password === 'string' ? password : '';
  const key = String(device_key || '').trim();
  const netName = String(ssid || '').trim();
  const mac = String(bssid || '').trim();
  const adp = String(adapter || '').trim();
  const mdl = String(model || '').trim();
  if (key) payload.device_key = key;
  if (netName) payload.ssid = netName;
  if (mac) payload.bssid = mac;
  if (pw) payload.password = pw;
  if (adp && mdl) { payload.adapter = adp; payload.model = mdl; }
  return payload;
}

/** Builds the exact JSON payload for `POST /api/agents/{id}/wifi-direct/scan`. */
export function buildScanPayload({ include_unrecognized = false } = {}) {
  return { include_unrecognized: Boolean(include_unrecognized) };
}

/** Builds the exact JSON payload for `POST /api/agents/{id}/wifi-direct/disconnect`. */
export function buildDisconnectPayload({ device_key = '', adapter_id = '' } = {}) {
  const payload = {};
  const key = String(device_key || '').trim();
  const aid = String(adapter_id || '').trim();
  if (key) payload.device_key = key;
  if (aid) payload.adapter_id = aid;
  return payload;
}

/** Builds the URL path for `DELETE /api/agents/{id}/wifi-direct/credential/{device_key}`. */
export function clearCredentialPath(agentId, deviceKey) {
  return `/api/agents/${encodeURIComponent(agentId)}/wifi-direct/credential/${encodeURIComponent(deviceKey)}`;
}

/** Concise secondary confirmation copy for clearing a saved Wi-Fi Direct password. */
export function clearPasswordConfirmCopy(label) {
  const name = String(label || '该设备').trim() || '该设备';
  return {
    title: `清除“${name}”的密码？`,
    message: '清除后需重新输入密码连接',
    confirm: '清除密码',
    danger: true,
  };
}

/** Computes the primary button descriptor for a Wi-Fi Direct row in the agent devices dialog. */
export function wifiDirectRowPrimaryAction(entry, agent, { busy = false } = {}) {
  if (!entry || !agentCanCallWifiDirectApi(agent)) return null;
  const host = wifiDirectHostStatusInfo(agent?.wifi_direct_status, {
    online: Boolean(agent?.online),
    supported: true,
  });
  if (!host.canConnect) return null;

  if (entry.kind === 'registered') {
    const wd = entry.wifi_direct_device;
    if (!wd?.device_key || !isWifiDeviceSelectedOnAgent(agent, wd.device_key)) return null;
    const cred = wifiDirectCredentialInfo(wd.wifi_direct);
    if (cred.state === 'auth_failed') {
      return { kind: 'password', label: '输入密码', disabled: false, deviceKey: wd.device_key };
    }
    return null;
  }

  if (entry.kind !== 'candidate' || entry.dev?.transport !== 'wifi_direct') return null;
  const dev = entry.dev;
  if (!dev.device_key || !isWifiDeviceSelectedOnAgent(agent, dev.device_key)) return null;
  const cred = wifiDirectCredentialInfo(dev.wifi_direct);
  if (cred.needsPassword) {
    return { kind: 'password', label: '输入密码', disabled: false, deviceKey: dev.device_key };
  }
  if (cred.canQuickAdd && dev.online) {
    return {
      kind: 'quick_add',
      label: busy ? '添加中…' : '添加',
      disabled: Boolean(busy),
      deviceKey: dev.device_key,
    };
  }
  return null;
}

/** Computes menu action descriptors for a Wi-Fi Direct row in the agent devices dialog. */
export function wifiDirectRowActions(entry, agent) {
  if (!entry || !agentCanCallWifiDirectApi(agent)) return [];
  const host = wifiDirectHostStatusInfo(agent?.wifi_direct_status, { online: Boolean(agent?.online), supported: true });

  if (entry.kind === 'detached') {
    const key = wifiDirectDeviceKeyFromEndpoint(entry.endpoint);
    if (!key || !isWifiDeviceSelectedOnAgent(agent, key)) return [];
    return [{ kind: 'clear_password', label: '清除密码', icon: 'trash', danger: true, deviceKey: key }];
  }

  const dev = entry.kind === 'registered'
    ? entry.wifi_direct_device
    : (entry.dev?.transport === 'wifi_direct' ? entry.dev : null);
  if (!dev || !dev.device_key || !isWifiDeviceSelectedOnAgent(agent, dev.device_key)) return [];

  const cred = wifiDirectCredentialInfo(dev.wifi_direct);
  const actions = [];
  if (host.canConnect) {
    if (cred.needsPassword) actions.push({ kind: 'password', label: '输入密码', icon: 'lock', deviceKey: dev.device_key });
    else if (cred.hasSavedPassword) actions.push({ kind: 'edit_password', label: '修改密码', icon: 'lock', deviceKey: dev.device_key });
    else if (cred.canEditPassword) actions.push({ kind: 'password', label: '输入密码', icon: 'lock', deviceKey: dev.device_key });
  }
  if (Boolean(dev.online) && cred.canDisconnect) actions.push({ kind: 'disconnect', label: '断开连接', icon: 'unlink', deviceKey: dev.device_key });
  if (cred.canClearPassword) actions.push({ kind: 'clear_password', label: '清除密码', icon: 'trash', danger: true, deviceKey: dev.device_key });
  return actions;
}

/** Renders the scan button, wrapping disabled states so tooltips remain hoverable. */
export function renderWifiScanButtonHtml(hostInfo, { scanning = false } = {}) {
  if (hostInfo.canScan) {
    return command({
      icon: 'sync',
      text: scanning ? '扫描中…' : '重新扫描',
      tipText: '扫描无线直连',
      attrs: `data-wifi-scan${scanning ? ' disabled' : ''}`,
      className: scanning ? 'spinning' : '',
    });
  }
  return `<span class="tip-wrap"${tip(hostInfo.scanTip)}>${command({
    icon: 'sync',
    text: '重新扫描',
    attrs: 'data-wifi-scan disabled',
  })}</span>`;
}

/** Renders the Wi-Fi Direct status bar above the agent device list.
 * Scan is tightened to refresh already-selected Wi-Fi Direct devices only; adding by SSID is
 * handled exclusively by the agent's local `lp-agent setup` wizard.
 */
export function renderWifiDirectToolbarHtml(
  agent,
  { scanning = false, hasWifiDevices = false } = {},
) {
  const host = wifiDirectHostStatusInfo(agent?.wifi_direct_status, {
    online: Boolean(agent?.online),
    supported: agentCanCallWifiDirectApi(agent),
  });
  if (!host.supported || !agent?.online) return '';
  const noteHtml = host.notice
    ? `<span class="wifi-direct-note${host.tone === 'warn' ? ' is-warn' : ''}">${esc(host.notice)}</span>`
    : '';
  const scanBtn = hasWifiDevices ? renderWifiScanButtonHtml(host, { scanning }) : '';
  if (!noteHtml && !scanBtn) return '';
  const actionsHtml = scanBtn ? `<div class="wifi-direct-actions">${scanBtn}</div>` : '';
  return `<div class="wifi-direct-bar">${noteHtml}${actionsHtml}</div>`;
}
