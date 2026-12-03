// Pure print-range, per-record copies, and serial numbering page-plan engine.
// Shared by print preview, native/IPP print submission, and PDF export.
import { bindText, documentWarnings } from './editor-model.js';
import { resolveDateTimeText } from './editor-datetime.js';
import { advanceSequence } from './editor-sequence.js';

export const RANGE_MODES = [
  { id: 'all', label: '全部记录' },
  { id: 'current', label: '当前记录' },
  { id: 'marked', label: '标记记录' },
  { id: 'range', label: '记录范围' },
];

export function parseRecordCopies(raw, { rowLabel, columnName, maxCopies = 1000 }) {
  const text = String(raw ?? '');
  const trimmed = text.trim();
  if (!trimmed) {
    throw new Error(`${rowLabel}“${columnName}”为空`);
  }
  if (!/^[+]?\d+$/.test(trimmed)) {
    throw new Error(`${rowLabel}“${columnName}”须为正整数`);
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value < 1) {
    throw new Error(`${rowLabel}“${columnName}”须为正整数`);
  }
  if (value > maxCopies) {
    throw new Error(`${rowLabel}份数超上限（最多 ${maxCopies}）`);
  }
  return value;
}

export function selectDatasetRecords(dataView, {
  range_mode = 'all',
  row_start = 1,
  row_end = null,
  range_every = 1,
  include_hidden = false,
  preview_row = 0,
} = {}) {
  const pool = include_hidden ? (dataView?.allRows || []) : (dataView?.visibleRows || []);
  const withDisplayNumber = (entry, idx) => ({
    ...entry,
    viewIndex: idx,
    displayRowNumber: idx + 1,
  });

  if (range_mode === 'all') {
    if (!pool.length) {
      throw new Error(include_hidden ? '没有可打印的记录' : '当前筛选无匹配记录');
    }
    return pool.map(withDisplayNumber);
  }

  if (range_mode === 'current') {
    const visible = dataView?.visibleRows || [];
    let current = visible[preview_row] || null;
    if (current) {
      const idxInPool = pool.findIndex((item) => item.sourceIndex === current.sourceIndex);
      if (idxInPool >= 0) return [withDisplayNumber(pool[idxInPool], idxInPool)];
    }
    if (pool.length) {
      const safeIndex = Math.max(0, Math.min(pool.length - 1, Number.isSafeInteger(preview_row) ? preview_row : 0));
      return [withDisplayNumber(pool[safeIndex], safeIndex)];
    }
    throw new Error('没有可打印的记录');
  }

  if (range_mode === 'marked') {
    const marked = pool.map(withDisplayNumber).filter((entry) => entry.marked);
    if (!marked.length) {
      const hint = !include_hidden && (dataView?.markedCount || 0) > 0
        ? '，可勾选“包括隐藏记录”'
        : '，请先在“数据”页标记';
      throw new Error(`没有已标记的记录${hint}`);
    }
    return marked;
  }

  if (range_mode === 'range') {
    if (!pool.length) throw new Error('当前范围无记录');
    const start = Number(row_start);
    const end = row_end == null ? pool.length : Number(row_end);
    const every = Number(range_every ?? 1);
    if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start || end > pool.length) {
      throw new Error(`记录范围须在 1–${pool.length} 且起止有序`);
    }
    if (!Number.isInteger(every) || every < 1 || every > 10_000) {
      throw new Error('每 N 条须为 1–10000 的整数');
    }
    const chosen = [];
    for (let i = start - 1; i < end; i += every) {
      chosen.push(withDisplayNumber(pool[i], i));
    }
    return chosen;
  }

  throw new Error('打印范围无效');
}

/**
 * Canonical single-record serial cursor computation shared across all range modes
 * (`all`, `current`, `range`, `marked`), native UI, and unified editor.
 * - When `resetPerRecord` is true, each record starts its serial sequence at `serialOffset` (0, 1, ...).
 * - Otherwise, the record's position in the active view (`record.viewIndex`) determines its base
 *   offset (`viewIndex * perRecordSerialCount + serialOffset`), so selecting `current`, a sub-range,
 *   or marked rows never restarts numbering from 0.
 */
export function resolveRecordSerialIndex(
  record,
  serialOffset = 0,
  { perRecordSerialCount = 1, resetPerRecord = false } = {},
) {
  const safeOffset = Number.isInteger(serialOffset) && serialOffset >= 0 ? serialOffset : 0;
  if (resetPerRecord) return safeOffset;
  const rawViewIndex = record?.viewIndex;
  const viewIndex = Number.isInteger(rawViewIndex) && rawViewIndex >= 0 ? rawViewIndex : 0;
  const safePerRecord =
    Number.isInteger(perRecordSerialCount) && perRecordSerialCount >= 1 ? perRecordSerialCount : 1;
  return viewIndex * safePerRecord + safeOffset;
}

/**
 * Builds the exact page plan for printing / PDF export / preview.
 * - Without dataset: generates `serial_count` pages (1..max_source_pages) with uniform `copies`.
 * - With dataset: selects records via range_mode + include_hidden + range_every, applies
 *   sequence counting (`serial_count` per record when sequence enabled, respecting `reset_per_record`),
 *   and applies either uniform `copies` or per-record `copies_column` (strictly validated).
 */
export function buildPrintPlan({
  hasDataset = false,
  dataView = null,
  sequence = null,
  options = {},
  limits = {},
} = {}) {
  const maxSourcePages = limits.max_source_pages ?? 100;
  const maxCopies = limits.max_copies ?? 1000;
  const maxOutputPages = limits.max_output_pages ?? 1000;
  const seqEnabled = Boolean(sequence?.enabled);
  const resetPerRecord = Boolean(options.reset_per_record ?? sequence?.reset_per_record ?? false);
  const resetAfterPrint = (options.reset_after_print ?? sequence?.reset_after_print ?? true) !== false;

  if (!hasDataset) {
    const serialCount = Number(options.serial_count ?? 1);
    if (!Number.isInteger(serialCount) || serialCount < 1 || serialCount > maxSourcePages) {
      throw new Error(`张数须为 1–${maxSourcePages}`);
    }
    const uniformCopies = Number(options.copies ?? 1);
    if (!Number.isInteger(uniformCopies) || uniformCopies < 1 || uniformCopies > maxCopies) {
      throw new Error(`份数须为 1–${maxCopies}`);
    }
    if (serialCount * uniformCopies > maxOutputPages) {
      throw new Error(`总张数超上限（最多 ${maxOutputPages} 张）`);
    }
    const baseSerialIndex =
      seqEnabled
      && options.range_mode === 'current'
      && Number.isInteger(options.preview_row)
      && options.preview_row > 0
        ? options.preview_row
        : 0;
    const uniqueEntries = Array.from({ length: serialCount }, (_, i) => ({
      uniqueIndex: i,
      row: {},
      sourceIndex: -1,
      displayRowNumber: baseSerialIndex + i + 1,
      serialIndex: baseSerialIndex + i,
      copies: 1,
    }));
    const sourceSlots = uniqueEntries.map((entry) => ({
      uniqueIndex: entry.uniqueIndex,
      row: entry.row,
      sourceIndex: entry.sourceIndex,
      displayRowNumber: entry.displayRowNumber,
      serialIndex: entry.serialIndex,
      copyNumber: 1,
      totalRecordCopies: 1,
    }));
    return {
      usesCopiesColumn: false,
      copiesColumn: '',
      uniformCopies,
      recordCount: serialCount,
      uniqueEntries,
      sourceSlots,
      totalSourcePages: sourceSlots.length,
      totalOutputPages: sourceSlots.length * uniformCopies,
      serialStepsConsumed: seqEnabled ? baseSerialIndex + serialCount : 0,
      resetAfterPrint,
      resetPerRecord: false,
    };
  }

  const records = selectDatasetRecords(dataView, options);
  const copiesColumn = typeof options.copies_column === 'string' ? options.copies_column : '';
  const usesCopiesColumn = Boolean(copiesColumn);
  const perRecordSerialCount = seqEnabled ? Number(options.serial_count ?? 1) : 1;
  if (!Number.isInteger(perRecordSerialCount) || perRecordSerialCount < 1 || perRecordSerialCount > maxSourcePages) {
    throw new Error(`序号计数须为 1–${maxSourcePages}`);
  }

  let uniformCopies = 1;
  if (!usesCopiesColumn) {
    uniformCopies = Number(options.copies ?? 1);
    if (!Number.isInteger(uniformCopies) || uniformCopies < 1 || uniformCopies > maxCopies) {
      throw new Error(`份数须为 1–${maxCopies}`);
    }
  }

  const uniqueEntries = [];
  const sourceSlots = [];
  const perRecordLimit = Math.min(maxCopies, maxSourcePages);
  let maxSerialIndex = -1;

  for (const record of records) {
    let recordCopies = 1;
    if (usesCopiesColumn) {
      if (!Object.hasOwn(record.row, copiesColumn)) {
        throw new Error(`份数列“${copiesColumn}”不存在`);
      }
      const rowLabel = record.displayRowNumber === record.sourceIndex + 1
        ? `第 ${record.displayRowNumber} 行`
        : `第 ${record.displayRowNumber} 行（原始第 ${record.sourceIndex + 1} 行）`;
      recordCopies = parseRecordCopies(record.row[copiesColumn], {
        rowLabel,
        columnName: copiesColumn,
        maxCopies: perRecordLimit,
      });
    }

    for (let s = 0; s < perRecordSerialCount; s++) {
      const serialIndex = resolveRecordSerialIndex(record, s, {
        perRecordSerialCount,
        resetPerRecord,
      });
      if (serialIndex > maxSerialIndex) maxSerialIndex = serialIndex;
      const uniqueIndex = uniqueEntries.length;
      const entry = {
        uniqueIndex,
        row: record.row,
        sourceIndex: record.sourceIndex,
        displayRowNumber: record.displayRowNumber,
        serialIndex,
        copies: usesCopiesColumn ? recordCopies : 1,
      };
      uniqueEntries.push(entry);

      const repeatSlots = usesCopiesColumn ? recordCopies : 1;
      if (sourceSlots.length + repeatSlots > maxSourcePages) {
        throw new Error(`总张数超 ${maxSourcePages} 张上限，请缩小范围`);
      }
      for (let copyNum = 1; copyNum <= repeatSlots; copyNum++) {
        sourceSlots.push({
          uniqueIndex,
          row: record.row,
          sourceIndex: record.sourceIndex,
          displayRowNumber: record.displayRowNumber,
          serialIndex,
          copyNumber: copyNum,
          totalRecordCopies: repeatSlots,
        });
      }
    }
  }

  const totalOutputPages = sourceSlots.length * uniformCopies;
  if (totalOutputPages > maxOutputPages) {
    throw new Error(`总张数超设备上限（最多 ${maxOutputPages} 张）`);
  }

  return {
    usesCopiesColumn,
    copiesColumn,
    uniformCopies,
    recordCount: records.length,
    uniqueEntries,
    sourceSlots,
    totalSourcePages: sourceSlots.length,
    totalOutputPages,
    serialStepsConsumed: seqEnabled
      ? (resetPerRecord ? perRecordSerialCount : (maxSerialIndex >= 0 ? maxSerialIndex + 1 : 0))
      : 0,
    resetAfterPrint,
    resetPerRecord,
  };
}

/**
 * Pure helper resolving each page's bound visible object texts according to a print plan.
 * Used for deterministic verification that preview, PDF and print share identical page sequences.
 */
export function resolvePlanTexts(doc, plan, sequence = null, { now = new Date() } = {}) {
  const jobNow = now instanceof Date && !Number.isNaN(now.getTime()) ? now : new Date();
  const resolvedUnique = plan.uniqueEntries.map((entry) => {
    const warnings = documentWarnings(doc, entry.row, sequence, entry.serialIndex, { now: jobNow });
    if (warnings.some((w) => w.includes('未绑定') || w.includes('没有可见') || w.includes('冲突') || w.includes('偏移字段'))) {
      throw new Error(`第 ${entry.displayRowNumber} 行：${warnings.join('；')}`);
    }
    return doc.objects
      .filter((o) => !o.hidden && ['text', 'datetime', 'barcode'].includes(o.type))
      .map((o) => ({
        id: o.id,
        type: o.type,
        text: o.type === 'datetime'
          ? resolveDateTimeText(o, { now: jobNow, row: entry.row, strict: true }).text
          : bindText(o.text, entry.row, sequence, entry.serialIndex),
      }));
  });
  return plan.sourceSlots.map((slot) => ({
    displayRowNumber: slot.displayRowNumber,
    sourceIndex: slot.sourceIndex,
    serialIndex: slot.serialIndex,
    copyNumber: slot.copyNumber,
    totalRecordCopies: slot.totalRecordCopies,
    objects: resolvedUnique[slot.uniqueIndex],
  }));
}

export function nextSequenceAfterPrint(sequence, plan) {
  if (!sequence?.enabled || !plan || plan.resetAfterPrint !== false) return sequence;
  return advanceSequence({ ...sequence, reset_after_print: false }, plan.serialStepsConsumed);
}

/** Expands source page indices into physical output order (matches backend print_settings::output_order). */
export function expandOutputOrder(sourcePages, copies = 1, { reverse_order = false, collate = false } = {}) {
  if (!Number.isSafeInteger(sourcePages) || sourcePages < 1 || sourcePages > 100) {
    throw new Error('张数须为 1–100');
  }
  if (!Number.isSafeInteger(copies) || copies < 1 || copies > 1000) {
    throw new Error('份数须为 1–1000');
  }
  if (sourcePages * copies > 1000) {
    throw new Error('总张数超上限（最多 1000 张）');
  }
  const sources = Array.from({ length: sourcePages }, (_, i) => i);
  if (reverse_order) sources.reverse();
  const order = [];
  if (collate) {
    for (let c = 0; c < copies; c++) order.push(...sources);
  } else {
    for (const s of sources) {
      for (let c = 0; c < copies; c++) order.push(s);
    }
  }
  return order;
}

function summarizeRowRuns(slots) {
  const runs = [];
  for (const slot of slots) {
    const last = runs.at(-1);
    if (last && last.row === slot.displayRowNumber) last.count++;
    else runs.push({ row: slot.displayRowNumber, count: 1 });
  }
  const head = runs.slice(0, 4).map((r) => `第 ${r.row} 行×${r.count}`).join('、');
  return runs.length > 4 ? `${head} 等共 ${slots.length} 张` : head;
}

function tryFactorUniformRange(remainingSlots, { jobSettings, maxSourcePages, maxCopies, maxOutputPages }) {
  const rowNumbers = remainingSlots.map((slot) => slot.displayRowNumber);
  const uniqueSorted = [...new Set(rowNumbers)].sort((a, b) => a - b);
  const m = uniqueSorted.length;
  if (!m || m > maxSourcePages) return null;
  if (remainingSlots.length > maxOutputPages || remainingSlots.length % m !== 0) return null;
  const copies = remainingSlots.length / m;
  if (!Number.isSafeInteger(copies) || copies < 1 || copies > maxCopies) return null;

  let rangeEvery = 1;
  if (m > 1) {
    rangeEvery = uniqueSorted[1] - uniqueSorted[0];
    if (!Number.isSafeInteger(rangeEvery) || rangeEvery < 1 || rangeEvery > 10_000) return null;
    for (let i = 2; i < m; i++) {
      if (uniqueSorted[i] - uniqueSorted[i - 1] !== rangeEvery) return null;
    }
  }

  const candidates = m === 1
    ? [[false, false]]
    : copies === 1
      ? [[false, false], [true, false]]
      : [
          [false, false],
          [Boolean(jobSettings.reverse_order), Boolean(jobSettings.collate)],
          [false, true],
          [true, false],
          [true, true],
        ];
  const seen = new Set();
  for (const [reverseOrder, collate] of candidates) {
    const key = `${reverseOrder}:${collate}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const expanded = expandOutputOrder(m, copies, { reverse_order: reverseOrder, collate })
      .map((idx) => uniqueSorted[idx]);
    if (expanded.length === rowNumbers.length && expanded.every((val, i) => val === rowNumbers[i])) {
      const rowStart = uniqueSorted[0], rowEnd = uniqueSorted[m - 1];
      const rangePart = rangeEvery > 1
        ? `第 ${rowStart}–${rowEnd} 行（每 ${rangeEvery} 条）`
        : `第 ${rowStart}${rowEnd > rowStart ? `–${rowEnd}` : ''} 行`;
      const copyPart = copies > 1 ? `，各 ${copies} 张` : '';
      const orderPart = `${reverseOrder ? '，逆序打印' : ''}${collate ? '，整套重复' : ''}`;
      return {
        rowStart,
        rowEnd,
        rangeEvery,
        copies,
        reverseOrder,
        collate,
        summaryText: `${rangePart}${copyPart}${orderPart}`,
      };
    }
  }
  return null;
}

/** Computes the leading short group size (`cut_first_group_n`) for an editor continuation. */
export function continuationCutFirstGroup(jobSettings, startPage) {
  if (!jobSettings || jobSettings.cut_mode !== 'every_n') return null;
  const n = jobSettings.cut_every_n;
  if (!Number.isSafeInteger(n) || n <= 1 || !Number.isSafeInteger(startPage) || startPage < 1) return null;
  const origFirst = Number.isSafeInteger(jobSettings.cut_first_group_n)
    && jobSettings.cut_first_group_n >= 1
    && jobSettings.cut_first_group_n < n
    ? jobSettings.cut_first_group_n
    : n;
  const dist = (((origFirst - startPage) % n) + n) % n + 1;
  return dist < n ? dist : null;
}

/**
 * Maps a 1-based physical output page range from a failed/unconfirmed native job back to exact
 * editor rows and copy counts according to the original job's expanded physical output order.
 * Returns `{ ok: false, reason, message }` whenever exact reconstruction cannot be guaranteed.
 */
export function planResumeFromPhysicalRange({
  fromDraft = false,
  hasDataset = false,
  dataView = null,
  sequence = null,
  draftOptions = {},
  resume = {},
  limits = {},
} = {}) {
  const fail = (reason, message) => ({ ok: false, reason, message });
  const maxSourcePages = limits.max_source_pages ?? 100;
  const maxCopies = limits.max_copies ?? 1000;
  const maxOutputPages = limits.max_output_pages ?? 1000;

  const { startPage, endPage, isBatchSegment, isContinuation, jobCopies, jobSourcePages, jobOutputPages, jobSettings } = resume || {};
  if (!Number.isSafeInteger(startPage) || startPage < 1) {
    return fail('invalid_range', '原范围无效，请重新选择范围');
  }
  if (endPage != null && (!Number.isSafeInteger(endPage) || endPage < startPage)) {
    return fail('invalid_range', '原范围无效，请重新选择范围');
  }
  if (!fromDraft) return fail('no_draft', '未关联草稿，请重新选择范围');
  if (!hasDataset || !dataView) return fail('no_dataset', '无数据集，请重新选择范围');
  if (isBatchSegment) return fail('batch_segment', '拆分任务无法定位，请重新选择范围');
  if (isContinuation) return fail('continuation_job', '续打任务无法定位，请重新选择范围');
  if (
    !jobSettings
    || typeof jobSettings.reverse_order !== 'boolean'
    || typeof jobSettings.collate !== 'boolean'
    || !Number.isSafeInteger(jobSourcePages) || jobSourcePages < 1
    || !Number.isSafeInteger(jobCopies) || jobCopies < 1
  ) {
    return fail('missing_order', '缺少原打印顺序，请重新选择范围');
  }
  if (draftOptions?.tiled === true) return fail('tiled', '分片设置无法定位，请重新选择范围');
  if (sequence?.enabled && sequence.reset_after_print === false && (sequence.continue_offset || 0) > 0) {
    return fail('sequence_advanced', '流水号已推进，请重新选择范围');
  }

  let basePlan, fullOrder;
  try {
    basePlan = buildPrintPlan({
      hasDataset: true,
      dataView,
      sequence,
      options: draftOptions,
      limits: { max_source_pages: 100, max_copies: 1000, max_output_pages: 1000 },
    });
    fullOrder = expandOutputOrder(jobSourcePages, jobCopies, jobSettings);
  } catch {
    return fail('dataset_mismatch', '数据与原任务不符，请重新选择范围');
  }

  const expectedOutputPages = Number.isSafeInteger(jobOutputPages) ? jobOutputPages : jobSourcePages * jobCopies;
  if (
    basePlan.totalSourcePages !== jobSourcePages
    || basePlan.uniformCopies !== jobCopies
    || basePlan.totalOutputPages !== expectedOutputPages
    || fullOrder.length !== expectedOutputPages
  ) {
    return fail('dataset_mismatch', '数据与原任务不符，请重新选择范围');
  }

  const effectiveEnd = endPage == null ? expectedOutputPages : endPage;
  if (startPage > expectedOutputPages || effectiveEnd > expectedOutputPages) {
    return fail('dataset_mismatch', '数据与原任务不符，请重新选择范围');
  }

  const remainingOrder = fullOrder.slice(startPage - 1, effectiveEnd);
  if (!remainingOrder.length) return fail('invalid_range', '原范围无效，请重新选择范围');
  const remainingSlots = remainingOrder.map((srcIdx) => basePlan.sourceSlots[srcIdx]);
  const includeHidden = Boolean(draftOptions?.include_hidden);
  const cutFirstGroupN = continuationCutFirstGroup(jobSettings, startPage);
  const cutEveryN = cutFirstGroupN ? jobSettings.cut_every_n : null;

  if (!basePlan.usesCopiesColumn && !sequence?.enabled) {
    const factored = tryFactorUniformRange(remainingSlots, {
      jobSettings,
      maxSourcePages,
      maxCopies,
      maxOutputPages,
    });
    if (factored) {
      return {
        ok: true,
        kind: 'range',
        includeHidden,
        totalOutputPages: remainingSlots.length,
        cutEveryN,
        cutFirstGroupN,
        ...factored,
      };
    }
  }

  if (remainingSlots.length > maxSourcePages || remainingSlots.length > maxOutputPages) {
    return fail('exceeds_source_limit', '剩余范围超 100 张，请手动分段');
  }

  const entryIndexByKey = new Map();
  const uniqueEntries = [];
  const totalPerEntry = new Map();
  for (const slot of remainingSlots) {
    const key = `${slot.sourceIndex}:${slot.serialIndex}`;
    totalPerEntry.set(key, (totalPerEntry.get(key) || 0) + 1);
  }
  const seenPerEntry = new Map();
  const sourceSlots = [];
  for (const slot of remainingSlots) {
    const key = `${slot.sourceIndex}:${slot.serialIndex}`;
    let uniqueIndex = entryIndexByKey.get(key);
    if (uniqueIndex === undefined) {
      uniqueIndex = uniqueEntries.length;
      entryIndexByKey.set(key, uniqueIndex);
      uniqueEntries.push({
        uniqueIndex,
        row: slot.row,
        sourceIndex: slot.sourceIndex,
        displayRowNumber: slot.displayRowNumber,
        serialIndex: slot.serialIndex,
        copies: totalPerEntry.get(key),
      });
    }
    const copyNumber = (seenPerEntry.get(key) || 0) + 1;
    seenPerEntry.set(key, copyNumber);
    sourceSlots.push({
      uniqueIndex,
      row: slot.row,
      sourceIndex: slot.sourceIndex,
      displayRowNumber: slot.displayRowNumber,
      serialIndex: slot.serialIndex,
      copyNumber,
      totalRecordCopies: totalPerEntry.get(key),
    });
  }

  const displayRows = remainingSlots.map((s) => s.displayRowNumber);
  const uniqueRowCount = new Set(displayRows).size;
  const plan = {
    usesCopiesColumn: false,
    copiesColumn: '',
    uniformCopies: 1,
    recordCount: uniqueRowCount,
    uniqueEntries,
    sourceSlots,
    totalSourcePages: sourceSlots.length,
    totalOutputPages: sourceSlots.length,
    serialStepsConsumed: sequence?.enabled ? uniqueEntries.length : 0,
    resetAfterPrint: basePlan.resetAfterPrint,
    resetPerRecord: basePlan.resetPerRecord,
  };

  return {
    ok: true,
    kind: 'exact_slice',
    includeHidden,
    minDisplayRow: Math.min(...displayRows),
    maxDisplayRow: Math.max(...displayRows),
    copies: 1,
    reverseOrder: false,
    collate: false,
    totalOutputPages: sourceSlots.length,
    summaryText: summarizeRowRuns(remainingSlots),
    cutEveryN,
    cutFirstGroupN,
    plan,
  };
}
