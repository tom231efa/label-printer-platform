import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildSettingsPatch,
  buildWritePayload,
  describeSettingsReadState,
  deviceSettingsReadPath,
  deviceSettingsSupport,
  formatReadbackSummary,
  halfCutDepthToDevice,
  halfCutDepthToUi,
  halfCutTestPath,
  hasDeviceSettings,
  needsPowerOffConfirmation,
  needsUnverifiedModelConfirmation,
  powerOffLabel,
  powerOffToDevice,
} from '../web/device-settings.js';

test('半切深度设定在设备值 0–6 与界面档位 1–7 之间准确互转并拒绝越界', () => {
  for (let device = 0; device <= 6; device++) {
    assert.equal(halfCutDepthToUi(device), device + 1);
    assert.equal(halfCutDepthToDevice(device + 1), device);
    assert.equal(halfCutDepthToDevice(String(device + 1)), device);
  }
  for (const badDevice of [-1, 7, 1.5, NaN, null, undefined, '']) {
    assert.equal(halfCutDepthToUi(badDevice), null, String(badDevice));
  }
  for (const badUi of [0, 8, -1, 2.5, NaN, null, undefined, '']) {
    assert.equal(halfCutDepthToDevice(badUi), null, String(badUi));
  }
});

test('自动关机设备值 0–3 映射到四个官方选项并校验边界', () => {
  assert.equal(powerOffLabel(0), '关闭');
  assert.equal(powerOffLabel(1), '5 分钟');
  assert.equal(powerOffLabel(2), '15 分钟');
  assert.equal(powerOffLabel(3), '60 分钟');
  for (let v = 0; v <= 3; v++) {
    assert.equal(powerOffToDevice(v), v);
    assert.equal(powerOffToDevice(String(v)), v);
  }
  for (const bad of [-1, 4, 1.2, NaN, null, undefined, '']) {
    assert.equal(powerOffLabel(bad), null);
    assert.equal(powerOffToDevice(bad), null);
  }
});

test('设备设置能力取自机型表字段，不写死机型名并过滤非法链接', () => {
  const z5000 = {
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    proof: 'device',
    device_settings: {
      half_cut_depth: true,
      power_off: true,
      half_cut_depth_guide: 'https://download.epson.com.sg/LW/LW-Z5000_Z5010_ug_en_02.pdf#page=35',
      half_cut_test_print: true,
    },
  };
  assert.equal(hasDeviceSettings(z5000), true);
  assert.deepEqual(deviceSettingsSupport(z5000), {
    half_cut_depth: true,
    power_off: true,
    half_cut_depth_guide: 'https://download.epson.com.sg/LW/LW-Z5000_Z5010_ug_en_02.pdf#page=35',
    half_cut_test_print: true,
  });
  const noHalfCutTest = {
    device_settings: { half_cut_depth: true, power_off: false },
  };
  assert.equal(deviceSettingsSupport(noHalfCutTest).half_cut_test_print, false);
  const badGuide = {
    device_settings: { half_cut_depth: true, power_off: false, half_cut_depth_guide: 'javascript:alert(1)' },
  };
  assert.equal(deviceSettingsSupport(badGuide).half_cut_depth_guide, '');
  assert.equal(hasDeviceSettings({ adapter: 'epson_labelworks', model: 'LW-1000P', device_settings: null }), false);
  assert.equal(hasDeviceSettings({ adapter: 'brother_raster', model: 'PT-P950NW', device_settings: null }), false);
  assert.equal(hasDeviceSettings(null), false);
  assert.equal(halfCutTestPath('p/1'), '/api/printers/p%2F1/half-cut-test');
});

test('构建写入载荷只包含实际改动的支持项，且修改自动关机触发二次确认', () => {
  const support = { half_cut_depth: true, power_off: true };
  const loaded = { half_cut_depth: 1, power_off: 0 };

  // 无改动：空载荷。
  const unchanged = buildSettingsPatch(loaded, { half_cut_depth: 2, power_off: 0 }, support);
  assert.deepEqual(unchanged, {});
  assert.equal(needsPowerOffConfirmation(unchanged), false);

  // 仅修改半切深度：绝不附带 power_off。
  const depthOnly = buildSettingsPatch(loaded, { half_cut_depth: 4, power_off: 0 }, support);
  assert.deepEqual(depthOnly, { half_cut_depth: 3 });
  assert.equal(needsPowerOffConfirmation(depthOnly), false);

  // 仅修改自动关机：触发确认。
  const powerOnly = buildSettingsPatch(loaded, { half_cut_depth: 2, power_off: 2 }, support);
  assert.deepEqual(powerOnly, { power_off: 2 });
  assert.equal(needsPowerOffConfirmation(powerOnly), true);

  // 不支持的项目被忽略。
  const hcdOnlySupport = { half_cut_depth: true, power_off: false };
  assert.deepEqual(buildSettingsPatch(loaded, { half_cut_depth: 5, power_off: 1 }, hcdOnlySupport), { half_cut_depth: 4 });

  assert.equal(
    formatReadbackSummary([
      { item: 'half_cut_depth', value: 3 },
      { item: 'power_off', value: 2 },
    ]),
    '半切深度设定 4；自动关机 15 分钟',
  );
});

test('未实机验证机型写入设备设置前要求确认并附带 confirm_unverified_model，已验证机型行为不变', () => {
  assert.equal(needsUnverifiedModelConfirmation({ proof: 'device' }), false);
  assert.equal(needsUnverifiedModelConfirmation('device'), false);
  assert.equal(needsUnverifiedModelConfirmation({ proof: 'official' }), true);
  assert.equal(needsUnverifiedModelConfirmation('official'), true);
  assert.equal(needsUnverifiedModelConfirmation(null), true);

  assert.deepEqual(buildWritePayload({ half_cut_depth: 3 }, false), { half_cut_depth: 3 });
  assert.deepEqual(buildWritePayload({ half_cut_depth: 3 }, true), {
    half_cut_depth: 3,
    confirm_unverified_model: true,
  });
  assert.deepEqual(buildWritePayload({}, true), {});
});

test('实时读取使用显式 POST 路径，设备忙碌返回缓存时切换只读状态提示', () => {
  assert.equal(deviceSettingsReadPath('p/1'), '/api/printers/p%2F1/device-settings/read');
  assert.deepEqual(describeSettingsReadState({ cached: false, busy: false }), {
    status: '已读取当前设置',
    readOnly: false,
  });
  assert.deepEqual(describeSettingsReadState({ cached: true, busy: true }), {
    status: '设备忙碌，显示上次结果',
    readOnly: true,
  });
  assert.deepEqual(describeSettingsReadState({ cached: true, busy: false }), {
    status: '已显示上次结果',
    readOnly: false,
  });
});
