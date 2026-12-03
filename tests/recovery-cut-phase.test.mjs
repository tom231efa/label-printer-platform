import test from 'node:test';
import assert from 'node:assert/strict';
import {
  defaultPrintSettings,
  normalizePrintSettings,
  printSettingsSummary,
} from '../web/print-settings.js';
import {
  applyCutUiToSettings,
  coordinatePrintSettings,
} from '../web/print-coordination.js';
import {
  continuationCutFirstGroup,
  planResumeFromPhysicalRange,
} from '../web/editor-output-range.js';
import { buildEditorResumeRequest } from '../web/job-recovery.js';

function makeRowsView(count) {
  const rows = Array.from({ length: count }, (_, i) => ({
    sourceIndex: i,
    row: { name: `R${i + 1}` },
    marked: false,
  }));
  return {
    allRows: rows,
    visibleRows: rows,
    allFields: ['name'],
    hiddenCount: 0,
    markedCount: 0,
    markedVisibleCount: 0,
  };
}

test('normalizePrintSettings accepts valid cut_first_group_n and rejects invalid values', () => {
  assert.deepEqual(normalizePrintSettings({}), defaultPrintSettings());
  const valid = normalizePrintSettings({
    cut_mode: 'every_n',
    cut_every_n: 3,
    cut_first_group_n: 2,
  });
  assert.equal(valid.cut_first_group_n, 2);
  assert.equal(printSettingsSummary(valid).includes('间隔（每 3 张）'), true);

  const stripped = normalizePrintSettings({
    cut_mode: 'every_n',
    cut_every_n: 3,
    cut_first_group_n: null,
  });
  assert.equal(Object.hasOwn(stripped, 'cut_first_group_n'), false);

  assert.throws(
    () => normalizePrintSettings({ cut_mode: 'every_n', cut_every_n: 3, cut_first_group_n: 0 }),
    /首组切割张数/,
  );
  assert.throws(
    () => normalizePrintSettings({ cut_mode: 'every_n', cut_every_n: 3, cut_first_group_n: 3 }),
    /首组切割张数/,
  );
  assert.throws(
    () => normalizePrintSettings({ cut_mode: 'each_label', cut_first_group_n: 1 }),
    /仅间隔切割/,
  );
});

test('continuationCutFirstGroup and editor resume preserve cut_every_n phase', () => {
  const every3 = { cut_mode: 'every_n', cut_every_n: 3 };
  assert.equal(continuationCutFirstGroup(every3, 5), 2);
  assert.equal(continuationCutFirstGroup(every3, 4), null);
  assert.equal(continuationCutFirstGroup(every3, 3), 1);
  assert.equal(continuationCutFirstGroup(every3, 2), 2);
  assert.equal(continuationCutFirstGroup(every3, 1), null);

  // Continuation of a continuation (leading group 2).
  const cont1 = { cut_mode: 'every_n', cut_every_n: 3, cut_first_group_n: 2 };
  assert.equal(continuationCutFirstGroup(cont1, 2), 1);
  assert.equal(continuationCutFirstGroup(cont1, 3), null);
  assert.equal(continuationCutFirstGroup(cont1, 4), 2);

  // buildEditorResumeRequest carries every_n settings cleanly into planResumeFromPhysicalRange.
  const req = buildEditorResumeRequest({
    source_ref: { draft_id: 'draft-1', template_id: null },
    page_start_global: 1,
    page_end_global: 10,
    total_pages: 10,
    batch: null,
    job: {
      copies: 1,
      native: {
        source_pages: 10,
        output_pages: 10,
        settings: { reverse_order: false, collate: false, cut_mode: 'every_n', cut_every_n: 3 },
        batch: null,
        recovery: null,
      },
    },
  }, 5);
  assert.deepEqual(req.jobSettings, {
    reverse_order: false,
    collate: false,
    cut_mode: 'every_n',
    cut_every_n: 3,
  });

  const mapped = planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView: makeRowsView(10),
    draftOptions: {
      range_mode: 'all',
      row_start: 1,
      row_end: 10,
      range_every: 1,
      include_hidden: false,
      copies_column: '',
      serial_count: 1,
      copies: 1,
      tiled: false,
    },
    resume: req,
  });
  assert.equal(mapped.ok, true);
  assert.equal(mapped.kind, 'range');
  assert.equal(mapped.rowStart, 5);
  assert.equal(mapped.rowEnd, 10);
  assert.equal(mapped.cutEveryN, 3);
  assert.equal(mapped.cutFirstGroupN, 2);

  // Exact-slice path (mid-copy split) also carries cutFirstGroupN.
  const exactMapped = planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView: makeRowsView(4),
    draftOptions: {
      range_mode: 'all',
      row_start: 1,
      row_end: 4,
      range_every: 1,
      include_hidden: false,
      copies_column: '',
      serial_count: 1,
      copies: 2,
      tiled: false,
    },
    resume: {
      startPage: 2,
      endPage: 8,
      totalPages: 8,
      isBatchSegment: false,
      isContinuation: false,
      jobCopies: 2,
      jobSourcePages: 4,
      jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: false, cut_mode: 'every_n', cut_every_n: 3 },
    },
  });
  assert.equal(exactMapped.ok, true);
  assert.equal(exactMapped.kind, 'exact_slice');
  assert.equal(exactMapped.cutEveryN, 3);
  assert.equal(exactMapped.cutFirstGroupN, 2);
});

test('coordination prunes cut_first_group_n when cut mode or interval changes', () => {
  const caps = {
    adapter: 'brother_raster',
    fields: {
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      chain_print: { supported: true },
      half_cut: { supported: true },
      special_tape_no_cut: { supported: true },
    },
  };
  const phased = normalizePrintSettings({
    cut_mode: 'every_n',
    cut_every_n: 3,
    cut_first_group_n: 2,
  });
  const kept = applyCutUiToSettings(phased, caps, { style: 'interval', endCut: true, everyN: 3 });
  assert.equal(kept.settings.cut_first_group_n, 2);

  const changedN = applyCutUiToSettings(phased, caps, { style: 'interval', endCut: true, everyN: 4 });
  assert.equal(Object.hasOwn(changedN.settings, 'cut_first_group_n'), false);

  const switchedFull = applyCutUiToSettings(phased, caps, { style: 'full', endCut: true });
  assert.equal(Object.hasOwn(switchedFull.settings, 'cut_first_group_n'), false);

  const coord = coordinatePrintSettings({ ...phased, cut_mode: 'each_label' }, caps, 'cut_mode');
  assert.equal(Object.hasOwn(coord.settings, 'cut_first_group_n'), false);
});
