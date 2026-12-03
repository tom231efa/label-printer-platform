// Official cable/low-voltage presets, Equipment Management template specs, and layout dialog form helpers.
// All preset dimensions come from official Brother/Epson cable tables; all equipment templates are original.
import { esc } from './editor-model.js';
import { info, switchRow } from './ui.js';

const PT_TENTH_TO_MM = 25.4 / 720; // 0.1 pt in mm, matching official cable geometry tables
const round2 = (v) => Math.round(v * 100) / 100;

/** Official Epson Repeat Text Print bounds (minimum 22 mm; platform ceiling 1000 mm). */
export const RIBBON_DEFAULTS = Object.freeze({
  minLengthMm: 22,
  maxLengthMm: 1000,
  defaultLengthMm: 150,
  minIntervalMm: 0,
  maxIntervalMm: 500,
  defaultIntervalMm: 15,
});

/** Six original structured Equipment Management templates aligned to official tape width tiers. */
export const EQUIPMENT_TEMPLATES = Object.freeze([
  { id: 'em_01', name: '标准五栏设备卡', widths: [24, 36], widthMm: 65, heightMm: 24, defaultBarcode: false, barcodeKind: '2d', fields: ['资产类别', '设备名称', '管理编号', '购置日期', '使用部门'] },
  { id: 'em_02', name: '紧凑双行资产标', widths: [12, 18], widthMm: 54, heightMm: 18, defaultBarcode: true, barcodeKind: '2d', fields: ['设备名称', '管理编号'] },
  { id: 'em_03', name: '三栏带条码资产标', widths: [18, 24], widthMm: 66, heightMm: 24, defaultBarcode: true, barcodeKind: '1d', fields: ['设备名称', '管理编号', '使用部门'] },
  { id: 'em_04', name: '极简编号条码标', widths: [12, 18], widthMm: 52, heightMm: 18, defaultBarcode: true, barcodeKind: '1d', fields: ['管理编号'] },
  { id: 'em_05', name: '四栏二维码巡检标', widths: [18, 24], widthMm: 68, heightMm: 24, defaultBarcode: true, barcodeKind: '2d', fields: ['设备名称', '规格型号', '管理编号', '责任人'] },
  { id: 'em_06', name: '完整资产档案卡', widths: [24, 36], widthMm: 78, heightMm: 36, defaultBarcode: true, barcodeKind: '2d', fields: ['设备名称', '管理编号', '使用部门', '存放位置', '购置日期'] },
]);

const awg = (id, label, rawCirc) => ({
  id, label, vendor: 'brother',
  diameterMm: round2(rawCirc / Math.PI * PT_TENTH_TO_MM),
  circumferenceMm: round2(rawCirc * PT_TENTH_TO_MM),
  overlapMm: 1,
});

/** Brother official AWG circumference presets (converted from 0.1 pt to mm; overlap constant 1.0 mm). */
export const BROTHER_AWG_PRESETS = Object.freeze([
  awg('brother_awg_4_0', 'AWG 4/0（Ø16.3 mm）', 1451),
  awg('brother_awg_3_0', 'AWG 3/0（Ø14.7 mm）', 1309),
  awg('brother_awg_2_0', 'AWG 2/0（Ø13.5 mm）', 1202),
  awg('brother_awg_1_0', 'AWG 1/0（Ø12.2 mm）', 1086),
  awg('brother_awg_1', 'AWG 1（Ø11.2 mm）', 997),
  awg('brother_awg_2', 'AWG 2（Ø9.7 mm）', 863),
  awg('brother_awg_3', 'AWG 3（Ø8.9 mm）', 792),
  awg('brother_awg_4', 'AWG 4（Ø8.1 mm）', 721),
  awg('brother_awg_6', 'AWG 6（Ø6.9 mm）', 614),
  awg('brother_awg_8', 'AWG 8（Ø6.1 mm）', 543),
  awg('brother_awg_10', 'AWG 10（Ø4.3 mm）', 382),
  awg('brother_awg_12', 'AWG 12（Ø3.8 mm）', 338),
  awg('brother_awg_14', 'AWG 14+（Ø3.3 mm）', 293),
]);

/** Brother fixed cable presets (`CAT5/6`, `CAT6A`, `COAX`). */
export const BROTHER_CABLE_PRESETS = Object.freeze([
  { id: 'cat5_6', label: 'CAT5/6（Ø6.0 mm）', vendor: 'brother', diameterMm: round2(170 * PT_TENTH_TO_MM), circumferenceMm: round2((562 - 28) * PT_TENTH_TO_MM), overlapMm: round2(28 * PT_TENTH_TO_MM) },
  { id: 'cat6a', label: 'CAT6A（Ø8.5 mm）', vendor: 'brother', diameterMm: round2(241 * PT_TENTH_TO_MM), circumferenceMm: round2((784 - 28) * PT_TENTH_TO_MM), overlapMm: round2(28 * PT_TENTH_TO_MM) },
  { id: 'coax', label: 'COAX（Ø7.0 mm）', vendor: 'brother', diameterMm: round2(198 * PT_TENTH_TO_MM), circumferenceMm: round2((651 - 28) * PT_TENTH_TO_MM), overlapMm: round2(28 * PT_TENTH_TO_MM) },
]);

const epsonWire = (id, label, diameterMm) => ({
  id, label, vendor: 'epson', diameterMm, circumferenceMm: round2(diameterMm * Math.PI), overlapMm: 3,
});

/** Epson official wire diameter presets (12 standard sizes). */
export const EPSON_WIRE_PRESETS = Object.freeze([
  epsonWire('epson_awg_14', 'AWG 14（Ø3.0 mm）', 3),
  epsonWire('epson_awg_12', 'AWG 12（Ø4.0 mm）', 4),
  epsonWire('epson_awg_10', 'AWG 10（Ø5.0 mm）', 5),
  epsonWire('epson_awg_8', 'AWG 8（Ø6.0 mm）', 6),
  epsonWire('epson_awg_6', 'AWG 6（Ø7.0 mm）', 7),
  epsonWire('epson_awg_4', 'AWG 4（Ø8.0 mm）', 8),
  epsonWire('epson_awg_3', 'AWG 3（Ø9.0 mm）', 9),
  epsonWire('epson_awg_2', 'AWG 2（Ø10.0 mm）', 10),
  epsonWire('epson_cat5', 'CAT5（Ø5.0 mm）', 5),
  epsonWire('epson_cat5e', 'CAT5e（Ø6.0 mm）', 6),
  epsonWire('epson_cat6', 'CAT6（Ø7.0 mm）', 7),
  epsonWire('epson_cat6a', 'CAT6a（Ø8.0 mm）', 8),
]);

/** All wire gauge presets in dropdown display order. */
export const WIRE_GAUGE_PRESETS = Object.freeze([
  ...BROTHER_CABLE_PRESETS,
  ...EPSON_WIRE_PRESETS,
  ...BROTHER_AWG_PRESETS,
]);

/** Official self-laminating cable presets (Brother 18/24/36 mm and Epson 24/36 mm). */
export const SELF_LAMINATING_PRESETS = Object.freeze([
  { id: 'sl_custom', label: '自定义比例', widthMm: null, heightMm: null, printableRatio: 45 },
  { id: 'sl_18', label: '18 mm（Ø3.0–4.1 mm）', widthMm: 50, heightMm: 18, printableRatio: 40 },
  { id: 'sl_24', label: '24 mm（Ø3.0–6.6 mm · CAT5e/6/6A）', widthMm: 53.9, heightMm: 24, printableRatio: 33 },
  { id: 'sl_36', label: '36 mm（Ø3.0–10.4 mm · CAT6/6A/7）', widthMm: 65, heightMm: 36, printableRatio: 33 },
]);

/** Official heat-shrink and PVC tube presets. */
export const HEAT_SHRINK_PRESETS = Object.freeze([
  { id: 'tube_custom', label: '自定义长度', kind: 'all', widthMm: 40, heightMm: null },
  { id: 'hse_5_8', label: 'HSe 2:1 · 5.8 mm（Ø1.7–3.2 mm）', kind: 'heat_shrink', widthMm: 35, heightMm: 5.8 },
  { id: 'hse_8_8', label: 'HSe 2:1 · 8.8 mm（Ø2.6–5.1 mm）', kind: 'heat_shrink', widthMm: 35, heightMm: 8.8 },
  { id: 'hse_11_7', label: 'HSe 2:1 · 11.7 mm（Ø3.6–7.0 mm）', kind: 'heat_shrink', widthMm: 40, heightMm: 11.7 },
  { id: 'hse_17_7', label: 'HSe 2:1 · 17.7 mm（Ø5.4–10.6 mm）', kind: 'heat_shrink', widthMm: 45, heightMm: 17.7 },
  { id: 'hse_23_6', label: 'HSe 2:1 · 23.6 mm（Ø7.3–14.3 mm）', kind: 'heat_shrink', widthMm: 50, heightMm: 23.6 },
  { id: 'hse3_5_2', label: 'HSe 3:1 · 5.2 mm', kind: 'heat_shrink', widthMm: 35, heightMm: 5.2 },
  { id: 'hse3_9_0', label: 'HSe 3:1 · 9.0 mm', kind: 'heat_shrink', widthMm: 40, heightMm: 9.0 },
  { id: 'hse3_11_2', label: 'HSe 3:1 · 11.2 mm', kind: 'heat_shrink', widthMm: 40, heightMm: 11.2 },
  { id: 'hse3_21_0', label: 'HSe 3:1 · 21.0 mm', kind: 'heat_shrink', widthMm: 45, heightMm: 21.0 },
  { id: 'hse3_31_0', label: 'HSe 3:1 · 31.0 mm', kind: 'heat_shrink', widthMm: 50, heightMm: 31.0 },
  { id: 'epson_hst_3', label: 'Epson 热缩管 Ø3 mm', kind: 'heat_shrink', widthMm: 35, heightMm: 5 },
  { id: 'epson_hst_5', label: 'Epson 热缩管 Ø5 mm', kind: 'heat_shrink', widthMm: 35, heightMm: 9 },
  { id: 'epson_hst_6', label: 'Epson 热缩管 Ø6 mm', kind: 'heat_shrink', widthMm: 40, heightMm: 11 },
  { id: 'epson_hst_11', label: 'Epson 热缩管 Ø10/11 mm', kind: 'heat_shrink', widthMm: 45, heightMm: 18 },
  { id: 'epson_hst_14', label: 'Epson 热缩管 Ø14 mm', kind: 'heat_shrink', widthMm: 45, heightMm: 24 },
  { id: 'epson_hst_21', label: 'Epson 热缩管 Ø21 mm', kind: 'heat_shrink', widthMm: 50, heightMm: 36 },
  { id: 'pvc_2_5', label: 'PVC 套管 Ø2.5 mm', kind: 'pvc_tube', widthMm: 35, heightMm: 6 },
  { id: 'pvc_3_2', label: 'PVC 套管 Ø3.2 mm', kind: 'pvc_tube', widthMm: 35, heightMm: 9 },
  { id: 'pvc_4_2', label: 'PVC 套管 Ø4.2 mm', kind: 'pvc_tube', widthMm: 40, heightMm: 12 },
  { id: 'pvc_5_2', label: 'PVC 套管 Ø5.2 mm', kind: 'pvc_tube', widthMm: 40, heightMm: 12 },
  { id: 'pvc_6_0', label: 'PVC 套管 Ø6.0 mm', kind: 'pvc_tube', widthMm: 45, heightMm: 18 },
]);

export const PANEL_SEPARATORS = Object.freeze([
  { id: 'frame', label: '框线' },
  { id: 'line', label: '实线' },
  { id: 'bold', label: '粗线' },
  { id: 'dash', label: '虚线' },
  { id: 'tic', label: '刻度线' },
  { id: 'none', label: '无' },
]);

export const FLAG_LAYOUTS = Object.freeze([
  { id: 'aa', label: 'AA（双面相同）' },
  { id: 'ab', label: 'AB（双面不同）' },
  { id: 'aa_invert', label: 'AA 倒置' },
  { id: 'ab_invert', label: 'AB 倒置' },
]);

export const PUNCHDOWN_BLOCK_TYPES = Object.freeze([
  { id: '4pair', label: '4 线对（6 组）', pairs: 4 },
  { id: '2pair', label: '2 线对（12 组）', pairs: 2 },
  { id: '3pair', label: '3 线对（8 组）', pairs: 3 },
  { id: '5pair', label: '5 线对（5 组）', pairs: 5 },
  { id: 'blank', label: '空白', pairs: 0 },
]);

export const PUNCHDOWN_SEQUENCES = Object.freeze([
  { id: 'horizontal', label: '水平' },
  { id: 'backbone', label: '主干' },
  { id: 'none', label: '无编号' },
]);

export const TEXT_DIRECTIONS = Object.freeze([
  { id: 'horizontal', label: '横向' },
  { id: 'vertical1', label: '垂直 1（竖排）' },
  { id: 'vertical2', label: '垂直 2（旋转 90°）' },
]);

export const findWirePreset = (id) => WIRE_GAUGE_PRESETS.find((item) => item.id === id) || null;
export const findSelfLamPreset = (id) => SELF_LAMINATING_PRESETS.find((item) => item.id === id) || null;
export const findTubePreset = (id) => HEAT_SHRINK_PRESETS.find((item) => item.id === id) || null;

const opt = (list) => list.map((item) => `<option value="${esc(item.id)}">${esc(item.label)}</option>`).join('');

/** Parameter section markup embedded inside `#ed-layout-dialog`. */
export function layoutParamsMarkup() {
  const wireOpts = `<option value="custom">自定义尺寸</option>${opt(WIRE_GAUGE_PRESETS)}`;
  const assetOpts = EQUIPMENT_TEMPLATES
    .map((t) => `<option value="${esc(t.id)}">${esc(t.name)}（${t.widths.join('/')} mm）</option>`)
    .join('');
  return `
    <div id="ed-layout-text-wrap"><label for="ed-layout-text">文字</label><input id="ed-layout-text" value="标签文字" maxlength="80"></div>
    <div data-ed-layout-id="mix_length" hidden><label for="ed-mix-lines">每行一张 ${info('每行生成一张纯文字标签，上限 50 行')}</label><textarea id="ed-mix-lines" rows="4" placeholder="每行输入一张标签文字，最多 50 行"></textarea></div>
    <div class="field-grid" data-ed-layout-id="ribbon_repeat" hidden>
      <div><label for="ed-ribbon-length">总长度 mm</label><input id="ed-ribbon-length" type="number" min="${RIBBON_DEFAULTS.minLengthMm}" max="${RIBBON_DEFAULTS.maxLengthMm}" step="1" value="${RIBBON_DEFAULTS.defaultLengthMm}"></div>
      <div><label for="ed-ribbon-interval">文字间隔 mm</label><input id="ed-ribbon-interval" type="number" min="${RIBBON_DEFAULTS.minIntervalMm}" max="${RIBBON_DEFAULTS.maxIntervalMm}" step="1" value="${RIBBON_DEFAULTS.defaultIntervalMm}"></div>
    </div>
    <div data-ed-layout-id="asset" hidden>
      <label for="ed-asset-variant">物品管理版式</label><select id="ed-asset-variant">${assetOpts}</select>
      <div class="layout-check-row">
        ${switchRow({ id: 'ed-asset-barcode', label: '包含条码 / 二维码', checked: true })}
        ${switchRow({ id: 'ed-asset-check-digit', label: '一维码校验位' })}
      </div>
    </div>
    <div data-ed-layout-kind="panel terminal" data-ed-layout-exclude="punchdown_block" hidden>
      <div class="field-grid">
        <div><label for="ed-layout-count">单元数</label><input id="ed-layout-count" type="number" min="1" max="48" value="6"></div>
        <div><label for="ed-layout-pitch">节距 mm</label><input id="ed-layout-pitch" type="number" min="2" max="100" step="0.5" value="12"></div>
        <div><label for="ed-panel-separator">分隔样式</label><select id="ed-panel-separator">${opt(PANEL_SEPARATORS)}</select></div>
        <div><label for="ed-panel-direction">文字方向</label><select id="ed-panel-direction">${opt(TEXT_DIRECTIONS)}</select></div>
      </div>
      <div class="layout-check-row">${switchRow({ id: 'ed-panel-reverse', label: '反向编号' })}</div>
      <details class="layout-params-fold"><summary>高级倍率与交替间距（选填）</summary>
        <label for="ed-panel-ratios">模块倍率 ${info('单元倍率 1–9.5，逗号分隔')}</label><input id="ed-panel-ratios" type="text" placeholder="留空均分，例如 1, 1.5, 2">
        <div class="field-grid">
          <div><label for="ed-gap1-every">间隔 1 每 N 格</label><input id="ed-gap1-every" type="number" min="0" max="48" value="0"></div>
          <div><label for="ed-gap1-mm">间隔 1 长度 mm</label><input id="ed-gap1-mm" type="number" min="0" max="100" step="0.5" value="0"></div>
          <div><label for="ed-gap2-every">间隔 2 每 N 格</label><input id="ed-gap2-every" type="number" min="0" max="48" value="0"></div>
          <div><label for="ed-gap2-mm">间隔 2 长度 mm</label><input id="ed-gap2-mm" type="number" min="0" max="100" step="0.5" value="0"></div>
        </div>
      </details>
    </div>
    <div data-ed-layout-id="punchdown_block" hidden>
      <div class="field-grid">
        <div><label for="ed-punch-block-type">线对规格</label><select id="ed-punch-block-type">${opt(PUNCHDOWN_BLOCK_TYPES)}</select></div>
        <div><label for="ed-punch-sequence">编号走向</label><select id="ed-punch-sequence">${opt(PUNCHDOWN_SEQUENCES)}</select></div>
        <div><label for="ed-punch-width">模块宽度 mm</label><input id="ed-punch-width" type="number" min="20" max="1000" step="1" value="100"></div>
        <div><label for="ed-punch-start">上排起始号</label><input id="ed-punch-start" type="number" min="1" max="999" value="1"></div>
        <div><label for="ed-punch-start2">下排起始号</label><input id="ed-punch-start2" type="number" min="1" max="999" placeholder="自动接续"></div>
      </div>
    </div>
    <div data-ed-layout-kind="wrap" hidden>
      <div class="field-grid">
        <div><label for="ed-wrap-preset">线规预设</label><select id="ed-wrap-preset">${wireOpts}</select></div>
        <div><label for="ed-wrap-mode">计算方式</label><select id="ed-wrap-mode"><option value="diameter">线缆直径</option><option value="circumference">线缆周长</option></select></div>
        <div><label for="ed-wrap-diameter">直径 mm</label><input id="ed-wrap-diameter" type="number" min="0.5" max="300" step="0.1" value="8"></div>
        <div><label for="ed-wrap-circumference">周长 mm</label><input id="ed-wrap-circumference" type="number" min="1" max="990" step="0.1" value="25.13"></div>
        <div><label for="ed-wrap-overlap">搭接 mm</label><input id="ed-wrap-overlap" type="number" min="0" max="100" step="0.5" value="3"></div>
        <div><label for="ed-wrap-orientation">文字方向</label><select id="ed-wrap-orientation"><option value="horizontal">横向</option><option value="vertical">纵向</option></select></div>
        <div><label for="ed-wrap-repeat-count">重复行数</label><input id="ed-wrap-repeat-count" type="number" min="1" max="8" value="3"></div>
      </div>
      <div class="layout-check-row">${switchRow({ id: 'ed-wrap-repeat', label: '重复排布文字', checked: true })}</div>
    </div>
    <div data-ed-layout-kind="flag" hidden>
      <div class="field-grid">
        <div><label for="ed-flag-preset">线规预设</label><select id="ed-flag-preset">${wireOpts}</select></div>
        <div><label for="ed-flag-layout">旗帜排布</label><select id="ed-flag-layout">${opt(FLAG_LAYOUTS)}</select></div>
        <div><label for="ed-flag-length">单边旗帜 mm</label><input id="ed-flag-length" type="number" min="5" max="400" value="25"></div>
        <div><label for="ed-flag-wrap">中间绕线 mm</label><input id="ed-flag-wrap" type="number" min="0" max="200" step="0.5" value="20"></div>
        <div><label for="ed-flag-separator">分隔线</label><select id="ed-flag-separator"><option value="none">无</option><option value="line">实线</option><option value="dash">虚线</option><option value="tic">刻度线</option></select></div>
        <div id="ed-flag-text-b-wrap" hidden><label for="ed-flag-text-b">右旗帜文字</label><input id="ed-flag-text-b" type="text" maxlength="80" placeholder="B 面文字"></div>
      </div>
    </div>
    <div data-ed-layout-kind="self_laminating" hidden>
      <div class="field-grid">
        <div><label for="ed-lam-preset">自覆膜规格</label><select id="ed-lam-preset">${opt(SELF_LAMINATING_PRESETS)}</select></div>
        <div><label for="ed-lam-ratio">可打印比例 %</label><input id="ed-lam-ratio" type="number" min="10" max="90" value="45"></div>
        <div><label for="ed-lam-length">标签长度 mm</label><input id="ed-lam-length" type="number" min="10" max="1000" step="0.5" value="53.9"></div>
      </div>
      <div class="layout-check-row">${switchRow({ id: 'ed-lam-repeat', label: '双行重复' })}</div>
    </div>
    <div data-ed-layout-kind="heat_shrink" hidden>
      <div class="field-grid">
        <div><label for="ed-tube-preset">套管规格</label><select id="ed-tube-preset">${opt(HEAT_SHRINK_PRESETS)}</select></div>
        <div><label for="ed-tube-length">套管长度 mm</label><input id="ed-tube-length" type="number" min="10" max="1000" step="1" value="40"></div>
      </div>
      <div class="layout-check-row">${switchRow({ id: 'ed-tube-auto', label: '按内容自动定长' })}</div>
    </div>`;
}

/** Auto-fills dependent inputs when a preset dropdown inside `#ed-layout-dialog` changes. */
export function syncLayoutPresetControl(dialog, target) {
  const byId = (id) => dialog.querySelector(`#${id}`);
  const id = target?.id;
  if (id === 'ed-wrap-preset') {
    const preset = findWirePreset(target.value);
    if (preset) {
      if (byId('ed-wrap-diameter')) byId('ed-wrap-diameter').value = preset.diameterMm;
      if (byId('ed-wrap-circumference')) byId('ed-wrap-circumference').value = preset.circumferenceMm;
      if (byId('ed-wrap-overlap')) byId('ed-wrap-overlap').value = preset.overlapMm;
    }
  } else if (id === 'ed-flag-preset') {
    const preset = findWirePreset(target.value);
    if (preset && byId('ed-flag-wrap')) {
      const extra = preset.vendor === 'brother' ? 4 : 0;
      byId('ed-flag-wrap').value = round2(preset.diameterMm * Math.PI + extra);
    }
  } else if (id === 'ed-flag-layout') {
    const wrap = byId('ed-flag-text-b-wrap');
    if (wrap) wrap.hidden = !(target.value === 'ab' || target.value === 'ab_invert');
  } else if (id === 'ed-lam-preset') {
    const preset = findSelfLamPreset(target.value);
    if (preset) {
      if (byId('ed-lam-ratio')) byId('ed-lam-ratio').value = preset.printableRatio;
      if (preset.widthMm && byId('ed-lam-length')) byId('ed-lam-length').value = preset.widthMm;
    }
  } else if (id === 'ed-tube-preset') {
    const preset = findTubePreset(target.value);
    if (preset && byId('ed-tube-length')) byId('ed-tube-length').value = preset.widthMm;
  } else if (id === 'ed-asset-variant') {
    const tpl = EQUIPMENT_TEMPLATES.find((t) => t.id === target.value);
    if (tpl && byId('ed-asset-barcode')) byId('ed-asset-barcode').checked = tpl.defaultBarcode;
  }
}

/** Reads the active layout dialog parameter inputs into an options object for `applyLabelStyle`. */
export function readLayoutDialogParams(dialog, selectedId) {
  const byId = (id) => dialog.querySelector(`#${id}`);
  const val = (id, fallback) => { const el = byId(id); return el ? el.value : fallback; };
  const num = (id, fallback) => { const el = byId(id); return el && el.value !== '' ? Number(el.value) : fallback; };
  const checked = (id, fallback = false) => { const el = byId(id); return el ? Boolean(el.checked) : fallback; };
  const isFlag = selectedId === 'cable_flag' || selectedId === 'diecut_flag';
  return {
    text: val('ed-layout-text', '标签文字') || '标签文字',
    mixLines: val('ed-mix-lines', ''),
    count: num('ed-layout-count', 6),
    pitch: num('ed-layout-pitch', 12),
    separator: val('ed-panel-separator', 'frame'),
    textDirection: val('ed-panel-direction', 'horizontal'),
    reverse: checked('ed-panel-reverse', false),
    ratios: val('ed-panel-ratios', ''),
    gap1Every: num('ed-gap1-every', 0),
    gap1Mm: num('ed-gap1-mm', 0),
    gap2Every: num('ed-gap2-every', 0),
    gap2Mm: num('ed-gap2-mm', 0),
    blockType: val('ed-punch-block-type', '4pair'),
    sequenceType: val('ed-punch-sequence', 'horizontal'),
    moduleWidth: num('ed-punch-width', 100),
    startValue: num('ed-punch-start', 1),
    startValue2: num('ed-punch-start2', null),
    wirePreset: isFlag ? val('ed-flag-preset', 'custom') : val('ed-wrap-preset', 'custom'),
    wrapMode: val('ed-wrap-mode', 'diameter'),
    diameter: num('ed-wrap-diameter', 8),
    circumference: num('ed-wrap-circumference', 25.13),
    overlap: num('ed-wrap-overlap', 3),
    wrapRepeat: selectedId === 'self_laminating' ? checked('ed-lam-repeat', false) : checked('ed-wrap-repeat', true),
    repeatCount: num('ed-wrap-repeat-count', 3),
    wrapOrientation: val('ed-wrap-orientation', 'horizontal'),
    flagLayout: val('ed-flag-layout', 'aa'),
    flagLength: num('ed-flag-length', 25),
    flagWrap: num('ed-flag-wrap', 20),
    flagSeparator: val('ed-flag-separator', 'none'),
    textB: val('ed-flag-text-b', ''),
    selfLamPreset: val('ed-lam-preset', 'sl_custom'),
    printableRatio: num('ed-lam-ratio', 45),
    slLengthMm: num('ed-lam-length', 53.9),
    tubePreset: val('ed-tube-preset', 'tube_custom'),
    tubeLength: num('ed-tube-length', 40),
    tubeAutoLength: checked('ed-tube-auto', false),
    ribbonLength: num('ed-ribbon-length', RIBBON_DEFAULTS.defaultLengthMm),
    ribbonInterval: num('ed-ribbon-interval', RIBBON_DEFAULTS.defaultIntervalMm),
    assetVariant: val('ed-asset-variant', 'em_01'),
    assetIncludeBarcode: checked('ed-asset-barcode', true),
    assetCheckDigit: checked('ed-asset-check-digit', false),
  };
}
