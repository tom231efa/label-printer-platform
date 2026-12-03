// Shared pure data helpers, file encoding/download utilities, table markup builders,
// dataset persistence (import/export/save/open/delete), and the active-dataset event bus.
import { mergeImportedData } from './editor-data-model.js';
import { hideImportOptionsUi, syncImportOptionsUi } from './editor-data-ui.js';
import { sequenceDefaults } from './editor-sequence.js';
import { command, confirmBox, esc, icon, noticeSource, showMenu, tip } from './ui.js';

const $ = (id) => document.getElementById(id);
const CSV_HELP = '安全模式加撇号防表格软件改写';

export function csvText(columns, rows, safe = true) {
  const quote = (value) => {
    let text = String(value ?? '');
    if (safe && (/^\s*[=+\-@]/.test(text) || /^0\d+$/.test(text) || /^\d{16,}$/.test(text))) text = `'${text}`;
    return `"${text.replaceAll('"', '""')}"`;
  };
  return '\uFEFF' + [columns, ...rows].map((row) => row.map(quote).join(',')).join('\r\n') + '\r\n';
}

export function transformValue(value, operation, first = '', second = '') {
  const text = String(value ?? '');
  if (operation === 'date') {
    if (!text.trim()) return { value: text };
    const match = text.trim().match(/^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:$|[T\s])/);
    if (!match) return { value: text, warning: '无法识别日期，保留原文' };
    const [, y, m, d] = match, date = new Date(0);
    date.setUTCFullYear(Number(y), Number(m) - 1, Number(d));
    if (date.getUTCFullYear() !== Number(y) || date.getUTCMonth() !== Number(m) - 1 || date.getUTCDate() !== Number(d)) {
      return { value: text, warning: '无效日期，保留原文' };
    }
    return { value: `${y}-${m.padStart(2, '0')}-${d.padStart(2, '0')}` };
  }
  if (operation === 'pad') {
    const width = Number(first);
    if (!Number.isInteger(width) || width < 1 || width > 100) throw new Error('补零位数须为 1–100');
    return { value: text.padStart(width, '0') };
  }
  if (operation === 'affix') return { value: `${first}${text}${second}` };
  if (operation === 'replace') {
    if (!first) throw new Error('请输入查找内容');
    return { value: text.split(first).join(second) };
  }
  if (operation === 'upper') return { value: text.toLocaleUpperCase() };
  if (operation === 'lower') return { value: text.toLocaleLowerCase() };
  throw new Error('请选择转换操作');
}

export function fileBase64(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(',')[1]);
    reader.onerror = () => reject(new Error('文件读取失败'));
    reader.readAsDataURL(file);
  });
}

export function downloadBase64(value, mime, filename) {
  const text = atob(value), bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
  const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Pure row-cleaning transform used by #data (trim whitespace, deduplicate, drop empty rows). */
export function cleanDatasetRows(datasetData, kind) {
  const rows = Array.isArray(datasetData?.rows) ? datasetData.rows : [];
  const marked = Array.isArray(datasetData?.marked) ? datasetData.marked : [];
  if (kind === 'trim') {
    return {
      rows: rows.map((row) => row.map((value) => String(value).trim())),
      marked: rows.map((_, idx) => Boolean(marked[idx])),
      removedCount: 0,
    };
  }
  const keepRows = [], keepMarked = [], seen = new Set();
  rows.forEach((row, idx) => {
    const keep = kind === 'empty'
      ? row.some((value) => String(value).trim())
      : (() => {
          const key = JSON.stringify(row);
          if (seen.has(key)) return false;
          seen.add(key);
          return true;
        })();
    if (keep) {
      keepRows.push(row);
      keepMarked.push(Boolean(marked[idx]));
    }
  });
  return {
    rows: keepRows,
    marked: keepMarked,
    removedCount: rows.length - keepRows.length,
  };
}

export function renderDataTableHtml({
  columns,
  jointFields = [],
  pageRows = [],
  page = 0,
  selectedRows = new Set(),
  allMarkedVisible = false,
  totalVisibleRows = 0,
}) {
  if (!columns?.length) {
    return `<div class="empty">${command({ icon: 'document', text: '新建', attrs: 'data-data-new' })}${command({ icon: 'import', text: '导入', attrs: 'data-data-import', className: 'primary' })}</div>`;
  }
  return `<table class="sheet"><thead><tr>
    <th class="mark-col"${tip('全选 / 取消当前可见行的标记')}><input id="ed-mark-all-box" class="row-check" type="checkbox" aria-label="全选或取消可见行标记" ${allMarkedVisible ? 'checked' : ''} ${totalVisibleRows ? '' : 'disabled'}></th>
    <th${tip('点击选行，支持多选')}>#</th>
    ${columns.map((name, colIdx) => `<th class="col-head"><button type="button" class="col-head-btn" data-col-menu="${colIdx}"${tip('点击重命名、插入或删除列')}><span>${esc(name)}</span>${icon('chevronDown')}</button></th>`).join('')}
    ${jointFields.map((jf) => `<th class="joint-col"${tip('联合字段（自动计算，只读）')}>${esc(jf.name)}</th>`).join('')}
  </tr></thead><tbody>${pageRows.map((entry, i) => {
    const displayNum = page * 20 + i + 1;
    const selectedClass = selectedRows.has(entry.sourceIndex) ? ' class="row-selected"' : '';
    return `<tr${selectedClass}>
      <td class="mark-col"><input class="row-check" type="checkbox" data-mark-row="${entry.sourceIndex}" aria-label="标记第 ${displayNum} 行" ${entry.marked ? 'checked' : ''}></td>
      <th class="row-num" data-select-row="${entry.sourceIndex}" title="点击选行，支持多选">${displayNum}</th>
      ${columns.map((name, col) => `<td><textarea class="ed-cell" rows="${Math.min(4, String(entry.values[col] ?? '').split(/\r?\n/).length)}" aria-label="第 ${displayNum} 行 ${esc(name)}" data-row="${entry.sourceIndex}" data-col="${col}">${esc(entry.values[col] ?? '')}</textarea></td>`).join('')}
      ${jointFields.map((jf) => `<td class="joint-cell">${esc(entry.row[jf.name] ?? '')}</td>`).join('')}
    </tr>`;
  }).join('')}</tbody></table>`;
}

export function formatDatasetVersion(dataset, dirty = false) {
  if (!dataset) return '';
  return dataset.id ? `v${dataset.revision}${dirty ? ' · 已修改' : ''}` : '未保存';
}

export function renderDataPagerHtml({ page = 0, totalRows = 0, pageSize = 20 }) {
  if (totalRows <= pageSize) return '';
  return `<span>${page * pageSize + 1}–${Math.min(totalRows, (page + 1) * pageSize)} / ${totalRows}</span>${command({ icon: 'chevronLeft', tipText: '上一页', attrs: `data-ed-page="-1" ${page === 0 ? 'disabled' : ''}` })}${command({ icon: 'chevronRight', tipText: '下一页', attrs: `data-ed-page="1" ${(page + 1) * pageSize >= totalRows ? 'disabled' : ''}` })}`;
}

export function createStandaloneDataState() {
  const sequence = sequenceDefaults();
  return {
    dataset: null,
    dataRows: [],
    previewRow: 0,
    sequence,
    document: { objects: [], table_groups: [], sequence: structuredClone(sequence) },
    dirty: false,
  };
}

/** Bounded undo/redo stack for #data edits. */
export function createDataHistory({ capture, onSync }) {
  const past = [], future = [];
  const sync = () => onSync?.({ canUndo: past.length > 0, canRedo: future.length > 0 });
  return {
    remember(meta = null, cellCount = 0) {
      past.push(capture(meta));
      future.length = 0;
      const limit = cellCount > 200_000 ? 2 : 12;
      while (past.length > limit) past.shift();
      sync();
    },
    step(direction) {
      const from = direction === 'undo' ? past : future;
      const to = direction === 'undo' ? future : past;
      if (!from.length) return null;
      const entry = from.pop();
      to.push(capture(entry.meta));
      sync();
      return entry;
    },
    lastMeta() {
      return past.length ? past.at(-1).meta : null;
    },
    clear() {
      past.length = 0;
      future.length = 0;
      sync();
    },
    sync,
  };
}

function cloneJson(value) {
  if (value == null) return null;
  return JSON.parse(JSON.stringify(value));
}

/**
 * Lightweight event bus synchronizing printers, active dataset state, dataset view,
 * preview row, and column renames across #data, the shell, and editors.
 */
export function createDataEventBus(options = {}) {
  const listeners = new Map();
  const documentProviders = new Map();
  let printers = (options.initialPrinters ?? []).map((p) => ({ ...p }));
  let selectedPrinterId = options.initialSelectedPrinterId ?? null;
  let activeDataset = cloneJson(options.initialDataset);
  let datasetView = cloneJson(options.initialDatasetView);
  let sequence = cloneJson(options.initialSequence ?? null);
  let previewRow = Number.isInteger(options.initialPreviewRow) && options.initialPreviewRow >= 0
    ? options.initialPreviewRow
    : 0;

  function applyState(type, payload) {
    if (type === 'printers:changed') {
      printers = (payload?.printers ?? []).map((p) => ({ ...p }));
    } else if (type === 'printers:synced') {
      if (payload?.printers) printers = payload.printers.map((p) => ({ ...p }));
    } else if (type === 'printer:selected') {
      selectedPrinterId = payload?.printerId ?? null;
    } else if (type === 'dataset:changed') {
      activeDataset = cloneJson(payload?.dataset);
      if (payload?.view !== undefined) datasetView = cloneJson(payload.view);
      else if (activeDataset === null) datasetView = null;
      const rowCount = activeDataset?.data?.rows?.length ?? 0;
      previewRow = rowCount === 0 ? 0 : Math.min(previewRow, rowCount - 1);
    } else if (type === 'dataset:preview-row') {
      const idx = payload?.rowIndex;
      if (Number.isInteger(idx) && idx >= 0) previewRow = idx;
    } else if (type === 'sequence:changed') {
      sequence = cloneJson(payload?.sequence ?? null);
    }
  }

  function on(type, listener) {
    let set = listeners.get(type);
    if (!set) {
      set = new Set();
      listeners.set(type, set);
    }
    set.add(listener);
    return () => {
      set.delete(listener);
      if (set.size === 0) listeners.delete(type);
    };
  }

  function emit(type, payload) {
    applyState(type, payload);
    const set = listeners.get(type);
    if (!set || set.size === 0) return;
    for (const listener of [...set]) {
      try {
        listener(payload);
      } catch (error) {
        options.onListenerError?.(error, type);
      }
    }
  }

  return {
    on,
    once(type, listener) {
      const off = on(type, (payload) => {
        off();
        listener(payload);
      });
      return off;
    },
    emit,
    getPrinters: () => printers.map((p) => ({ ...p })),
    getSelectedPrinterId: () => selectedPrinterId,
    getActiveDataset: () => cloneJson(activeDataset),
    getDatasetView: () => cloneJson(datasetView),
    getPreviewRow: () => previewRow,
    getSequence: () => cloneJson(sequence),
    setPrinters(nextPrinters, source = 'shell') {
      emit('printers:changed', { printers: (nextPrinters ?? []).map((p) => ({ ...p })), source });
    },
    notifyPrintersSynced(info = {}, source = 'shell') {
      emit('printers:synced', {
        ...(info.printerIds ? { printerIds: [...info.printerIds] } : {}),
        ...(info.printers ? { printers: info.printers.map((p) => ({ ...p })) } : {}),
        source,
      });
    },
    selectPrinter(printerId, source = 'editor') {
      const matched = printerId ? (printers.find((p) => p.id === printerId) ?? null) : null;
      emit('printer:selected', { printerId: printerId ?? null, printer: matched ? { ...matched } : null, source });
    },
    setActiveDataset(dataset, opts = {}) {
      emit('dataset:changed', {
        dataset: cloneJson(dataset),
        ...(opts?.view !== undefined ? { view: cloneJson(opts.view) } : {}),
        source: opts?.source ?? 'editor',
      });
    },
    setPreviewRow(rowIndex, source = 'editor') {
      emit('dataset:preview-row', {
        rowIndex: Number.isInteger(rowIndex) && rowIndex >= 0 ? rowIndex : 0,
        source,
      });
    },
    setSequence(nextSequence, source = 'editor') {
      emit('sequence:changed', {
        sequence: cloneJson(nextSequence ?? null),
        source,
      });
    },
    registerDocumentProvider(idOrGetter, maybeGetter) {
      const getter = typeof idOrGetter === 'function' ? idOrGetter : maybeGetter;
      if (typeof getter !== 'function') return () => {};
      const key = typeof idOrGetter === 'function' ? Symbol('doc-provider') : String(idOrGetter);
      documentProviders.set(key, getter);
      return () => {
        if (documentProviders.get(key) === getter) documentProviders.delete(key);
      };
    },
    getDocuments() {
      const docs = [];
      for (const getter of documentProviders.values()) {
        try {
          const doc = getter();
          if (doc && !docs.includes(doc)) docs.push(doc);
        } catch (error) {
          options.onListenerError?.(error, 'document:provider');
        }
      }
      return docs;
    },
    notifyColumnRenamed(oldName, newName, opts = {}) {
      emit('dataset:column-renamed', {
        oldName,
        newName,
        ...(opts?.datasetId !== undefined ? { datasetId: opts.datasetId } : {}),
        source: opts?.source ?? 'data-view',
      });
    },
    clear() {
      listeners.clear();
      documentProviders.clear();
    },
  };
}

/** Handles dataset server CRUD, CSV/XLSX import (replace/append), and export menus for #data. */
export function mountDataPersistence({
  api,
  toast,
  getDataset,
  setDataset,
  getData,
  getRows,
  ensureDataIntegrity,
  activeSequenceField,
  rememberData,
  invalidateData,
  updateColumns,
  loadDataset,
  render,
  setDirty,
  replaceGuard,
  run,
  showError,
}) {
  let upload = null, importMode = 'replace', appendBase = null, saved = [];

  function resetUpload({ clearFileInput = false } = {}) {
    upload = null;
    appendBase = null;
    if (clearFileInput && $('ed-data-file')) $('ed-data-file').value = '';
    hideImportOptionsUi();
  }

  async function reloadSaved() {
    saved = await api('/api/datasets');
  }

  async function parse(file) {
    if (!file.size || file.size > 20 * 1024 * 1024) throw new Error('文件不能为空且不超过 20 MB');
    const isNewFile = !upload || upload.file !== file;
    if (isNewFile) upload = { file, filename: file.name, payload_base64: await fileBase64(file) };
    const delimiter = $('ed-delimiter').value;
    const result = await api('/api/data/import', 'POST', {
      filename: upload.filename, payload_base64: upload.payload_base64,
      sheet: $('ed-data-sheet').value || null, header_row: Number($('ed-header-row').value),
      delimiter: delimiter === 'tab' ? '\t' : delimiter || null, encoding: $('ed-encoding').value.trim() || 'utf-8',
    });
    const effectiveMode = importMode === 'append' && appendBase ? 'append' : 'replace';
    syncImportOptionsUi({ filename: upload.filename, result, effectiveMode, isNewFile });
    const mismatch = $('ed-import-mismatch').value || 'union';

    if (effectiveMode === 'append') {
      const merged = mergeImportedData(appendBase.data, result, {
        mode: 'append', mismatch, sequenceField: activeSequenceField(),
      });
      if (merged.summary.noCommonColumns && !await confirmBox({
        title: '追加文件与现有数据无同名列',
        message: '无相同列名，将新增列并补空',
        confirm: '继续追加',
      })) return;
      rememberData();
      setDataset({ ...structuredClone(appendBase), data: merged.data });
      setDirty(true); invalidateData(); updateColumns(); render();
      const extraNote = merged.summary.addedColumns.length ? `，新增 ${merged.summary.addedColumns.length} 列` : '';
      toast(`已追加 ${merged.summary.addedRows} 行${extraNote}（可撤销）`, { tone: 'success', source: noticeSource('data-import', file.name || 'file') });
    } else {
      loadDataset({ name: file.name.replace(/\.[^.]+$/, ''), data: result, id: null, revision: null }, { markDirty: true });
      toast(`已导入 ${result.rows.length} 行`, { tone: 'success', source: noticeSource('data-import', file.name || 'file') });
    }
  }

  function startFilePick(mode) {
    importMode = mode;
    const current = getDataset();
    appendBase = mode === 'append' && current ? structuredClone(current) : null;
    $('ed-data-file').value = '';
    $('ed-data-file').click();
  }

  async function save(asCopy = false) {
    const current = getDataset();
    if (!current) throw new Error('无可用数据');
    const name = $('ed-dataset-name').value.trim(); if (!name) throw new Error('请填写数据集名称');
    ensureDataIntegrity();
    const body = { name, data: { ...current.data, total_rows: current.data.rows.length } };
    if (current.id && !asCopy) body.revision = current.revision;
    const result = await api(current.id && !asCopy ? `/api/datasets/${encodeURIComponent(current.id)}` : '/api/datasets', current.id && !asCopy ? 'PUT' : 'POST', body);
    setDataset(result); $('ed-dataset-name').value = result.name;
    invalidateData(); setDirty(false); await reloadSaved(); render(); toast('数据集已保存', { tone: 'success', source: noticeSource('data-save', result.id || result.name || 'current') });
  }

  async function openSaved(item) {
    if (!await replaceGuard(`打开“${item.name}”？`)) return;
    loadDataset(await api(`/api/datasets/${encodeURIComponent(item.id)}`));
    resetUpload();
  }

  async function removeSaved(item) {
    if (!await confirmBox({ title: `删除数据集“${item.name}”？`, message: '仅删除已存版本，当前内容保留', confirm: '删除', danger: true })) return;
    await api(`/api/datasets/${encodeURIComponent(item.id)}?revision=${item.revision}`, 'DELETE');
    const current = getDataset();
    if (current?.id === item.id) { current.id = null; current.revision = null; setDirty(true); }
    await reloadSaved(); render(); toast('已删除', { tone: 'success', source: noticeSource('data-delete', item.id) });
  }

  async function exportCsvServer(safe) {
    const rows = getRows().map((item) => item.values);
    const result = await api('/api/data/export-csv', 'POST', { columns: getData().columns, rows, safe });
    downloadBase64(result.csv_base64, 'text/csv;charset=utf-8', `${getDataset().name.replace(/[<>:"/\\|?*]/g, '_')}.csv`);
  }

  $('ed-import-data').onclick = (event) => {
    if (!getData()) { startFilePick('replace'); return; }
    showMenu(event.currentTarget, [
      { label: '覆盖现有数据', icon: 'import', hint: '以新文件替换当前数据集', run: () => startFilePick('replace') },
      { label: '添加至现有数据', icon: 'add', hint: '按列名对齐并追加行', run: () => startFilePick('append') },
    ]);
  };

  $('ed-data-file').onchange = () => run($('ed-import-data'), async () => {
    const file = $('ed-data-file').files[0]; if (!file) return;
    if (importMode === 'replace' && !await replaceGuard(`导入“${file.name}”？`)) { $('ed-data-file').value = ''; return; }
    $('ed-data-sheet').innerHTML = '<option value="">首个工作表</option>';
    $('ed-header-row').value = 1;
    await parse(file);
  });

  for (const id of ['ed-import-mode', 'ed-import-mismatch', 'ed-data-sheet', 'ed-header-row', 'ed-encoding', 'ed-delimiter']) {
    $(id).onchange = () => run(null, async () => {
      if (id === 'ed-import-mode') {
        importMode = $('ed-import-mode').value;
        const current = getDataset();
        if (importMode === 'append' && !appendBase && current) appendBase = structuredClone(current);
        $('ed-import-mismatch-label').hidden = importMode !== 'append';
      }
      if (upload) await parse(upload.file);
    });
  }

  $('ed-save-data').onclick = (event) => {
    const button = event.currentTarget;
    if (!getDataset()?.id) { run(button, () => save()); return; }
    showMenu(button, [{ label: '保存', icon: 'save', run: () => run(button, () => save()) }, { label: '另存为新数据集', icon: 'copy', run: () => run(button, () => save(true)) }]);
  };

  $('ed-open-data').onclick = () => run(null, async () => {
    const button = $('ed-open-data');
    await reloadSaved();
    const current = saved.find((item) => item.id === getDataset()?.id);
    showMenu(button, saved.length ? [
      ...saved.map((item) => ({ label: item.name, hint: `v${item.revision}`, run: () => run(button, () => openSaved(item)) })),
      ...(current ? ['-', { label: `删除“${current.name}”`, icon: 'trash', danger: true, run: () => run(button, () => removeSaved(current)) }] : []),
    ] : [{ label: '无已存数据集', disabled: true, run: () => {} }]);
  });

  $('ed-export-data').onclick = (event) => {
    if (!getData()) { showError('无可用数据'); return; }
    const button = event.currentTarget;
    showMenu(button, [
      { label: 'XLSX', hint: '所有单元格按文本保存', run: () => run(button, async () => { const result = await api('/api/data/export-xlsx', 'POST', { columns: getData().columns, rows: getRows().map((item) => item.values) }); downloadBase64(result.xlsx_base64, 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', `${getDataset().name.replace(/[<>:"/\\|?*]/g, '_')}.xlsx`); }) },
      { label: '安全 CSV', hint: '为公式与长编号添加撇号前缀', tip: CSV_HELP, run: () => run(button, () => exportCsvServer(true)) },
      { label: '原样 CSV', hint: '不添加撇号前缀', tip: CSV_HELP, run: () => run(button, async () => { if (await confirmBox({ title: '按原样导出 CSV？', message: '长编号或公式开头在表格软件中会被自动转换', confirm: '导出' })) await exportCsvServer(false); }) },
    ]);
  };

  return {
    reloadSaved,
    clearSaved: () => { saved = []; },
    resetUpload,
    startFilePick,
  };
}

/** Pure row-selection helper for single, Ctrl/Cmd-toggle, and Shift-range clicks on row numbers. */
export function selectVisibleRow({ selectedRows, selectionAnchor, visibleRows, sourceIndex, shiftKey, toggleKey }) {
  if (shiftKey && selectionAnchor !== null) {
    const a = visibleRows.findIndex((r) => r.sourceIndex === selectionAnchor);
    const b = visibleRows.findIndex((r) => r.sourceIndex === sourceIndex);
    if (a >= 0 && b >= 0) {
      const [from, to] = a < b ? [a, b] : [b, a];
      return { selectedRows: new Set(visibleRows.slice(from, to + 1).map((r) => r.sourceIndex)), selectionAnchor };
    }
    return { selectedRows, selectionAnchor };
  }
  if (toggleKey) {
    const next = new Set(selectedRows);
    if (next.has(sourceIndex)) next.delete(sourceIndex);
    else next.add(sourceIndex);
    return { selectedRows: next, selectionAnchor: sourceIndex };
  }
  return { selectedRows: new Set([sourceIndex]), selectionAnchor: sourceIndex };
}

export function showGridOpsMenu(anchor, { columns, colIdx, hasDelRow, run, onInsertRow, onDeleteRows, onInsertColumn, onRenameColumn, onDeleteColumn }) {
  showMenu(anchor, [
    { label: '插入行', icon: 'rowAdd', run: () => run(null, onInsertRow) },
    { label: '删除选中行', icon: 'trash', danger: true, disabled: !hasDelRow, run: () => run(null, onDeleteRows) },
    '-',
    { label: '插入列', icon: 'colAdd', run: () => run(null, onInsertColumn) },
    { label: `重命名列（${columns[colIdx]}）`, icon: 'rename', run: () => onRenameColumn(colIdx) },
    { label: `删除列（${columns[colIdx]}）`, icon: 'trash', danger: true, disabled: columns.length <= 1, run: () => run(null, () => onDeleteColumn(colIdx)) },
  ]);
}

export function showColumnMenu(anchor, { colIdx, columnCount, run, onRenameColumn, onSerializeFill, onInsertColumn, onDeleteColumn }) {
  showMenu(anchor, [
    { label: '重命名列', icon: 'rename', run: () => onRenameColumn(colIdx) },
    { label: '序列填列', icon: 'seqFill', run: () => onSerializeFill({ colIndex: colIdx }) },
    '-',
    { label: '左侧插入列', icon: 'colAdd', run: () => run(null, () => onInsertColumn(colIdx)) },
    { label: '右侧插入列', icon: 'colAdd', run: () => run(null, () => onInsertColumn(colIdx + 1)) },
    { label: '删除此列', icon: 'trash', danger: true, disabled: columnCount <= 1, run: () => run(null, () => onDeleteColumn(colIdx)) },
  ]);
}

export function showMarkMenu(anchor, { view, selectedCount, onApplyMark }) {
  const hasSelected = selectedCount > 0;
  const items = [
    { label: '全选', hint: '标记当前所有可见记录', run: () => onApplyMark('all') },
    { label: '选择选定的部分', hint: hasSelected ? `标记已选定的 ${selectedCount} 行` : '请先点击行号选定行', disabled: !hasSelected, run: () => onApplyMark('selected') },
    { label: '全部取消', hint: '取消当前所有可见记录的标记', run: () => onApplyMark('none') },
    { label: '取消选定的部分', hint: hasSelected ? `取消已选定 ${selectedCount} 行的标记` : '请先点击行号选定行', disabled: !hasSelected, run: () => onApplyMark('unselect') },
  ];
  if (view.markedCount > view.markedVisibleCount) {
    items.push('-', { label: '全部取消（含隐藏记录）', run: () => onApplyMark('none_all') });
  }
  showMenu(anchor, items);
}

export function showCleanMenu(anchor, onClean) {
  showMenu(anchor, [
    { label: '清除首尾空白', run: () => onClean('trim') },
    { label: '删除重复行', run: () => onClean('duplicate') },
    { label: '删除空行', run: () => onClean('empty') },
  ]);
}

