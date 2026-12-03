import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildSetCredentialPayload,
  wifiDirectRowActions,
  wifiDirectRowPrimaryAction,
} from '../web/agent-wifi-direct.js';
import { mountAgentWifiDirect } from '../web/agent-wifi-direct-ui.js';

test('W-15: 网页上“断开连接”菜单项仅在设备在线且确实已连接时出现', () => {
  const agent = {
    agent_id: 'ag-w15',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
    selection_unknown: false,
    selected_devices: [{ transport: 'wifi_direct', device_key: 'wifi-020000009501' }],
  };

  const makeRegistered = ({ online, connected, status = 'ready', credential_state = 'configured' }) => ({
    kind: 'registered',
    printer_id: 'p-1',
    name: 'RJ-4255WB-0001',
    status,
    online,
    wifi_direct_device: {
      device_key: 'wifi-020000009501',
      transport: 'wifi_direct',
      online,
      wifi_direct: {
        ssid: 'DIRECT-9501_RJ-4255WB',
        security: 'wpa2_psk',
        credential_state,
        connected,
      },
    },
  });

  // Online + connected -> shows disconnect.
  assert.deepEqual(
    wifiDirectRowActions(makeRegistered({ online: true, connected: true }), agent).map((a) => a.label),
    ['修改密码', '断开连接', '清除密码'],
  );

  // Online + disconnected (e.g. displaced by another printer -> agent_busy) -> no disconnect.
  assert.deepEqual(
    wifiDirectRowActions(
      makeRegistered({ online: true, connected: false, status: 'agent_busy' }),
      agent,
    ).map((a) => a.label),
    ['修改密码', '清除密码'],
  );

  // Offline device with stale connected=true -> must NOT show disconnect.
  assert.deepEqual(
    wifiDirectRowActions(makeRegistered({ online: false, connected: true }), agent).map((a) => a.label),
    ['修改密码', '清除密码'],
  );

  // Detached device -> no disconnect.
  assert.deepEqual(
    wifiDirectRowActions(
      { kind: 'detached', endpoint: 'agent://ag-w15/wifi_direct/wifi-020000009501' },
      agent,
    ).map((a) => a.label),
    ['清除密码'],
  );
});

test('W-03: 免密与官方默认密码扫描行的主操作为“添加”，默认密码失败后转为“输入密码”，菜单保留输入密码', () => {
  const agent = {
    agent_id: 'ag-w03',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
    selection_unknown: false,
    selected_devices: [
      { transport: 'wifi_direct', device_key: 'wifi-020000000301' },
      { transport: 'wifi_direct', device_key: 'wifi-020000000302' },
      { transport: 'wifi_direct', device_key: 'wifi-020000000304' },
    ],
  };

  const makeCandidate = ({ deviceKey, model, ssid, security, credential_state, online = true }) => ({
    kind: 'candidate',
    dev: {
      device_key: deviceKey,
      transport: 'wifi_direct',
      online,
      adapter: model === 'VC-500W' ? 'brother_vc500w' : 'brother_ql',
      model,
      wifi_direct: { ssid, security, credential_state, connected: false },
    },
  });

  // 1. Open AP (not_required): primary button is "添加", busy shows "添加中…", no extra password menu.
  const openRow = makeCandidate({
    deviceKey: 'wifi-020000000301',
    model: 'VC-500W',
    ssid: 'Brother VC-500W 0301',
    security: 'open',
    credential_state: 'not_required',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(openRow, agent), {
    kind: 'quick_add',
    label: '添加',
    disabled: false,
    deviceKey: 'wifi-020000000301',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(openRow, agent, { busy: true }), {
    kind: 'quick_add',
    label: '添加中…',
    disabled: true,
    deviceKey: 'wifi-020000000301',
  });
  assert.deepEqual(wifiDirectRowActions(openRow, agent), []);

  // 2. Factory default available (QL-820NWB): primary button is "添加", menu retains "输入密码".
  const defaultRow = makeCandidate({
    deviceKey: 'wifi-020000000302',
    model: 'QL-820NWB',
    ssid: 'DIRECT-03021_QL-820NWB',
    security: 'wpa2_psk',
    credential_state: 'factory_default_available',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(defaultRow, agent), {
    kind: 'quick_add',
    label: '添加',
    disabled: false,
    deviceKey: 'wifi-020000000302',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(defaultRow, agent, { busy: true }), {
    kind: 'quick_add',
    label: '添加中…',
    disabled: true,
    deviceKey: 'wifi-020000000302',
  });
  assert.deepEqual(
    wifiDirectRowActions(defaultRow, agent).map((a) => a.label),
    ['输入密码'],
  );

  // 3. After official default password fails (auth_failed): primary button switches to "输入密码".
  const authFailedRow = makeCandidate({
    deviceKey: 'wifi-020000000302',
    model: 'QL-820NWB',
    ssid: 'DIRECT-03021_QL-820NWB',
    security: 'wpa2_psk',
    credential_state: 'auth_failed',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(authFailedRow, agent), {
    kind: 'password',
    label: '输入密码',
    disabled: false,
    deviceKey: 'wifi-020000000302',
  });

  // 4. Required password row keeps "输入密码" primary button.
  const requiredRow = makeCandidate({
    deviceKey: 'wifi-020000000304',
    model: 'RJ-4255WB',
    ssid: 'DIRECT-03041_RJ-4255WB',
    security: 'wpa2_psk',
    credential_state: 'required',
  });
  assert.deepEqual(wifiDirectRowPrimaryAction(requiredRow, agent), {
    kind: 'password',
    label: '输入密码',
    disabled: false,
    deviceKey: 'wifi-020000000304',
  });

  // 5. Offline device or unavailable host has no primary button.
  assert.equal(wifiDirectRowPrimaryAction(makeCandidate({
    deviceKey: 'wifi-020000000301',
    model: 'VC-500W',
    ssid: 'Brother VC-500W 0301',
    security: 'open',
    credential_state: 'not_required',
    online: false,
  }), agent), null);
  assert.equal(
    wifiDirectRowPrimaryAction(openRow, { ...agent, wifi_direct_status: 'no_dedicated_nic' }),
    null,
  );
  assert.equal(
    wifiDirectRowPrimaryAction(defaultRow, { ...agent, wifi_direct_status: 'user_wifi_busy' }),
    null,
  );

  // 6. Passwordless credential payload omits `password` field.
  const noPwPayload = buildSetCredentialPayload({
    device_key: 'wifi-020000000302',
    ssid: 'DIRECT-03021_QL-820NWB',
    adapter: 'brother_ql',
    model: 'QL-820NWB',
    verify: true,
  });
  assert.equal(Object.hasOwn(noPwPayload, 'password'), false);
  assert.deepEqual(noPwPayload, {
    device_key: 'wifi-020000000302',
    ssid: 'DIRECT-03021_QL-820NWB',
    adapter: 'brother_ql',
    model: 'QL-820NWB',
    verify: true,
  });
});

test('W-03: 点击添加调用不带密码的设置凭据接口，执行中显示忙碌态，失败时重载代理状态', async () => {
  const calls = [];
  const toasts = [];
  const errors = [];
  const busyTrace = [];
  let refreshed = 0;
  let reloaded = 0;
  let resolveReq = null;

  const ctrl = mountAgentWifiDirect({
    api: (url, method, body) => new Promise((resolve, reject) => {
      calls.push({ url, method, body });
      resolveReq = { resolve, reject };
    }),
    toast: (msg) => toasts.push(msg),
    refresh: async () => { refreshed += 1; },
    reloadAgents: async () => { reloaded += 1; },
    onDialogError: (msg) => errors.push(msg),
    onStateChange: () => {
      busyTrace.push(ctrl.isAdding('ag-w03', 'wifi-020000000302'));
    },
  });

  // 1. Success flow: busy toggles true -> false, omits password, refreshes and toasts.
  const p1 = ctrl.quickAdd({
    agentId: 'ag-w03',
    deviceKey: 'wifi-020000000302',
    ssid: 'DIRECT-03021_QL-820NWB',
    adapter: 'brother_ql',
    model: 'QL-820NWB',
  });
  assert.equal(ctrl.isAdding('ag-w03', 'wifi-020000000302'), true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, '/api/agents/ag-w03/wifi-direct/credential');
  assert.equal(calls[0].method, 'POST');
  assert.equal(Object.hasOwn(calls[0].body, 'password'), false);
  assert.equal(calls[0].body.verify, true);

  resolveReq.resolve({ ok: true, created: true });
  assert.equal(await p1, true);
  assert.equal(ctrl.isAdding('ag-w03', 'wifi-020000000302'), false);
  assert.deepEqual(busyTrace, [true, false]);
  assert.equal(refreshed, 1);
  assert.deepEqual(toasts, ['设备已添加']);

  // 2. Auth failure flow: reloads agent snapshot so row flips to "输入密码" and reports short error.
  const p2 = ctrl.quickAdd({
    agentId: 'ag-w03',
    deviceKey: 'wifi-020000000303',
    ssid: 'DIRECT-03031_PT-P950NW',
    adapter: 'brother_raster',
    model: 'PT-P950NW',
  });
  resolveReq.reject(new Error('连接密码错误'));
  assert.equal(await p2, false);
  assert.equal(ctrl.isAdding('ag-w03', 'wifi-020000000303'), false);
  assert.equal(reloaded, 1);
  assert.equal(errors.at(-1), '连接密码错误');
});
