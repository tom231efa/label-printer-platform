import test from 'node:test';
import assert from 'node:assert/strict';
import {
  activePrinterTransport,
  agentIdFromEndpoint,
  agentModelsForTransport,
  agentUsbModels,
  buildInstallCommands,
  canCancelQl2Printer,
  canDeviceSettingsPrinter,
  canTapeFeedPrinter,
  channelIconInfo,
  formatAgentOs,
  groupAgentDialogRows,
  isAgentBleModel,
  isAgentBtClassicModel,
  isAgentEndpoint,
  isAgentSupportedModel,
  isAgentUsbModel,
  pendingAgentDeviceCount,
  printerChannels,
  transportFromEndpoint,
} from '../web/agent-helpers.js';
import { modelStatusInfo } from '../web/catalog-filter.js';
import { icon } from '../web/icons.js';

test('一键安装命令按当前站点 origin 与配对码精确拼接，缺失脚本的系统自动隐藏', () => {
  const origin = 'http://192.0.2.5:8080';
  const code = 'ABCD-1234-EF56';
  const both = buildInstallCommands(origin, code, { linux: true, windows: true });
  assert.equal(
    both.linux,
    'curl -fsSL http://192.0.2.5:8080/agent/install.sh | sudo sh -s -- --server http://192.0.2.5:8080 --code ABCD-1234-EF56',
  );
  assert.equal(
    both.windows,
    'powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((irm http://192.0.2.5:8080/agent/install.ps1))) -Server http://192.0.2.5:8080 -Code ABCD-1234-EF56"',
  );

  // 去除末尾多余斜杠
  const trailing = buildInstallCommands('https://labels.example.com///', code, { linux: true, windows: false });
  assert.equal(
    trailing.linux,
    'curl -fsSL https://labels.example.com/agent/install.sh | sudo sh -s -- --server https://labels.example.com --code ABCD-1234-EF56',
  );
  assert.equal(trailing.windows, null);

  const winOnly = buildInstallCommands(origin, code, { linux: false, windows: true });
  assert.equal(winOnly.linux, null);
  assert.ok(winOnly.windows.includes('-Code ABCD-1234-EF56'));

  const none = buildInstallCommands(origin, code, { linux: false, windows: false });
  assert.deepEqual(none, { linux: null, windows: null });

  assert.deepEqual(buildInstallCommands('', code, { linux: true, windows: true }), { linux: null, windows: null });
  assert.deepEqual(buildInstallCommands(origin, '   ', { linux: true, windows: true }), { linux: null, windows: null });
});

test('代理地址识别与 agent_id 提取', () => {
  assert.equal(isAgentEndpoint('agent://abc-123/usb/04b8-0705-sn-001'), true);
  assert.equal(agentIdFromEndpoint('agent://abc-123/usb/04b8-0705-sn-001'), 'abc-123');
  assert.equal(isAgentEndpoint('tcp://192.0.2.50:9100'), false);
  assert.equal(agentIdFromEndpoint('tcp://192.0.2.50:9100'), '');
  assert.equal(isAgentEndpoint('ipp://192.0.2.50/ipp/print'), false);
  assert.equal(isAgentEndpoint(null), false);
});

test('支持 USB 代理的 Brother PT / QL / TD-RJ / FBPL / VC-500W 与 Epson 机型可参与代理设备登记', () => {
  const sample = [
    { native: true, adapter: 'brother_raster', model: 'PT-P950NW', connections: { usb: true, lan: true }, agent_identifiers: { usb: { vid: 0x04f9 } } },
    { native: true, adapter: 'brother_raster', model: 'PT-P300BT', connections: { usb: false, bluetooth: true }, agent_identifiers: { usb: null } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-Z5000', connections: { usb: true, lan: true }, agent_identifiers: { usb: { vid: 0x04b8 } } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-C410', connections: { usb: false, bluetooth: true }, agent_identifiers: { usb: null } },
    { native: true, adapter: 'brother_ql', model: 'QL-820NWB', connections: { usb: true, lan: true }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x209d } } },
    { native: true, adapter: 'brother_tdrj', model: 'TD-2020', connections: { usb: true, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x205d } } },
    { native: true, adapter: 'brother_fbpl', model: 'RJ-2035B', connections: { usb: true, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x2114, model_token: 'RJ-2035B' } } },
    { native: true, adapter: 'brother_vc500w', model: 'VC-500W', connections: { usb: true, wifi: true }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x20b0 } } },
    { native: false, adapter: 'brother_raster', model: 'PT-UNKNOWN', connections: { usb: true }, agent_identifiers: { usb: {} } },
  ];
  assert.deepEqual(
    agentUsbModels(sample).map((m) => m.model),
    ['PT-P950NW', 'LW-Z5000', 'QL-820NWB', 'TD-2020', 'RJ-2035B', 'VC-500W'],
  );
  assert.equal(isAgentUsbModel(sample[0]), true);
  assert.equal(isAgentUsbModel(sample[1]), false);
  assert.equal(isAgentUsbModel(sample[4]), true);
  assert.equal(isAgentUsbModel(sample[5]), true);
  assert.equal(isAgentUsbModel(sample[6]), true);
  assert.equal(isAgentUsbModel(sample[7]), true);
  assert.equal(isAgentUsbModel(sample[8]), false);
});

test('操作系统与待登记设备数格式化', () => {
  assert.equal(formatAgentOs('linux', 'x86_64'), 'Linux · x86_64');
  assert.equal(formatAgentOs('windows', 'x86_64'), 'Windows · x86_64');
  assert.equal(formatAgentOs('macos', 'aarch64'), 'macOS · aarch64');
  assert.equal(formatAgentOs('', ''), '未知');

  assert.equal(pendingAgentDeviceCount({ pending_device_count: 2 }), 2);
  assert.equal(pendingAgentDeviceCount({ devices: [{ printer_id: 'p1' }, { printer_id: null }] }), 1);
  assert.equal(pendingAgentDeviceCount({}), 0);
});

test('经典蓝牙与全系列 USB 机型范围与机型表状态：支持全系列经典蓝牙与 VC-500W USB', () => {
  const sample = [
    { native: true, adapter: 'brother_raster', model: 'PT-P300BT', requires_local_agent: true, connections: { usb: false, bluetooth_classic: true, ble: false }, agent_identifiers: { usb: null, bluetooth_classic: { spp_uuid: '00001101-0000-1000-8000-00805F9B34FB' } } },
    { native: true, adapter: 'brother_raster', model: 'PT-P710BT', requires_local_agent: true, connections: { usb: true, bluetooth_classic: true, ble: false }, agent_identifiers: { usb: { vid: 0x04f9 }, bluetooth_classic: { spp_uuid: '00001101-0000-1000-8000-00805F9B34FB' } } },
    { native: true, adapter: 'brother_raster', model: 'PT-P320BT', requires_local_agent: true, connections: { usb: false, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: null, bluetooth_classic: null, ble: {} } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-C410', requires_local_agent: true, connections: { usb: false, bluetooth_classic: true, ble: false }, agent_identifiers: { usb: null, bluetooth_classic: { status_command: 'Q' } } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-C610', requires_local_agent: true, connections: { usb: false, bluetooth_classic: true, ble: false }, agent_identifiers: { usb: null, bluetooth_classic: { status_command: 'I' } } },
    { native: true, adapter: 'brother_ql', model: 'QL-820NWB', requires_local_agent: false, connections: { usb: true, bluetooth_classic: true, lan: true }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x209d }, bluetooth_classic: {} } },
    { native: true, adapter: 'brother_ql', model: 'QL-800', requires_local_agent: true, connections: { usb: true, bluetooth_classic: false, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x209b }, bluetooth_classic: null } },
    { native: true, adapter: 'brother_tdrj', model: 'TD-2310D (203 dpi)', requires_local_agent: true, connections: { usb: true, bluetooth_classic: false, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x220d }, bluetooth_classic: null } },
    { native: true, adapter: 'brother_tdrj', model: 'RJ-4230B', requires_local_agent: true, connections: { usb: true, bluetooth_classic: true, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x20c1 }, bluetooth_classic: {} } },
    { native: true, adapter: 'brother_fbpl', model: 'RJ-2035B', requires_local_agent: true, connections: { usb: true, bluetooth_classic: true, lan: false }, agent_identifiers: { usb: { vid: 0x04f9, pid: 0x2114, model_token: 'RJ-2035B' }, bluetooth_classic: {} } },
    { native: true, adapter: 'brother_raster', model: 'PT-9800PCN', requires_local_agent: false, connections: { usb: true, lan: true, wifi: false, bluetooth_classic: false, ble: false }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x202e] }, bluetooth_classic: null, ble: null } },
    { native: false, adapter: 'brother_raster', model: 'PT-UNLISTED', requires_local_agent: false, connections: { usb: true, lan: true }, agent_identifiers: null },
  ];

  assert.deepEqual(
    agentModelsForTransport(sample, 'bt_classic').map((m) => m.model),
    ['PT-P300BT', 'PT-P710BT', 'LW-C410', 'LW-C610', 'QL-820NWB', 'RJ-4230B', 'RJ-2035B'],
  );
  assert.deepEqual(
    agentModelsForTransport(sample, 'ble').map((m) => m.model),
    ['PT-P320BT'],
  );
  assert.equal(isAgentBtClassicModel(sample[0]), true);
  assert.equal(isAgentSupportedModel(sample[0]), true);
  assert.equal(isAgentBleModel(sample[2]), true);
  assert.equal(isAgentSupportedModel(sample[2]), true);
  for (const idx of [5, 8, 9]) {
    assert.equal(isAgentUsbModel(sample[idx]), true, sample[idx].model);
    assert.equal(isAgentBtClassicModel(sample[idx]), true, sample[idx].model);
    assert.equal(isAgentSupportedModel(sample[idx]), true, sample[idx].model);
  }
  for (const idx of [6, 7]) {
    assert.equal(isAgentUsbModel(sample[idx]), true, sample[idx].model);
    assert.equal(isAgentBtClassicModel(sample[idx]), false, sample[idx].model);
  }

  assert.equal(modelStatusInfo(sample[0]).code, 'local_agent');
  assert.equal(modelStatusInfo(sample[0]).text, '代理');
  assert.equal(modelStatusInfo(sample[3]).code, 'local_agent');
  assert.equal(modelStatusInfo(sample[4]).code, 'local_agent');
  assert.equal(modelStatusInfo(sample[2]).code, 'local_agent');
  assert.equal(modelStatusInfo(sample[2]).text, '代理');
  assert.equal(modelStatusInfo(sample[5]).code, 'supported');
  for (const idx of [6, 7, 8, 9]) {
    const info = modelStatusInfo(sample[idx]);
    assert.equal(info.code, 'local_agent', sample[idx].model);
    assert.equal(info.text, '代理', sample[idx].model);
    assert.equal(info.tone, 'good', sample[idx].model);
  }
  assert.equal(isAgentUsbModel(sample[10]), true);
  assert.equal(isAgentBtClassicModel(sample[10]), false);
  assert.equal(modelStatusInfo(sample[10]).code, 'supported');
  assert.equal(modelStatusInfo(sample[11]).code, 'unsupported');

  // Unsupported Epson-only ops stay hidden for QL / TD-RJ / FBPL / VC-500W agent printers.
  for (const adapter of ['brother_ql', 'brother_tdrj', 'brother_fbpl', 'brother_vc500w']) {
    const p = { id: `p-${adapter}`, adapter, endpoint: 'agent://ag1/usb/04f9-209b-sn-1', status: 'ready' };
    assert.equal(canTapeFeedPrinter(p), false);
    assert.equal(canDeviceSettingsPrinter(p, false), false);
  }
});

test('Brother QL2 USB 与经典蓝牙代理支持：USB-only 显示代理，BT 机型同时开放蓝牙与取消打印', () => {
  const ql2Models = [
    { native: true, adapter: 'brother_ql2', model: 'QL-2010', requires_local_agent: true, connections: { usb: true, lan: false, wifi: false, bluetooth_classic: false, ble: false }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x2227] }, bluetooth_classic: null } },
    { native: true, adapter: 'brother_ql2', model: 'QL-2110', requires_local_agent: true, connections: { usb: true, lan: false, wifi: false, bluetooth_classic: false, ble: false }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x2228] }, bluetooth_classic: null } },
    { native: true, adapter: 'brother_ql2', model: 'QL-4110', requires_local_agent: true, connections: { usb: true, lan: false, wifi: false, bluetooth_classic: false, ble: false }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x222b] }, bluetooth_classic: null } },
    { native: true, adapter: 'brother_ql2', model: 'QL-2150NWB', requires_local_agent: false, connections: { usb: true, lan: true, wifi: true, bluetooth_classic: true, ble: true }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x222a] }, bluetooth_classic: { spp_uuid: '00001101-0000-1000-8000-00805F9B34FB' } } },
    { native: true, adapter: 'brother_ql2', model: 'QL-4150NWB', requires_local_agent: false, connections: { usb: true, lan: true, wifi: true, bluetooth_classic: true, ble: true }, agent_identifiers: { usb: { vid: 0x04f9, pids: [0x222c] }, bluetooth_classic: { spp_uuid: '00001101-0000-1000-8000-00805F9B34FB' } } },
  ];

  for (const m of ql2Models) {
    assert.equal(isAgentUsbModel(m), true, m.model);
    assert.equal(isAgentSupportedModel(m), true, m.model);
  }
  assert.deepEqual(
    agentModelsForTransport(ql2Models, 'usb').map((m) => m.model),
    ['QL-2010', 'QL-2110', 'QL-4110', 'QL-2150NWB', 'QL-4150NWB'],
  );
  assert.deepEqual(
    agentModelsForTransport(ql2Models, 'bt_classic').map((m) => m.model),
    ['QL-2150NWB', 'QL-4150NWB'],
  );

  for (const usbOnly of ql2Models.slice(0, 3)) {
    const info = modelStatusInfo(usbOnly);
    assert.equal(info.code, 'local_agent', usbOnly.model);
    assert.equal(info.text, '代理', usbOnly.model);
  }
  assert.equal(modelStatusInfo(ql2Models[3]).code, 'supported');

  assert.equal(canCancelQl2Printer({ adapter: 'brother_ql2', endpoint: 'tcp://192.0.2.50:9100' }), true);
  assert.equal(canCancelQl2Printer({ adapter: 'brother_ql2', endpoint: 'agent://ag1/usb/04f9-2228-sn-1' }), true);
  assert.equal(canCancelQl2Printer({ adapter: 'brother_ql2', endpoint: 'agent://ag1/bt_classic/020000000001' }), true);
  assert.equal(canCancelQl2Printer({ adapter: 'brother_ql', endpoint: 'agent://ag1/usb/04f9-209b-sn-1' }), false);
});

test('经典蓝牙通道图标、操作隐藏、双通道分组与原创 SVG 图标', () => {
  assert.equal(transportFromEndpoint('agent://ag1/bt_classic/020000000001'), 'bt_classic');
  assert.equal(transportFromEndpoint('agent://ag1/usb/04f9-209d-sn-1'), 'usb');
  assert.equal(transportFromEndpoint('tcp://192.0.2.5:9100'), '');

  const dualUsbActive = {
    id: 'p-dual',
    adapter: 'epson_labelworks',
    endpoint: 'agent://ag1/usb/04b8-0705-sn-1',
    status: 'ready',
    active_transport: 'usb',
    agent_channels: [
      { transport: 'usb', device_key: '04b8-0705-sn-1', online: true, active: true },
      { transport: 'bt_classic', device_key: '020000000001', online: true, active: false },
    ],
  };
  assert.equal(activePrinterTransport(dualUsbActive), 'usb');
  assert.equal(canTapeFeedPrinter(dualUsbActive), true);
  assert.equal(canDeviceSettingsPrinter(dualUsbActive, true), true);
  assert.deepEqual(channelIconInfo(dualUsbActive.agent_channels[0], 2), {
    iconName: 'usb',
    state: 'active',
    tipText: 'USB · 使用中',
  });
  assert.deepEqual(channelIconInfo(dualUsbActive.agent_channels[1], 2), {
    iconName: 'bluetooth',
    state: 'standby',
    tipText: '蓝牙 · 备用',
  });

  const dualBtFallback = {
    ...dualUsbActive,
    active_transport: 'bt_classic',
    agent_channels: [
      { transport: 'usb', device_key: '04b8-0705-sn-1', online: false, active: false },
      { transport: 'bt_classic', device_key: '020000000001', online: true, active: true },
    ],
  };
  assert.equal(activePrinterTransport(dualBtFallback), 'bt_classic');
  assert.equal(canTapeFeedPrinter(dualBtFallback), false);
  assert.equal(canDeviceSettingsPrinter(dualBtFallback, true), false);
  assert.deepEqual(channelIconInfo(dualBtFallback.agent_channels[0], 2), {
    iconName: 'usb',
    state: 'offline',
    tipText: 'USB · 离线',
  });
  assert.deepEqual(channelIconInfo(dualBtFallback.agent_channels[1], 2), {
    iconName: 'bluetooth',
    state: 'active',
    tipText: '蓝牙 · 使用中',
  });

  const btOnly = {
    id: 'p-bt',
    adapter: 'epson_labelworks',
    endpoint: 'agent://ag1/bt_classic/020000000002',
    status: 'ready',
  };
  assert.equal(printerChannels(btOnly).length, 1);
  assert.equal(activePrinterTransport(btOnly), 'bt_classic');
  assert.equal(canTapeFeedPrinter(btOnly), false);
  assert.equal(canDeviceSettingsPrinter(btOnly, true), false);
  assert.deepEqual(channelIconInfo(printerChannels(btOnly)[0], 1), {
    iconName: 'bluetooth',
    state: 'active',
    tipText: '蓝牙',
  });

  const rows = groupAgentDialogRows({
    devices: [
      { device_key: '04b8-0705-sn-1', transport: 'usb', online: true, printer_id: 'p-dual', printer_name: 'LW-600P-0001', manufacturer: 'Epson', model: 'LW-600P' },
      { device_key: '020000000001', transport: 'bt_classic', online: true, printer_id: 'p-dual', printer_name: 'LW-600P-0001', manufacturer: 'Epson', model: 'LW-600P' },
      { device_key: '020000000009', transport: 'bt_classic', online: true, printer_id: null, model: 'PT-P710BT' },
    ],
    printers: [dualUsbActive],
  });
  assert.equal(rows.length, 2);
  assert.equal(rows[0].kind, 'registered');
  assert.equal(rows[0].channels.length, 2);
  assert.equal(rows[1].kind, 'candidate');

  assert.match(icon('usb'), /<svg[^>]+viewBox="0 0 20 20"/);
  assert.match(icon('bluetooth'), /<svg[^>]+viewBox="0 0 20 20"/);
  assert.match(icon('ble'), /<svg[^>]+viewBox="0 0 20 20"/);
});

test('BLE 通道图标、操作隐藏、双通道优先级与双模机型隔离', () => {
  const bleSample = [
    { native: true, adapter: 'brother_raster', model: 'PT-P320BT', requires_local_agent: true, connections: { usb: false, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: null, bluetooth_classic: null, ble: {} } },
    { native: true, adapter: 'brother_raster', model: 'PT-N25BT', requires_local_agent: true, connections: { usb: false, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: null, bluetooth_classic: null, ble: {} } },
    // Dual-mode Brother model with both BT Classic and BLE stays on BT Classic.
    { native: true, adapter: 'brother_raster', model: 'PT-P710BT', requires_local_agent: true, connections: { usb: true, bluetooth_classic: true, ble: true }, agent_identifiers: { usb: {}, bluetooth_classic: {}, ble: {} } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-C630', requires_local_agent: true, connections: { usb: true, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: {}, bluetooth_classic: null, ble: {} } },
    { native: true, adapter: 'epson_labelworks', model: 'LW-C650', requires_local_agent: true, connections: { usb: true, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: {}, bluetooth_classic: null, ble: {} } },
  ];

  assert.deepEqual(
    agentModelsForTransport(bleSample, 'ble').map((m) => m.model),
    ['PT-P320BT', 'PT-N25BT', 'LW-C630', 'LW-C650'],
  );
  assert.equal(isAgentBleModel(bleSample[2]), false);

  const bleOnly = {
    id: 'p-ble',
    adapter: 'epson_labelworks',
    endpoint: 'agent://ag1/ble/020000000105',
    status: 'ready',
  };
  assert.equal(transportFromEndpoint(bleOnly.endpoint), 'ble');
  assert.equal(printerChannels(bleOnly).length, 1);
  assert.equal(activePrinterTransport(bleOnly), 'ble');
  assert.equal(canTapeFeedPrinter(bleOnly), false);
  assert.equal(canDeviceSettingsPrinter(bleOnly, true), false);
  assert.deepEqual(channelIconInfo(printerChannels(bleOnly)[0], 1), {
    iconName: 'ble',
    state: 'active',
    tipText: 'BLE',
  });

  const dualUsbBle = {
    id: 'p-usb-ble',
    adapter: 'epson_labelworks',
    endpoint: 'agent://ag1/usb/04b8-0705-sn-9',
    status: 'ready',
    active_transport: 'ble',
    agent_channels: [
      { transport: 'usb', device_key: '04b8-0705-sn-9', online: false, active: false },
      { transport: 'ble', device_key: '020000000106', online: true, active: true },
    ],
  };
  assert.equal(canTapeFeedPrinter(dualUsbBle), false);
  assert.equal(canDeviceSettingsPrinter(dualUsbBle, true), false);
  assert.deepEqual(channelIconInfo(dualUsbBle.agent_channels[1], 2), {
    iconName: 'ble',
    state: 'active',
    tipText: 'BLE · 使用中',
  });
  assert.deepEqual(
    channelIconInfo({ transport: 'ble', device_key: '020000000106', online: true, active: false }, 2),
    { iconName: 'ble', state: 'standby', tipText: 'BLE · 备用' },
  );
  assert.deepEqual(
    channelIconInfo({ transport: 'ble', device_key: '020000000106', online: false, active: false }, 2),
    { iconName: 'ble', state: 'offline', tipText: 'BLE · 离线' },
  );

  const rows = groupAgentDialogRows({
    devices: [
      { device_key: '020000000107', transport: 'ble', online: false, printer_id: null, model: 'PT-P320BT' },
    ],
    printers: [],
  });
  assert.equal(rows.length, 1);
  assert.equal(rows[0].kind, 'candidate');
  assert.equal(rows[0].channels[0].transport, 'ble');
});
