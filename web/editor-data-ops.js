// Pure dataset editing, column-rename binding sync, batch sequence fill, and auto-match operations.
// Zero DOM dependencies; enforces the same limits as backend dataset and draft storage.
import { createObject, syncLinkedText } from './editor-model.js';
import { expandSequence, MAX_EXPAND_SEQUENCE_COUNT } from './editor-sequence.js';

export const DATASET_LIMITS = Object.freeze({
  MAX_ROWS: 10_000,
  MAX_COLS: 200,
  MAX_CELL_CHARS: 32_767,
  MAX_COL_NAME_BYTES: 500,
  MAX_DATASET_BYTES: 16 * 1024 * 1024,
  MAX_JSON_BYTES: 24 * 1024 * 1024,
  MAX_DOCUMENT_OBJECTS: 200,
  MAX_FILL_ROWS: MAX_EXPAND_SEQUENCE_COUNT,
});

const ENCODER = new TextEncoder();
const PLACEHOLDER_RE = /\{\{\s*([^{}]+?)\s*\}\}/g;

const utf8Bytes = (text) => ENCODER.encode(String(text ?? '')).length;
const charCount = (text) => [...String(text ?? '')].length;

/** Validates a single cell string against backend character limits. */
export function validateCellValue(raw) {
  const value = String(raw ?? '');
  if (charCount(value) > DATASET_LIMITS.MAX_CELL_CHARS) {
    throw new Error('单元格内容过长');
  }
  return value;
}

/** Validates dataset structure, row/column bounds, cell length, total text bytes, and JSON size. */
export function assertDatasetLimits(data, { checkJsonSize = true } = {}) {
  if (!data || !Array.isArray(data.columns) || !Array.isArray(data.rows)) {
    throw new Error('数据集格式无效');
  }
  if (data.columns.length < 1 || data.columns.length > DATASET_LIMITS.MAX_COLS) {
    throw new Error(`列数须为 1–${DATASET_LIMITS.MAX_COLS}`);
  }
  if (data.rows.length > DATASET_LIMITS.MAX_ROWS) {
    throw new Error(`已达 ${DATASET_LIMITS.MAX_ROWS} 行上限`);
  }
  let totalBytes = 0;
  for (const row of data.rows) {
    if (!Array.isArray(row) || row.length !== data.columns.length) {
      throw new Error('数据行宽度与列数不符');
    }
    for (const raw of row) {
      const cell = validateCellValue(raw);
      totalBytes += utf8Bytes(cell);
      if (totalBytes > DATASET_LIMITS.MAX_DATASET_BYTES) {
        throw new Error('数据体积超过上限');
      }
    }
  }
  if (checkJsonSize && utf8Bytes(JSON.stringify(data)) > DATASET_LIMITS.MAX_JSON_BYTES) {
    throw new Error('数据集过大，超出保存上限');
  }
  return totalBytes;
}

/** Validates a dataset column title (non-empty, unique, no control chars or placeholder braces). */
export function validateColumnName(rawName, {
  columns = [],
  jointFields = [],
  sequenceField = null,
  ignoreName = null,
} = {}) {
  const name = String(rawName ?? '').trim();
  if (!name) throw new Error('列名不能为空');
  if (utf8Bytes(name) > DATASET_LIMITS.MAX_COL_NAME_BYTES) throw new Error('列名过长');
  if (/[\x00-\x1f\x7f]/.test(name) || name.includes('{{') || name.includes('}}')) {
    throw new Error('列名含不支持的字符');
  }
  if (columns.some((col) => col === name && col !== ignoreName)) {
    throw new Error('列名已存在');
  }
  if (jointFields.some((jf) => jf.name === name)) {
    throw new Error('列名与联合字段重名');
  }
  if (sequenceField && name === sequenceField) {
    throw new Error('列名与流水号重名');
  }
  return name;
}

/** Generates the next non-colliding default column name (列1, 列2, ...). */
export function nextDefaultColumnName(columns = [], jointFields = [], sequenceField = null) {
  const taken = new Set([
    ...columns,
    ...(jointFields || []).map((jf) => jf.name),
    ...(sequenceField ? [sequenceField] : []),
  ]);
  for (let i = 1; i <= DATASET_LIMITS.MAX_COLS + 200; i++) {
    const candidate = `列${i}`;
    if (!taken.has(candidate)) return candidate;
  }
  throw new Error('无法生成可用列名');
}

function normalizeDataClone(data) {
  if (!data || !Array.isArray(data.columns) || !Array.isArray(data.rows)) {
    throw new Error('无可用数据集');
  }
  const next = structuredClone(data);
  const colLen = next.columns.length;
  next.rows = next.rows.map((row) => Array.from({ length: colLen }, (_, i) => String(row?.[i] ?? '')));
  next.marked = Array.from({ length: next.rows.length }, (_, i) => next.marked?.[i] === true);
  next.joint_fields = Array.isArray(next.joint_fields) ? next.joint_fields : [];
  next.warnings = Array.isArray(next.warnings) ? next.warnings : [];
  next.total_rows = next.rows.length;
  return next;
}

/** Creates an empty editable dataset compatible with import/save/draft/print pipelines. */
export function createEmptyDataset({
  name = '未命名数据集',
  columns = null,
  columnCount = 3,
  rowCount = 5,
  sequenceField = null,
} = {}) {
  const datasetName = String(name ?? '').trim() || '未命名数据集';
  if (utf8Bytes(datasetName) > 200 || /[\x00-\x1f\x7f]/.test(datasetName)) {
    throw new Error('数据集名称无效');
  }
  let resolvedCols;
  if (Array.isArray(columns)) {
    if (columns.length < 1 || columns.length > DATASET_LIMITS.MAX_COLS) {
      throw new Error(`列数须为 1–${DATASET_LIMITS.MAX_COLS}`);
    }
    resolvedCols = [];
    for (const raw of columns) {
      resolvedCols.push(validateColumnName(raw, { columns: resolvedCols, sequenceField }));
    }
  } else {
    const cols = Number(columnCount);
    if (!Number.isInteger(cols) || cols < 1 || cols > DATASET_LIMITS.MAX_COLS) {
      throw new Error(`列数须为 1–${DATASET_LIMITS.MAX_COLS}`);
    }
    resolvedCols = [];
    for (let i = 0; i < cols; i++) {
      resolvedCols.push(nextDefaultColumnName(resolvedCols, [], sequenceField));
    }
  }
  const rowsCount = Number(rowCount);
  if (!Number.isInteger(rowsCount) || rowsCount < 0 || rowsCount > DATASET_LIMITS.MAX_ROWS) {
    throw new Error(`行数须为 0–${DATASET_LIMITS.MAX_ROWS}`);
  }
  const rows = Array.from({ length: rowsCount }, () => Array(resolvedCols.length).fill(''));
  const data = {
    columns: resolvedCols,
    rows,
    marked: Array(rowsCount).fill(false),
    joint_fields: [],
    total_rows: rowsCount,
    formula_cells: 0,
    warnings: [],
  };
  assertDatasetLimits(data);
  return { id: null, revision: null, name: datasetName, data };
}

/** Inserts one or more rows at `index` (appending at the end when omitted). */
export function insertRow(data, { index = null, values = null, count = 1 } = {}) {
  const next = normalizeDataClone(data);
  if (!Number.isInteger(count) || count < 1) throw new Error('插入行数须为正整数');
  if (next.rows.length + count > DATASET_LIMITS.MAX_ROWS) {
    throw new Error(`已达 ${DATASET_LIMITS.MAX_ROWS} 行上限`);
  }
  const at = index == null ? next.rows.length : Math.max(0, Math.min(next.rows.length, Number(index)));
  if (!Number.isInteger(at)) throw new Error('行位置无效');
  const template = Array.from({ length: next.columns.length }, (_, col) => validateCellValue(values?.[col] ?? ''));
  const inserted = Array.from({ length: count }, () => [...template]);
  const insertedMarks = Array(count).fill(false);
  next.rows.splice(at, 0, ...inserted);
  next.marked.splice(at, 0, ...insertedMarks);
  next.total_rows = next.rows.length;
  assertDatasetLimits(next);
  return {
    data: next,
    insertedIndices: Array.from({ length: count }, (_, i) => at + i),
  };
}

/** Deletes rows at the given source indices while keeping `marked` aligned. */
export function deleteRows(data, indices) {
  const next = normalizeDataClone(data);
  const toDelete = new Set(
    [...(indices || [])].filter((idx) => Number.isInteger(idx) && idx >= 0 && idx < next.rows.length),
  );
  if (!toDelete.size) throw new Error('请先选定要删除的行');
  const rows = [];
  const marked = [];
  for (let i = 0; i < next.rows.length; i++) {
    if (!toDelete.has(i)) {
      rows.push(next.rows[i]);
      marked.push(next.marked[i]);
    }
  }
  next.rows = rows;
  next.marked = marked;
  next.total_rows = rows.length;
  return { data: next, deletedCount: toDelete.size };
}

/** Inserts a new column at `index` (defaulting to rightmost). */
export function insertColumn(data, {
  name = null,
  index = null,
  defaultValue = '',
  sequenceField = null,
} = {}) {
  const next = normalizeDataClone(data);
  if (next.columns.length >= DATASET_LIMITS.MAX_COLS) {
    throw new Error(`已达 ${DATASET_LIMITS.MAX_COLS} 列上限`);
  }
  const colName = name == null || String(name).trim() === ''
    ? nextDefaultColumnName(next.columns, next.joint_fields, sequenceField)
    : validateColumnName(name, { columns: next.columns, jointFields: next.joint_fields, sequenceField });
  const cellVal = validateCellValue(defaultValue);
  const at = index == null ? next.columns.length : Math.max(0, Math.min(next.columns.length, Number(index)));
  if (!Number.isInteger(at)) throw new Error('列位置无效');
  next.columns.splice(at, 0, colName);
  for (const row of next.rows) row.splice(at, 0, cellVal);
  assertDatasetLimits(next);
  return { data: next, columnIndex: at, columnName: colName };
}

/** Counts canvas objects (v1 or unified v3) referencing a given field name. */
export function countFieldReferences(doc, fieldName) {
  if (!doc || !fieldName) return 0;
  let count = 0;
  const mirroredTables = new Set();
  if (Array.isArray(doc.objects)) {
    for (const o of doc.objects) {
      if (o?.table_group) mirroredTables.add(o.table_group);
      if (o?.type === 'text' || o?.type === 'barcode') {
        const raw = typeof o.content === 'string' ? o.content : o.text;
        const matches = [...String(raw || '').matchAll(PLACEHOLDER_RE)];
        if (matches.some((m) => m[1] === fieldName) || (o.partial_sequence?.enabled && o.partial_sequence.field === fieldName)) {
          count++;
        }
      } else if (o?.type === 'datetime' && o.dt_offset_field === fieldName) {
        count++;
      }
    }
  }
  if (Array.isArray(doc.table_groups)) {
    for (const tb of doc.table_groups) {
      if (!tb || mirroredTables.has(tb.id) || !Array.isArray(tb.cells)) continue;
      for (const cell of tb.cells) {
        if (!cell) continue;
        const matches = [...String(cell.text || '').matchAll(PLACEHOLDER_RE)];
        if (matches.some((m) => m[1] === fieldName) || cell.datetime?.dt_offset_field === fieldName) count++;
      }
    }
  }
  return count;
}

/** Deletes a column by index; refuses to delete the last column or a column used by joint fields. */
export function deleteColumn(data, columnIndex, { document = null, documents = null } = {}) {
  const next = normalizeDataClone(data);
  if (!Number.isInteger(columnIndex) || columnIndex < 0 || columnIndex >= next.columns.length) {
    throw new Error('指定列不存在');
  }
  if (next.columns.length <= 1) throw new Error('至少保留一列');
  const deletedName = next.columns[columnIndex];
  const blockingJoint = next.joint_fields.find((jf) => (jf.parts || []).some((p) => p.kind === 'column' && p.column === deletedName));
  if (blockingJoint) {
    throw new Error(`列被联合字段“${blockingJoint.name}”引用`);
  }
  next.columns.splice(columnIndex, 1);
  for (const row of next.rows) row.splice(columnIndex, 1);
  const uniqueDocs = new Set([document, ...(Array.isArray(documents) ? documents : [])].filter(Boolean));
  let affectedObjects = 0;
  for (const doc of uniqueDocs) affectedObjects += countFieldReferences(doc, deletedName);
  return {
    data: next,
    deletedName,
    affectedObjects,
  };
}

/** Renames a column header and keeps joint_fields references consistent. */
export function renameColumn(data, columnIndex, rawNewName, { sequenceField = null } = {}) {
  const next = normalizeDataClone(data);
  if (!Number.isInteger(columnIndex) || columnIndex < 0 || columnIndex >= next.columns.length) {
    throw new Error('指定列不存在');
  }
  const oldName = next.columns[columnIndex];
  const newName = validateColumnName(rawNewName, {
    columns: next.columns,
    jointFields: next.joint_fields,
    sequenceField,
    ignoreName: oldName,
  });
  if (newName === oldName) {
    return { data: next, oldName, newName, changed: false, updatedJointFields: 0 };
  }
  next.columns[columnIndex] = newName;
  let updatedJointFields = 0;
  for (const jf of next.joint_fields) {
    let touched = false;
    for (const part of jf.parts || []) {
      if (part.kind === 'column' && part.column === oldName) {
        part.column = newName;
        touched = true;
      }
    }
    if (touched) updatedJointFields++;
  }
  assertDatasetLimits(next);
  return { data: next, oldName, newName, changed: true, updatedJointFields };
}

function replacePlaceholder(text, oldName, newName) {
  const raw = String(text ?? '');
  let replaced = 0;
  const updated = raw.replace(PLACEHOLDER_RE, (full, key) => {
    if (key !== oldName) return full;
    replaced++;
    return `{{${newName}}}`;
  });
  const remainder = raw.replace(PLACEHOLDER_RE, '');
  const malformed = (remainder.includes('{{') || remainder.includes('}}')) && remainder.includes(oldName);
  return { updated, replaced, malformed };
}

/**
 * Synchronizes a renamed data column across canvas objects (`text`, `barcode`, `datetime`)
 * and `table_groups` cells. Skips edit-locked objects and flags malformed placeholders.
 */
export function syncRenamedColumnInDocument(document, oldName, newName) {
  if (!document || !Array.isArray(document.objects) || !oldName || !newName || oldName === newName) {
    return {
      document: document ? structuredClone(document) : document,
      changed: false,
      updatedObjects: 0,
      updatedTableCells: 0,
      skippedLocked: 0,
      skippedMalformed: 0,
      warnings: [],
    };
  }
  const next = structuredClone(document);
  let updatedObjects = 0;
  let updatedTableCells = 0;
  let skippedLocked = 0;
  let skippedMalformed = 0;
  const updatedLinks = new Set();
  const lockedLinks = new Set();
  const lockedTableCells = new Set();

  for (const o of next.objects) {
    if (o.table_group && o.table_cell && o.edit_locked) {
      lockedTableCells.add(`${o.table_group}::${o.table_cell}`);
    }
    if (o.type === 'text' || o.type === 'barcode') {
      const res = replacePlaceholder(o.text, oldName, newName);
      if (res.malformed) skippedMalformed++;
      if (res.replaced > 0) {
        if (o.edit_locked) {
          skippedLocked++;
          if (o.link_id) lockedLinks.add(o.link_id);
        } else {
          o.text = res.updated;
          updatedObjects++;
          if (o.link_id) updatedLinks.add(o.link_id);
        }
      }
    } else if (o.type === 'datetime' && o.dt_offset_field === oldName) {
      if (o.edit_locked) {
        skippedLocked++;
      } else {
        o.dt_offset_field = newName;
        updatedObjects++;
      }
    }
  }

  for (const table of next.table_groups || []) {
    for (const cell of table.cells || []) {
      const cellKey = `${table.id}::${cell.row}:${cell.col}`;
      if (cell.kind === 'datetime' && cell.datetime?.dt_offset_field === oldName && !lockedTableCells.has(cellKey)) {
        cell.datetime.dt_offset_field = newName;
        updatedTableCells++;
      } else {
        const res = replacePlaceholder(cell.text, oldName, newName);
        if (res.replaced > 0 && !lockedTableCells.has(cellKey)) {
          cell.text = res.updated;
          updatedTableCells++;
        }
      }
    }
  }

  const warnings = [];
  if (skippedLocked > 0) warnings.push(`有 ${skippedLocked} 个禁编对象未同步`);
  if ([...lockedLinks].some((id) => updatedLinks.has(id))) warnings.push('部分链接对象禁编未同步');
  if (skippedMalformed > 0) warnings.push('存在异常占位符，请核对');

  return {
    document: next,
    changed: updatedObjects > 0 || updatedTableCells > 0,
    updatedObjects,
    updatedTableCells,
    skippedLocked,
    skippedMalformed,
    warnings,
  };
}

/** Updates a single cell value while enforcing cell length and dataset size limits. */
export function updateCellValue(data, rowIndex, colIndex, rawValue) {
  const next = normalizeDataClone(data);
  if (!Number.isInteger(rowIndex) || rowIndex < 0 || rowIndex >= next.rows.length) {
    throw new Error('行号超出范围');
  }
  if (!Number.isInteger(colIndex) || colIndex < 0 || colIndex >= next.columns.length) {
    throw new Error('列号超出范围');
  }
  next.rows[rowIndex][colIndex] = validateCellValue(rawValue);
  assertDatasetLimits(next, { checkJsonSize: false });
  return next;
}

/**
 * Batch-fills a column using the shared sequence expansion engine (1–1000 rows).
 * Creates a new dataset when `data` is null, appends rows as needed, and checks all limits.
 */
export function fillColumnWithSequence(data, {
  sequence,
  count,
  columnIndex = null,
  newColumnName = null,
  startRow = 0,
  mode = 'overwrite',
  sequenceField = null,
} = {}) {
  if (!sequence || typeof sequence !== 'object') throw new Error('流水号规则无效');
  const values = expandSequence({ ...sequence, continue_offset: 0 }, Number(count), 0);
  for (const val of values) validateCellValue(val);

  let next;
  let colIdx;
  let colName;
  if (!data) {
    const preferred = newColumnName && String(newColumnName).trim()
      ? String(newColumnName).trim()
      : (sequence.field && String(sequence.field).trim() && sequence.field !== sequenceField
        ? String(sequence.field).trim()
        : nextDefaultColumnName([], [], sequenceField));
    const created = createEmptyDataset({
      name: '未命名数据集',
      columns: [preferred],
      rowCount: 0,
      sequenceField,
    });
    next = created.data;
    colIdx = 0;
    colName = next.columns[0];
  } else if (newColumnName != null && String(newColumnName).trim() !== '') {
    const inserted = insertColumn(data, { name: newColumnName, sequenceField });
    next = inserted.data;
    colIdx = inserted.columnIndex;
    colName = inserted.columnName;
  } else {
    next = normalizeDataClone(data);
    colIdx = Number(columnIndex);
    if (!Number.isInteger(colIdx) || colIdx < 0 || colIdx >= next.columns.length) {
      throw new Error('请选择目标列');
    }
    colName = next.columns[colIdx];
  }

  const originRow = mode === 'append' ? next.rows.length : Number(startRow);
  if (!Number.isInteger(originRow) || originRow < 0 || originRow > next.rows.length) {
    throw new Error(`起始行须为 1–${next.rows.length + 1}`);
  }
  const targetRows = Math.max(next.rows.length, originRow + values.length);
  if (targetRows > DATASET_LIMITS.MAX_ROWS) {
    throw new Error(`超出 ${DATASET_LIMITS.MAX_ROWS} 行上限`);
  }
  const addedRows = targetRows - next.rows.length;
  for (let i = 0; i < addedRows; i++) {
    next.rows.push(Array(next.columns.length).fill(''));
    next.marked.push(false);
  }
  for (let i = 0; i < values.length; i++) {
    next.rows[originRow + i][colIdx] = values[i];
  }
  next.total_rows = next.rows.length;
  assertDatasetLimits(next);
  return {
    data: next,
    columnIndex: colIdx,
    columnName: colName,
    filledCount: values.length,
    addedRows,
    startRow: originRow,
  };
}

function sortVisualReadingOrder(items) {
  const byY = [...items].sort((a, b) => (a.y_mm - b.y_mm) || (a.x_mm - b.x_mm) || (a.order - b.order));
  const rows = [];
  for (const item of byY) {
    const lastRow = rows.at(-1);
    const tol = lastRow ? Math.min(2.0, Math.max(0.5, lastRow.baseH * 0.4)) : 1.5;
    if (!lastRow || item.y_mm - lastRow.baseY > tol) {
      rows.push({ baseY: item.y_mm, baseH: item.height_mm || 4, items: [item] });
    } else {
      lastRow.items.push(item);
    }
  }
  const ordered = [];
  for (const row of rows) {
    row.items.sort((a, b) => (a.x_mm - b.x_mm) || (a.y_mm - b.y_mm) || (a.order - b.order));
    ordered.push(...row.items);
  }
  return ordered;
}

function collectBindableSlots(doc, selectedIds = null) {
  const hasFilter = selectedIds && selectedIds.size > 0;
  const tableMap = new Map((doc.table_groups || []).map((t) => [t.id, t]));
  const selectedTables = new Set();
  if (hasFilter) {
    for (const o of doc.objects) {
      if (selectedIds.has(o.id) && o.table_group && tableMap.has(o.table_group)) {
        selectedTables.add(o.table_group);
      }
    }
  }

  let skippedLocked = 0;
  const topUnits = [];
  const seenLinks = new Set();

  // 1. Table groups as cohesive visual units whose internal cells follow (row, col) reading order.
  for (const [tIdx, table] of (doc.table_groups || []).entries()) {
    if (hasFilter && !selectedTables.has(table.id)) continue;
    const tableObjects = doc.objects.filter((o) => o.table_group === table.id);
    if (!tableObjects.length || tableObjects.every((o) => o.hidden)) continue;
    const partialSelect = hasFilter && tableObjects.some((o) => !selectedIds.has(o.id));
    const sortedCells = [...(table.cells || [])].sort((a, b) => (a.row - b.row) || (a.col - b.col));
    const slots = [];
    for (const cell of sortedCells) {
      if (cell.kind === 'image' || cell.kind === 'datetime') continue;
      const cellKey = `${cell.row}:${cell.col}`;
      if (tableObjects.some((o) => o.table_cell === cellKey && (o.type === 'image' || o.type === 'datetime'))) continue;
      const existing = tableObjects.find((o) => o.table_cell === cellKey && (o.type === 'text' || o.type === 'barcode'));
      const rect = tableObjects.find((o) => o.table_cell === cellKey && o.type === 'rect') || null;
      if (partialSelect && !selectedIds.has(existing?.id) && !selectedIds.has(rect?.id)) continue;
      if (existing?.hidden) continue;
      if (existing?.edit_locked) { skippedLocked++; continue; }
      if (!existing && rect?.hidden) continue;
      slots.push({ kind: 'table-cell', table, cell, cellKey, object: existing || null, rect });
    }
    if (slots.length) {
      topUnits.push({
        x_mm: Number(table.x_mm) || 0,
        y_mm: Number(table.y_mm) || 0,
        height_mm: Number(table.height_mm) || 10,
        order: tIdx,
        slots,
      });
    }
  }

  // 2. Standalone text and barcode objects (grouping link_id peers into one logical slot).
  for (const [idx, o] of doc.objects.entries()) {
    if (o.table_group || o.hidden) continue;
    if (o.type !== 'text' && o.type !== 'barcode') continue;
    if (hasFilter && !selectedIds.has(o.id)) continue;
    if (o.link_id) {
      if (seenLinks.has(o.link_id)) continue;
      seenLinks.add(o.link_id);
      const peers = doc.objects.filter((item) => item.link_id === o.link_id && !item.hidden && !item.table_group && (item.type === 'text' || item.type === 'barcode') && (!hasFilter || selectedIds.has(item.id)));
      const editablePeers = peers.filter((item) => !item.edit_locked);
      skippedLocked += peers.length - editablePeers.length;
      if (!editablePeers.length) continue;
      topUnits.push({
        x_mm: o.x_mm,
        y_mm: o.y_mm,
        height_mm: o.height_mm,
        order: 1000 + idx,
        slots: [{ kind: 'objects', objects: editablePeers, primary: editablePeers[0] }],
      });
    } else {
      if (o.edit_locked) { skippedLocked++; continue; }
      topUnits.push({
        x_mm: o.x_mm,
        y_mm: o.y_mm,
        height_mm: o.height_mm,
        order: 1000 + idx,
        slots: [{ kind: 'objects', objects: [o], primary: o }],
      });
    }
  }

  const orderedUnits = sortVisualReadingOrder(topUnits);
  const slots = orderedUnits.flatMap((unit) => unit.slots);
  return { slots, skippedLocked };
}

function matchSlotByName(slot, fields) {
  const exactMap = new Map(fields.map((f) => [f, f]));
  const lowerMap = new Map(fields.map((f) => [f.toLocaleLowerCase(), f]));
  const lookup = (candidate) => {
    const trimmed = String(candidate ?? '').trim();
    if (!trimmed) return null;
    return exactMap.get(trimmed) || lowerMap.get(trimmed.toLocaleLowerCase()) || null;
  };

  const primary = slot.kind === 'table-cell' ? slot.object : slot.primary;
  const rawText = slot.kind === 'table-cell' ? String(slot.object?.text ?? slot.cell.text ?? '') : String(primary?.text ?? '');

  // 1. Custom object name match (highest priority).
  const byObjName = lookup(primary?.name);
  if (byObjName) return { field: byObjName, nextText: `{{${byObjName}}}` };

  // 2. Single placeholder match (e.g. case-normalized existing {{col}}).
  const trimmedText = rawText.trim();
  const singlePlaceholder = trimmedText.match(/^\{\{\s*([^{}]+?)\s*\}\}$/);
  if (singlePlaceholder) {
    const matched = lookup(singlePlaceholder[1]);
    if (matched) return { field: matched, nextText: `{{${matched}}}` };
  }

  // 3. Exact label text match.
  const exactText = lookup(trimmedText);
  if (exactText) return { field: exactText, nextText: `{{${exactText}}}` };

  // 4. Prefix label ending with ':' or '：' (preserves prefix, e.g. '编号：' -> '编号：{{编号}}').
  const colonMatch = trimmedText.match(/^(.+?)([:：])$/);
  if (colonMatch) {
    const prefixField = lookup(colonMatch[1]);
    if (prefixField) return { field: prefixField, nextText: `${colonMatch[1].trim()}${colonMatch[2]}{{${prefixField}}}` };
  }
  return null;
}

function applySlotBinding(doc, slot, nextText) {
  if (slot.kind === 'objects') {
    for (const o of slot.objects) {
      o.text = nextText;
      syncLinkedText(doc, o);
    }
    return { ok: true, createdObject: false };
  }
  // Table cell slot
  const { table, cell, cellKey, object, rect } = slot;
  if (object) {
    object.text = nextText;
    cell.text = nextText;
    syncLinkedText(doc, object);
    return { ok: true, createdObject: false };
  }
  if (doc.objects.length >= DATASET_LIMITS.MAX_DOCUMENT_OBJECTS) {
    return { ok: false, limitHit: true };
  }
  const padRaw = Number.isFinite(Number(table.padding_mm)) ? Number(table.padding_mm) : 0.5;
  const box = rect || {
    x_mm: table.x_mm + (table.width_mm * cell.col) / table.columns,
    y_mm: table.y_mm + (table.height_mm * cell.row) / table.rows,
    width_mm: (table.width_mm * cell.colspan) / table.columns,
    height_mm: (table.height_mm * cell.rowspan) / table.rows,
  };
  const padX = Math.min(padRaw, Math.max(0, (box.width_mm - 0.2) / 2));
  const padY = Math.min(padRaw, Math.max(0, (box.height_mm - 0.2) / 2));
  const textObj = createObject('text', doc, {
    table_group: table.id,
    table_cell: cellKey,
    ...(rect?.group_id ? { group_id: rect.group_id } : {}),
    x_mm: box.x_mm + padX,
    y_mm: box.y_mm + padY,
    width_mm: Math.max(0.2, box.width_mm - padX * 2),
    height_mm: Math.max(0.2, box.height_mm - padY * 2),
    rotation: Number(rect?.rotation) || 0,
    font_size_mm: Number.isFinite(Number(table.font_size_mm)) ? Number(table.font_size_mm) : 2.5,
    line_height: 1.1,
    align: 'center',
    valign: 'middle',
    text: nextText,
  });
  doc.objects.push(textObj);
  cell.kind = 'text';
  cell.text = nextText;
  return { ok: true, createdObject: true };
}

/**
 * Decides whether auto-match should be scoped to `selectedIds` or applied to the whole document.
 * Selecting 0 or 1 object defaults to the entire canvas (e.g. right after inserting a new text box);
 * explicit multi-selection (2+ valid objects, including a selected table) scopes to the selection.
 */
export function resolveAutoMatchScope(document, selectedIds = null) {
  const objects = Array.isArray(document?.objects) ? document.objects : [];
  const raw = selectedIds instanceof Set ? [...selectedIds] : Array.isArray(selectedIds) ? selectedIds : [];
  if (raw.length <= 1) return { scoped: false, selectedIds: null };
  const idSet = new Set(objects.map((o) => o.id));
  const valid = raw.filter((id) => idSet.has(id));
  if (valid.length <= 1) return { scoped: false, selectedIds: null };
  const candidate = new Set(valid);
  if (!collectBindableSlots(document, candidate).slots.length) {
    return { scoped: false, selectedIds: null };
  }
  return { scoped: true, selectedIds: candidate };
}

/** Formats up to `maxCols` non-empty cell values from a preview row, omitting blank columns. */
export function formatPreviewRecord(row, { maxCols = 3 } = {}) {
  if (!row || typeof row !== 'object') return '';
  return Object.values(row)
    .map((v) => String(v ?? '').replace(/\s*\r?\n\s*/g, ' ').trim())
    .filter(Boolean)
    .slice(0, maxCols)
    .join(' · ');
}

/**
 * Auto-matches dataset fields to canvas objects (tables, patch panels, text & barcode objects).
 * - mode='order': binds fields sequentially in visual reading order (left-to-right, top-to-bottom).
 * - mode='name': binds targets whose object name or text matches a field name.
 * Returns a cloned document plus a structured match report; caller applies inside `change(state, ...)`
 * so the whole operation is one undoable step.
 */
export function autoMatchColumnsToDocument(document, fields, { mode = 'order', selectedIds = null } = {}) {
  if (!document || !Array.isArray(document.objects)) throw new Error('文档无效');
  if (!Array.isArray(fields) || !fields.length) throw new Error('请先准备数据列');
  if (!['order', 'name'].includes(mode)) throw new Error('映射方式无效');

  const next = structuredClone(document);
  let scoped = Boolean(selectedIds?.size);
  let { slots, skippedLocked } = collectBindableSlots(next, selectedIds);
  if (selectedIds?.size && !slots.length) {
    // Fallback to whole document when selection contains only non-bindable shapes.
    scoped = false;
    ({ slots, skippedLocked } = collectBindableSlots(next, null));
  }
  if (!slots.length) {
    throw new Error(skippedLocked > 0 ? '对象已禁止编辑，无法绑定' : '画布无可绑定的文字或表格');
  }

  const bindings = [];
  let truncatedByObjectLimit = false;
  if (mode === 'order') {
    const pairCount = Math.min(slots.length, fields.length);
    for (let i = 0; i < pairCount; i++) {
      const field = fields[i];
      const applied = applySlotBinding(next, slots[i], `{{${field}}}`);
      if (!applied.ok) {
        if (applied.limitHit) truncatedByObjectLimit = true;
        break;
      }
      bindings.push({ field, slotIndex: i, kind: slots[i].kind, cellKey: slots[i].cellKey || null });
    }
  } else {
    for (let i = 0; i < slots.length; i++) {
      const matched = matchSlotByName(slots[i], fields);
      if (!matched) continue;
      const applied = applySlotBinding(next, slots[i], matched.nextText);
      if (!applied.ok) {
        if (applied.limitHit) truncatedByObjectLimit = true;
        break;
      }
      bindings.push({ field: matched.field, slotIndex: i, kind: slots[i].kind, cellKey: slots[i].cellKey || null });
    }
  }

  const changed = bindings.length > 0 && JSON.stringify(next) !== JSON.stringify(document);
  return {
    document: next,
    changed,
    scoped,
    matchedCount: bindings.length,
    totalTargets: slots.length,
    totalFields: fields.length,
    skippedLocked,
    truncatedByObjectLimit,
    bindings,
  };
}
