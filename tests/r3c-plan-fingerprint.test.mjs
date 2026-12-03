import test from 'node:test';
import assert from 'node:assert/strict';
import {
  createNativeSubmission,
  nativeRequest,
  prepareNativeJob,
  verifyNativePreview,
} from '../web/editor-native-print.js';
import { defaultPrintSettings } from '../web/print-settings.js';

const FP_A = 'a'.repeat(64);
const FP_B = 'b'.repeat(64);
const TARGET_FP = 'c'.repeat(64);

function samplePreview(planFingerprint = FP_A) {
  return {
    effective_settings: { ...defaultPrintSettings(), mode: 'standard' },
    source_pages: [{ png_base64: 'AQ==', width: 200, height: 150 }],
    output_order: [0],
    cut_after: [true],
    half_cut_after: [false],
    half_cut_requested: false,
    profile: { feed_dpi: 360, head_dpi: 360, printable_height_points: 150 },
    media_signature: 'sig-24',
    target_fingerprint: TARGET_FP,
    plan_fingerprint: planFingerprint,
    dispatch_mode: 'fixed',
    priority: 50,
    scheduling: {
      strategy: 'model_and_media',
      selected_printer_id: 'p1',
      reason: '单机打印',
      candidates: [{ printer_id: 'p1', name: 'P1', eligible: true, reasons: [], queue_pages: 0 }],
      targets: [],
    },
  };
}

test('nativeRequest 与 verifyNativePreview 校验并透传 plan_fingerprint', () => {
  const req = nativeRequest({
    printer_id: 'p1',
    name: '测试',
    pages_base64: ['AQ=='],
    copies: 1,
    settings: { ...defaultPrintSettings(), mode: 'standard' },
    idempotency_key: 'plan-fp-req-1',
    media_signature: 'sig-24',
    target_fingerprint: TARGET_FP,
    plan_fingerprint: FP_A,
  });
  assert.equal(req.plan_fingerprint, FP_A);

  assert.throws(
    () =>
      nativeRequest({
        printer_id: 'p1',
        name: '测试',
        pages_base64: ['AQ=='],
        copies: 1,
        settings: { ...defaultPrintSettings(), mode: 'standard' },
        idempotency_key: 'plan-fp-req-2',
        media_signature: 'sig-24',
        target_fingerprint: TARGET_FP,
        plan_fingerprint: 'not-a-sha256',
      }),
    /预览方案已失效/,
  );

  const verified = verifyNativePreview(samplePreview(FP_A), 1, 1);
  assert.equal(verified.plan_fingerprint, FP_A);

  assert.throws(
    () => verifyNativePreview(samplePreview('bad-fp'), 1, 1),
    /预览方案校验无效/,
  );
});

test('prepareNativeJob 透传 plan_fingerprint 且 createNativeSubmission 在 plan_changed 时清空 pending', async () => {
  const calls = [];
  let submitCount = 0;
  const api = async (path, method, body) => {
    calls.push({ path, method, body });
    if (path === '/api/print/preview') {
      return samplePreview(submitCount === 0 ? FP_A : FP_B);
    }
    if (path === '/api/jobs/native') {
      submitCount += 1;
      if (submitCount === 1) {
        const err = new Error('设备状态已变，请重新确认');
        err.category = 'plan_changed';
        err.http = 409;
        throw err;
      }
      return { job: { id: 'job-ok', printer_id: 'p1' }, created: true };
    }
    throw new Error(`unexpected ${path}`);
  };

  const first = await prepareNativeJob({
    api,
    printer_id: 'p1',
    name: '测试',
    pages_base64: ['AQ=='],
    copies: 1,
    settings: { ...defaultPrintSettings(), mode: 'standard' },
    idFactory: () => 'plan-changed-idem-1',
  });
  assert.equal(first.request.plan_fingerprint, FP_A);

  const sub = createNativeSubmission(api);
  await assert.rejects(
    () => sub.send(first.request),
    (err) => err?.category === 'plan_changed' && /设备状态已变，请重新确认/.test(err.message),
  );
  // Critical: plan_changed must clear pending so a freshly re-previewed request can be sent
  // without getting stuck retrying the stale fingerprint.
  assert.equal(sub.hasPending(), false);

  const second = await prepareNativeJob({
    api,
    printer_id: 'p1',
    name: '测试',
    pages_base64: ['AQ=='],
    copies: 1,
    settings: { ...defaultPrintSettings(), mode: 'standard' },
    idFactory: () => 'plan-changed-idem-2',
  });
  assert.equal(second.request.plan_fingerprint, FP_B);

  const res = await sub.send(second.request);
  assert.equal(res.created, true);
  assert.equal(sub.hasPending(), false);
  const nativePosts = calls.filter((c) => c.path === '/api/jobs/native');
  assert.equal(nativePosts.length, 2);
  assert.equal(nativePosts[0].body.plan_fingerprint, FP_A);
  assert.equal(nativePosts[1].body.plan_fingerprint, FP_B);
});
