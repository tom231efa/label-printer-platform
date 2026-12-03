// Dialogs for dataset creation, column rename, and batch sequence fill used by #data.
import { esc } from './editor-model.js';
import {
  DATASET_LIMITS, nextDefaultColumnName, validateColumnName,
} from './editor-data-ops.js';
import { expandSequence, sequenceDefaults } from './editor-sequence.js';
import { command, info, setFormError } from './ui.js';

const $ = (id) => document.getElementById(id);

export function mountDataDialogs({
  getData,
  getSequence,
  getSequenceField,
  onCreateEmpty,
  onRenameColumn,
  onSerializeFill,
}) {
  // 1. New empty dataset dialog
  const newDialog = document.createElement('dialog');
  newDialog.id = 'ed-new-dataset-dialog';
  newDialog.className = 'form-dialog';
  newDialog.innerHTML = `
    <div class="dialog-head"><h2>新建数据集 ${info('创建空白数据表')}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
    <label for="ed-new-ds-name">名称</label>
    <input id="ed-new-ds-name" maxlength="100" value="未命名数据集">
    <div class="field-grid">
      <div><label for="ed-new-ds-cols">列数</label><input id="ed-new-ds-cols" type="number" min="1" max="${DATASET_LIMITS.MAX_COLS}" value="3"></div>
      <div><label for="ed-new-ds-rows">行数</label><input id="ed-new-ds-rows" type="number" min="0" max="${DATASET_LIMITS.MAX_ROWS}" value="5"></div>
    </div>
    <label for="ed-new-ds-headers">列名（可选，逗号分隔）</label>
    <input id="ed-new-ds-headers" placeholder="留空自动命名为 列1, 列2…" maxlength="1000">
    <div id="ed-new-ds-error" class="form-message" role="alert"></div>
    <div class="form-actions"><button type="button" data-close-dialog>取消</button><button id="ed-new-ds-ok" type="button" class="primary">创建</button></div>`;

  // 2. Rename column dialog
  const renameDialog = document.createElement('dialog');
  renameDialog.id = 'ed-rename-col-dialog';
  renameDialog.className = 'form-dialog';
  renameDialog.innerHTML = `
    <div class="dialog-head"><h2>重命名列 ${info('同步更新已绑定的对象')}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
    <p id="ed-rename-col-from" class="sub"></p>
    <label for="ed-rename-col-input">新列名</label>
    <input id="ed-rename-col-input" maxlength="200">
    <div id="ed-rename-col-error" class="form-message" role="alert"></div>
    <div class="form-actions"><button type="button" data-close-dialog>取消</button><button id="ed-rename-col-ok" type="button" class="primary">确定</button></div>`;

  // 3. Batch serialize fill dialog
  const fillDialog = document.createElement('dialog');
  fillDialog.id = 'ed-seq-fill-dialog';
  fillDialog.className = 'wide-dialog';
  fillDialog.innerHTML = `
    <div class="dialog-head"><h2>序列填列 ${info('按序号规则填充数据列')}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
    <div class="field-grid">
      <div><label for="ed-fill-col">目标列</label><select id="ed-fill-col"></select></div>
      <div id="ed-fill-newcol-wrap" hidden><label for="ed-fill-newcol">新列名</label><input id="ed-fill-newcol" maxlength="200"></div>
      <div><label for="ed-fill-mode">写入位置</label><select id="ed-fill-mode"><option value="overwrite">从指定行覆盖</option><option value="append">追加到末尾</option></select></div>
      <div id="ed-fill-start-row-wrap"><label for="ed-fill-start-row">起始行</label><input id="ed-fill-start-row" type="number" min="1" max="${DATASET_LIMITS.MAX_ROWS}" value="1"></div>
      <div><label for="ed-fill-count">填充行数</label><input id="ed-fill-count" type="number" min="1" max="${DATASET_LIMITS.MAX_FILL_ROWS}" value="10"></div>
      <div><label for="ed-fill-source">规则来源</label><select id="ed-fill-source"><option value="quick">快捷规则</option><option value="current">当前流水号配置</option></select></div>
    </div>
    <div id="ed-fill-quick" class="field-grid">
      <div><label for="ed-fill-seq-mode">方式</label><select id="ed-fill-seq-mode"><option value="numeric">数字</option><option value="octal">八进制</option><option value="hex">十六进制</option><option value="alphabetic">字母</option></select></div>
      <div id="ed-fill-start-num-wrap"><label for="ed-fill-start-num">起始</label><input id="ed-fill-start-num" type="number" min="-999999999" max="999999999" value="1"></div>
      <div id="ed-fill-start-text-wrap" hidden><label for="ed-fill-start-text">起始</label><input id="ed-fill-start-text" maxlength="32" value="1" spellcheck="false"></div>
      <div><label for="ed-fill-step">步长</label><input id="ed-fill-step" type="number" min="-999999" max="999999" value="1"></div>
      <div id="ed-fill-digits-wrap"><label for="ed-fill-digits">位数</label><input id="ed-fill-digits" type="number" min="0" max="16" value="3"></div>
      <div><label for="ed-fill-repeat">重复</label><input id="ed-fill-repeat" type="number" min="1" max="10000" value="1"></div>
      <div><label for="ed-fill-limit">上限/下限</label><input id="ed-fill-limit" maxlength="32" placeholder="不限" spellcheck="false"></div>
      <div><label for="ed-fill-prefix">前缀</label><input id="ed-fill-prefix" maxlength="50"></div>
      <div><label for="ed-fill-suffix">后缀</label><input id="ed-fill-suffix" maxlength="50"></div>
    </div>
    <p id="ed-fill-preview" class="sub"></p>
    <div id="ed-fill-error" class="form-message" role="alert"></div>
    <div class="form-actions"><button type="button" data-close-dialog>取消</button><button id="ed-fill-ok" type="button" class="primary">填入</button></div>`;

  document.body.append(newDialog, renameDialog, fillDialog);
  for (const dlg of [newDialog, renameDialog, fillDialog]) {
    dlg.addEventListener('click', (event) => {
      if (event.target.closest('[data-close-dialog]')) dlg.close();
    });
  }

  let renameIndex = -1;

  function openNewDataset() {
    $('ed-new-ds-name').value = '未命名数据集';
    $('ed-new-ds-cols').value = 3;
    $('ed-new-ds-rows').value = 5;
    $('ed-new-ds-headers').value = '';
    setFormError($('ed-new-ds-error'), '');
    newDialog.showModal();
  }

  $('ed-new-ds-ok').onclick = () => {
    setFormError($('ed-new-ds-error'), '');
    try {
      const name = $('ed-new-ds-name').value.trim() || '未命名数据集';
      const rawHeaders = $('ed-new-ds-headers').value.trim();
      const columns = rawHeaders
        ? rawHeaders.split(/[,，]/).map((s) => s.trim()).filter((s) => s.length > 0)
        : null;
      const columnCount = Number($('ed-new-ds-cols').value);
      const rowCount = Number($('ed-new-ds-rows').value);
      onCreateEmpty({ name, columns, columnCount, rowCount });
      newDialog.close();
    } catch (error) {
      setFormError($('ed-new-ds-error'), error);
    }
  };

  function openRenameColumn(colIndex) {
    const data = getData();
    if (!data || colIndex < 0 || colIndex >= data.columns.length) return;
    renameIndex = colIndex;
    const oldName = data.columns[colIndex];
    $('ed-rename-col-from').textContent = `当前列名：${oldName}`;
    $('ed-rename-col-input').value = oldName;
    setFormError($('ed-rename-col-error'), '');
    renameDialog.showModal();
    $('ed-rename-col-input').select();
  }

  function submitRename() {
    setFormError($('ed-rename-col-error'), '');
    try {
      onRenameColumn(renameIndex, $('ed-rename-col-input').value);
      renameDialog.close();
    } catch (error) {
      setFormError($('ed-rename-col-error'), error);
    }
  }
  $('ed-rename-col-ok').onclick = submitRename;
  $('ed-rename-col-input').addEventListener('keydown', (event) => {
    if (event.key === 'Enter') { event.preventDefault(); submitRename(); }
  });

  function readFillSequence() {
    if ($('ed-fill-source').value === 'current') {
      return { ...sequenceDefaults(), ...(getSequence() || {}), continue_offset: 0 };
    }
    const mode = $('ed-fill-seq-mode').value;
    const radix = mode === 'octal' ? 8 : mode === 'hex' ? 16 : 10;
    const startText = $('ed-fill-start-text').value;
    return {
      ...sequenceDefaults(),
      mode,
      radix,
      start: Number($('ed-fill-start-num').value),
      start_text: startText,
      alpha_start: startText,
      step: Number($('ed-fill-step').value),
      digits: Number($('ed-fill-digits').value),
      zero_fill: Number($('ed-fill-digits').value) > 0,
      repeat: Number($('ed-fill-repeat').value),
      limit: $('ed-fill-limit').value.trim(),
      prefix: $('ed-fill-prefix').value,
      suffix: $('ed-fill-suffix').value,
      continue_offset: 0,
    };
  }

  function syncFillUi() {
    const isNewCol = $('ed-fill-col').value === '__new__';
    $('ed-fill-newcol-wrap').hidden = !isNewCol;
    const isAppend = $('ed-fill-mode').value === 'append';
    $('ed-fill-start-row-wrap').hidden = isAppend;
    const useQuick = $('ed-fill-source').value === 'quick';
    $('ed-fill-quick').hidden = !useQuick;
    const seqMode = $('ed-fill-seq-mode').value;
    $('ed-fill-start-num-wrap').hidden = seqMode !== 'numeric';
    $('ed-fill-start-text-wrap').hidden = seqMode === 'numeric';
    $('ed-fill-digits-wrap').hidden = seqMode === 'alphabetic';

    setFormError($('ed-fill-error'), '');
    try {
      const count = Number($('ed-fill-count').value);
      const seq = readFillSequence();
      const values = expandSequence(seq, count, 0);
      const shown = values.length <= 4
        ? values
        : [...values.slice(0, 3), '…', values.at(-1)];
      $('ed-fill-preview').innerHTML = `预览（共 ${values.length} 行）：${shown.map((v) => v === '…' ? '…' : `<code>${esc(v.replace(/\n/g, '↵'))}</code>`).join(' ')}`;
    } catch (error) {
      $('ed-fill-preview').textContent = '';
      setFormError($('ed-fill-error'), error);
    }
  }

  function openSerializeFill({ colIndex = null, useCurrentRule = false } = {}) {
    const data = getData();
    const columns = data?.columns || [];
    const options = columns.map((name, i) => `<option value="${i}">${esc(name)}</option>`);
    options.push('<option value="__new__">+ 新建列</option>');
    $('ed-fill-col').innerHTML = options.join('');
    if (columns.length && Number.isInteger(colIndex) && colIndex >= 0 && colIndex < columns.length) {
      $('ed-fill-col').value = String(colIndex);
    } else if (columns.length) {
      $('ed-fill-col').value = '0';
    } else {
      $('ed-fill-col').value = '__new__';
    }
    $('ed-fill-newcol').value = nextDefaultColumnName(columns, data?.joint_fields || [], getSequenceField?.());
    $('ed-fill-mode').value = 'overwrite';
    $('ed-fill-start-row').value = 1;
    const defaultCount = data?.rows?.length ? Math.min(DATASET_LIMITS.MAX_FILL_ROWS, data.rows.length) : 10;
    $('ed-fill-count').value = defaultCount;
    const curSeq = { ...sequenceDefaults(), ...(getSequence() || {}) };
    const preferCurrent = useCurrentRule || ['substring', 'segments'].includes(curSeq.mode) || Boolean(curSeq.format);
    $('ed-fill-source').value = preferCurrent ? 'current' : 'quick';
    $('ed-fill-seq-mode').value = ['numeric', 'octal', 'hex', 'alphabetic'].includes(curSeq.mode) ? curSeq.mode : 'numeric';
    $('ed-fill-start-num').value = curSeq.start ?? 1;
    $('ed-fill-start-text').value = curSeq.mode === 'alphabetic' ? (curSeq.alpha_start || 'A') : (curSeq.start_text || '1');
    $('ed-fill-step').value = curSeq.step ?? 1;
    $('ed-fill-digits').value = curSeq.digits ?? 3;
    $('ed-fill-repeat').value = curSeq.repeat ?? 1;
    $('ed-fill-limit').value = curSeq.limit || '';
    $('ed-fill-prefix').value = curSeq.prefix || '';
    $('ed-fill-suffix').value = curSeq.suffix || '';
    syncFillUi();
    fillDialog.showModal();
  }

  for (const id of [
    'ed-fill-col', 'ed-fill-mode', 'ed-fill-count', 'ed-fill-source', 'ed-fill-seq-mode',
    'ed-fill-start-num', 'ed-fill-start-text', 'ed-fill-step', 'ed-fill-digits',
    'ed-fill-repeat', 'ed-fill-limit', 'ed-fill-prefix', 'ed-fill-suffix',
  ]) {
    $(id).addEventListener('input', syncFillUi);
    $(id).addEventListener('change', syncFillUi);
  }
  $('ed-fill-seq-mode').addEventListener('change', () => {
    const mode = $('ed-fill-seq-mode').value;
    if (mode === 'alphabetic' && !/^[A-Za-z]+$/.test($('ed-fill-start-text').value.trim())) {
      $('ed-fill-start-text').value = 'A';
    } else if ((mode === 'octal' || mode === 'hex') && $('ed-fill-start-text').value.trim() === 'A') {
      $('ed-fill-start-text').value = '1';
    }
    syncFillUi();
  });

  $('ed-fill-ok').onclick = () => {
    setFormError($('ed-fill-error'), '');
    try {
      const colChoice = $('ed-fill-col').value;
      const isNew = colChoice === '__new__';
      const data = getData();
      let newColumnName = null;
      if (isNew) {
        newColumnName = validateColumnName($('ed-fill-newcol').value, {
          columns: data?.columns || [],
          jointFields: data?.joint_fields || [],
          sequenceField: getSequenceField?.(),
        });
      }
      const mode = $('ed-fill-mode').value;
      const startRow = mode === 'append' ? (data?.rows?.length || 0) : Math.max(0, Number($('ed-fill-start-row').value) - 1);
      onSerializeFill({
        sequence: readFillSequence(),
        count: Number($('ed-fill-count').value),
        columnIndex: isNew ? null : Number(colChoice),
        newColumnName,
        startRow,
        mode,
      });
      fillDialog.close();
    } catch (error) {
      setFormError($('ed-fill-error'), error);
    }
  };

  return { openNewDataset, openRenameColumn, openSerializeFill };
}
