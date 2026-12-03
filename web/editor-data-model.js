// Pure data model for filtering, enhanced search, row marking, joint fields,
// 3-level sorting, append/replace import merging, and dataset editing operations. Zero DOM dependencies.
export {
  DATASET_LIMITS, assertDatasetLimits, autoMatchColumnsToDocument, countFieldReferences,
  createEmptyDataset, deleteColumn, deleteRows, fillColumnWithSequence, formatPreviewRecord,
  insertColumn, insertRow, nextDefaultColumnName, renameColumn, resolveAutoMatchScope,
  syncRenamedColumnInDocument, updateCellValue, validateCellValue, validateColumnName,
} from './editor-data-ops.js';

export const FILTER_OPERATORS = [
  { id: 'eq', label: '等于', supportsCompare: true },
  { id: 'neq', label: '不等于', supportsCompare: true },
  { id: 'contains', label: '包含', supportsCompare: false },
  { id: 'not_contains', label: '不包含', supportsCompare: false },
  { id: 'starts_with', label: '以此开始', supportsCompare: false },
  { id: 'not_starts_with', label: '不以此开始', supportsCompare: false },
  { id: 'ends_with', label: '以此结束', supportsCompare: false },
  { id: 'not_ends_with', label: '不以此结束', supportsCompare: false },
  { id: 'gt', label: '大于', supportsCompare: true },
  { id: 'gte', label: '大于或等于', supportsCompare: true },
  { id: 'lt', label: '小于', supportsCompare: true },
  { id: 'lte', label: '小于或等于', supportsCompare: true },
];

const OPERATOR_IDS = new Set(FILTER_OPERATORS.map((item) => item.id));
const ORDER_OPERATORS = new Set(['gt', 'gte', 'lt', 'lte']);
const EQUALITY_OPERATORS = new Set(['eq', 'neq']);

export const CONTROL_CODES = {
  lf: { label: '换行 (LF)', text: '\n', badge: '↵ LF' },
  crlf: { label: '回车换行 (CRLF)', text: '\r\n', badge: '↵ CRLF' },
  tab: { label: '制表符 (TAB)', text: '\t', badge: '⇥ TAB' },
  gs: { label: '分组符 (GS)', text: '\x1d', badge: '<GS>' },
  space: { label: '空格', text: ' ', badge: '␣ 空格' },
};

const MAX_ROWS = 10_000;
const MAX_COLS = 200;
const MAX_DATASET_BYTES = 16 * 1024 * 1024;
const MAX_JOINT_FIELDS = 100;
const MAX_JOINT_PARTS = 50;
const MAX_SORTS = 3;

/** Exact decimal parser for arbitrary-length numbers without float precision loss. */
export function parseDecimal(raw) {
  const trimmed = String(raw ?? '').trim();
  const match = trimmed.match(/^([+-]?)(?:(\d+)(?:\.(\d*))?|\.(\d+))$/);
  if (!match) return null;
  const sign = match[1] === '-' ? -1 : 1;
  const intRaw = match[2] ?? '0';
  const fracRaw = match[3] ?? match[4] ?? '';
  const intPart = intRaw.replace(/^0+(?=\d)/, '') || '0';
  const fracPart = fracRaw.replace(/0+$/, '');
  const zero = intPart === '0' && fracPart === '';
  return { sign: zero ? 1 : sign, intPart, fracPart };
}

export function compareDecimals(a, b) {
  if (a.sign !== b.sign) return a.sign < b.sign ? -1 : 1;
  let mag = 0;
  if (a.intPart.length !== b.intPart.length) {
    mag = a.intPart.length < b.intPart.length ? -1 : 1;
  } else if (a.intPart !== b.intPart) {
    mag = a.intPart < b.intPart ? -1 : 1;
  } else if (a.fracPart !== b.fracPart) {
    const len = Math.max(a.fracPart.length, b.fracPart.length);
    const fa = a.fracPart.padEnd(len, '0'), fb = b.fracPart.padEnd(len, '0');
    mag = fa < fb ? -1 : 1;
  }
  return a.sign < 0 ? -mag : mag;
}

export function validateFilter(filter) {
  if (!filter || typeof filter !== 'object') throw new Error('过滤条件无效');
  if (!OPERATOR_IDS.has(filter.operator)) throw new Error('不支持该过滤条件');
  const compare = filter.compare || 'auto';
  if (!['auto', 'text', 'number'].includes(compare)) throw new Error('比较方式无效');
  if (compare === 'number' && (EQUALITY_OPERATORS.has(filter.operator) || ORDER_OPERATORS.has(filter.operator))) {
    if (!parseDecimal(filter.value)) throw new Error('数字比较须输入有效数字');
  }
  return {
    field: String(filter.field || ''),
    operator: filter.operator,
    value: String(filter.value ?? ''),
    compare,
    case_sensitive: !!filter.case_sensitive,
  };
}

function compareTextOrder(left, right, caseSensitive) {
  const a = caseSensitive ? left : left.toLocaleLowerCase();
  const b = caseSensitive ? right : right.toLocaleLowerCase();
  return a.localeCompare(b, 'zh-CN', { numeric: false });
}

/**
 * Evaluates a single P-touch Editor filter condition.
 * Rules (platform convention where official docs omit details):
 * - Substring ops (contains/starts_with/ends_with and negations) always compare as text.
 * - eq/neq default ('auto') compares as text so leading-zero IDs ('0010' vs '10') stay distinct;
 *   compare='number' compares numerically (numeric equal / not-equal).
 * - gt/gte/lt/lte default ('auto') compares numerically when both sides are valid decimals;
 *   if the criterion is numeric and the cell is blank, returns false; otherwise falls back to text.
 */
export function matchesFilter(cellValue, filter) {
  const op = filter.operator;
  if (!OPERATOR_IDS.has(op)) throw new Error('不支持该过滤条件');
  const rawLeft = String(cellValue ?? ''), rawRight = String(filter.value ?? '');
  const compare = filter.compare || 'auto';
  const caseSensitive = !!filter.case_sensitive;
  const left = caseSensitive ? rawLeft : rawLeft.toLocaleLowerCase();
  const right = caseSensitive ? rawRight : rawRight.toLocaleLowerCase();

  if (op === 'contains') return left.includes(right);
  if (op === 'not_contains') return !left.includes(right);
  if (op === 'starts_with') return left.startsWith(right);
  if (op === 'not_starts_with') return !left.startsWith(right);
  if (op === 'ends_with') return left.endsWith(right);
  if (op === 'not_ends_with') return !left.endsWith(right);

  if (EQUALITY_OPERATORS.has(op)) {
    if (compare === 'number') {
      const numRight = parseDecimal(rawRight);
      if (!numRight) throw new Error('数字比较须输入有效数字');
      const numLeft = parseDecimal(rawLeft);
      const equal = numLeft !== null && compareDecimals(numLeft, numRight) === 0;
      return op === 'eq' ? equal : !equal;
    }
    const equal = left === right;
    return op === 'eq' ? equal : !equal;
  }

  // Ordering operators: gt, gte, lt, lte
  let cmp;
  if (compare === 'number') {
    const numRight = parseDecimal(rawRight);
    if (!numRight) throw new Error('数字比较须输入有效数字');
    const numLeft = parseDecimal(rawLeft);
    if (numLeft === null) return false;
    cmp = compareDecimals(numLeft, numRight);
  } else if (compare === 'text') {
    cmp = compareTextOrder(rawLeft, rawRight, caseSensitive);
  } else {
    const numRight = parseDecimal(rawRight);
    const numLeft = parseDecimal(rawLeft);
    if (numLeft !== null && numRight !== null) {
      cmp = compareDecimals(numLeft, numRight);
    } else if (numRight !== null && rawLeft.trim() === '') {
      return false;
    } else {
      cmp = compareTextOrder(rawLeft, rawRight, caseSensitive);
    }
  }
  if (op === 'gt') return cmp > 0;
  if (op === 'gte') return cmp >= 0;
  if (op === 'lt') return cmp < 0;
  return cmp <= 0;
}

export function matchesSearch(values, { query = '', match_case = false, exact_field = false } = {}) {
  const rawQuery = String(query ?? '');
  if (!exact_field && rawQuery.trim() === '') return true;
  if (exact_field && rawQuery === '') return true;
  const needle = match_case ? rawQuery : rawQuery.toLocaleLowerCase();
  return values.some((value) => {
    const cell = match_case ? String(value ?? '') : String(value ?? '').toLocaleLowerCase();
    return exact_field ? cell === needle : cell.includes(needle);
  });
}

export function validateJointField(field, columns = [], existingJointFields = [], sequenceField = null, ignoreName = null) {
  if (!field || typeof field !== 'object') throw new Error('联合字段配置无效');
  const name = String(field.name ?? '').trim();
  if (!name || new TextEncoder().encode(name).length > 500) throw new Error('字段名不能为空或过长');
  if (/[\x00-\x1f\x7f]/.test(name) || name.includes('{{') || name.includes('}}')) {
    throw new Error('字段名不能含控制符或 {{ }}');
  }
  if (columns.includes(name)) throw new Error(`“${name}”与数据列重名，请重命名`);
  if (existingJointFields.some((item) => item.name === name && item.name !== ignoreName)) {
    throw new Error(`联合字段“${name}”已存在`);
  }
  if (sequenceField && name === sequenceField) {
    throw new Error(`“${name}”与流水号重名，请重命名`);
  }
  if (!Array.isArray(field.parts) || field.parts.length < 1 || field.parts.length > MAX_JOINT_PARTS) {
    throw new Error(`请添加 1–${MAX_JOINT_PARTS} 个片段`);
  }
  const parts = field.parts.map((part, idx) => {
    if (!part || typeof part !== 'object') throw new Error(`第 ${idx + 1} 个片段无效`);
    if (part.kind === 'column') {
      const column = String(part.column ?? '');
      if (!columns.includes(column)) throw new Error(`第 ${idx + 1} 个片段引用的列不存在`);
      return { kind: 'column', column };
    }
    if (part.kind === 'text') {
      const value = String(part.value ?? '');
      if ([...value].length > 1000) throw new Error(`第 ${idx + 1} 个文字片段超 1000 字`);
      return { kind: 'text', value };
    }
    if (part.kind === 'control') {
      if (!Object.hasOwn(CONTROL_CODES, part.code)) throw new Error(`第 ${idx + 1} 个片段控制码无效`);
      return { kind: 'control', code: part.code };
    }
    throw new Error(`第 ${idx + 1} 个片段类型无效`);
  });
  if (existingJointFields.length >= MAX_JOINT_FIELDS && !ignoreName) {
    throw new Error(`最多创建 ${MAX_JOINT_FIELDS} 个联合字段`);
  }
  return { name, parts };
}

export function evaluateJointField(field, baseRow) {
  return (field.parts || []).map((part) => {
    if (part.kind === 'column') return String(baseRow[part.column] ?? '');
    if (part.kind === 'text') return String(part.value ?? '');
    if (part.kind === 'control') return CONTROL_CODES[part.code]?.text ?? '';
    return '';
  }).join('');
}

export function allFieldNames(data) {
  if (!data) return [];
  const columns = Array.isArray(data.columns) ? data.columns : [];
  const jointNames = Array.isArray(data.joint_fields) ? data.joint_fields.map((f) => f.name) : [];
  return [...columns, ...jointNames];
}

export function normalizeMarked(data) {
  const length = Array.isArray(data?.rows) ? data.rows.length : 0;
  const source = Array.isArray(data?.marked) ? data.marked : [];
  return Array.from({ length }, (_, index) => source[index] === true);
}

export function applyMarkAction(data, action, { visibleIndices = [], selectedIndices = [] } = {}) {
  const next = normalizeMarked(data);
  const targets = action === 'all' || action === 'none' ? visibleIndices
    : action === 'selected' || action === 'unselect' ? selectedIndices
      : action === 'none_all' ? next.map((_, index) => index)
        : null;
  if (!targets) throw new Error('标记操作无效');
  const flag = action === 'all' || action === 'selected';
  let changed = 0;
  for (const index of targets) {
    if (Number.isInteger(index) && index >= 0 && index < next.length && next[index] !== flag) {
      next[index] = flag;
      changed++;
    }
  }
  return { marked: next, changed };
}

export function normalizeSorts(view = {}, availableFields = []) {
  const fieldSet = new Set(availableFields);
  let raw = [];
  if (Array.isArray(view.sorts)) {
    raw = view.sorts;
  } else if (view.sort_column) {
    raw = [{ column: view.sort_column, descending: !!view.descending }];
  }
  const result = [];
  for (const item of raw) {
    if (!item || typeof item.column !== 'string' || !item.column || !fieldSet.has(item.column)) continue;
    result.push({ column: item.column, descending: !!item.descending });
    if (result.length >= MAX_SORTS) break;
  }
  return result;
}

export function evaluateDataView(data, view = {}) {
  if (!data || !Array.isArray(data.columns) || !Array.isArray(data.rows)) {
    return { allRows: [], visibleRows: [], hiddenCount: 0, markedCount: 0, markedVisibleCount: 0, activeFilters: [], activeSorts: [] };
  }
  const columns = data.columns;
  const jointFields = Array.isArray(data.joint_fields) ? data.joint_fields : [];
  const fields = allFieldNames(data);
  const fieldSet = new Set(fields);
  const markedFlags = normalizeMarked(data);
  const activeFilters = (Array.isArray(view.filters) ? view.filters : [])
    .filter((item) => item && item.field && fieldSet.has(item.field) && OPERATOR_IDS.has(item.operator))
    .map((item) => ({
      field: item.field,
      operator: item.operator,
      value: String(item.value ?? ''),
      compare: item.compare || 'auto',
      case_sensitive: !!item.case_sensitive,
    }));
  const activeSorts = normalizeSorts(view, fields);
  const searchOptions = {
    query: typeof view.query === 'string' ? view.query : '',
    match_case: !!view.search_match_case,
    exact_field: !!view.search_exact_field,
  };

  const entries = data.rows.map((values, sourceIndex) => {
    const baseRow = Object.create(null);
    for (let i = 0; i < columns.length; i++) baseRow[columns[i]] = String(values[i] ?? '');
    const row = Object.fromEntries(columns.map((name, i) => [name, baseRow[name]]));
    const jointValues = [];
    for (const jf of jointFields) {
      if (!Object.hasOwn(row, jf.name)) {
        const computed = evaluateJointField(jf, baseRow);
        row[jf.name] = computed;
        jointValues.push(computed);
      }
    }
    const searchOk = matchesSearch([...values, ...jointValues], searchOptions);
    let filterOk = true;
    for (const filter of activeFilters) {
      if (!matchesFilter(row[filter.field], filter)) { filterOk = false; break; }
    }
    const visible = searchOk && filterOk;
    return { values, sourceIndex, row, marked: markedFlags[sourceIndex], visible, hidden: !visible };
  });

  if (activeSorts.length) {
    entries.sort((a, b) => {
      for (const level of activeSorts) {
        const cmp = String(a.row[level.column] ?? '').localeCompare(String(b.row[level.column] ?? ''), 'zh-CN', { numeric: true });
        if (cmp !== 0) return level.descending ? -cmp : cmp;
      }
      return a.sourceIndex - b.sourceIndex;
    });
  }

  const visibleRows = entries.filter((entry) => entry.visible);
  const markedCount = entries.filter((entry) => entry.marked).length;
  const markedVisibleCount = visibleRows.filter((entry) => entry.marked).length;
  return {
    allRows: entries,
    visibleRows,
    hiddenCount: entries.length - visibleRows.length,
    markedCount,
    markedVisibleCount,
    activeFilters,
    activeSorts,
  };
}

/**
 * Merges newly imported tabular data with an existing dataset.
 * - mode='replace': replaces columns/rows and clears marked flags & joint fields.
 * - mode='append': aligns columns strictly by column name.
 *   - mismatch='union' (default): keeps existing columns, appends new columns to the right
 *     (fills blanks in older rows), fills blanks for missing columns in incoming rows; rejects
 *     if an added column collides with an existing joint field or sequence field.
 *   - mismatch='existing_only': keeps existing columns, ignores extra incoming columns, blanks missing.
 *   - mismatch='strict': requires identical column name sets (order may differ).
 */
export function mergeImportedData(existingData, incomingData, { mode = 'replace', mismatch = 'union', sequenceField = null } = {}) {
  if (!incomingData || !Array.isArray(incomingData.columns) || !Array.isArray(incomingData.rows)) {
    throw new Error('导入数据格式无效');
  }
  if (mode === 'replace' || !existingData) {
    const data = structuredClone(incomingData);
    data.marked = Array(data.rows.length).fill(false);
    data.joint_fields = [];
    data.total_rows = data.rows.length;
    return {
      data,
      summary: {
        mode: 'replace',
        addedRows: data.rows.length,
        matchedColumns: [...data.columns],
        addedColumns: [],
        missingColumns: [],
        ignoredColumns: [],
        noCommonColumns: false,
      },
      warnings: [...(data.warnings || [])],
    };
  }
  if (mode !== 'append') throw new Error('导入方式无效');
  if (!['union', 'existing_only', 'strict'].includes(mismatch)) throw new Error('列处理方式无效');

  const existingCols = [...existingData.columns];
  const incomingCols = [...incomingData.columns];
  const existingSet = new Set(existingCols);
  const incomingIndex = new Map(incomingCols.map((name, idx) => [name, idx]));
  const matchedColumns = existingCols.filter((name) => incomingIndex.has(name));
  const missingColumns = existingCols.filter((name) => !incomingIndex.has(name));
  const extraColumns = incomingCols.filter((name) => !existingSet.has(name));

  if (mismatch === 'strict' && (missingColumns.length || extraColumns.length)) {
    const detail = [
      missingColumns.length ? `缺少列：${missingColumns.join('、')}` : '',
      extraColumns.length ? `多出列：${extraColumns.join('、')}` : '',
    ].filter(Boolean).join('；');
    throw new Error(`列名不一致（${detail}）`);
  }

  const jointFields = Array.isArray(existingData.joint_fields) ? structuredClone(existingData.joint_fields) : [];
  let targetColumns = [...existingCols];
  let addedColumns = [];
  let ignoredColumns = [];
  if (mismatch === 'union') {
    for (const col of extraColumns) {
      if (jointFields.some((jf) => jf.name === col)) {
        throw new Error(`新列“${col}”与联合字段重名`);
      }
      if (sequenceField && col === sequenceField) {
        throw new Error(`新列“${col}”与流水号重名`);
      }
    }
    addedColumns = extraColumns;
    targetColumns = [...existingCols, ...addedColumns];
  } else {
    ignoredColumns = extraColumns;
  }

  if (targetColumns.length > MAX_COLS) {
    throw new Error(`合并后超过 ${MAX_COLS} 列上限`);
  }
  const totalRows = existingData.rows.length + incomingData.rows.length;
  if (totalRows > MAX_ROWS) {
    throw new Error(`合并后超过 ${MAX_ROWS} 行上限`);
  }

  const existingRows = existingData.rows.map((row) => [
    ...Array.from({ length: existingCols.length }, (_, i) => String(row[i] ?? '')),
    ...Array(addedColumns.length).fill(''),
  ]);
  const incomingRows = incomingData.rows.map((row) => targetColumns.map((colName) => {
    const idx = incomingIndex.get(colName);
    return idx === undefined ? '' : String(row[idx] ?? '');
  }));
  const mergedRows = [...existingRows, ...incomingRows];

  const encoder = new TextEncoder();
  let bytes = 0;
  for (const row of mergedRows) {
    for (const cell of row) {
      bytes += encoder.encode(cell).length;
      if (bytes > MAX_DATASET_BYTES) {
        throw new Error('合并后数据超过 16 MB 上限');
      }
    }
  }

  const mergedMarked = [...normalizeMarked(existingData), ...Array(incomingRows.length).fill(false)];
  const warnings = [...(existingData.warnings || []), ...(incomingData.warnings || [])];
  if (matchedColumns.length === 0) warnings.push('无同名列，不匹配位置已补空');
  if (addedColumns.length) warnings.push(`新增 ${addedColumns.length} 列（${addedColumns.join('、')}），原行已补空`);
  if (missingColumns.length) warnings.push(`缺少 ${missingColumns.length} 列（${missingColumns.join('、')}），新行已补空`);
  if (ignoredColumns.length) warnings.push(`已忽略 ${ignoredColumns.length} 个多余列（${ignoredColumns.join('、')}）`);

  const merged = {
    ...structuredClone(existingData),
    columns: targetColumns,
    rows: mergedRows,
    marked: mergedMarked,
    joint_fields: jointFields,
    total_rows: mergedRows.length,
    formula_cells: (existingData.formula_cells || 0) + (incomingData.formula_cells || 0),
    warnings: [...new Set(warnings)],
  };

  return {
    data: merged,
    summary: {
      mode: 'append',
      addedRows: incomingRows.length,
      matchedColumns,
      addedColumns,
      missingColumns,
      ignoredColumns,
      noCommonColumns: matchedColumns.length === 0,
    },
    warnings: merged.warnings,
  };
}
