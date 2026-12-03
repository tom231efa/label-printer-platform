import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { STATUS_TEXT } from '../web/app-common.js';
import {
  activePrinterTransport,
  agentModelsForTransport,
  canCancelQl2Printer,
  canDeviceSettingsPrinter,
  canTapeFeedPrinter,
  channelIconInfo,
  deviceKeyFromEndpoint,
  formatAgentCapacity,
  groupAgentDialogRows,
  isAgentSupportedModel,
  isAgentWifiDirectModel,
  printerChannels,
  transportFromEndpoint,
} from '../web/agent-helpers.js';
import {
  agentCanCallWifiDirectApi,
  agentHasSelectedWifiDevice,
  agentSupportsWifiDirect,
  buildDisconnectPayload,
  buildScanPayload,
  buildSetCredentialPayload,
  clearCredentialPath,
  clearPasswordConfirmCopy,
  isWifiDeviceSelectedOnAgent,
  renderWifiDirectToolbarHtml,
  validateWifiPassphrase,
  wifiDirectCredentialInfo,
  wifiDirectDeviceKeyFromEndpoint,
  wifiDirectHostStatusInfo,
  wifiDirectRowActions,
} from '../web/agent-wifi-direct.js';
import { mountAgentWifiDirect } from '../web/agent-wifi-direct-ui.js';
import { icon } from '../web/icons.js';

const ROOT = path.resolve(import.meta.dirname, '..');

const SAMPLE_MODELS = [
  {
    native: true,
    adapter: 'brother_vc500w',
    manufacturer: 'Brother',
    model: 'VC-500W',
    connections: { usb: true, wifi: true },
    agent_identifiers: {
      usb: { vid: 0x04f9, pid: 0x20b0 },
      wifi_direct: {
        protocol: 'brother_vc500w_tcp9100',
        ssid_prefixes: ['Brother VC-500W'],
        ssid_model_tokens: [],
        default_password_policy: 'open',
      },
    },
  },
  {
    native: true,
    adapter: 'brother_ql',
    manufacturer: 'Brother',
    model: 'QL-810W',
    connections: { usb: true, wifi: true },
    agent_identifiers: {
      usb: { vid: 0x04f9, pid: 0x209c },
      wifi_direct: {
        protocol: 'brother_snmp_tcp9100',
        ssid_prefixes: ['DIRECT-'],
        ssid_model_tokens: ['QL-810W'],
        default_password_policy: 'brother_prefix_serial5_once',
        default_password_hint: '810',
      },
    },
  },
  {
    native: true,
    adapter: 'epson_labelworks',
    manufacturer: 'Epson',
    model: 'LW-1000P',
    connections: { usb: true, lan: true, wifi: true },
    agent_identifiers: {
      usb: { vid: 0x04b8, pid: 0x0705 },
      wifi_direct: {
        protocol: 'epson_tprt_tcp9100',
        ssid_prefixes: ['DIRECT-LW-1000P'],
        ssid_model_tokens: [],
        default_password_policy: 'fixed_once',
        default_password_hint: '12345678',
      },
    },
  },
  {
    native: true,
    adapter: 'brother_tdrj',
    manufacturer: 'Brother',
    model: 'RJ-4255WB',
    connections: { usb: true, wifi: true, bluetooth_classic: true },
    agent_identifiers: {
      usb: { vid: 0x04f9, pid: 0x20c2 },
      wifi_direct: {
        protocol: 'brother_snmp_tcp9100',
        ssid_prefixes: ['DIRECT-'],
        ssid_model_tokens: ['RJ-4255WB'],
        default_password_policy: 'user_required',
      },
    },
  },
  {
    native: true,
    adapter: 'brother_ql2',
    manufacturer: 'Brother',
    model: 'QL-2150NWB',
    connections: { usb: true, lan: true, wifi: true, bluetooth_classic: true },
    agent_identifiers: {
      usb: { vid: 0x04f9, pids: [0x222a] },
      wifi_direct: {
        protocol: 'brother_ql2_snmp_tcp9100',
        ssid_prefixes: ['DIRECT-'],
        ssid_model_tokens: ['QL-2150NWB'],
        default_password_policy: 'brother_prefix_serial5_once',
      },
    },
  },
  {
    native: true,
    adapter: 'brother_raster',
    manufacturer: 'Brother',
    model: 'PT-P950NW',
    connections: { usb: true, lan: true, wifi: true },
    agent_identifiers: {
      usb: { vid: 0x04f9, pids: [0x2085] },
      wifi_direct: {
        protocol: 'brother_snmp_tcp9100',
        ssid_prefixes: ['DIRECT-'],
        ssid_model_tokens: ['PT-P950NW', 'P950NW'],
        default_password_policy: 'fixed_once',
      },
    },
  },
  {
    native: true,
    adapter: 'brother_fbpl',
    manufacturer: 'Brother',
    model: 'TD-4650TNWB',
    connections: { usb: true, lan: true, wifi: true },
    agent_identifiers: { usb: { vid: 0x04f9, pid: 0x20b5 }, wifi_direct: null },
  },
  {
    native: true,
    adapter: 'brother_ql',
    manufacturer: 'Brother',
    model: 'QL-710W',
    connections: { usb: true, wifi: true },
    agent_identifiers: { usb: { vid: 0x04f9, pid: 0x2043 }, wifi_direct: null },
  },
];

test('无线直连通道图标、端点解析、机型筛选、并发芯片与维护操作放行', () => {
  const svg = icon('wifiDirect');
  assert.match(svg, /<svg[^>]+viewBox="0 0 20 20"/);
  assert.match(svg, /<path d="/);

  assert.equal(transportFromEndpoint('agent://ag1/wifi_direct/wifi-020000007001'), 'wifi_direct');
  assert.equal(deviceKeyFromEndpoint('agent://ag1/wifi_direct/wifi-020000007001'), 'wifi-020000007001');
  assert.equal(wifiDirectDeviceKeyFromEndpoint('agent://ag1/wifi_direct/wifi-020000007001'), 'wifi-020000007001');
  assert.equal(wifiDirectDeviceKeyFromEndpoint('agent://ag1/usb/04f9-209c-sn-1'), '');

  assert.deepEqual(
    agentModelsForTransport(SAMPLE_MODELS, 'wifi_direct').map((m) => m.model),
    ['VC-500W', 'QL-810W', 'LW-1000P', 'RJ-4255WB', 'QL-2150NWB', 'PT-P950NW'],
  );
  assert.equal(isAgentWifiDirectModel(SAMPLE_MODELS[6]), false);
  assert.equal(isAgentWifiDirectModel(SAMPLE_MODELS[7]), false);
  assert.equal(isAgentSupportedModel(SAMPLE_MODELS[0]), true);

  const epsonWd = {
    id: 'p-epson-wd',
    adapter: 'epson_labelworks',
    endpoint: 'agent://ag1/wifi_direct/wifi-020000001001',
    status: 'ready',
    active_transport: 'wifi_direct',
    agent_channels: [
      { transport: 'wifi_direct', device_key: 'wifi-020000001001', online: true, active: true },
    ],
  };
  assert.equal(activePrinterTransport(epsonWd), 'wifi_direct');
  assert.equal(canTapeFeedPrinter(epsonWd), true);
  assert.equal(canDeviceSettingsPrinter(epsonWd, true), true);
  assert.equal(canDeviceSettingsPrinter(epsonWd, false), false);
  assert.deepEqual(channelIconInfo(printerChannels(epsonWd)[0], 1), {
    iconName: 'wifiDirect',
    state: 'active',
    tipText: '无线直连',
  });

  const ql2Wd = {
    id: 'p-ql2-wd',
    adapter: 'brother_ql2',
    endpoint: 'agent://ag1/wifi_direct/wifi-020000001002',
    status: 'agent_busy',
  };
  assert.equal(canCancelQl2Printer(ql2Wd), true);
  assert.equal(STATUS_TEXT.agent_busy, '代理繁忙');

  assert.deepEqual(
    channelIconInfo({ transport: 'wifi_direct', device_key: 'k1', online: true, active: true }, 2),
    { iconName: 'wifiDirect', state: 'active', tipText: '无线直连 · 使用中' },
  );
  assert.deepEqual(
    channelIconInfo({ transport: 'wifi_direct', device_key: 'k1', online: true, active: false }, 2),
    { iconName: 'wifiDirect', state: 'standby', tipText: '无线直连 · 备用' },
  );
  assert.deepEqual(
    channelIconInfo({ transport: 'wifi_direct', device_key: 'k1', online: false, active: false }, 2),
    { iconName: 'wifiDirect', state: 'offline', tipText: '无线直连 · 离线' },
  );

  const chips = formatAgentCapacity({
    online: true,
    capacity: {
      total_used: 1,
      total_limit: 8,
      transports: [{ transport: 'wifi_direct', used: 1, limit: 1 }],
    },
  });
  assert.deepEqual(chips, [
    { transport: 'wifi_direct', label: '无线直连', used: 1, limit: 1, full: true, text: '无线直连 1 / 1' },
  ]);
});

test('宿主状态到中文简短文案与能力标志映射覆盖全部 9 种状态且不含技术术语', () => {
  const forbiddenTerms = ['SSID', 'BSSID', 'WPA2', 'SoftAP', 'DHCP', 'SNMP', 'NIC', 'NetworkManager', 'D-Bus', '9100', '本机代理', '暂无', '！'];
  const cases = [
    ['ready', { canScan: true, canConnect: true, notice: '', scanTip: '扫描无线直连' }],
    ['location_permission_denied', { canScan: false, canConnect: true, notice: '位置权限关闭，开启后可自动发现', scanTip: '需开启系统位置权限' }],
    ['wireless_uplink_disabled', { canScan: false, canConnect: false, notice: '仅无线上网，直连已关闭', scanTip: '仅无线上网已关闭' }],
    ['uplink_unknown', { canScan: false, canConnect: false, notice: '无法确认联网方式', scanTip: '无法确认联网方式' }],
    ['no_dedicated_nic', { canScan: false, canConnect: false, notice: '直连需独立无线网卡', scanTip: '直连需独立无线网卡' }],
    ['user_wifi_busy', { canScan: false, canConnect: false, notice: '无线网卡已被占用', scanTip: '无线网卡已被占用' }],
    ['permission_denied', { canScan: false, canConnect: false, notice: '代理缺少网络权限', scanTip: '代理缺少网络权限' }],
    ['nm_unavailable', { canScan: false, canConnect: false, notice: '当前系统不支持无线直连', scanTip: '当前系统不支持无线直连' }],
    ['unsupported', { canScan: false, canConnect: false, notice: '当前系统不支持无线直连', scanTip: '当前系统不支持无线直连' }],
  ];
  for (const [status, expected] of cases) {
    const info = wifiDirectHostStatusInfo(status, { online: true, supported: true });
    assert.equal(info.canScan, expected.canScan, status);
    assert.equal(info.canConnect, expected.canConnect, status);
    assert.equal(info.notice, expected.notice, status);
    assert.equal(info.scanTip, expected.scanTip, status);
    assert.ok([...info.notice].length <= 15, `notice > 15 chars for ${status}: ${info.notice}`);
    assert.ok([...info.scanTip].length <= 12, `scanTip > 12 chars for ${status}: ${info.scanTip}`);
    assert.ok(!info.notice.endsWith('。'), `trailing period in notice for ${status}`);
    for (const term of forbiddenTerms) {
      assert.ok(!info.notice.includes(term), `${status} notice leaks ${term}`);
      assert.ok(!info.scanTip.includes(term), `${status} scanTip leaks ${term}`);
    }
  }

  const offline = wifiDirectHostStatusInfo('ready', { online: false, supported: true });
  assert.equal(offline.canScan, false);
  assert.equal(offline.canConnect, false);
  assert.equal(offline.scanTip, '代理离线');

  const legacy = wifiDirectHostStatusInfo(null, { online: true, supported: false });
  assert.equal(legacy.supported, false);
  assert.equal(legacy.notice, '');
});

test('凭据状态映射、默认密码不强制输入、双通道分组与行操作菜单', () => {
  const openInfo = wifiDirectCredentialInfo({ credential_state: 'not_required', security: 'open', connected: true });
  assert.equal(openInfo.badgeText, '免密直连');
  assert.equal(openInfo.needsPassword, false);
  assert.equal(openInfo.canEditPassword, false);
  assert.equal(openInfo.canClearPassword, false);
  assert.equal(openInfo.canDisconnect, true);

  const defaultInfo = wifiDirectCredentialInfo({ credential_state: 'factory_default_available', security: 'wpa2_psk', connected: false });
  assert.equal(defaultInfo.badgeText, '自动连接');
  assert.equal(defaultInfo.needsPassword, false);
  assert.equal(defaultInfo.autoDefault, true);

  const reqInfo = wifiDirectCredentialInfo({ credential_state: 'required', security: 'wpa2_psk', connected: false });
  assert.equal(reqInfo.badgeText, '待输入密码');
  assert.equal(reqInfo.needsPassword, true);

  const authFailInfo = wifiDirectCredentialInfo({ credential_state: 'auth_failed', security: 'wpa2_psk', connected: false });
  assert.equal(authFailInfo.badgeText, '连接密码错误');
  assert.equal(authFailInfo.needsPassword, true);

  const cfgInfo = wifiDirectCredentialInfo({ credential_state: 'configured', security: 'wpa2_psk', connected: true });
  assert.equal(cfgInfo.badgeText, '已设密码');
  assert.equal(cfgInfo.hasSavedPassword, true);
  assert.equal(cfgInfo.canClearPassword, true);
  assert.equal(cfgInfo.canDisconnect, true);

  const agent = {
    agent_id: 'ag-1',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
    selection_unknown: false,
    selected_devices: [
      { transport: 'usb', device_key: '04f9-2085-sn-1' },
      { transport: 'wifi_direct', device_key: 'wifi-020000007001' },
      { transport: 'wifi_direct', device_key: 'wifi-020000007002' },
      { transport: 'wifi_direct', device_key: 'wifi-020000007099' },
    ],
    devices: [
      {
        device_key: '04f9-2085-sn-1',
        transport: 'usb',
        online: true,
        printer_id: 'p-1',
        printer_name: 'PT-P950NW-0001',
        manufacturer: 'Brother',
        model: 'PT-P950NW',
      },
      {
        device_key: 'wifi-020000007001',
        transport: 'wifi_direct',
        online: true,
        printer_id: 'p-1',
        printer_name: 'PT-P950NW-0001',
        manufacturer: 'Brother',
        model: 'PT-P950NW',
        wifi_direct: {
          ssid: 'DIRECT-7001_PT-P950NW',
          security: 'wpa2_psk',
          credential_state: 'configured',
          connected: true,
        },
      },
      {
        device_key: 'wifi-020000007002',
        transport: 'wifi_direct',
        online: true,
        printer_id: null,
        adapter: 'brother_tdrj',
        model: 'RJ-4255WB',
        wifi_direct: {
          ssid: 'DIRECT-7002_RJ-4255WB',
          security: 'wpa2_psk',
          credential_state: 'required',
          connected: false,
        },
      },
    ],
    printers: [
      {
        id: 'p-1',
        name: 'PT-P950NW-0001',
        manufacturer: 'Brother',
        model: 'PT-P950NW',
        endpoint: 'agent://ag-1/usb/04f9-2085-sn-1',
        status: 'agent_busy',
        agent_channels: [
          { transport: 'usb', device_key: '04f9-2085-sn-1', online: true, active: true },
          { transport: 'wifi_direct', device_key: 'wifi-020000007001', online: true, active: false },
        ],
      },
      {
        id: 'p-detached',
        name: 'QL-810W-0002',
        manufacturer: 'Brother',
        model: 'QL-810W',
        endpoint: 'agent://ag-1/wifi_direct/wifi-020000007099',
        status: 'offline',
      },
    ],
  };

  assert.equal(agentSupportsWifiDirect(agent), true);
  assert.equal(agentCanCallWifiDirectApi(agent), true);

  const rows = groupAgentDialogRows(agent);
  assert.equal(rows.length, 3);
  assert.equal(rows[0].kind, 'registered');
  assert.equal(rows[0].status, 'agent_busy');
  assert.equal(rows[0].channels.length, 2);
  assert.equal(rows[0].wifi_direct_device?.device_key, 'wifi-020000007001');
  assert.deepEqual(
    wifiDirectRowActions(rows[0], agent).map((a) => a.label),
    ['修改密码', '断开连接', '清除密码'],
  );

  assert.equal(rows[1].kind, 'candidate');
  assert.deepEqual(
    wifiDirectRowActions(rows[1], agent).map((a) => a.label),
    ['输入密码'],
  );

  assert.equal(rows[2].kind, 'detached');
  assert.deepEqual(
    wifiDirectRowActions(rows[2], agent).map((a) => a.label),
    ['清除密码'],
  );

  // Offline or legacy agent exposes no control actions.
  assert.deepEqual(wifiDirectRowActions(rows[0], { ...agent, online: false }), []);
  assert.deepEqual(wifiDirectRowActions(rows[0], { ...agent, features: [] }), []);
});

test('S5: 网页直连扫描与清除密码按钮严格跟随当前已选设备', () => {
  const detachedRow = {
    kind: 'detached',
    printer_id: 'p-old-wifi',
    name: 'QL-810W-OLD',
    endpoint: 'agent://ag1/wifi_direct/020000007099',
    channels: [{ transport: 'wifi_direct', state: 'offline' }],
  };
  const agentDeselected = {
    agent_id: 'ag1',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
    selection_unknown: false,
    selected_devices: [{ transport: 'usb', device_key: '04f9-2086-sn-1' }],
  };
  assert.equal(agentHasSelectedWifiDevice(agentDeselected, [detachedRow]), false);
  assert.equal(isWifiDeviceSelectedOnAgent(agentDeselected, '020000007099'), false);
  assert.deepEqual(wifiDirectRowActions(detachedRow, agentDeselected), []);
  assert.doesNotMatch(
    renderWifiDirectToolbarHtml(agentDeselected, {
      hasWifiDevices: agentHasSelectedWifiDevice(agentDeselected, [detachedRow]),
    }),
    /data-wifi-scan/,
  );

  // Missing selection fields (omitted or null) must also be treated as unknown: hide scan &
  // credential actions instead of falling back to historical rows.
  const agentMissingSelection = {
    agent_id: 'ag1',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
  };
  assert.equal(agentHasSelectedWifiDevice(agentMissingSelection, [detachedRow]), false);
  assert.equal(isWifiDeviceSelectedOnAgent(agentMissingSelection, '020000007099'), false);
  assert.deepEqual(wifiDirectRowActions(detachedRow, agentMissingSelection), []);
  assert.doesNotMatch(
    renderWifiDirectToolbarHtml(agentMissingSelection, {
      hasWifiDevices: agentHasSelectedWifiDevice(agentMissingSelection, [detachedRow]),
    }),
    /data-wifi-scan/,
  );

  // `selection_unknown` omitted with array present must also fail closed until explicitly false.
  const agentUnknownFlagOmitted = {
    agent_id: 'ag1',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'ready',
    selected_devices: [{ transport: 'wifi_direct', device_key: '020000007099' }],
  };
  assert.equal(agentHasSelectedWifiDevice(agentUnknownFlagOmitted, [detachedRow]), false);
  assert.equal(isWifiDeviceSelectedOnAgent(agentUnknownFlagOmitted, '020000007099'), false);

  // Unknown selection state (corrupt file) also hides scan and clear-password controls.
  const agentUnknown = {
    ...agentDeselected,
    selection_unknown: true,
    selected_devices: [{ transport: 'wifi_direct', device_key: '020000007099' }],
  };
  assert.equal(agentHasSelectedWifiDevice(agentUnknown, [detachedRow]), false);
  assert.deepEqual(wifiDirectRowActions(detachedRow, agentUnknown), []);

  // Currently selected Wi-Fi Direct device restores both scan and detached clear-password.
  const agentSelected = {
    ...agentDeselected,
    selected_devices: [{ transport: 'wifi_direct', device_key: '020000007099' }],
  };
  assert.equal(agentHasSelectedWifiDevice(agentSelected, [detachedRow]), true);
  assert.deepEqual(
    wifiDirectRowActions(detachedRow, agentSelected).map((a) => a.kind),
    ['clear_password'],
  );
  assert.match(
    renderWifiDirectToolbarHtml(agentSelected, {
      hasWifiDevices: agentHasSelectedWifiDevice(agentSelected, [detachedRow]),
    }),
    /data-wifi-scan/,
  );
});

test('密码校验不回显，以及全部有效无线直连管理接口请求体构造', () => {
  const shortSecret = 'abc12';
  const shortRes = validateWifiPassphrase(shortSecret, { required: true });
  assert.equal(shortRes.ok, false);
  assert.equal(shortRes.error, '密码需为 8 至 63 位');
  assert.ok(!shortRes.error.includes(shortSecret));

  assert.deepEqual(validateWifiPassphrase('', { required: true }), { ok: false, error: '请输入设备连接密码' });
  assert.deepEqual(validateWifiPassphrase('', { required: false }), { ok: true, error: '' });
  assert.deepEqual(validateWifiPassphrase('valid pass 123', { required: true }), { ok: true, error: '' });
  assert.equal(validateWifiPassphrase('中文密码1234', { required: true }).ok, false);
  assert.equal(validateWifiPassphrase('x'.repeat(64), { required: true }).ok, false);

  // 1) POST /api/agents/{id}/wifi-direct/credential
  assert.deepEqual(
    buildSetCredentialPayload({
      device_key: 'wifi-020000007001',
      ssid: 'DIRECT-7001_QL-810W',
      password: 'TestPassWord1',
      adapter: 'brother_ql',
      model: 'QL-810W',
      verify: true,
    }),
    {
      device_key: 'wifi-020000007001',
      ssid: 'DIRECT-7001_QL-810W',
      password: 'TestPassWord1',
      adapter: 'brother_ql',
      model: 'QL-810W',
      verify: true,
    },
  );
  // Partial adapter without model must be omitted (backend rejects unmatched pair).
  assert.deepEqual(
    buildSetCredentialPayload({ device_key: 'wifi-1', password: 'TestPassWord1', adapter: 'brother_ql' }),
    { device_key: 'wifi-1', password: 'TestPassWord1', verify: true },
  );

  // 2) POST /api/agents/{id}/wifi-direct/scan (tightened to selected devices only by default)
  assert.deepEqual(buildScanPayload(), { include_unrecognized: false });
  assert.deepEqual(buildScanPayload({ include_unrecognized: true }), { include_unrecognized: true });

  // 3) POST /api/agents/{id}/wifi-direct/disconnect
  assert.deepEqual(buildDisconnectPayload(), {});
  assert.deepEqual(buildDisconnectPayload({ device_key: 'wifi-020000007001' }), { device_key: 'wifi-020000007001' });
  assert.deepEqual(buildDisconnectPayload({ adapter_id: 'wifi:wlan1' }), { adapter_id: 'wifi:wlan1' });

  // 4) DELETE /api/agents/{id}/wifi-direct/credential/{device_key}
  assert.equal(
    clearCredentialPath('ag/1', 'wifi 01'),
    '/api/agents/ag%2F1/wifi-direct/credential/wifi%2001',
  );

  const confirm = clearPasswordConfirmCopy('QL-810W');
  assert.equal(confirm.danger, true);
  assert.equal(confirm.confirm, '清除密码');
  assert.ok([...confirm.message].length <= 20);
});

test('工具栏与空列表渲染：移除网页手动添加入口，扫描仅对已有直连设备可用，纯无线与位置权限状态均简短提示', () => {
  const locDeniedAgent = {
    agent_id: 'ag-loc',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'location_permission_denied',
  };
  const barEmpty = renderWifiDirectToolbarHtml(locDeniedAgent, { hasWifiDevices: false });
  assert.match(barEmpty, /位置权限关闭，开启后可自动发现/);
  assert.doesNotMatch(barEmpty, /data-wifi-manual-add/);
  assert.doesNotMatch(barEmpty, /data-wifi-scan/);

  const barWithDevices = renderWifiDirectToolbarHtml(locDeniedAgent, { hasWifiDevices: true });
  assert.match(barWithDevices, /data-tip="需开启系统位置权限"/);
  assert.match(barWithDevices, /data-wifi-scan disabled/);
  assert.doesNotMatch(barWithDevices, /data-wifi-manual-add/);

  const pureWlanAgent = {
    agent_id: 'ag-wlan',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'wireless_uplink_disabled',
  };
  const wlanBar = renderWifiDirectToolbarHtml(pureWlanAgent, { hasWifiDevices: true });
  assert.match(wlanBar, /仅无线上网，直连已关闭/);
  assert.match(wlanBar, /data-tip="仅无线上网已关闭"/);
  assert.match(wlanBar, /data-wifi-scan disabled/);
  assert.doesNotMatch(wlanBar, /data-wifi-manual-add/);

  const unknownAgent = {
    agent_id: 'ag-unk',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'uplink_unknown',
  };
  const unkBar = renderWifiDirectToolbarHtml(unknownAgent, { hasWifiDevices: false });
  assert.match(unkBar, /无法确认联网方式/);
  assert.doesNotMatch(unkBar, /data-wifi-manual-add/);

  const noNicAgent = {
    agent_id: 'ag-no-nic',
    online: true,
    features: ['wifi_direct'],
    wifi_direct_status: 'no_dedicated_nic',
  };
  const noNicBar = renderWifiDirectToolbarHtml(noNicAgent, { hasWifiDevices: true });
  assert.match(noNicBar, /直连需独立无线网卡/);
  assert.match(noNicBar, /data-wifi-scan disabled/);
  assert.doesNotMatch(noNicBar, /data-wifi-manual-add/);

  const legacyAgent = { agent_id: 'ag-old', online: true, features: [], wifi_direct_status: null };
  assert.equal(renderWifiDirectToolbarHtml(legacyAgent, { hasWifiDevices: false }), '');
});

test('密码不回显、不写浏览器存储、不写日志，且弹窗提交后立即清空密码框', async () => {
  // Static security audit of Wi-Fi Direct web modules.
  for (const rel of ['web/agent-wifi-direct.js', 'web/agent-wifi-direct-ui.js', 'web/app-agents.js']) {
    const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    assert.doesNotMatch(src, /\b(?:localStorage|sessionStorage|indexedDB)\b/, `${rel} must not use browser storage`);
    assert.doesNotMatch(src, /\bconsole\./, `${rel} must not log to console`);
    for (const m of src.matchAll(/<input\b[^>]*type="password"[^>]*>/g)) {
      assert.match(m[0], /autocomplete="new-password"/, `${rel}: password input must set autocomplete="new-password"`);
      assert.doesNotMatch(m[0], /\bvalue=/, `${rel}: password input must never prefill value`);
    }
    assert.doesNotMatch(src, /type\s*=\s*['"]text['"]/, `${rel} must not toggle password visibility to plaintext`);
  }

  // Runtime DOM test: submitting password clears input immediately and never leaks secret into toast/error/DOM.
  const createdDialogs = [];
  const fakeInput = (id) => ({
    id,
    value: '',
    required: false,
    placeholder: '',
    focused: false,
    focus() { this.focused = true; },
    addEventListener() {},
  });
  const makeDialogStub = () => {
    const fields = {
      '#wifi-pw-input': fakeInput('wifi-pw-input'),
      '#wifi-pw-model': null,
      '#wifi-pw-error': { textContent: '' },
      '#wifi-pw-form': { onsubmit: null },
      'button[type=submit]': { disabled: false },
    };
    const listeners = new Map();
    const el = {
      className: '',
      innerHTML: '',
      open: false,
      removed: false,
      querySelector(sel) { return fields[sel] ?? null; },
      addEventListener(type, fn) {
        if (!listeners.has(type)) listeners.set(type, []);
        listeners.get(type).push(fn);
      },
      showModal() { this.open = true; },
      close() {
        this.open = false;
        for (const fn of listeners.get('close') || []) fn();
      },
      remove() { this.removed = true; },
    };
    createdDialogs.push({ el, fields });
    return el;
  };

  const prevDocument = globalThis.document;
  globalThis.document = {
    createElement: () => makeDialogStub(),
    body: { append() {} },
  };
  try {
    const calls = [];
    const toasts = [];
    let refreshed = 0;
    const ctrl = mountAgentWifiDirect({
      api: async (url, method, body) => {
        calls.push({ url, method, body });
        if (calls.length === 1) throw new Error('连接密码错误');
        return { ok: true };
      },
      toast: (msg) => toasts.push(msg),
      refresh: async () => { refreshed += 1; },
      reloadAgents: async () => {},
      onDialogError: () => {},
    });

    ctrl.openPasswordDialog({
      agentId: 'ag-1',
      deviceKey: 'wifi-020000007001',
      ssid: 'DIRECT-7001_QL-810W',
      label: 'Brother QL-810W',
      adapter: 'brother_ql',
      model: 'QL-810W',
      allModels: SAMPLE_MODELS,
    });
    assert.equal(createdDialogs.length, 1);
    const { el, fields } = createdDialogs[0];
    assert.match(el.innerHTML, /type="password" autocomplete="new-password"/);

    // 1) Wrong password -> cleared immediately on submit, error does not echo secret.
    const badSecret = 'WrongTestSecret99';
    fields['#wifi-pw-input'].value = badSecret;
    await fields['#wifi-pw-form'].onsubmit({ preventDefault() {}, submitter: fields['button[type=submit]'] });
    assert.equal(fields['#wifi-pw-input'].value, '');
    assert.equal(fields['#wifi-pw-error'].textContent, '连接密码错误');
    assert.ok(!fields['#wifi-pw-error'].textContent.includes(badSecret));
    assert.equal(el.open, true);

    // 2) Correct password -> cleared immediately, sent to backend, modal closed and removed, toast free of secret.
    const okSecret = 'ValidTestSecret88';
    fields['#wifi-pw-input'].value = okSecret;
    await fields['#wifi-pw-form'].onsubmit({ preventDefault() {}, submitter: fields['button[type=submit]'] });
    assert.equal(fields['#wifi-pw-input'].value, '');
    assert.equal(el.open, false);
    assert.equal(el.removed, true);
    assert.equal(refreshed, 1);
    assert.deepEqual(toasts, ['已保存并连接']);
    assert.ok(!toasts.join(' ').includes(okSecret));
    assert.equal(calls[1].url, '/api/agents/ag-1/wifi-direct/credential');
    assert.equal(calls[1].method, 'POST');
    assert.equal(calls[1].body.password, okSecret);
    assert.equal(calls[1].body.verify, true);

    // 3) Scan & disconnect send exact request payloads (scan requests selected devices only).
    await ctrl.scan('ag-1');
    assert.equal(calls[2].url, '/api/agents/ag-1/wifi-direct/scan');
    assert.equal(calls[2].method, 'POST');
    assert.deepEqual(calls[2].body, { include_unrecognized: false });

    await ctrl.disconnect('ag-1', 'wifi-020000007001');
    assert.equal(calls[3].url, '/api/agents/ag-1/wifi-direct/disconnect');
    assert.equal(calls[3].method, 'POST');
    assert.deepEqual(calls[3].body, { device_key: 'wifi-020000007001' });

    // 4) Clear credential requires secondary confirmBox (cancel -> no DELETE; confirm -> DELETE).
    let confirmDecision = 'no';
    globalThis.document = {
      createElement: () => {
        const l = new Map();
        return {
          className: '',
          innerHTML: '',
          returnValue: '',
          addEventListener(t, fn) { if (!l.has(t)) l.set(t, []); l.get(t).push(fn); },
          showModal() {
            this.returnValue = confirmDecision;
            for (const fn of l.get('close') || []) fn();
          },
          remove() {},
        };
      },
      body: { append() {} },
    };
    const canceled = await ctrl.clearCredential('ag-1', 'wifi-020000007001', 'QL-810W');
    assert.equal(canceled, false);
    assert.equal(calls.length, 4);

    confirmDecision = 'yes';
    const cleared = await ctrl.clearCredential('ag-1', 'wifi-020000007001', 'QL-810W');
    assert.equal(cleared, true);
    assert.equal(calls.length, 5);
    assert.equal(calls[4].url, '/api/agents/ag-1/wifi-direct/credential/wifi-020000007001');
    assert.equal(calls[4].method, 'DELETE');
    assert.equal(toasts.at(-1), '已清除密码');
  } finally {
    globalThis.document = prevDocument;
  }

  // Dialog button order (V-15): primary submit button is always rightmost in .form-actions.
  const uiSrc = fs.readFileSync(path.join(ROOT, 'web/agent-wifi-direct-ui.js'), 'utf8');
  for (const m of uiSrc.matchAll(/<div class="form-actions">([\s\S]*?)<\/div>/g)) {
    const buttons = [...m[1].matchAll(/<button\b[^>]*>[\s\S]*?<\/button>/g)].map((b) => b[0]);
    assert.ok(buttons.length >= 2);
    assert.equal(buttons.findIndex((b) => /\bprimary\b/.test(b)), buttons.length - 1);
  }
});
