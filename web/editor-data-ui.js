// Sub-panels for the Data view: filter settings, joint fields, 3-level sorting,
// and the full numbering/sequence editor.
import { esc } from './editor-model.js';
import {
  CONTROL_CODES, FILTER_OPERATORS, evaluateJointField, validateFilter, validateJointField,
} from './editor-data-model.js';
import {
  defaultSegment, previewSequence, resetSequenceProgress, selectionFromOffsets, sequenceDefaults,
} from './editor-sequence.js';
import { command, icon, info, setFormError, switchRow, tip } from './ui.js';

const $ = (id) => document.getElementById(id);

const FILTER_HELP = '多条件同时满足，等于默认按文本比较';

const JOINT_HELP = '拼接多列、文字与控制码为新字段';

const SEQUENCE_HELP = '插入字段每张递增，支持多段与回绕';

const TRANSFORM_HELP = '仅作用于当前筛选行，可撤销';

const MARK_HELP = '勾选打印行';

export function dataPageMarkup() {
  return `
    <div class="page-head"><h1>数据</h1><div class="command-bar">
      ${command({ icon: 'document', text: '新建', tipText: '新建空数据集', attrs: 'id="ed-new-data"' })}
      ${command({ icon: 'import', text: '导入', tipText: '导入表格或文本，支持覆盖或追加', attrs: 'id="ed-import-data"' })}
      ${command({ icon: 'folder', text: '打开', tipText: '打开已保存的数据集', attrs: 'id="ed-open-data"' })}
      ${command({ icon: 'save', text: '保存', attrs: 'id="ed-save-data"' })}
      ${command({ icon: 'undo', text: '撤销', tipText: '撤销数据修改', attrs: 'id="ed-undo-data" disabled' })}
      ${command({ icon: 'redo', text: '重做', tipText: '重做数据修改', attrs: 'id="ed-redo-data" disabled' })}
      ${command({ icon: 'tableGrid', text: '行列', tipText: '插入或删除行、列，或重命名列', attrs: 'id="ed-grid-ops" disabled' })}
      ${command({ icon: 'seqFill', text: '序列填列', tipText: '按流水号规则填充', attrs: 'id="ed-seq-fill"' })}
      ${command({ icon: 'check', text: '标记记录', tipText: MARK_HELP, attrs: 'id="ed-mark-data" disabled' })}
      ${command({ icon: 'filter', text: '过滤设置', tipText: '按字段条件筛选记录', attrs: 'id="ed-filter-toggle" disabled' })}
      ${command({ icon: 'tune', text: '清理', attrs: 'id="ed-clean-data"' })}
      ${command({ icon: 'export', text: '导出', attrs: 'id="ed-export-data"' })}
      <a class="cmd" href="#editor"${tip('返回编辑页')}>${icon('arrowLeft')}<span>返回编辑</span></a>
    </div><span id="ed-data-version" class="muted"></span></div>
    <div id="ed-data-error" class="message error" role="alert" hidden></div>
    <input id="ed-data-file" type="file" accept=".xlsx,.xlsm,.xls,.xlsb,.ods,.csv,.tsv,.txt" hidden>
    <section class="card flush">
      <div class="data-bar">
        <input id="ed-dataset-name" maxlength="100" placeholder="数据集名称" aria-label="数据集名称">
        <input id="ed-data-search" type="search" placeholder="搜索" aria-label="搜索">
        ${switchRow({ id: 'ed-search-case', label: '区分大小写', tip: '搜索区分大小写', className: 'inline-check' })}
        ${switchRow({ id: 'ed-search-exact', label: '精确匹配', tip: '仅匹配整格完全一致的内容', className: 'inline-check' })}
        <div id="ed-sort-bar" class="sort-bar"></div>
        <span id="ed-data-count" class="muted"></span>
        <span id="ed-data-warnings" class="issue-host"></span>
      </div>
      <details id="ed-import-options" class="import-options-fold" hidden>
        <summary>导入设置 <span id="ed-import-summary" class="muted"></span></summary>
        <div class="data-bar compact-bar">
          <label>读取方式<select id="ed-import-mode"><option value="replace">覆盖现有数据</option><option value="append">添加至现有数据</option></select></label>
          <label id="ed-import-mismatch-label" hidden${tip('列不一致时的处理方式')}>列不一致<select id="ed-import-mismatch"><option value="union">并入新列</option><option value="existing_only">仅保留现有列</option><option value="strict">严格一致</option></select></label>
          <label id="ed-data-sheet-label">工作表<select id="ed-data-sheet"><option value="">首个工作表</option></select></label>
          <label>表头行号<input id="ed-header-row" type="number" min="1" max="100000" value="1"></label>
          <label id="ed-encoding-label"${tip('文本文件编码')}>编码<select id="ed-encoding"><option value="utf-8">UTF-8</option><option value="gb18030">GB18030 / GBK</option><option value="utf-16le">UTF-16 LE</option><option value="shift_jis">Shift-JIS</option><option value="auto">自动</option></select></label>
          <label id="ed-delimiter-label"${tip('文本列分隔符')}>分隔符<select id="ed-delimiter"><option value="">自动</option><option value=",">逗号</option><option value=";">分号</option><option value="tab">制表符</option><option value="|">竖线</option></select></label>
        </div>
      </details>
      <div id="ed-data-table" class="data-scroll"></div>
      <div id="ed-data-pages" class="pager"></div>
    </section>
    ${dataAuxiliaryMarkup()}
    <details class="card fold-card"><summary>批量转换列 ${info(TRANSFORM_HELP)}</summary>
      <div class="data-bar"><label>列<select id="ed-transform-column"><option value="">选择</option></select></label><label>操作<select id="ed-transform-operation"><option value="date">提取日期</option><option value="pad">左侧补零</option><option value="affix">添加前后缀</option><option value="replace">替换文本</option><option value="upper">转为大写</option><option value="lower">转为小写</option></select></label><label id="ed-transform-first-label" hidden><span>参数</span><input id="ed-transform-first"></label><label id="ed-transform-second-label" hidden><span>参数二</span><input id="ed-transform-second"></label><button id="ed-apply-transform" type="button" class="primary" disabled>应用</button></div>
      <div id="ed-transform-preview" class="transform-preview"></div>
    </details>
    ${sequencePanelMarkup()}`;
}

export function dataAuxiliaryMarkup() {
  return `
    <details id="ed-filter-card" class="card fold-card" hidden>
      <summary>过滤设置 <span id="ed-filter-badge" class="muted"></span> ${info(FILTER_HELP)}</summary>
      <div id="ed-filter-rows" class="filter-list"></div>
      <div class="data-bar compact-bar">
        ${command({ icon: 'add', text: '添加条件', attrs: 'id="ed-filter-add"' })}
        ${command({ icon: 'trash', text: '清除过滤', attrs: 'id="ed-filter-clear" disabled' })}
        <span id="ed-filter-error" class="form-message"></span>
      </div>
    </details>
    <details id="ed-joint-card" class="card fold-card" hidden>
      <summary>联合字段 <span id="ed-joint-badge" class="muted"></span> ${info(JOINT_HELP)}</summary>
      <div id="ed-joint-list"></div>
      <div class="data-bar compact-bar">
        ${command({ icon: 'add', text: '新增联合字段', attrs: 'id="ed-joint-add"' })}
      </div>
    </details>`;
}

export function sequencePanelMarkup() {
  return `
    <details class="card fold-card ed-sequence"><summary>流水号 ${info(SEQUENCE_HELP)}</summary>
      <div class="data-bar compact-bar">
        ${switchRow({ id: 'ed-seq-enabled', label: '开启', className: 'inline-check' })}
        <label>字段名<input id="ed-seq-field" value="打印序号" maxlength="50"></label>
        <label>方式<select id="ed-seq-mode">
          <option value="numeric">数字</option>
          <option value="octal">八进制</option>
          <option value="hex">十六进制</option>
          <option value="alphabetic">字母</option>
          <option value="substring">局部递增</option>
          <option value="segments">多段组合</option>
        </select></label>
        <label data-seq-show="numeric">起始<input id="ed-seq-start" type="number" value="1" min="-999999999" max="999999999"></label>
        <label data-seq-show="octal hex" hidden>起始<input id="ed-seq-start-text" value="1" maxlength="18" spellcheck="false"></label>
        <label data-seq-show="alphabetic" hidden>起始<input id="ed-seq-alpha-start" value="A" maxlength="32" spellcheck="false"></label>
        <label data-seq-show="numeric octal hex alphabetic substring">步长<input id="ed-seq-step" type="number" value="1" min="-999999" max="999999"></label>
        <label data-seq-show="numeric octal hex"${tip('不足位数左侧补零')}>位数<input id="ed-seq-digits" type="number" value="3" min="0" max="16"></label>
        <label data-seq-show="numeric octal hex alphabetic substring"${tip('同值连续使用张数')}>重复<input id="ed-seq-repeat" type="number" value="1" min="1" max="10000"></label>
        <label data-seq-show="numeric octal hex alphabetic substring"${tip('超出后自动回绕，留空不限')}>上限/下限<input id="ed-seq-limit" maxlength="32" placeholder="不限" spellcheck="false"></label>
      </div>
      <div class="data-bar compact-bar" data-seq-show="numeric octal hex">
        <label data-seq-show="numeric"${tip('用 # 占位，如 0####')}>格式占位符<input id="ed-seq-format" maxlength="64" placeholder="如 0#### 或 $#,###" spellcheck="false"></label>
        ${switchRow({ id: 'ed-seq-zero-fill', label: '补零', checked: true, className: 'inline-check' })}
        ${switchRow({ id: 'ed-seq-thousand-sep', label: '千位分隔符', className: 'inline-check', labelAttrs: 'data-seq-show="numeric"' })}
      </div>
      <div class="data-bar compact-bar">
        <label>前缀<input id="ed-seq-prefix" maxlength="50"></label>
        <label>后缀<input id="ed-seq-suffix" maxlength="50"></label>
        ${switchRow({ id: 'ed-seq-reset-after', label: '打印后重置', checked: true, tip: '打完重置初始值，取消则自动递增', className: 'inline-check' })}
        ${switchRow({ id: 'ed-seq-reset-record', label: '每条记录重置', tip: '每条记录从初始值开始', className: 'inline-check' })}
        <span id="ed-seq-progress" class="muted" hidden></span>
        <button id="ed-seq-reset-now" type="button" hidden>重置为初始值</button>
        ${command({ icon: 'seqFill', text: '序列填列', tipText: '按当前规则填充', attrs: 'id="ed-seq-fill-from-panel"' })}
      </div>
      <div data-seq-show="substring" hidden>
        <label for="ed-seq-template">基础文本 ${info('拖动选中需递增的片段')}</label>
        <textarea id="ed-seq-template" rows="2" maxlength="500">设备-001-A</textarea>
        <div class="data-bar compact-bar">
          <label>起始位置<input id="ed-seq-substring-start" type="number" min="1" max="500" value="4"></label>
          <label>字符数<input id="ed-seq-substring-length" type="number" min="1" max="500" value="3"></label>
          <label>类型<select id="ed-seq-substring-kind"><option value="numeric">数字</option><option value="alphabetic">字母</option></select></label>
          <span id="ed-seq-selected" class="muted"></span>
        </div>
      </div>
      <div data-seq-show="segments" hidden>
        <div id="ed-seq-segments" class="segment-list"></div>
        <div class="data-bar compact-bar">${command({ icon: 'add', text: '添加段', attrs: 'id="ed-seq-seg-add"' })}</div>
      </div>
      <div id="ed-seq-example" class="sub"></div>
    </details>`;
}

export function syncImportOptionsUi({ filename = '', result = null, effectiveMode = 'replace', isNewFile = false } = {}) {
  const fold = $('ed-import-options');
  if (!fold) return;
  const isSheetFile = /\.(xlsx|xlsm|xls|xlsb|ods)$/i.test(String(filename || ''));
  const sheets = Array.isArray(result?.sheets) ? result.sheets : [];
  $('ed-data-sheet').innerHTML = sheets.length
    ? sheets.map((name) => `<option value="${esc(name)}">${esc(name)}</option>`).join('')
    : '<option value="">首个工作表</option>';
  $('ed-data-sheet').value = result?.selected_sheet || '';
  if ($('ed-data-sheet-label')) $('ed-data-sheet-label').hidden = !isSheetFile;
  if ($('ed-encoding-label')) $('ed-encoding-label').hidden = isSheetFile;
  if ($('ed-delimiter-label')) $('ed-delimiter-label').hidden = isSheetFile;
  $('ed-import-mode').value = effectiveMode;
  $('ed-import-mismatch-label').hidden = effectiveMode !== 'append';
  const summaryParts = [filename];
  if (isSheetFile && result?.selected_sheet) summaryParts.push(result.selected_sheet);
  if (isSheetFile && sheets.length > 1) summaryParts.push(`共 ${sheets.length} 表`);
  if ($('ed-import-summary')) $('ed-import-summary').textContent = summaryParts.filter(Boolean).join(' · ');
  fold.hidden = false;
  if (isNewFile) fold.open = false;
}

export function hideImportOptionsUi() {
  const fold = $('ed-import-options');
  if (!fold) return;
  fold.open = false;
  fold.hidden = true;
}

export function renderSortBar(container, fields, sorts) {
  const levels = [0, 1, 2];
  const visibleCount = !fields.length ? 0 : sorts.length >= 2 ? 3 : sorts.length === 1 ? 2 : 1;
  if (!visibleCount) { container.replaceChildren(); return; }
  container.innerHTML = levels.slice(0, visibleCount).map((idx) => {
    const current = sorts[idx] || { column: '', descending: false };
    const title = idx === 0 ? '排序' : `第 ${idx + 1} 优先`;
    return `<span class="sort-item">
      <select data-sort-col="${idx}" aria-label="${title}"${tip(idx === 0 ? '最多三级排序，决定打印顺序' : `第 ${idx} 优先相同时生效`)}>
        <option value="">${idx === 0 ? '原顺序' : `第 ${idx + 1} 优先`}</option>
        ${fields.map((name) => `<option value="${esc(name)}" ${current.column === name ? 'selected' : ''}>${esc(name)}</option>`).join('')}
      </select>
      ${current.column ? `<button type="button" class="cmd" data-sort-dir="${idx}"${tip(current.descending ? '降序，点击切升序' : '升序，点击切降序')} aria-label="${title}升降序">${icon(current.descending ? 'down' : 'up')}</button>` : ''}
    </span>`;
  }).join('');
}

export function mountFilterPanel({ getFields, getFilters, setFilters }) {
  let renderedKey = '';
  function structureKey(fields, filters) {
    return JSON.stringify([fields, filters.map((item) => [item.field, item.operator, item.compare, item.case_sensitive])]);
  }
  function render(force = false) {
    const fields = getFields(), filters = getFilters();
    $('ed-filter-card').hidden = !fields.length;
    $('ed-filter-badge').textContent = filters.length ? `已启用 ${filters.length} 条` : '';
    $('ed-filter-clear').disabled = !filters.length;
    const key = structureKey(fields, filters);
    if (!force && key === renderedKey && $('ed-filter-rows').contains(document.activeElement)) return;
    renderedKey = key;
    setFormError($('ed-filter-error'), '');
    if (!filters.length) {
      $('ed-filter-rows').innerHTML = '<p class="sub">未设置过滤条件</p>';
      return;
    }
    $('ed-filter-rows').innerHTML = filters.map((item, idx) => {
      const opMeta = FILTER_OPERATORS.find((op) => op.id === item.operator) || FILTER_OPERATORS[0];
      return `<div class="filter-row" data-filter-idx="${idx}">
        <select data-filter-key="field" aria-label="过滤字段">${fields.map((name) => `<option value="${esc(name)}" ${item.field === name ? 'selected' : ''}>${esc(name)}</option>`).join('')}</select>
        <select data-filter-key="operator" aria-label="条件">${FILTER_OPERATORS.map((op) => `<option value="${op.id}" ${item.operator === op.id ? 'selected' : ''}>${esc(op.label)}</option>`).join('')}</select>
        ${opMeta.supportsCompare ? `<select data-filter-key="compare" aria-label="比较方式"${tip('自动判断，或指定文本/数字')}><option value="auto" ${item.compare === 'auto' ? 'selected' : ''}>自动</option><option value="text" ${item.compare === 'text' ? 'selected' : ''}>文本</option><option value="number" ${item.compare === 'number' ? 'selected' : ''}>数字</option></select>` : ''}
        <input data-filter-key="value" value="${esc(item.value)}" placeholder="条件值" aria-label="条件值">
        ${switchRow({ label: '区分大小写', checked: Boolean(item.case_sensitive), tip: '文本比较时区分大小写', className: 'inline-check', attrs: 'data-filter-key="case_sensitive"' })}
        ${command({ icon: 'trash', tipText: '删除此条件', attrs: `data-filter-remove="${idx}"` })}
      </div>`;
    }).join('');
  }

  function applyRowChange(rowEl) {
    const idx = Number(rowEl.dataset.filterIdx);
    const next = structuredClone(getFilters());
    const current = next[idx]; if (!current) return;
    current.field = rowEl.querySelector('[data-filter-key="field"]').value;
    current.operator = rowEl.querySelector('[data-filter-key="operator"]').value;
    const cmpEl = rowEl.querySelector('[data-filter-key="compare"]');
    current.compare = cmpEl ? cmpEl.value : 'auto';
    current.value = rowEl.querySelector('[data-filter-key="value"]').value;
    current.case_sensitive = rowEl.querySelector('[data-filter-key="case_sensitive"]').checked;
    try {
      validateFilter(current);
      setFormError($('ed-filter-error'), '');
      setFilters(next);
    } catch (error) {
      setFormError($('ed-filter-error'), error);
    }
  }

  $('ed-filter-add').onclick = () => {
    const fields = getFields(); if (!fields.length) return;
    renderedKey = '';
    setFilters([...getFilters(), { field: fields[0], operator: 'contains', value: '', compare: 'auto', case_sensitive: false }]);
    $('ed-filter-card').open = true;
  };
  $('ed-filter-clear').onclick = () => { renderedKey = ''; setFilters([]); };
  $('ed-filter-rows').addEventListener('change', (event) => {
    const rowEl = event.target.closest('[data-filter-idx]');
    if (!rowEl) return;
    applyRowChange(rowEl);
    if (event.target.matches('[data-filter-key="operator"]')) render(true);
  });
  $('ed-filter-rows').addEventListener('input', (event) => {
    if (event.target.matches('[data-filter-key="value"]')) {
      const rowEl = event.target.closest('[data-filter-idx]');
      if (rowEl) applyRowChange(rowEl);
    }
  });
  $('ed-filter-rows').addEventListener('click', (event) => {
    const btn = event.target.closest('[data-filter-remove]');
    if (!btn) return;
    renderedKey = '';
    const idx = Number(btn.dataset.filterRemove);
    setFilters(getFilters().filter((_, i) => i !== idx));
  });
  return { render };
}

export function mountJointFieldPanel({ getData, getSequenceField, onSave, onDelete }) {
  let editingName = null, parts = [];
  const dialog = document.createElement('dialog');
  dialog.id = 'ed-joint-dialog';
  dialog.className = 'wide-dialog';
  dialog.innerHTML = `
    <div class="dialog-head"><h2 id="ed-joint-title">联合字段</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'id="ed-joint-close"' })}</div>
    <label for="ed-joint-name">字段名称 ${info('不可与现有列或流水号重名')}</label>
    <input id="ed-joint-name" maxlength="100" placeholder="例如：设备完整编号">
    <div class="joint-builder">
      <div class="data-bar compact-bar">
        <select id="ed-joint-col-pick" aria-label="选择数据列"></select>
        ${command({ icon: 'add', text: '插入列', attrs: 'id="ed-joint-add-col"' })}
        ${command({ icon: 'add', text: '固定文字', attrs: 'id="ed-joint-add-text"' })}
        <select id="ed-joint-ctrl-pick" aria-label="选择控制码">${Object.entries(CONTROL_CODES).map(([code, meta]) => `<option value="${code}">${esc(meta.label)}</option>`).join('')}</select>
        ${command({ icon: 'add', text: '插入控制码', attrs: 'id="ed-joint-add-ctrl"' })}
      </div>
      <div id="ed-joint-parts" class="joint-parts"></div>
      <p id="ed-joint-preview" class="sub"></p>
    </div>
    <div id="ed-joint-error" class="form-message" role="alert"></div>
    <div class="form-actions"><button id="ed-joint-cancel" type="button">取消</button><button id="ed-joint-save" type="button" class="primary">确定</button></div>`;
  document.body.append(dialog);

  function sampleRow() {
    const data = getData();
    if (!data?.columns?.length || !data.rows?.length) return {};
    return Object.fromEntries(data.columns.map((name, i) => [name, String(data.rows[0][i] ?? '')]));
  }

  function updatePreview() {
    const preview = evaluateJointField({ parts }, sampleRow());
    $('ed-joint-preview').innerHTML = parts.length
      ? `首行预览：<code>${esc(preview.replace(/\r/g, '\\r').replace(/\n/g, '\\n').replace(/\t/g, '\\t').replace(/\x1d/g, '<GS>'))}</code>`
      : '';
  }

  function renderParts() {
    const columns = getData()?.columns || [];
    $('ed-joint-parts').innerHTML = parts.length ? parts.map((part, idx) => {
      let body = '';
      if (part.kind === 'column') {
        body = `<span class="joint-tag">列</span><select data-jp-col="${idx}">${columns.map((c) => `<option value="${esc(c)}" ${part.column === c ? 'selected' : ''}>${esc(c)}</option>`).join('')}</select>`;
      } else if (part.kind === 'text') {
        body = `<span class="joint-tag">文字</span><input data-jp-text="${idx}" value="${esc(part.value)}" placeholder="固定字符（如 - 或 / ）">`;
      } else {
        body = `<span class="joint-tag">控制码</span><select data-jp-ctrl="${idx}">${Object.entries(CONTROL_CODES).map(([code, meta]) => `<option value="${code}" ${part.code === code ? 'selected' : ''}>${esc(meta.label)}</option>`).join('')}</select>`;
      }
      return `<div class="joint-part">${body}
        ${command({ icon: 'up', tipText: '上移', attrs: `data-jp-move="-1" data-jp-idx="${idx}" ${idx === 0 ? 'disabled' : ''}` })}
        ${command({ icon: 'down', tipText: '下移', attrs: `data-jp-move="1" data-jp-idx="${idx}" ${idx === parts.length - 1 ? 'disabled' : ''}` })}
        ${command({ icon: 'trash', tipText: '删除片段', attrs: `data-jp-del="${idx}"` })}
      </div>`;
    }).join('') : '<p class="sub">请至少添加一个片段</p>';
    updatePreview();
  }

  function openDialog(field = null) {
    const data = getData(); if (!data?.columns?.length) return;
    editingName = field ? field.name : null;
    parts = field ? structuredClone(field.parts) : [{ kind: 'column', column: data.columns[0] }];
    $('ed-joint-title').textContent = field ? `编辑联合字段“${field.name}”` : '新增联合字段';
    $('ed-joint-name').value = field ? field.name : '';
    $('ed-joint-col-pick').innerHTML = data.columns.map((c) => `<option value="${esc(c)}">${esc(c)}</option>`).join('');
    setFormError($('ed-joint-error'), '');
    renderParts();
    dialog.showModal();
  }

  function render() {
    const data = getData(), items = data?.joint_fields || [];
    $('ed-joint-card').hidden = !data?.columns?.length;
    $('ed-joint-badge').textContent = items.length ? `共 ${items.length} 个` : '';
    if (!items.length) {
      $('ed-joint-list').innerHTML = '<p class="sub">未定义联合字段</p>';
      return;
    }
    const row = sampleRow();
    $('ed-joint-list').innerHTML = `<ul class="list">${items.map((item) => {
      const desc = item.parts.map((p) => p.kind === 'column' ? `[${p.column}]` : p.kind === 'control' ? CONTROL_CODES[p.code]?.badge || p.code : `"${p.value}"`).join(' + ');
      const sample = evaluateJointField(item, row);
      return `<li><div class="list-main"><strong>{{${esc(item.name)}}}</strong><span class="sub">${esc(desc)} · 首行：<code>${esc(sample.slice(0, 60))}</code></span></div>
        <button type="button" data-joint-edit="${esc(item.name)}">编辑</button>
        ${command({ icon: 'trash', tipText: '删除联合字段', attrs: `data-joint-del="${esc(item.name)}"` })}</li>`;
    }).join('')}</ul>`;
  }

  $('ed-joint-add').onclick = () => openDialog(null);
  $('ed-joint-close').onclick = $('ed-joint-cancel').onclick = () => dialog.close();
  $('ed-joint-add-col').onclick = () => { const col = $('ed-joint-col-pick').value; if (col) { parts.push({ kind: 'column', column: col }); renderParts(); } };
  $('ed-joint-add-text').onclick = () => { parts.push({ kind: 'text', value: '-' }); renderParts(); };
  $('ed-joint-add-ctrl').onclick = () => { parts.push({ kind: 'control', code: $('ed-joint-ctrl-pick').value }); renderParts(); };
  $('ed-joint-parts').addEventListener('change', (event) => {
    if (event.target.matches('[data-jp-col]')) { parts[Number(event.target.dataset.jpCol)].column = event.target.value; renderParts(); }
    if (event.target.matches('[data-jp-ctrl]')) { parts[Number(event.target.dataset.jpCtrl)].code = event.target.value; renderParts(); }
  });
  $('ed-joint-parts').addEventListener('input', (event) => {
    if (event.target.matches('[data-jp-text]')) { parts[Number(event.target.dataset.jpText)].value = event.target.value; updatePreview(); }
  });
  $('ed-joint-parts').addEventListener('click', (event) => {
    const del = event.target.closest('[data-jp-del]');
    if (del) { parts.splice(Number(del.dataset.jpDel), 1); renderParts(); return; }
    const move = event.target.closest('[data-jp-move]');
    if (move && !move.disabled) {
      const idx = Number(move.dataset.jpIdx), dir = Number(move.dataset.jpMove);
      const [item] = parts.splice(idx, 1);
      parts.splice(idx + dir, 0, item);
      renderParts();
    }
  });
  $('ed-joint-save').onclick = () => {
    try {
      const data = getData();
      const validated = validateJointField({ name: $('ed-joint-name').value, parts }, data.columns, data.joint_fields || [], getSequenceField(), editingName);
      onSave(validated, editingName);
      dialog.close();
    } catch (error) {
      setFormError($('ed-joint-error'), error);
    }
  };
  $('ed-joint-list').addEventListener('click', (event) => {
    const edit = event.target.closest('[data-joint-edit]');
    if (edit) { const item = (getData()?.joint_fields || []).find((f) => f.name === edit.dataset.jointEdit); if (item) openDialog(item); return; }
    const del = event.target.closest('[data-joint-del]');
    if (del) onDelete(del.dataset.jointDel);
  });
  return { render };
}

export function mountSequencePanel({ state, getAllFields, onUpdate }) {
  function renderSegments() {
    const segments = Array.isArray(state.sequence.segments) && state.sequence.segments.length
      ? state.sequence.segments : [defaultSegment('string'), defaultSegment('numeric')];
    $('ed-seq-seg-add').disabled = segments.length >= 4;
    $('ed-seq-segments').innerHTML = segments.map((seg, idx) => {
      const kind = seg.kind || 'numeric';
      const radix = Number(seg.radix ?? 10);
      let detail = '';
      if (kind === 'string') {
        detail = `<label>文字<input data-seg-prop="text" value="${esc(seg.text ?? '')}" maxlength="100"></label>`;
      } else if (kind === 'newline') {
        detail = '<span class="muted">输出换行符</span>';
      } else if (kind === 'alphabetic') {
        detail = `<label>起始<input data-seg-prop="alpha_start" value="${esc(seg.alpha_start ?? 'A')}" maxlength="32"></label>
          <label>步长<input data-seg-prop="step" type="number" min="-999999" max="999999" value="${esc(seg.step ?? 1)}"></label>
          <label>重复<input data-seg-prop="repeat" type="number" min="1" max="10000" value="${esc(seg.repeat ?? 1)}"></label>
          <label>上限/下限<input data-seg-prop="limit" value="${esc(seg.limit ?? '')}" placeholder="不限" maxlength="32"></label>`;
      } else {
        detail = `<label>进制<select data-seg-prop="radix"><option value="10" ${radix === 10 ? 'selected' : ''}>十进制</option><option value="8" ${radix === 8 ? 'selected' : ''}>八进制</option><option value="16" ${radix === 16 ? 'selected' : ''}>十六进制</option></select></label>
          ${radix === 10
            ? `<label>起始<input data-seg-prop="start" type="number" min="-999999999" max="999999999" value="${esc(seg.start ?? 1)}"></label>`
            : `<label>起始<input data-seg-prop="start_text" value="${esc(seg.start_text ?? String(seg.start ?? '1'))}" maxlength="18"></label>`}
          <label>步长<input data-seg-prop="step" type="number" min="-999999" max="999999" value="${esc(seg.step ?? 1)}"></label>
          <label>重复<input data-seg-prop="repeat" type="number" min="1" max="10000" value="${esc(seg.repeat ?? 1)}"></label>
          <label>位数<input data-seg-prop="digits" type="number" min="0" max="16" value="${esc(seg.digits ?? 3)}"></label>
          <label>上限/下限<input data-seg-prop="limit" value="${esc(seg.limit ?? '')}" placeholder="不限" maxlength="32"></label>
          ${radix === 10 ? `<label>格式<input data-seg-prop="format" value="${esc(seg.format ?? '')}" placeholder="如 0####" maxlength="64"></label>
          ${switchRow({ label: '补零', checked: seg.zero_fill !== false, className: 'inline-check', attrs: 'data-seg-prop="zero_fill"' })}
          ${switchRow({ label: '千位符', checked: Boolean(seg.thousand_sep), className: 'inline-check', attrs: 'data-seg-prop="thousand_sep"' })}` : switchRow({ label: '补零', checked: seg.zero_fill !== false, className: 'inline-check', attrs: 'data-seg-prop="zero_fill"' })}`;
      }
      return `<div class="segment-row" data-seg-idx="${idx}">
        <strong>段 ${idx + 1}</strong>
        <select data-seg-prop="kind" aria-label="第 ${idx + 1} 段类型">
          <option value="numeric" ${kind === 'numeric' ? 'selected' : ''}>数字</option>
          <option value="alphabetic" ${kind === 'alphabetic' ? 'selected' : ''}>字母</option>
          <option value="string" ${kind === 'string' ? 'selected' : ''}>字符串</option>
          <option value="newline" ${kind === 'newline' ? 'selected' : ''}>换行</option>
        </select>
        ${detail}
        ${command({ icon: 'trash', tipText: '删除此段', attrs: `data-seg-del="${idx}" ${segments.length <= 1 ? 'disabled' : ''}` })}
      </div>`;
    }).join('');
  }

  function renderExample() {
    const s = state.sequence, mode = s.mode || 'numeric';
    document.querySelectorAll('[data-seq-show]').forEach((el) => {
      el.hidden = !el.dataset.seqShow.split(' ').includes(mode);
    });
    $('ed-seq-selected').textContent = `递增：“${[...String(s.substring_template || '')].slice(s.substring_start, s.substring_start + s.substring_length).join('')}”`;
    const offset = Number(s.continue_offset || 0);
    $('ed-seq-progress').hidden = !s.enabled || offset === 0;
    $('ed-seq-reset-now').hidden = !s.enabled || offset === 0;
    if (offset > 0) $('ed-seq-progress').textContent = `已续打前进 ${offset} 步`;
    try {
      if (!s.enabled) { $('ed-seq-example').textContent = ''; return; }
      if (getAllFields().includes(s.field)) {
        $('ed-seq-example').innerHTML = '<span class="form-message">字段名与现有列重名，请重命名</span>';
        return;
      }
      const preview = previewSequence(s, 6);
      $('ed-seq-example').innerHTML = `{{${esc(s.field)}}}：${preview.map((item) => `<code>${esc(item.value.replace(/\n/g, '↵'))}</code>`).join(' ')} …`;
    } catch (error) {
      $('ed-seq-example').innerHTML = `<span class="form-message">${esc(error.message)}</span>`;
    }
  }

  function readFromInputs(resetProgress = true) {
    const prev = { ...sequenceDefaults(), ...state.sequence };
    const mode = $('ed-seq-mode').value;
    const radix = mode === 'octal' ? 8 : mode === 'hex' ? 16 : 10;
    state.sequence = {
      ...prev,
      enabled: $('ed-seq-enabled').checked,
      field: $('ed-seq-field').value.trim() || '打印序号',
      mode,
      radix,
      start: Number($('ed-seq-start').value),
      start_text: $('ed-seq-start-text').value,
      step: Number($('ed-seq-step').value),
      digits: Number($('ed-seq-digits').value),
      zero_fill: $('ed-seq-zero-fill').checked,
      thousand_sep: $('ed-seq-thousand-sep').checked,
      limit: $('ed-seq-limit').value.trim(),
      format: $('ed-seq-format').value,
      prefix: $('ed-seq-prefix').value,
      suffix: $('ed-seq-suffix').value,
      repeat: Number($('ed-seq-repeat').value),
      alpha_start: $('ed-seq-alpha-start').value,
      substring_template: $('ed-seq-template').value,
      substring_start: Number($('ed-seq-substring-start').value) - 1,
      substring_length: Number($('ed-seq-substring-length').value),
      substring_kind: $('ed-seq-substring-kind').value,
      reset_after_print: $('ed-seq-reset-after').checked,
      reset_per_record: $('ed-seq-reset-record').checked,
      continue_offset: resetProgress ? 0 : (prev.continue_offset || 0),
    };
    state.document.sequence = structuredClone(state.sequence);
    state.dirty = true;
    renderExample();
    onUpdate();
  }

  function sync() {
    const s = { ...sequenceDefaults(), ...state.sequence };
    state.sequence = s;
    $('ed-seq-enabled').checked = !!s.enabled;
    $('ed-seq-zero-fill').checked = s.zero_fill !== false;
    $('ed-seq-thousand-sep').checked = !!s.thousand_sep;
    $('ed-seq-reset-after').checked = s.reset_after_print !== false;
    $('ed-seq-reset-record').checked = !!s.reset_per_record;
    const fields = {
      field: s.field, mode: s.mode || 'numeric', start: s.start, 'start-text': s.start_text ?? String(s.start ?? '1'),
      step: s.step, digits: s.digits, limit: s.limit ?? '', format: s.format ?? '',
      prefix: s.prefix, suffix: s.suffix, repeat: s.repeat, 'alpha-start': s.alpha_start,
      template: s.substring_template, 'substring-start': (s.substring_start ?? 0) + 1,
      'substring-length': s.substring_length ?? 1, 'substring-kind': s.substring_kind || 'numeric',
    };
    Object.entries(fields).forEach(([key, value]) => {
      const el = $(`ed-seq-${key}`);
      if (el && document.activeElement !== el) el.value = value;
    });
    if (s.mode === 'segments') renderSegments();
    renderExample();
  }

  $('ed-seq-template').addEventListener('select', () => {
    const area = $('ed-seq-template');
    if (area.selectionStart === area.selectionEnd) return;
    try {
      const sel = selectionFromOffsets(area.value, area.selectionStart, area.selectionEnd);
      $('ed-seq-substring-start').value = sel.substring_start + 1;
      $('ed-seq-substring-length').value = sel.substring_length;
      readFromInputs(true);
    } catch (error) { $('ed-seq-example').textContent = error.message; }
  });

  document.querySelectorAll('.ed-sequence > .data-bar input, .ed-sequence > .data-bar select, [data-seq-show="substring"] input, [data-seq-show="substring"] select, [data-seq-show="substring"] textarea').forEach((el) => {
    el.addEventListener('input', () => {
      const keepProgress = ['ed-seq-enabled', 'ed-seq-reset-after', 'ed-seq-reset-record'].includes(el.id);
      readFromInputs(!keepProgress);
      if (el.id === 'ed-seq-mode' && el.value === 'segments') renderSegments();
    });
  });

  $('ed-seq-seg-add').onclick = () => {
    const segments = structuredClone(state.sequence.segments || []);
    if (segments.length >= 4) return;
    segments.push(defaultSegment('numeric'));
    state.sequence.segments = segments;
    state.sequence.continue_offset = 0;
    state.document.sequence = structuredClone(state.sequence);
    state.dirty = true;
    renderSegments(); renderExample(); onUpdate();
  };

  $('ed-seq-segments').addEventListener('input', (event) => {
    const rowEl = event.target.closest('[data-seg-idx]');
    const prop = event.target.dataset?.segProp;
    if (!rowEl || !prop) return;
    const idx = Number(rowEl.dataset.segIdx);
    const segments = structuredClone(state.sequence.segments || []);
    if (prop === 'kind') {
      segments[idx] = defaultSegment(event.target.value);
    } else if (prop === 'radix') {
      segments[idx].radix = Number(event.target.value);
    } else if (event.target.type === 'checkbox') {
      segments[idx][prop] = event.target.checked;
    } else if (event.target.type === 'number') {
      segments[idx][prop] = Number(event.target.value);
    } else {
      segments[idx][prop] = event.target.value;
    }
    state.sequence.segments = segments;
    state.sequence.continue_offset = 0;
    state.document.sequence = structuredClone(state.sequence);
    state.dirty = true;
    if (prop === 'kind' || prop === 'radix') renderSegments();
    renderExample(); onUpdate();
  });

  $('ed-seq-segments').addEventListener('click', (event) => {
    const del = event.target.closest('[data-seg-del]');
    if (!del || del.disabled) return;
    const segments = structuredClone(state.sequence.segments || []);
    if (segments.length <= 1) return;
    segments.splice(Number(del.dataset.segDel), 1);
    state.sequence.segments = segments;
    state.sequence.continue_offset = 0;
    state.document.sequence = structuredClone(state.sequence);
    state.dirty = true;
    renderSegments(); renderExample(); onUpdate();
  });

  $('ed-seq-reset-now').onclick = () => {
    state.sequence = resetSequenceProgress(state.sequence);
    state.document.sequence = structuredClone(state.sequence);
    state.dirty = true;
    renderExample(); onUpdate();
  };

  return { sync, renderExample };
}

export function mountTransformPanel({
  getData, getRows, getGeneration, transformValue, onApply, run,
}) {
  let transformTimer = null;
  let conversion = null;

  function clear() {
    conversion = null;
    $('ed-apply-transform').disabled = true;
  }

  function preview() {
    $('ed-transform-preview').replaceChildren(); conversion = null; $('ed-apply-transform').disabled = true;
    const operation = $('ed-transform-operation').value, first = $('ed-transform-first').value, second = $('ed-transform-second').value;
    $('ed-transform-first-label').hidden = !['pad', 'affix', 'replace'].includes(operation);
    $('ed-transform-second-label').hidden = !['affix', 'replace'].includes(operation);
    $('ed-transform-first-label').querySelector('span').textContent = operation === 'pad' ? '目标位数' : operation === 'replace' ? '查找' : '前缀';
    $('ed-transform-second-label').querySelector('span').textContent = operation === 'replace' ? '替换为' : '后缀';
    const data = getData();
    const column = data ? data.columns.indexOf($('ed-transform-column').value) : -1; if (column < 0) return;
    if ((operation === 'pad' || operation === 'replace') && !first) return;
    try {
      const changes = []; let failed = 0;
      for (const item of getRows()) {
        const before = String(item.values[column] ?? ''), result = transformValue(before, operation, first, second);
        if (result.warning) failed++;
        if (result.value !== before) changes.push({ index: item.sourceIndex, before, after: result.value });
      }
      conversion = { generation: getGeneration(), column, changes }; $('ed-apply-transform').disabled = !changes.length;
      $('ed-transform-preview').innerHTML = `<p class="sub">将修改 ${changes.length} 项${failed ? `，${failed} 项无法识别将保留原文` : ''}</p>${changes.length ? `<table class="grid"><tbody>${changes.slice(0, 5).map((item) => `<tr><td>${esc(item.before)}</td><td>→ ${esc(item.after)}</td></tr>`).join('')}</tbody></table>` : ''}`;
    } catch (error) { $('ed-transform-preview').innerHTML = `<p class="form-message">${esc(error.message)}</p>`; }
  }

  for (const id of ['ed-transform-column', 'ed-transform-operation', 'ed-transform-first', 'ed-transform-second']) {
    $(id).addEventListener('input', () => { clearTimeout(transformTimer); transformTimer = setTimeout(preview, 200); });
  }
  $('ed-apply-transform').onclick = (e) => run(e.currentTarget, async () => {
    if (!conversion || conversion.generation !== getGeneration()) { preview(); throw new Error('数据已变更，请再次点击应用'); }
    onApply(conversion);
    preview();
  });

  return { clear, preview };
}
