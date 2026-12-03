import test from 'node:test';
import assert from 'node:assert/strict';
import {
  channelLinkAction,
  channelLinkButtonHtml,
  channelLinkCandidates,
  channelLinkConfirmCopy,
  shortLinkError,
} from '../web/channel-link.js';
import { icon } from '../web/icons.js';

test('候选判断：过滤非代理、已关联、双通道、自身与重复项', () => {
  const lan = {
    id: 'p-lan',
    endpoint: 'tcp://192.0.2.20:9100',
    channel_link_candidates: [{ id: 'p-bt', name: 'BT', transport: 'bt_classic' }],
  };
  assert.deepEqual(channelLinkCandidates(lan), []);

  const usbWithCandidates = {
    id: 'p-usb',
    endpoint: 'agent://ag1/usb/04f9-209d-sn-1',
    channel_link_manual: false,
    agent_channels: [{ transport: 'usb', device_key: '04f9-209d-sn-1', online: true, active: true }],
    channel_link_candidates: [
      { id: 'p-usb', name: '自身应跳过', transport: 'bt_classic' },
      { id: 'p-bt-1', name: 'PT-P710BT-A', transport: 'bt_classic' },
      { id: 'p-bt-1', name: '重复应跳过', transport: 'bt_classic' },
      { id: 'p-bt-2', name: '  PT-P710BT-B  ', transport: 'bt_classic' },
      { id: '', name: '空标识' },
    ],
  };
  assert.deepEqual(channelLinkCandidates(usbWithCandidates), [
    { id: 'p-bt-1', name: 'PT-P710BT-A', transport: 'bt_classic' },
    { id: 'p-bt-2', name: 'PT-P710BT-B', transport: 'bt_classic' },
  ]);

  const manualLinked = {
    ...usbWithCandidates,
    channel_link_manual: true,
    agent_channels: [
      { transport: 'usb', device_key: '04f9-209d-sn-1', online: true, active: true },
      { transport: 'bt_classic', device_key: '020000000001', online: true, active: false },
    ],
  };
  assert.deepEqual(channelLinkCandidates(manualLinked), []);

  const autoMerged = {
    ...usbWithCandidates,
    channel_link_manual: false,
    agent_channels: [
      { transport: 'usb', device_key: '04f9-209d-sn-1', online: true, active: true },
      { transport: 'bt_classic', device_key: '020000000001', online: true, active: false },
    ],
  };
  assert.deepEqual(channelLinkCandidates(autoMerged), []);
});

test('按钮显示条件：无候选不显示，有候选显示关联，手动关联显示取消关联，自动合并隐藏', () => {
  const lan = { id: 'p-lan', endpoint: 'tcp://192.0.2.50:9100' };
  assert.equal(channelLinkAction(lan), null);
  assert.equal(channelLinkButtonHtml(lan), '');

  const singleNoCand = {
    id: 'p-usb-only',
    endpoint: 'agent://ag1/usb/04f9-2091-sn-1',
    channel_link_manual: false,
    channel_link_candidates: [],
    agent_channels: [{ transport: 'usb', device_key: '04f9-2091-sn-1', online: true, active: true }],
  };
  assert.equal(channelLinkAction(singleNoCand), null);
  assert.equal(channelLinkButtonHtml(singleNoCand), '');

  const autoDual = {
    id: 'p-auto-dual',
    endpoint: 'agent://ag1/usb/04f9-209d-sn-2',
    channel_link_manual: false,
    channel_link_candidates: [],
    agent_channels: [
      { transport: 'usb', device_key: '04f9-209d-sn-2', online: true, active: true },
      { transport: 'bt_classic', device_key: '020000000002', online: true, active: false },
    ],
  };
  assert.equal(channelLinkAction(autoDual), null);
  assert.equal(channelLinkButtonHtml(autoDual), '');

  const linkable = {
    id: 'p-usb-1',
    endpoint: 'agent://ag1/usb/04f9-209d-sn-3',
    channel_link_manual: false,
    channel_link_candidates: [{ id: 'p-bt-1', name: '蓝牙机', transport: 'bt_classic' }],
    agent_channels: [{ transport: 'usb', device_key: '04f9-209d-sn-3', online: true, active: true }],
  };
  const linkAction = channelLinkAction(linkable);
  assert.equal(linkAction.kind, 'link');
  assert.equal(linkAction.iconName, 'channelLink');
  assert.equal(linkAction.tipText, '关联');
  assert.equal(linkAction.candidates.length, 1);
  const linkHtml = channelLinkButtonHtml(linkable);
  assert.match(linkHtml, /data-channel-link="link"/);
  assert.match(linkHtml, /data-tip="关联"/);
  assert.doesNotMatch(linkHtml, /\bdisabled\b/);
  assert.match(channelLinkButtonHtml(linkable, { busy: true }), /\bdisabled\b/);

  const manualDual = {
    id: 'p-usb-1',
    endpoint: 'agent://ag1/usb/04f9-209d-sn-3',
    channel_link_manual: true,
    channel_link_candidates: [],
    agent_channels: [
      { transport: 'usb', device_key: '04f9-209d-sn-3', online: true, active: true },
      { transport: 'bt_classic', device_key: '020000000003', online: false, active: false },
    ],
  };
  const unlinkAction = channelLinkAction(manualDual);
  assert.equal(unlinkAction.kind, 'unlink');
  assert.equal(unlinkAction.iconName, 'channelUnlink');
  assert.equal(unlinkAction.tipText, '取消关联');
  const unlinkHtml = channelLinkButtonHtml(manualDual);
  assert.match(unlinkHtml, /data-channel-link="unlink"/);
  assert.match(unlinkHtml, /data-tip="取消关联"/);
});

test('确认文案与错误提示字数不超过 20 字且不含技术词，原创图标完整', () => {
  const banned = ['序列号', '通道', '端点', '适配器', 'RFCOMM', 'UUID'];
  for (const kind of ['link', 'unlink']) {
    const copy = channelLinkConfirmCopy(kind);
    assert.ok([...copy.title].length <= 20, `title too long: ${copy.title}`);
    assert.ok([...copy.message].length <= 20, `message too long: ${copy.message}`);
    for (const word of banned) {
      assert.ok(!copy.title.includes(word), `banned word ${word} in ${copy.title}`);
      assert.ok(!copy.message.includes(word), `banned word ${word} in ${copy.message}`);
    }
  }

  assert.equal(shortLinkError(new Error('设备有进行中的打印任务')), '设备有进行中的打印任务');
  assert.equal(
    shortLinkError(new Error('这是一个非常非常非常非常非常非常长超过二十个字的后端异常说明'), '关联失败，请重试'),
    '关联失败，请重试',
  );
  assert.equal(shortLinkError(null, '取消关联失败，请重试'), '取消关联失败，请重试');

  assert.match(icon('channelLink'), /<svg[^>]+viewBox="0 0 20 20"/);
  assert.match(icon('channelUnlink'), /<svg[^>]+viewBox="0 0 20 20"/);
});
