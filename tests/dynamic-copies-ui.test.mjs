import test from 'node:test';
import assert from 'node:assert/strict';

import {
  createNativeSubmission,
  nativeDisplayPage,
  prepareNativeJob,
} from '../web/editor-native-print.js';
import { poolPreviewHtml } from '../web/print-pool.js';
import { splitPlanHtml } from '../web/print-pool-variants.js';
import {
  batchBadgeHtml,
  batchDialogContentHtml,
  canCancelBatch,
  waitingBatchesHtml,
} from '../web/job-recovery.js';

const FP = 'a'.repeat(64);
const TINY_PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

function makeAutoDistributePreview(overrides = {}) {
  return {
    effective_settings: {
      mode: 'standard',
      density: null,
      cut_mode: 'every_n',
      cut_every_n: 2,
      half_cut: false,
      half_cut_continuous: false,
      half_cut_error_detection: false,
      drop_stop: false,
      chain_print: false,
      special_tape_no_cut: false,
      margin_mm: 2,
      mirror: false,
      reverse_order: false,
      collate: true,
      expected_media_type: 1,
      acknowledge_media_recommendations: false,
    },
    source_pages: [{ png_base64: TINY_PNG, width: 60, height: 150 }],
    output_order: [0, 0, 0, 0],
    cut_after: [false, true, false, true],
    half_cut_after: [false, false, false, false],
    half_cut_requested: false,
    encoded_bytes: 120,
    warnings: [],
    profile: { adapter: 'brother_raster', model: 'PT-P950NW', feed_dpi: 360, head_dpi: 360, printable_height_points: 150 },
    media_signature: 'sig-1',
    target_fingerprint: FP,
    dispatch_mode: 'pool',
    scheduling_strategy: 'model_and_media',
    priority: 50,
    auto_distribute: true,
    scheduling: {
      strategy: 'model_and_media',
      selected_printer_id: 'p1',
      reason: '按排队量优先分配至设备 A',
      candidates: [
        { printer_id: 'p1', name: '设备 A', eligible: true, reasons: [], queue_pages: 0, rank: 0 },
        { printer_id: 'p2', name: '设备 B', eligible: true, reasons: [], queue_pages: 0, rank: 1 },
      ],
      targets: [
        { printer_id: 'p1', target_fingerprint: FP, media_signature: 'sig-1' },
        { printer_id: 'p2', target_fingerprint: FP, media_signature: 'sig-1' },
      ],
    },
    ...overrides,
  };
}

test('multi-copy pool preview shows auto-distribute line with tooltip, no split toggle, and single-printer cut marks', async () => {
  const preview = makeAutoDistributePreview();
  const api = async () => preview;
  const prepared = await prepareNativeJob({
    api,
    printer_id: 'p1',
    name: '整份分配测试',
    pages_base64: [TINY_PNG],
    copies: 4,
    settings: preview.effective_settings,
    candidate_printer_ids: ['p2'],
    split: true,
    idFactory: () => 'auto-dist-ui-001',
  });

  assert.equal(prepared.request.split, undefined, 'request.split must not be sent for auto-distributed jobs');
  assert.equal(prepared.preview.auto_distribute, true);

  const splitHtml = splitPlanHtml(prepared, { splitEnabled: true, toggleId: 'split-toggle' });
  assert.match(splitHtml, /按整份自动分配至多台设备/);
  assert.match(splitHtml, /data-tip="[^"]*按份分配[^"]*自动改派[^"]*"/);
  assert.doesNotMatch(splitHtml, /分批|领取剩余/);
  assert.doesNotMatch(splitHtml, /data-split-toggle/);
  assert.doesNotMatch(splitHtml, /split-segments/);

  const poolHtml = poolPreviewHtml(prepared, { splitHtml });
  assert.match(poolHtml, /<h3>自动分配打印<\/h3>/);
  assert.doesNotMatch(poolHtml, /已选中/);
  assert.match(poolHtml, /可用/);

  // Cut marks remain the single-printer plan.
  assert.equal(nativeDisplayPage(prepared, 0).cut_after, false);
  assert.equal(nativeDisplayPage(prepared, 1).cut_after, true);
  assert.equal(nativeDisplayPage(prepared, 2).cut_after, false);
  assert.equal(nativeDisplayPage(prepared, 3).cut_after, true);
});

test('single-copy multi-page pool preview retains static split plan and toggle', () => {
  const prepared = {
    request: { priority: 50 },
    preview: {
      dispatch_mode: 'pool',
      output_order: [0, 1, 2, 3],
      scheduling: {
        strategy: 'model_and_media',
        selected_printer_id: 'p1',
        reason: '负载最少',
        candidates: [
          { printer_id: 'p1', name: '设备 A', eligible: true, reasons: [], queue_pages: 0, rank: 0 },
          { printer_id: 'p2', name: '设备 B', eligible: true, reasons: [], queue_pages: 0, rank: 1 },
        ],
        targets: [],
      },
      split_plan: {
        total_pages: 4,
        split_active: true,
        segments: [
          { printer_id: 'p1', name: '设备 A', page_start: 1, page_end: 2, page_count: 2, queue_pages_before: 0 },
          { printer_id: 'p2', name: '设备 B', page_start: 3, page_end: 4, page_count: 2, queue_pages_before: 0 },
        ],
      },
    },
  };
  const html = splitPlanHtml(prepared, { splitEnabled: true, toggleId: 'ed-split-toggle' });
  assert.match(html, /data-split-toggle/);
  assert.match(html, /split-segments/);
  assert.match(html, /第 1–2 张/);
  assert.match(html, /第 3–4 张/);
});

test('createNativeSubmission accepts dynamic batch confirmation when no initial chunk is created yet', async () => {
  const preview = makeAutoDistributePreview();
  const submission = createNativeSubmission(async () => ({
    job: null,
    jobs: [],
    batch: { batch_id: 'batch-waiting-1', dynamic: true, unassigned_pages: 100 },
    created: true,
  }));
  const res = await submission.send({
    printer_id: 'p1',
    name: '等待分配测试',
    pages_base64: [TINY_PNG],
    copies: 4,
    settings: preview.effective_settings,
    idempotency_key: 'wait-submit-001',
    media_signature: 'sig-1',
    target_fingerprint: FP,
    dispatch_mode: 'pool',
    candidate_targets: preview.scheduling.targets,
  });
  assert.equal(res.batch.batch_id, 'batch-waiting-1');
  assert.equal(submission.hasPending(), false);

  const badSubmission = createNativeSubmission(async () => ({ job: null, batch: null, created: true }));
  await assert.rejects(() => badSubmission.send({
    printer_id: 'p1',
    name: '无效确认测试',
    pages_base64: [TINY_PNG],
    copies: 4,
    settings: preview.effective_settings,
    idempotency_key: 'wait-submit-002',
    media_signature: 'sig-1',
    target_fingerprint: FP,
    dispatch_mode: 'pool',
    candidate_targets: preview.scheduling.targets,
  }), /未收到任务确认/);
});

test('batch view and jobs list render waiting remainder, returned chunks, and cancel availability', () => {
  const batch = {
    batch_id: 'batch-dyn-1',
    name: '100 份标签',
    strategy: 'model_and_media',
    total_pages: 100,
    completed_pages: 25,
    dynamic: true,
    unassigned_pages: 50,
    unassigned_ranges: [{ start: 51, end: 100 }],
    canceled: false,
    segments: [
      {
        job_id: 'j1',
        printer_id: 'p1',
        printer_name: '设备 A',
        page_start: 1,
        page_end: 25,
        output_pages: 25,
        confirmed_pages: 25,
        status: 'completed',
      },
      {
        job_id: 'j2',
        printer_id: 'p2',
        printer_name: '设备 B',
        page_start: 26,
        page_end: 50,
        output_pages: 25,
        confirmed_pages: 0,
        status: 'canceled',
        handled_action: 'returned',
      },
    ],
  };

  const badge = batchBadgeHtml(
    { batch_id: 'batch-dyn-1', native: { batch: { batch_id: 'batch-dyn-1', page_start: 1, page_end: 25 } } },
    { 'batch-dyn-1': batch },
  );
  assert.match(badge, /自动分配/);
  assert.match(badge, /已完成 25\/100/);
  assert.match(badge, /待分配 50 张/);

  const dialogHtml = batchDialogContentHtml(batch, new Map());
  assert.match(dialogHtml, /已完成 <strong>25 \/ 100<\/strong> 张/);
  assert.match(dialogHtml, /待分配 <strong>50<\/strong> 张/);
  assert.match(dialogHtml, /等待分配/);
  assert.match(dialogHtml, /第 51–100 张/);
  assert.match(dialogHtml, /已退回/);
  assert.equal(canCancelBatch(batch), true);

  const settledBatch = { ...batch, unassigned_pages: 0, unassigned_ranges: [], segments: [batch.segments[0]] };
  assert.equal(canCancelBatch(settledBatch), false);

  const waitingTable = waitingBatchesHtml([batch]);
  assert.match(waitingTable, /等待分配/);
  assert.match(waitingTable, /待分配 50 张/);
  assert.match(waitingTable, /data-batch-open="batch-dyn-1"/);
  assert.match(waitingTable, /data-batch-cancel-inline="batch-dyn-1"/);
  assert.match(waitingTable, /取消剩余/);
});
