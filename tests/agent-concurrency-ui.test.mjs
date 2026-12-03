import test from 'node:test';
import assert from 'node:assert/strict';
import { printerStatusBadge, queueHold, STATUS_TEXT, statusBadge } from '../web/app-common.js';
import { formatAgentCapacity } from '../web/agent-helpers.js';
import {
  preferredPrinter,
  printerOptionLabel,
  printerPoolAvailabilityReason,
  printerSelectionScore,
  printerStatusReason,
  sortPrintersForSelect,
} from '../web/printer-linkage.js';

test('agent_busy 状态徽章、队列 hold 原因与下拉标签均展示代理繁忙', () => {
  assert.equal(STATUS_TEXT.agent_busy, '代理繁忙');
  const badge = statusBadge('agent_busy', true);
  assert.match(badge, /class="status warn"/);
  assert.match(badge, />代理繁忙</);

  const printer = {
    id: 'p-bt-2',
    name: 'PT-P300BT-02',
    adapter: 'brother_raster',
    model: 'PT-P300BT',
    enabled: true,
    status: 'agent_busy',
    media_width_mm: 12,
    last_seen: 1_700_000_000,
    capabilities: { device_state: { label: '就绪', category: 'ready', blocking: false } },
  };
  const pBadge = printerStatusBadge(printer);
  assert.match(pBadge, /class="status warn"/);
  assert.match(pBadge, />代理繁忙</);
  assert.match(pBadge, /空出后自动恢复/);

  // 即使旧缓存带有非阻断 device_state.label，agent_busy 也优先展示代理繁忙
  const withStaleLabel = {
    ...printer,
    capabilities: { device_state: { label: '余量低', category: 'ready', severity: 'warn', blocking: false } },
  };
  assert.match(printerStatusBadge(withStaleLabel), />代理繁忙</);

  const hold = queueHold({ code: 'agent_busy', ahead: 0 });
  assert.deepEqual(hold, { text: '代理繁忙', tone: 'warn', tipText: '空出后自动继续' });
  assert.equal(hold.query, undefined);

  assert.equal(printerStatusReason(printer), '代理繁忙');
  assert.equal(printerPoolAvailabilityReason(printer, { now: 1_700_000_010 }), '');
  assert.match(printerOptionLabel(printer), /代理繁忙/);
});

test('默认选择与下拉排序：就绪优先于代理繁忙，代理繁忙优先于忙碌与离线', () => {
  const ready = { id: 'p-ready', name: 'A', adapter: 'brother_raster', enabled: true, status: 'ready' };
  const agentBusy = { id: 'p-ab', name: 'B', adapter: 'brother_raster', enabled: true, status: 'agent_busy' };
  const busy = { id: 'p-busy', name: 'C', adapter: 'brother_raster', enabled: true, status: 'busy' };
  const offline = { id: 'p-off', name: 'D', adapter: 'brother_raster', enabled: true, status: 'offline' };

  assert.ok(printerSelectionScore(ready) < printerSelectionScore(agentBusy));
  assert.ok(printerSelectionScore(agentBusy) < printerSelectionScore(busy));
  assert.ok(printerSelectionScore(busy) < printerSelectionScore(offline));

  assert.equal(preferredPrinter([offline, busy, agentBusy, ready])?.id, 'p-ready');
  assert.equal(preferredPrinter([offline, busy, agentBusy])?.id, 'p-ab');
  assert.deepEqual(
    sortPrintersForSelect([offline, busy, agentBusy, ready]).map((p) => p.id),
    ['p-ready', 'p-ab', 'p-busy', 'p-off'],
  );
});

test('formatAgentCapacity 仅展示有限上限通道并在总并发打满时追加总并发芯片', () => {
  assert.deepEqual(formatAgentCapacity({ online: false, capacity: { total_used: 1, total_limit: 8, transports: [{ transport: 'bt_classic', used: 1, limit: 1 }] } }), []);
  assert.deepEqual(formatAgentCapacity({ online: true, capacity: null }), []);

  const normal = formatAgentCapacity({
    online: true,
    capacity: {
      total_used: 1,
      total_limit: 8,
      transports: [
        { transport: 'usb', used: 0, limit: null },
        { transport: 'bt_classic', used: 1, limit: 1 },
      ],
    },
  });
  assert.deepEqual(normal, [
    { transport: 'bt_classic', label: '蓝牙', used: 1, limit: 1, full: true, text: '蓝牙 1 / 1' },
  ]);

  const totalFull = formatAgentCapacity({
    online: true,
    capacity: {
      total_used: 2,
      total_limit: 2,
      transports: [
        { transport: 'usb', used: 1, limit: null },
        { transport: 'bt_classic', used: 1, limit: 2 },
      ],
    },
  });
  assert.deepEqual(totalFull.map((c) => [c.text, c.full]), [
    ['蓝牙 1 / 2', false],
    ['总并发 2 / 2', true],
  ]);
});
