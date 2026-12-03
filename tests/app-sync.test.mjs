import test from 'node:test';
import assert from 'node:assert/strict';
import { apiErrorMessage, helpWithVersion, printerDeviceIssues, printerStatusBadge, queueHold, reportedWidth, setModels, tapeWidthText } from '../web/app-common.js';
import { preferredPrinter } from '../web/printer-linkage.js';
import { quickAutoLength } from '../web/quick-print.js';

test('同步只采用设备回报且该型号允许的带宽', () => {
  setModels([
    {
      adapter: 'brother_raster', model: 'PT-P950NW',
      widths: [4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36],
      widths_mm: [3.5, 5.2, 6, 9, 11.2, 12, 18, 21, 24, 31, 36],
      width_labels: [null, '5.2（热缩管 3:1）', null, null, '11.2（热缩管 3:1）', null, null, '21（FLe / 热缩管 3:1）', null, '31（热缩管 3:1）', null],
      copies_max: 1000,
    },
    { adapter: 'epson_labelworks', model: 'LW-Z5000', widths: [4, 6, 9, 12, 18, 24, 36, 50], widths_mm: [4, 6, 9, 12, 18, 24, 36, 50], copies_max: 1000 },
  ]);
  const brother = (capabilities, media_width_mm = 24) => ({ adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm, capabilities });
  assert.equal(reportedWidth(brother({ media_width_mm: 12 })), 12);
  assert.equal(reportedWidth(brother({ media_width_mm: 4 })), 4, '完整状态来源按登记值 4 识别 3.5 mm 带');
  assert.equal(reportedWidth(brother({ media_width_mm: 21 })), 21, '完整状态来源接受 FLe / HS 3:1 宽度码 21');
  assert.equal(reportedWidth(brother({ media_width_mm: 11 })), 11, '完整状态来源接受 HS 3:1 宽度码 11');
  assert.equal(reportedWidth(brother({ media_width_mm: 5 })), 5);
  assert.equal(reportedWidth(brother({ media_width_mm: 31 })), 31);
  assert.equal(reportedWidth(brother({ media_width_mm: 3.5 })), null, '完整状态来源不接受非登记值');
  assert.equal(reportedWidth(brother({ source: 'brother_web', width_mm: 3.5 })), 4, '网页来源的纸面 3.5 mm 换回登记值 4');
  assert.equal(reportedWidth(brother({ source: 'brother_web', width_mm: 3.5 }, 4)), 4, '已登记为 4 时与网页 3.5 mm 一致');
  assert.equal(reportedWidth(brother({ source: 'brother_web', width_mm: 4 })), null, 'Brother 网页没有 4 mm 纸面带');
  assert.equal(reportedWidth(brother({ source: 'brother_web', width_mm: 36, media_width_mm: 12 })), 36);
  assert.equal(reportedWidth(brother({ media_width_mm: 50 })), null, 'Brother 不支持 50 mm');
  assert.equal(reportedWidth({ adapter: 'epson_labelworks', model: 'LW-Z5000', capabilities: { media_width_mm: 4 } }), 4);
  assert.equal(reportedWidth({ adapter: 'epson_labelworks', model: 'LW-Z5000', capabilities: { media_width_mm: 50 } }), 50);
  assert.equal(reportedWidth({ adapter: 'brother_raster', model: '未收录', capabilities: { media_width_mm: 12 } }), null, '机型表之外的型号没有可用带宽');
  assert.equal(reportedWidth(brother({ media_width_mm: 0 })), null, '未装带');
  assert.equal(reportedWidth(brother({})), null);
  assert.equal(reportedWidth({ adapter: 'ipp', capabilities: { media_width_mm: 12 } }), null, '非标签机没有带宽');
  assert.equal(reportedWidth({ adapter: 'brother_raster', model: 'PT-P950NW', capabilities: null }), null);
  assert.equal(reportedWidth(undefined), null);
});

test('带宽展示优先用设备纸面毫米数，其余按机型表换算，表外原样显示', () => {
  const brotherModel = {
    adapter: 'brother_raster', model: 'PT-P950NW',
    widths: [4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36],
    widths_mm: [3.5, 5.2, 6, 9, 11.2, 12, 18, 21, 24, 31, 36],
    width_labels: [null, '5.2（热缩管 3:1）', null, null, '11.2（热缩管 3:1）', null, null, '21（FLe / 热缩管 3:1）', null, '31（热缩管 3:1）', null],
    copies_max: 1000,
  };
  const epsonModel = { adapter: 'epson_labelworks', model: 'LW-Z5000', widths: [4, 6, 9, 12, 18, 24, 36, 50], widths_mm: [4, 6, 9, 12, 18, 24, 36, 50], copies_max: 1000 };
  setModels([brotherModel, epsonModel]);
  // 设备自带 tape_width_mm 时优先采用（包括机型表未覆盖的情况）。
  assert.equal(tapeWidthText({ adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 4, tape_width_mm: 3.5 }), '3.5');
  assert.equal(tapeWidthText({ adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 21, tape_width_mm: 21 }), '21');
  assert.equal(tapeWidthText({ adapter: 'brother_raster', model: '未收录', media_width_mm: 4, tape_width_mm: 3.5 }), '3.5');
  // 换算非当前登记值（如设备回报带宽）时查机型表，不误用设备上的 tape_width_mm。
  const p = { adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 24, tape_width_mm: 24 };
  assert.equal(tapeWidthText(p), '24');
  assert.equal(tapeWidthText(p, 4), '3.5');
  assert.equal(tapeWidthText(p, 21), '21（FLe / 热缩管 3:1）');
  // 设备对话框下拉项只复制 widths/widths_mm 时，通过机型表补全特殊耗材说明。
  const dialogItem = { adapter: 'brother_raster', model: 'PT-P950NW', widths: brotherModel.widths, widths_mm: brotherModel.widths_mm };
  assert.equal(tapeWidthText(dialogItem, 21), '21（FLe / 热缩管 3:1）');
  assert.equal(tapeWidthText(dialogItem, 11), '11.2（热缩管 3:1）');
  assert.equal(tapeWidthText(dialogItem, 12), '12');
  // 无 tape_width_mm（如 probe 返回）时按机型表换算。
  assert.equal(tapeWidthText({ adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 4 }), '3.5');
  assert.equal(tapeWidthText({ adapter: 'epson_labelworks', model: 'LW-Z5000', media_width_mm: 4 }), '4');
  // 直接传入机型对象与登记值（下拉选项与机型表弹窗）。
  assert.equal(tapeWidthText(brotherModel, 4), '3.5');
  assert.equal(tapeWidthText(brotherModel, 12), '12');
  assert.equal(tapeWidthText(brotherModel, 5), '5.2（热缩管 3:1）');
  assert.equal(tapeWidthText(epsonModel, 4), '4');
  // 机型表未收录或无该宽度时原样返回登记值；无宽度时返回空串。
  assert.equal(tapeWidthText({ adapter: 'brother_raster', model: '未收录', media_width_mm: 4 }), '4');
  assert.equal(tapeWidthText(brotherModel, 99), '99');
  assert.equal(tapeWidthText({ adapter: 'ipp', model: 'Office', media_width_mm: null }), '');
  assert.equal(tapeWidthText(null), '');
});

test('默认打印机优先选就绪的标签机，从不默认选 RAW 或停用的设备', () => {
  const printer = (id, adapter, status, enabled = true) => ({ id, adapter, status, enabled });
  const pick = (...printers) => preferredPrinter(printers)?.id ?? null;
  assert.equal(pick(printer('ipp', 'ipp', 'ready'), printer('offline', 'brother_raster', 'offline'), printer('ready', 'epson_labelworks', 'ready')), 'ready');
  assert.equal(pick(printer('ipp', 'ipp', 'ready'), printer('offline', 'brother_raster', 'offline')), 'offline', '离线的标签机仍优先于普通打印机');
  assert.equal(pick(printer('a', 'ipp', 'offline'), printer('b', 'ipp', 'ready')), 'b');
  assert.equal(pick(printer('raw', 'raw_tcp', 'port_ready')), null);
  assert.equal(pick(printer('off', 'brother_raster', 'ready', false)), null);
  assert.equal(pick(), null);
});

test('快速打印自动长度按最长一行计算，两端留白并限制在设备范围内', () => {
  const context = { font: '', measureText: (text) => ({ width: text.length * 100 }) };
  const profile = { feed_dpi: 360, head_dpi: 360, min_length_dots: 57, max_length_dots: 14145 };
  // 5 个字 = 500 点，加 20 点余量后约 36.7 mm，再加两端各 2 mm。
  assert.equal(quickAutoLength(context, { text: 'ABCDE\nAB', font_mm: 4, profile }), 41);
  assert.equal(quickAutoLength(context, { text: 'A', font_mm: 4, profile }), 13);
  assert.equal(quickAutoLength(context, { text: '', font_mm: 4, profile }), 10, '不短于 10 mm');
  assert.equal(quickAutoLength(context, { text: 'A'.repeat(500), font_mm: 4, profile }), 998, '不超过设备最大长度');
  assert.match(context.font, /^56\.69\d*px /, '按打印头分辨率换算字号');
});

test('等待原因给出说明；需要人处理的给出一键处理，等设备的自动查询', () => {
  const hold = (value) => { const { text, action = null } = queueHold(value); return [text, action]; };
  assert.deepEqual(hold({ code: 'ready', ahead: 0 }), ['即将发送', null]);
  assert.deepEqual(hold({ code: 'ready', ahead: 3 }), ['前方 3 个任务', null]);
  // Waiting on the device is settled by an automatic query, not by a button per job.
  for (const code of ['printer_offline', 'printer_stopped', 'printer_busy', 'status_unknown']) { const result = queueHold({ code, ahead: 0 }); assert.equal(result.action, undefined, code); assert.equal(result.query, true, code); }
  for (const code of ['ready', 'printer_disabled', 'printer_missing']) assert.equal(queueHold({ code, ahead: 0 }).query, undefined, code);
  assert.deepEqual(hold({ code: 'printer_disabled', ahead: 0 }), ['设备已停用', 'enable']);
  assert.deepEqual(hold({ code: 'printer_missing', ahead: 0 }), ['设备已删除', null]);
  assert.deepEqual(hold({ code: 'unsettled_job', ahead: 0, job: { id: 'j', name: '机柜', status: 'needs_review' } }), ['待核对“机柜”', 'resolve']);
  assert.deepEqual(hold({ code: 'unsettled_job', ahead: 0, job: { id: 'j', name: '机柜', status: 'submitted_unconfirmed' } }), ['待核对“机柜”', 'resolve']);
  assert.deepEqual(hold({ code: 'unsettled_job', ahead: 1, job: { id: 'j', name: '机柜', status: 'sending' } }), ['正在处理“机柜”', null], '发送中的任务不需要人工处理');
  assert.deepEqual(hold({ code: 'something_new' }), ['排队中', null]);
  assert.deepEqual(hold(undefined), ['排队中', null]);
  for (const code of ['ready', 'printer_offline', 'printer_stopped', 'printer_busy', 'status_unknown', 'printer_disabled', 'printer_missing']) assert.ok(queueHold({ code, ahead: 0 }).tipText, code);
});

test('查找结果按接入方式生成设备配置，未识别或已添加的不随“添加全部”加入', async () => {
  const { addedByDefault, canAdd, printerFromFound } = await import('../web/discovery.js');
  const native = { address: '192.0.2.5', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.5:9100', media_width_mm: 24, support: 'device', existing: null };
  assert.deepEqual(printerFromFound(native), { name: 'PT-P950NW 192.0.2.5', manufacturer: 'Brother', model: 'PT-P950NW', location: '', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.5:9100', web_url: null, media_width_mm: 24, enabled: true });
  assert.equal(printerFromFound({ address: '192.0.2.6', manufacturer: '', model: '', adapter: 'raw_tcp', endpoint: 'tcp://192.0.2.6:9100', support: 'unidentified' }).name, 'RAW 192.0.2.6');
  assert.equal(printerFromFound({ address: '192.0.2.7', manufacturer: '', model: '', adapter: 'ipp', endpoint: 'ipp://192.0.2.7:631/ipp/print', support: 'standard' }).media_width_mm, null);
  assert.equal(addedByDefault(native), true);
  assert.equal(addedByDefault({ ...native, support: 'official' }), true, '待验证机型照常加入，由界面标明');
  assert.equal(addedByDefault({ ...native, existing: { id: 'x', name: '已有' } }), false);
  assert.equal(addedByDefault({ adapter: 'raw_tcp', support: 'unidentified' }), false);
  assert.equal(canAdd({ adapter: 'raw_tcp', support: 'unidentified' }), true, '未识别设备只能单独添加');
  assert.equal(canAdd({ adapter: null, support: 'unidentified' }), false);
  assert.equal(canAdd({ adapter: null, support: 'local_agent' }), false);
  assert.equal(addedByDefault({ adapter: null, support: 'local_agent' }), false);
});

test('登录失败错误文案原样完整保留，帮助文案附带服务端版本号', () => {
  assert.equal(apiErrorMessage({ error: '访问密钥不正确' }, 401), '访问密钥不正确');
  const originMsg = '请求来源校验失败：未配置 HTTPS 源（LP_PUBLIC_ORIGIN）时只能在回环地址（http://127.0.0.1 或 http://localhost）登录。从其他电脑访问请使用 SSH 端口转发到回环地址，或改用 HTTPS 入口（compose.public.yaml）。';
  assert.equal(apiErrorMessage({ error: originMsg }, 403), originMsg);
  assert.equal(apiErrorMessage(null, 500), '请求失败（500）');
  assert.equal(helpWithVersion('使用说明', '0.4.0'), '使用说明\n\n版本 0.4.0');
  assert.equal(helpWithVersion('使用说明', null), '使用说明');
});

test('Brother Template 合并 SNMP 后按登记带宽码识别，设备状态徽章与感叹号按统一中文短名渲染', () => {
  setModels([
    {
      adapter: 'brother_raster', model: 'PT-P950NW',
      widths: [4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36],
      widths_mm: [3.5, 5.2, 6, 9, 11.2, 12, 18, 21, 24, 31, 36],
      copies_max: 1000,
    },
  ]);
  assert.equal(
    reportedWidth({
      adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 12,
      capabilities: { source: 'brother_web_snmp', width_mm: 3.5, media_width_mm: 4, command_mode: 'P-touch Template' },
    }),
    4,
  );
  const tapeEnd = {
    enabled: true, status: 'stopped',
    capabilities: {
      device_state: {
        category: 'stopped', label: '标签带已用完', severity: 'error', blocking: true, recoverable_busy: false,
        issues: [{ code: 'error_1:0x02', label: '标签带已用完', severity: 'error', action: '请更换新的标签带盒后重新同步。' }],
      },
    },
  };
  const badge = printerStatusBadge(tapeEnd);
  assert.match(badge, /class="status bad"/);
  assert.match(badge, />标签带已用完</);
  assert.match(badge, /请更换新的标签带盒后重新同步/);
  assert.deepEqual(printerDeviceIssues(tapeEnd), [
    { text: '标签带已用完：请更换新的标签带盒后重新同步。', severity: 'error' },
  ]);

  const cooling = {
    enabled: true, status: 'busy',
    capabilities: {
      device_state: {
        category: 'busy', label: '冷却中', severity: 'info', blocking: true, recoverable_busy: true,
        issues: [{ code: 'notification:0x03', label: '冷却中', severity: 'info', action: '打印头冷却中，完成后继续' }],
      },
    },
  };
  const busyBadge = printerStatusBadge(cooling);
  assert.match(busyBadge, /class="status busy"/);
  assert.match(busyBadge, />冷却中</);
  assert.deepEqual(printerDeviceIssues(cooling), [], '忙状态不重复生成感叹号告警');

  assert.equal(queueHold({ code: 'printer_stopped', label: '标签带已用完', action: '请更换新的标签带盒后重新同步。' }).text, '标签带已用完');
  assert.match(queueHold({ code: 'printer_stopped', label: '标签带已用完', action: '请更换新的标签带盒后重新同步。' }).tipText, /更换新的标签带盒/);
  assert.equal(queueHold({ code: 'printer_busy', label: '冷却中', action: '打印头冷却中，完成后继续' }).text, '冷却中');
});
