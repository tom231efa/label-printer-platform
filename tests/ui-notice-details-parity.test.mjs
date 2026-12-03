import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { printerDeviceIssues } from '../web/app-common.js';
import { renderIssueListHtml, summarizeIssues } from '../web/issues.js';
import { NOTICE_DETAIL_CATALOG, inferNoticeCategory, resolveNoticeDetail } from '../web/notice-details.js';

function parseUnifiedNoticeDetailsZhCn() {
  const src = fs.readFileSync(
    new URL('../frontend/color-editor/src/i18n/unified-notice-details.ts', import.meta.url),
    'utf8',
  );
  const catalog = {};
  const re = /"uNotice\.([a-z0-9_]+)\.(what|how)"\s*:\s*"([^"]+)"/g;
  let m;
  while ((m = re.exec(src))) {
    const [, cat, field, value] = m;
    if (!catalog[cat]) catalog[cat] = {};
    catalog[cat][field] = value;
  }
  return catalog;
}

test('R3-6: Brother extended_error 按具体状态映射，不把高分辨/电源插拔/切刀/卡纸/未知状态通配归成耗材不符', () => {
  assert.equal(
    inferNoticeCategory({ message: '高分辨模式错误', code: 'extended_error:0x1D' }),
    'high_res_error',
  );
  assert.equal(
    inferNoticeCategory({ message: '电源插拔异常', code: 'extended_error:0x1E' }),
    'power_supply_error',
  );
  assert.equal(
    inferNoticeCategory({ message: '电源适配器断开', code: 'extended_error:0x1E' }),
    'power_supply_error',
  );
  assert.equal(
    inferNoticeCategory({ message: '套管切刀故障', code: 'extended_error:0x22' }),
    'cutter_fault',
  );
  assert.equal(
    inferNoticeCategory({ message: '进纸异常或卡纸', code: 'extended_error:0x26' }),
    'paper_jam',
  );
  assert.equal(
    inferNoticeCategory({ message: 'USB 供电不支持', code: 'extended_error:0x27' }),
    'high_voltage',
  );
  assert.equal(
    inferNoticeCategory({ message: 'FLe 模切旗帜已用完', code: 'extended_error:0x10' }),
    'media_end',
  );
  assert.equal(
    inferNoticeCategory({ message: '未装套管碳带', code: 'extended_error:0x14' }),
    'no_media',
  );
  assert.equal(
    inferNoticeCategory({ message: '未知状态', code: 'extended_error:0xFF' }),
    'unknown_state',
  );
});

test('R3-6: Epson 复卷机与电源切换/机身取消给出准确处置，不笼统提示重启', () => {
  const winderSet = resolveNoticeDetail('已装复卷机', { code: 'ER:94' });
  assert.ok(winderSet);
  assert.equal(winderSet.category, 'winder_remove');
  assert.match(winderSet.how, /取下/);
  assert.doesNotMatch(winderSet.how, /重启/);

  const winderNotSet = resolveNoticeDetail('未装复卷机', { code: 'ER:95' });
  assert.ok(winderNotSet);
  assert.equal(winderNotSet.category, 'winder_install');
  assert.match(winderNotSet.how, /装上/);
  assert.doesNotMatch(winderNotSet.how, /重启/);

  const powerChange = resolveNoticeDetail('电源切换中止打印', { code: 'ER:93' });
  assert.ok(powerChange);
  assert.equal(powerChange.category, 'power_supply_error');
  assert.doesNotMatch(powerChange.how, /原装电源适配器/);

  const canceled = resolveNoticeDetail('已在设备上取消', { code: 'ER:32' });
  assert.ok(canceled);
  assert.equal(canceled.category, 'device_canceled');
  assert.doesNotMatch(canceled.how, /机身完成提示操作/);
});

test('R3-6: 原生问题弹层优先采用后端 StatusIssue.category 与中文 action，不另编矛盾处置', () => {
  const printer = {
    name: 'Epson LW-1000P',
    capabilities: {
      device_state: {
        label: '已装复卷机',
        issues: [
          {
            code: 'ER:94',
            category: 'winder_remove',
            label: '已装复卷机',
            severity: 'error',
            action: '当前任务不能使用复卷机，请取下',
          },
          {
            code: 'error_2:0x08',
            category: 'settings_conflict',
            label: '图像生成错误',
            severity: 'error',
            action: '请检查打印内容并重新发送',
          },
        ],
      },
    },
  };
  const issues = printerDeviceIssues(printer);
  assert.equal(issues.length, 2);
  const html = renderIssueListHtml(summarizeIssues(issues));
  assert.match(html, /当前任务不能使用复卷机，请取下/);
  assert.match(html, /请检查打印内容并重新发送/);
  assert.doesNotMatch(html, /查看机身指示灯并重启/);
});

test('R3-6: FBPL / QL / QL2 / TD-RJ / MIB 各系列细分状态全部有准确类别映射', () => {
  const cases = [
    [{ message: '缺碳带', code: 'fbpl_1b:0x08' }, 'no_media'],
    [{ message: '碳带卡住', code: 'fbpl_e2:0x48' }, 'paper_jam'],
    [{ message: '电机过热', code: 'fbpl_e1:0x42' }, 'overheat'],
    [{ message: '打印头故障', code: 'fbpl_e1:0x44' }, 'hardware_fault'],
    [{ message: '内存不足', code: 'fbpl_e1:0x50' }, 'settings_conflict'],
    [{ message: '已暂停', code: 'fbpl_1b:0x10' }, 'device_wait_action'],
    [{ message: '等待按键', code: 'fbpl_msg:0x4B' }, 'device_wait_action'],
    [{ message: '标签纸将尽', code: 'fbpl_warn:0x41' }, 'media_low'],
    [{ message: '碳带将尽', code: 'fbpl_warn:0x42' }, 'media_low'],
    [{ message: '打印头存在坏点', code: 'fbpl_warn:0x60' }, 'device_advisory'],
    [{ message: '设备告警', code: 'fbpl_warn:0x44' }, 'device_advisory'],
    [{ message: '不支持大卷耗材', code: 'BR:1' }, 'media_mismatch'],
    [{ message: '未知耗材' }, 'device_advisory'],
    [{ message: '保养逾期' }, 'device_advisory'],
    [{ message: '出纸盒将满' }, 'device_advisory'],
    [{ message: '未识别标签卷', code: 'media:0x99' }, 'media_mismatch'],
    [{ message: '不支持该标签规格', code: 'media:10/99x0' }, 'media_mismatch'],
    [{ message: '不支持该设备型号', code: 'model:0xFF' }, 'model_mismatch'],
    [{ message: '不支持当前分辨率', code: 'extended_error:0x1D' }, 'high_res_error'],
    [{ message: '耗材不支持黑红', code: 'extended_error:0x23' }, 'media_mismatch'],
    [{ message: '耗材不支持黑白', code: 'extended_error:0x24' }, 'media_mismatch'],
    [{ message: '外接选件不兼容', code: 'extended_error:0x28' }, 'hardware_fault'],
    [{ message: '等待手动裁切', code: 'notification:0x0B' }, 'device_wait_action'],
    [{ message: '未装 PVC 套管', code: 'tube:absent' }, 'no_media'],
    [{ message: '设备脱机' }, 'offline_unreachable'],
    [{ message: '未知状态', code: 'ER:99' }, 'unknown_state'],
  ];
  for (const [input, expected] of cases) {
    assert.equal(
      inferNoticeCategory(input),
      expected,
      `expected ${expected} for ${JSON.stringify(input)}`,
    );
  }
});

test('R3-6: 原生 web/notice-details.js 与统一编辑器 unified-notice-details.ts 文案表逐条一致不分叉', () => {
  const unified = parseUnifiedNoticeDetailsZhCn();
  const nativeKeys = Object.keys(NOTICE_DETAIL_CATALOG).sort();
  const unifiedKeys = Object.keys(unified).sort();
  assert.deepEqual(nativeKeys, unifiedKeys, 'native and unified notice detail categories must match exactly');
  for (const key of nativeKeys) {
    assert.equal(
      NOTICE_DETAIL_CATALOG[key].what,
      unified[key].what,
      `what mismatch for category "${key}"`,
    );
    assert.equal(
      NOTICE_DETAIL_CATALOG[key].how,
      unified[key].how,
      `how mismatch for category "${key}"`,
    );
    assert.ok(
      NOTICE_DETAIL_CATALOG[key].what.length <= 20,
      `what exceeds 20 chars for "${key}": ${NOTICE_DETAIL_CATALOG[key].what}`,
    );
    assert.ok(
      NOTICE_DETAIL_CATALOG[key].how.length <= 20,
      `how exceeds 20 chars for "${key}": ${NOTICE_DETAIL_CATALOG[key].how}`,
    );
  }
});

test('R3-7: 未登录、会话失效与密钥错误三类身份错误明确分开，文件格式不支持原生与编辑器一致', () => {
  const notLoggedIn = resolveNoticeDetail('请登录管理平台', { http: 401 });
  assert.ok(notLoggedIn);
  assert.equal(notLoggedIn.category, 'not_logged_in');
  assert.match(notLoggedIn.what, /尚未登录/);

  const expired = resolveNoticeDetail('登录已过期，请重新登录', { http: 401 });
  assert.ok(expired);
  assert.equal(expired.category, 'session_expired');
  assert.match(expired.what, /已失效/);

  const authFailed = resolveNoticeDetail('访问密钥不正确', { http: 401 });
  assert.ok(authFailed);
  assert.equal(authFailed.category, 'auth_failed');

  const unsupportedFile = resolveNoticeDetail('该设备不支持此文件格式');
  assert.ok(unsupportedFile);
  assert.equal(unsupportedFile.category, 'data_or_file_invalid');
});
