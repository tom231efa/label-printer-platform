// Standalone #data view controller decoupled from web/editor.js.
// Shares active dataset state with legacy and unified editors via an event bus.
import {
  cleanDatasetRows, createDataEventBus, createDataHistory, createStandaloneDataState,
  formatDatasetVersion, mountDataPersistence, renderDataPagerHtml, renderDataTableHtml, selectVisibleRow,
  showCleanMenu, showColumnMenu, showGridOpsMenu, showMarkMenu, transformValue,
} from './editor-data.js';
import {
  allFieldNames, applyMarkAction, assertDatasetLimits, createEmptyDataset, deleteColumn,
  deleteRows, evaluateDataView, fillColumnWithSequence, insertColumn, insertRow,
  normalizeMarked, normalizeSorts, renameColumn, updateCellValue,
} from './editor-data-model.js';
import { mountDataDialogs } from './editor-data-dock.js';
import {
  dataPageMarkup, mountFilterPanel, mountJointFieldPanel, mountSequencePanel,
  mountTransformPanel, renderSortBar,
} from './editor-data-ui.js';
import { sequenceDefaults } from './editor-sequence.js';
import { confirmBox, esc, noticeSource, setMessage } from './ui.js';
import { setIssues } from './issues.js';

export { createDataEventBus };

const $ = (id) => document.getElementById(id);

export function mountDataView({
  api,
  toast,
  eventBus = null,
  container = null,
  onChange = null,
  onSequenceChange = null,
  onColumnRenamed = null,
  getDocument = null,
} = {}) {
  const state = createStandaloneDataState();
  const bus = eventBus || createDataEventBus();
  let editorLink = { getDocument, onDatasetChange: onChange, onSequenceChange, onColumnRenamed };
  let active = false, emittingToBus = false, page = 0;
  let query = '', searchMatchCase = false, searchExactField = false;
  let filters = [], sorts = [], dirty = false, cachedView = null;
  let searchTimer, generation = 0, cellUndoCaptured = false;
  let selectedRows = new Set(), selectionAnchor = null, activeRow = null, activeCol = null;
  let transformPanel = null;

  const root = container || $('view-data');
  root.innerHTML = dataPageMarkup();

  const data = () => state.dataset?.data;
  const showError = (message) => setMessage($('ed-data-error'), message || '');
  const getAllFields = () => allFieldNames(data());
  const activeSequenceField = () => (state.sequence?.enabled ? state.sequence.field : null);

  function ensureDataIntegrity() {
    if (!data()) return;
    data().marked = normalizeMarked(data());
    if (!Array.isArray(data().joint_fields)) data().joint_fields = [];
  }

  function syncSearchInputs() {
    $('ed-data-search').value = query;
    $('ed-search-case').checked = searchMatchCase;
    $('ed-search-exact').checked = searchExactField;
  }

  const history = createDataHistory({
    capture: (meta) => {
      ensureDataIntegrity();
      return {
        dataset: state.dataset ? {
          id: state.dataset.id ?? null,
          revision: state.dataset.revision ?? null,
          name: state.dataset.name,
          data: structuredClone(state.dataset.data),
        } : null,
        filters: structuredClone(filters),
        sorts: structuredClone(sorts),
        meta,
      };
    },
    onSync: ({ canUndo, canRedo }) => {
      $('ed-undo-data').disabled = !canUndo;
      $('ed-redo-data').disabled = !canRedo;
    },
  });

  function rememberData(meta = null) {
    const cells = data() ? data().rows.length * data().columns.length : 0;
    history.remember(meta, cells);
  }

  function invalidateData() {
    cachedView = null;
    generation++;
    transformPanel?.clear();
  }

  function getView() {
    if (!data()) return evaluateDataView(null);
    if (cachedView) return cachedView;
    ensureDataIntegrity();
    cachedView = evaluateDataView(data(), {
      query, search_match_case: searchMatchCase, search_exact_field: searchExactField, filters, sorts,
    });
    return cachedView;
  }

  const getRows = () => getView().visibleRows;
  const getDataView = () => ({
    ...getView(),
    columns: data()?.columns || [],
    jointFields: data()?.joint_fields || [],
    allFields: getAllFields(),
  });

  function activeDatasetSnapshot() {
    if (!state.dataset) return null;
    ensureDataIntegrity();
    const name = $('ed-dataset-name')?.value?.trim() || state.dataset.name;
    return {
      id: state.dataset.id ?? null,
      revision: state.dataset.revision ?? null,
      name,
      data: structuredClone(state.dataset.data),
      dirty,
    };
  }

  function busViewState() {
    return {
      query,
      search_match_case: searchMatchCase,
      search_exact_field: searchExactField,
      filters: structuredClone(filters),
      sorts: structuredClone(sorts),
      preview_row: state.previewRow,
    };
  }

  function publishBusDataset(source = 'data-view') {
    if (emittingToBus) return;
    emittingToBus = true;
    try {
      const targetRow = state.previewRow;
      bus.setActiveDataset(activeDatasetSnapshot(), { view: busViewState(), source });
      if (bus.getPreviewRow() !== targetRow) bus.setPreviewRow(targetRow, source);
    } finally {
      emittingToBus = false;
    }
  }

  function emitColumnRenamed(oldName, newName) {
    if (emittingToBus) return;
    emittingToBus = true;
    try {
      bus.notifyColumnRenamed(oldName, newName, { datasetId: state.dataset?.id ?? null, source: 'data-view' });
    } finally {
      emittingToBus = false;
    }
  }

  function publishBusSequence(source = 'data-view') {
    if (emittingToBus) return;
    emittingToBus = true;
    try { bus.setSequence?.(structuredClone(state.sequence), source); }
    finally { emittingToBus = false; }
  }

  function announce({ publishBus = true, busSource = 'data-view', notifyEditor = true } = {}) {
    state.dataRows = getRows();
    if (state.dataset) state.previewRow = Math.min(state.previewRow, Math.max(0, state.dataRows.length - 1));
    else state.previewRow = 0;
    if (publishBus) publishBusDataset(busSource);
    if (notifyEditor) {
      editorLink.onDatasetChange?.({
        dataset: state.dataset,
        rows: state.dataRows,
        previewRow: state.previewRow,
        view: getDataView(),
        dirty,
        source: busSource,
      });
    }
  }

  function stepDataHistory(direction) {
    const entry = history.step(direction);
    if (!entry) return;
    state.dataset = entry.dataset;
    filters = entry.filters || [];
    sorts = entry.sorts || [];
    $('ed-dataset-name').value = state.dataset?.name || '';
    selectedRows.clear(); activeRow = null; activeCol = null;
    if (entry.meta?.type === 'renameColumn') {
      const [src, dst] = direction === 'undo'
        ? [entry.meta.newName, entry.meta.oldName]
        : [entry.meta.oldName, entry.meta.newName];
      if (entry.meta.syncedDoc) editorLink.onColumnRenamed?.(src, dst);
      emitColumnRenamed(src, dst);
    }
    invalidateData(); dirty = !!state.dataset;
    updateColumns(); render();
  }

  const filterPanel = mountFilterPanel({
    getFields: getAllFields,
    getFilters: () => filters,
    setFilters: (next) => { filters = next; invalidateData(); page = 0; render(); },
  });

  const jointPanel = mountJointFieldPanel({
    getData: data,
    getSequenceField: activeSequenceField,
    onSave: (field, previousName) => {
      rememberData();
      const list = [...(data().joint_fields || [])];
      const idx = previousName ? list.findIndex((item) => item.name === previousName) : -1;
      if (idx >= 0) list[idx] = field; else list.push(field);
      data().joint_fields = list;
      if (previousName && previousName !== field.name) {
        filters = filters.map((item) => (item.field === previousName ? { ...item, field: field.name } : item));
        sorts = sorts.map((item) => (item.column === previousName ? { ...item, column: field.name } : item));
      }
      dirty = true; invalidateData(); updateColumns(); render();
      toast(previousName ? `已更新联合字段“${field.name}”` : `已添加联合字段“${field.name}”`, { tone: 'success', source: noticeSource('data-field', field.name) });
    },
    onDelete: (name) => {
      rememberData();
      data().joint_fields = (data().joint_fields || []).filter((item) => item.name !== name);
      filters = filters.filter((item) => item.field !== name);
      sorts = sorts.filter((item) => item.column !== name);
      dirty = true; invalidateData(); updateColumns(); render();
      toast(`已删除联合字段“${name}”`, { tone: 'success', source: noticeSource('data-field', name) });
    },
  });

  const sequencePanel = mountSequencePanel({
    state,
    getAllFields,
    onUpdate: () => {
      state.dataRows = getRows();
      if (state.dataset) state.previewRow = Math.min(state.previewRow, Math.max(0, state.dataRows.length - 1));
      publishBusSequence('data-view');
      editorLink.onSequenceChange?.(structuredClone(state.sequence));
    },
  });

  function render(opts = {}) {
    const view = getView(), rows = view.visibleRows, columns = data()?.columns || [];
    const jointFields = data()?.joint_fields || [], hasData = !!data();
    page = Math.min(page, Math.max(0, Math.ceil(rows.length / 20) - 1));
    $('ed-import-data')?.classList.toggle('primary', hasData && columns.length > 0);
    $('ed-grid-ops').disabled = !hasData || !columns.length;
    $('ed-mark-data').disabled = !hasData || !data().rows.length;
    $('ed-filter-toggle').disabled = !hasData || !columns.length;
    const parts = [];
    if (hasData) {
      parts.push(`${rows.length.toLocaleString()} / ${data().rows.length.toLocaleString()} 行`);
      if (view.hiddenCount) parts.push(`隐藏 ${view.hiddenCount}`);
      if (view.markedCount) parts.push(`已标记 ${view.markedVisibleCount}${view.markedCount !== view.markedVisibleCount ? `（含隐藏共 ${view.markedCount}）` : ''}`);
      parts.push(`${columns.length} 列${jointFields.length ? ` + ${jointFields.length} 联合` : ''}`);
    }
    $('ed-data-count').textContent = parts.join(' · ');
    $('ed-data-version').textContent = formatDatasetVersion(state.dataset, dirty);
    $('ed-data-version').dataset.tip = data()?.formula_cells ? `含 ${data().formula_cells} 个公式单元格，已采用文件缓存值` : '';
    renderSortBar($('ed-sort-bar'), getAllFields(), sorts);
    filterPanel.render();
    jointPanel.render();
    sequencePanel.renderExample();

    const pageRows = columns.length ? rows.slice(page * 20, page * 20 + 20) : [];
    const allMarkedVisible = rows.length > 0 && view.markedVisibleCount === rows.length;
    $('ed-data-table').innerHTML = renderDataTableHtml({
      columns, jointFields, pageRows, page, selectedRows, allMarkedVisible, totalVisibleRows: rows.length,
    });
    if (columns.length) {
      const headerBox = $('ed-mark-all-box');
      if (headerBox) headerBox.indeterminate = view.markedVisibleCount > 0 && view.markedVisibleCount < rows.length;
    }
    $('ed-data-pages').innerHTML = renderDataPagerHtml({ page, totalRows: rows.length });
    setIssues($('ed-data-warnings'), (data()?.warnings || []).map(String));
    announce(opts);
  }

  function updateColumns() {
    const columns = data()?.columns || [], fields = getAllFields();
    $('ed-transform-column').innerHTML = '<option value="">选择</option>' + columns.map((name) => `<option value="${esc(name)}">${esc(name)}</option>`).join('');
    sorts = normalizeSorts({ sorts }, fields);
    filters = filters.filter((item) => fields.includes(item.field));
  }

  function clearActiveDatasetState() {
    state.dataset = null; dirty = false; history.clear();
    query = ''; searchMatchCase = false; searchExactField = false; filters = []; sorts = []; page = 0;
    selectedRows.clear(); selectionAnchor = null; activeRow = null; activeCol = null; state.previewRow = 0;
    syncSearchInputs(); $('ed-dataset-name').value = '';
    invalidateData(); updateColumns(); $('ed-transform-preview').replaceChildren();
  }

  function applyDatasetObject(dataset, { markDirty = false, view = null } = {}) {
    if (!dataset?.data || !Array.isArray(dataset.data.columns) || !Array.isArray(dataset.data.rows)) {
      throw new Error('数据集格式无效');
    }
    state.dataset = structuredClone(dataset);
    ensureDataIntegrity();
    invalidateData(); history.clear();
    dirty = Boolean(markDirty);
    selectedRows.clear(); selectionAnchor = null; activeRow = null; activeCol = null;
    const fields = getAllFields();
    if (view && typeof view === 'object') {
      query = typeof view.query === 'string' ? view.query : '';
      searchMatchCase = !!view.search_match_case;
      searchExactField = !!view.search_exact_field;
      filters = Array.isArray(view.filters) ? view.filters.filter((f) => f && fields.includes(f.field)) : [];
      sorts = normalizeSorts(view, fields);
      page = Number.isSafeInteger(view.page) && view.page >= 0 ? view.page : 0;
      if (Number.isInteger(view.preview_row) && view.preview_row >= 0) state.previewRow = view.preview_row;
    } else if (view === null) {
      query = ''; searchMatchCase = false; searchExactField = false; filters = []; sorts = []; page = 0;
    } else {
      page = 0;
    }
    syncSearchInputs();
    $('ed-dataset-name').value = state.dataset.name || '';
    updateColumns();
    $('ed-transform-preview').replaceChildren();
  }

  function loadDataset(dataset, { markDirty = false, busSource = 'data-view' } = {}) {
    applyDatasetObject(dataset, { markDirty, view: null });
    render({ busSource });
  }

  function applyPreviewRow(rowIndex, { publishBus = true, busSource = 'editor' } = {}) {
    const idx = Number.isInteger(rowIndex) && rowIndex >= 0 ? rowIndex : 0;
    const total = getRows().length;
    state.previewRow = state.dataset ? (total > 0 ? Math.min(idx, total - 1) : 0) : idx;
    if (publishBus && !emittingToBus) {
      emittingToBus = true;
      try { bus.setPreviewRow(state.previewRow, busSource); }
      finally { emittingToBus = false; }
    }
  }

  async function run(button, operation) {
    if (button) button.disabled = true; showError('');
    try { await operation(); } catch (error) { showError(error); } finally { if (button) button.disabled = false; }
  }
  const replaceGuard = async (title) => !dirty || confirmBox({ title, message: '未保存修改将被覆盖，是否继续？', confirm: '继续', danger: true });

  const persistence = mountDataPersistence({
    api, toast,
    getDataset: () => state.dataset,
    setDataset: (next) => { state.dataset = next; },
    getData: data,
    getRows,
    ensureDataIntegrity,
    activeSequenceField,
    rememberData,
    invalidateData,
    updateColumns,
    loadDataset,
    render,
    setDirty: (next) => { dirty = Boolean(next); },
    replaceGuard,
    run,
    showError,
  });

  function applyExternalDataset(dataset, view) {
    persistence.resetUpload({ clearFileInput: true });
    clearTimeout(searchTimer);
    if (!dataset) {
      clearActiveDatasetState();
      render({ publishBus: false });
      return;
    }
    if (!dataset.data || !Array.isArray(dataset.data.columns) || !Array.isArray(dataset.data.rows)) return;
    applyDatasetObject(
      { id: dataset.id ?? null, revision: dataset.revision ?? null, name: dataset.name || '未命名数据集', data: dataset.data },
      { markDirty: Boolean(dataset.dirty), view: view === undefined ? undefined : view },
    );
    render({ publishBus: false });
  }

  function doInsertRow(at = null) {
    if (!data()) return;
    let index = at;
    if (index == null) {
      if (selectedRows.size) index = Math.max(...selectedRows) + 1;
      else if (activeRow !== null) index = activeRow + 1;
    }
    const res = insertRow(data(), { index });
    rememberData();
    state.dataset.data = res.data;
    dirty = true; invalidateData();
    const visible = getRows();
    const pos = visible.findIndex((r) => r.sourceIndex === res.insertedIndices[0]);
    if (pos >= 0) page = Math.floor(pos / 20);
    render(); toast('已插入 1 行', { tone: 'success', source: noticeSource('data-rows', state.dataset?.id || 'current') });
  }

  function doDeleteSelectedRows() {
    if (!data()) return;
    const targets = selectedRows.size ? [...selectedRows] : (activeRow !== null ? [activeRow] : []);
    const res = deleteRows(data(), targets);
    rememberData();
    state.dataset.data = res.data;
    selectedRows.clear(); activeRow = null;
    dirty = true; invalidateData(); render();
    toast(`已删除 ${res.deletedCount} 行`, { tone: 'success', source: noticeSource('data-rows', state.dataset?.id || 'current') });
  }

  function doInsertColumn(at = null) {
    if (!data()) return;
    const res = insertColumn(data(), { index: at, sequenceField: activeSequenceField() });
    rememberData();
    state.dataset.data = res.data;
    dirty = true; invalidateData(); updateColumns(); render();
    toast(`已添加列“${res.columnName}”`, { tone: 'success', source: noticeSource('data-column', res.columnName) });
  }

  function doDeleteColumn(colIdx) {
    if (!data()) return;
    const res = deleteColumn(data(), colIdx, { document: editorLink.getDocument?.() || null, documents: bus.getDocuments?.() || [] });
    rememberData();
    state.dataset.data = res.data;
    filters = filters.filter((item) => item.field !== res.deletedName);
    sorts = sorts.filter((item) => item.column !== res.deletedName);
    dirty = true; invalidateData(); updateColumns(); render();
    const src = noticeSource('data-column', res.deletedName);
    if (res.affectedObjects) toast(`已删列“${res.deletedName}”，${res.affectedObjects} 对象仍引用`, { tone: 'warn', source: src });
    else toast(`已删除列“${res.deletedName}”`, { tone: 'success', source: src });
  }

  function doRenameColumn(colIdx, rawNewName) {
    if (!data()) return;
    const res = renameColumn(data(), colIdx, rawNewName, { sequenceField: activeSequenceField() });
    if (!res.changed) return;
    rememberData({ type: 'renameColumn', oldName: res.oldName, newName: res.newName, syncedDoc: false });
    state.dataset.data = res.data;
    filters = filters.map((item) => (item.field === res.oldName ? { ...item, field: res.newName } : item));
    sorts = sorts.map((item) => (item.column === res.oldName ? { ...item, column: res.newName } : item));
    const syncRes = editorLink.onColumnRenamed?.(res.oldName, res.newName) || {};
    emitColumnRenamed(res.oldName, res.newName);
    const meta = history.lastMeta();
    if (meta) meta.syncedDoc = Boolean(syncRes.changed);
    dirty = true; invalidateData(); updateColumns(); render();
    const src = noticeSource('data-column', res.newName);
    if (syncRes.warnings?.length) toast(`已重命名；${syncRes.warnings[0]}`, { tone: 'warn', source: src });
    else if (syncRes.updatedObjects > 0) toast(`已重命名并同步 ${syncRes.updatedObjects} 个对象`, { tone: 'success', source: src });
    else toast(`列已重命名为“${res.newName}”`, { tone: 'success', source: src });
  }

  function doSerializeFill(opts) {
    const res = fillColumnWithSequence(data(), { ...opts, sequenceField: activeSequenceField() });
    rememberData();
    if (!state.dataset) {
      state.dataset = { id: null, revision: null, name: '未命名数据集', data: res.data };
      $('ed-dataset-name').value = state.dataset.name;
    } else {
      state.dataset.data = res.data;
    }
    persistence.resetUpload();
    dirty = true; invalidateData(); updateColumns(); render();
    toast(`已填充 ${res.filledCount} 行至“${res.columnName}”`, { tone: 'success', source: noticeSource('data-column', res.columnName) });
  }

  function editCell(sourceIndex, colIndex, nextVal) {
    if (!data()) return;
    const next = updateCellValue(data(), sourceIndex, colIndex, nextVal);
    rememberData();
    state.dataset.data = next;
    dirty = true; invalidateData(); render();
  }

  const dialogs = mountDataDialogs({
    getData: data,
    getSequence: () => state.sequence,
    getSequenceField: activeSequenceField,
    onCreateEmpty: (opts) => {
      const created = createEmptyDataset({ ...opts, sequenceField: activeSequenceField() });
      rememberData();
      state.dataset = created;
      persistence.resetUpload();
      query = ''; searchMatchCase = false; searchExactField = false; filters = []; sorts = []; page = 0;
      selectedRows.clear(); selectionAnchor = null; activeRow = null; activeCol = null;
      syncSearchInputs();
      $('ed-dataset-name').value = created.name;
      dirty = true; invalidateData(); updateColumns(); render();
      toast(`已新建 ${created.data.columns.length} 列 ${created.data.rows.length} 行`, { tone: 'success', source: noticeSource('data-dataset', created.name || 'new') });
    },
    onRenameColumn: doRenameColumn,
    onSerializeFill: doSerializeFill,
  });

  async function openNewDataset() {
    if (!await replaceGuard('新建空数据集？')) return;
    dialogs.openNewDataset();
  }

  $('ed-new-data').onclick = () => run(null, openNewDataset);
  $('ed-seq-fill').onclick = () => dialogs.openSerializeFill();
  $('ed-seq-fill-from-panel').onclick = () => dialogs.openSerializeFill({ useCurrentRule: true });
  $('ed-grid-ops').onclick = (event) => {
    if (!data()) return;
    const colIdx = activeCol !== null && activeCol < data().columns.length ? activeCol : 0;
    showGridOpsMenu(event.currentTarget, {
      columns: data().columns, colIdx, hasDelRow: selectedRows.size > 0 || activeRow !== null, run,
      onInsertRow: () => doInsertRow(), onDeleteRows: () => doDeleteSelectedRows(),
      onInsertColumn: () => doInsertColumn(), onRenameColumn: dialogs.openRenameColumn, onDeleteColumn: doDeleteColumn,
    });
  };

  $('ed-data-table').addEventListener('click', (event) => {
    if (event.target.closest('[data-data-new]')) { run(null, openNewDataset); return; }
    if (event.target.closest('[data-data-import]')) { persistence.startFilePick('replace'); return; }
    const colBtn = event.target.closest('[data-col-menu]');
    if (colBtn && data()) {
      activeCol = Number(colBtn.dataset.colMenu);
      showColumnMenu(colBtn, {
        colIdx: activeCol, columnCount: data().columns.length, run,
        onRenameColumn: dialogs.openRenameColumn, onSerializeFill: dialogs.openSerializeFill,
        onInsertColumn: doInsertColumn, onDeleteColumn: doDeleteColumn,
      });
      return;
    }
    const numCell = event.target.closest('[data-select-row]');
    if (!numCell) return;
    ({ selectedRows, selectionAnchor } = selectVisibleRow({
      selectedRows, selectionAnchor, visibleRows: getRows(),
      sourceIndex: Number(numCell.dataset.selectRow), shiftKey: event.shiftKey, toggleKey: event.ctrlKey || event.metaKey,
    }));
    render();
  });

  function applyMark(actionName) {
    if (!data()) return;
    const view = getView();
    const visibleIndices = view.visibleRows.map((entry) => entry.sourceIndex);
    const selectedIndices = [...selectedRows];
    const { marked, changed } = applyMarkAction(data(), actionName, { visibleIndices, selectedIndices });
    const src = noticeSource('data-mark', state.dataset?.id || 'current');
    if (!changed) { toast('标记状态无变化', { tone: 'info', source: src }); return; }
    rememberData();
    data().marked = marked;
    dirty = true; invalidateData(); render();
    toast(`已更新 ${changed} 行标记`, { tone: 'success', source: src });
  }

  $('ed-mark-data').onclick = (event) => {
    if (!data()) return;
    showMarkMenu(event.currentTarget, { view: getView(), selectedCount: selectedRows.size, onApplyMark: applyMark });
  };

  $('ed-filter-toggle').onclick = () => {
    const card = $('ed-filter-card');
    card.hidden = false;
    card.open = !card.open;
    if (card.open && !filters.length && getAllFields().length) {
      filters = [{ field: getAllFields()[0], operator: 'contains', value: '', compare: 'auto', case_sensitive: false }];
      invalidateData(); render();
    }
  };

  $('ed-dataset-name').oninput = () => { if (state.dataset) { dirty = true; render(); } };
  $('ed-data-search').oninput = () => { clearTimeout(searchTimer); searchTimer = setTimeout(() => { query = $('ed-data-search').value; invalidateData(); page = 0; render(); }, 150); };
  $('ed-search-case').onchange = () => { searchMatchCase = $('ed-search-case').checked; invalidateData(); page = 0; render(); };
  $('ed-search-exact').onchange = () => { searchExactField = $('ed-search-exact').checked; invalidateData(); page = 0; render(); };

  $('ed-sort-bar').addEventListener('change', (event) => {
    const select = event.target.closest('[data-sort-col]');
    if (!select) return;
    const idx = Number(select.dataset.sortCol), col = select.value;
    const next = [...sorts];
    if (!col) next.splice(idx, 1);
    else next[idx] = { column: col, descending: !!next[idx]?.descending };
    sorts = normalizeSorts({ sorts: next }, getAllFields());
    invalidateData(); page = 0; render();
  });
  $('ed-sort-bar').addEventListener('click', (event) => {
    const btn = event.target.closest('[data-sort-dir]');
    if (!btn) return;
    const idx = Number(btn.dataset.sortDir);
    if (!sorts[idx]) return;
    sorts[idx] = { ...sorts[idx], descending: !sorts[idx].descending };
    invalidateData(); render();
  });

  $('ed-data-table').addEventListener('focusin', (event) => {
    cellUndoCaptured = false;
    const cell = event.target.closest('[data-row]');
    if (cell) { activeRow = Number(cell.dataset.row); activeCol = Number(cell.dataset.col); }
  });
  $('ed-data-table').addEventListener('input', (event) => {
    const input = event.target.closest('[data-row]');
    if (!input || !data()) return;
    const rowIdx = Number(input.dataset.row), colIdx = Number(input.dataset.col);
    const prevVal = String(data().rows[rowIdx]?.[colIdx] ?? '');
    try {
      const next = updateCellValue(data(), rowIdx, colIdx, input.value);
      if (!cellUndoCaptured) { rememberData(); cellUndoCaptured = true; }
      state.dataset.data = next;
      showError('');
      invalidateData(); dirty = true;
    } catch (error) {
      input.value = prevVal;
      showError(error.message);
    }
  });
  $('ed-data-table').addEventListener('change', (event) => {
    if (event.target.id === 'ed-mark-all-box') { applyMark(event.target.checked ? 'all' : 'none'); return; }
    const box = event.target.closest('[data-mark-row]');
    if (box && data()) {
      ensureDataIntegrity();
      rememberData();
      data().marked[Number(box.dataset.markRow)] = box.checked;
      dirty = true; invalidateData(); render(); return;
    }
    render();
  });
  $('ed-data-pages').onclick = (event) => { const button = event.target.closest('[data-ed-page]'); if (button && !button.disabled) { page += Number(button.dataset.edPage); render(); } };

  function clean(kind) {
    if (!data()) { showError('无可用数据'); return; }
    ensureDataIntegrity();
    rememberData();
    const cleaned = cleanDatasetRows(data(), kind);
    data().rows = cleaned.rows;
    data().marked = cleaned.marked;
    if (kind !== 'trim') selectedRows.clear();
    invalidateData(); dirty = true; data().total_rows = data().rows.length; render();
    toast(kind === 'trim' ? '已清除首尾空白' : `已删除 ${cleaned.removedCount} 行`, { tone: 'success', source: noticeSource('data-clean', kind) });
  }

  $('ed-clean-data').onclick = (event) => showCleanMenu(event.currentTarget, clean);

  $('ed-undo-data').onclick = () => stepDataHistory('undo');
  $('ed-redo-data').onclick = () => stepDataHistory('redo');

  transformPanel = mountTransformPanel({
    getData: data,
    getRows,
    getGeneration: () => generation,
    transformValue,
    run,
    onApply: (current) => {
      const next = structuredClone(data());
      current.changes.forEach((entry) => { next.rows[entry.index][current.column] = entry.after; });
      assertDatasetLimits(next);
      rememberData();
      state.dataset.data = next;
      invalidateData(); dirty = true; render();
      toast(`已修改 ${current.changes.length} 项，可撤销`, { tone: 'success', source: noticeSource('data-transform', String(current.column)) });
    },
  });

  function draftDataset() {
    if (!state.dataset) return null;
    ensureDataIntegrity();
    return {
      id: state.dataset.id || null,
      revision: state.dataset.revision ?? null,
      name: $('ed-dataset-name').value.trim() || state.dataset.name,
      data: structuredClone(state.dataset.data),
    };
  }

  function restoreDataset(dataset, view = {}, opts = {}) {
    persistence.resetUpload({ clearFileInput: true });
    clearTimeout(searchTimer);
    if (dataset) applyDatasetObject(dataset, { markDirty: true, view });
    else clearActiveDatasetState();
    render(opts);
    sequencePanel.sync();
  }

  function syncSequence(nextSequence = null, { publishBus = true, busSource = 'legacy-editor' } = {}) {
    if (nextSequence && typeof nextSequence === 'object') {
      state.sequence = structuredClone(nextSequence);
      state.document.sequence = structuredClone(nextSequence);
    }
    sequencePanel.sync();
    if (publishBus) publishBusSequence(busSource);
  }

  function connectEditor(callbacks = {}) {
    const next = {
      getDocument: callbacks.getDocument || null,
      onDatasetChange: callbacks.onDatasetChange || null,
      onSequenceChange: callbacks.onSequenceChange || null,
      onColumnRenamed: callbacks.onColumnRenamed || null,
    };
    editorLink = next;
    return () => {
      if (editorLink === next) {
        editorLink = { getDocument: null, onDatasetChange: null, onSequenceChange: null, onColumnRenamed: null };
      }
    };
  }

  async function activate(view = 'data') {
    active = view === 'data';
    if (!active) return;
    try { await persistence.reloadSaved(); } catch (error) { showError(error.message); }
  }

  function disconnect() {
    active = false;
    persistence.clearSaved();
    showError('');
    state.sequence = sequenceDefaults();
    state.document = { objects: [], table_groups: [], sequence: structuredClone(state.sequence) };
    state.dirty = false;
    publishBusSequence('shell');
    restoreDataset(null, {}, { busSource: 'shell' });
  }

  const offBusDataset = bus.on('dataset:changed', (payload) => {
    if (emittingToBus || payload?.source === 'data-view') return;
    applyExternalDataset(payload?.dataset ?? null, payload?.view);
  });
  const offBusPreview = bus.on('dataset:preview-row', (payload) => {
    if (emittingToBus || payload?.source === 'data-view') return;
    applyPreviewRow(payload?.rowIndex, { publishBus: false });
  });
  const offBusSequence = bus.on('sequence:changed', (payload) => {
    if (emittingToBus || payload?.source === 'data-view') return;
    if (payload?.sequence) syncSequence(payload.sequence, { publishBus: false });
  });

  const initialBusDataset = bus.getActiveDataset();
  if (initialBusDataset) {
    applyExternalDataset(initialBusDataset, bus.getDatasetView());
    applyPreviewRow(bus.getPreviewRow(), { publishBus: false });
  } else {
    render({ publishBus: false, notifyEditor: false });
  }
  const initialBusSequence = bus.getSequence?.();
  if (initialBusSequence) syncSequence(initialBusSequence, { publishBus: false });
  else sequencePanel.sync();

  return {
    eventBus: bus,
    on: bus.on,
    once: bus.once,
    activate,
    deactivate: () => { active = false; },
    disconnect,
    destroy: () => { offBusDataset(); offBusPreview(); offBusSequence(); },
    isActive: () => active,
    connectEditor,
    showError,
    getDataset: () => state.dataset,
    getActiveDataset: activeDatasetSnapshot,
    getDatasetView: busViewState,
    setActiveDataset: (dataset, opts = {}) => bus.setActiveDataset(dataset, opts),
    getPreviewRow: () => state.previewRow,
    setPreviewRow: (rowIndex, source = 'editor') => applyPreviewRow(rowIndex, { publishBus: true, busSource: source }),
    getSequence: () => structuredClone(state.sequence),
    getRows,
    getDataView,
    getColumns: () => data()?.columns || [],
    getAllFields,
    hasUnsaved: () => dirty,
    loadDataset,
    render: () => render(),
    openNewDataset,
    openImport: () => persistence.startFilePick('replace'),
    openSerializeFill: (opts) => dialogs.openSerializeFill(opts),
    insertRow: (at) => doInsertRow(at),
    insertColumn: (at) => doInsertColumn(at),
    editCell,
    syncSequence,
    draftDataset,
    draftView: () => ({
      query, search_match_case: searchMatchCase, search_exact_field: searchExactField,
      filters: structuredClone(filters), sorts: structuredClone(sorts),
      sort_column: sorts[0]?.column || '', descending: !!sorts[0]?.descending, page,
    }),
    restoreDataset,
  };
}
