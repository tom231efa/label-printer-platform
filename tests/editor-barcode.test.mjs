import test from 'node:test';
import assert from 'node:assert/strict';
import { createObject, newDocument, validateDocument } from '../web/editor-model.js';
import {
  applySymbologySwitch,
  barcodeApiPayload,
  barcodeOptionsFor,
  barcodeRenderMultiplier,
  groupedBarcodeSelectHtml,
  quantizeBarcodeMetrics,
  renderBarcodePropertiesHtml,
  visibleBarcodeFields,
} from '../web/editor-barcode.js';

// Catalog fixture matching the backend GET /api/barcodes contract.
const CATALOG_FIXTURE = [
  {
    id: 'CODE_128',
    name: 'Code 128',
    group: '1d',
    group_label: '一维条码',
    two_dimensional: false,
    supports_bar_height: true,
    supports_include_text: true,
    narrow_bar_mm_range: [0.1, 25.0],
    bar_height_mm_range: [1.0, 1000.0],
    options: [],
  },
  {
    id: 'CODE_39',
    name: 'Code 39',
    group: '1d',
    group_label: '一维条码',
    two_dimensional: false,
    supports_bar_height: true,
    supports_include_text: true,
    options: [
      { key: 'check_digit', label: '校验位（Mod-43）', kind: 'boolean', default: false },
      { key: 'wide_ratio', label: '宽/窄条比', kind: 'select', default: '2.0', choices: [{ value: '2.0', label: '2.0' }, { value: '2.5', label: '2.5' }, { value: '3.0', label: '3.0' }] },
    ],
  },
  {
    id: 'CODABAR',
    name: 'NW-7（Codabar）',
    group: '1d',
    group_label: '一维条码',
    two_dimensional: false,
    supports_bar_height: true,
    supports_include_text: true,
    options: [
      { key: 'check_digit', label: '校验位（Mod-16）', kind: 'boolean', default: false },
      { key: 'wide_ratio', label: '宽/窄条比', kind: 'select', default: '2.0', choices: [{ value: '2.0', label: '2.0' }, { value: '3.0', label: '3.0' }] },
      { key: 'nw7_start_code', label: '起始码', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: 'T', label: 'T' }] },
      { key: 'nw7_stop_code', label: '终止码', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: '*', label: '*' }] },
    ],
  },
  {
    id: 'GS1_DATABAR_EXPANDED_STACKED',
    name: 'GS1 DataBar Expanded Stacked',
    group: 'databar',
    group_label: 'GS1 DataBar',
    two_dimensional: false,
    supports_bar_height: true,
    supports_include_text: true,
    options: [
      { key: 'check_digit', label: '自动校验位', kind: 'boolean', default: true },
      { key: 'prepend_ai01', label: '在数据前面加上 (01)', kind: 'boolean', default: false },
      { key: 'stacked_segments', label: '水平符号数', kind: 'select', default: '4', choices: [{ value: '2', label: '2 段' }, { value: '4', label: '4 段' }, { value: '6', label: '6 段' }] },
    ],
  },
  {
    id: 'QR_CODE',
    name: 'QR Code',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: 'L', choices: [{ value: 'L', label: 'L' }, { value: 'H', label: 'H' }] },
      { key: 'qr_version', label: '符号尺寸', kind: 'optional_number', default: null, min: 1, max: 40, step: 1 },
      { key: 'charset', label: '字符编码', kind: 'select', default: 'UTF-8', choices: [{ value: 'UTF-8', label: 'UTF-8' }, { value: 'GB2312', label: 'GB2312' }] },
    ],
  },
  {
    id: 'DATA_MATRIX',
    name: 'Data Matrix',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'dm_shape', label: '符号外形', kind: 'select', default: 'auto', choices: [{ value: 'auto', label: '自动' }, { value: 'square', label: '正方形' }, { value: 'rectangle', label: '长方形' }] },
    ],
  },
  {
    id: 'PDF_417',
    name: 'PDF417',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'pdf417_ec_level', label: '纠错级别', kind: 'select', default: '2', choices: [{ value: '2', label: '级别 2' }] },
      { key: 'pdf417_cols', label: '列数', kind: 'optional_number', default: null, min: 1, max: 30, step: 1 },
      { key: 'pdf417_rows', label: '行数', kind: 'optional_number', default: null, min: 3, max: 90, step: 1 },
      { key: 'pdf417_compact', label: '截短型（Truncated）', kind: 'boolean', default: false },
    ],
  },
  {
    id: 'MICRO_QR_CODE',
    name: 'Micro QR Code',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: 'L', label: 'L' }, { value: 'M', label: 'M' }, { value: 'Q', label: 'Q' }] },
      { key: 'qr_version', label: '符号尺寸', kind: 'optional_number', default: null, min: 1, max: 4, step: 1 },
    ],
  },
  {
    id: 'RMQR_CODE',
    name: 'rMQR Code',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: 'M', choices: [{ value: 'M', label: 'M' }, { value: 'H', label: 'H' }] },
      { key: 'rmqr_size', label: '符号尺寸', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: 'R11x43', label: 'R11x43' }] },
      { key: 'charset', label: '字符编码', kind: 'select', default: 'UTF-8', choices: [{ value: 'UTF-8', label: 'UTF-8' }, { value: 'GBK', label: 'GBK' }] },
    ],
  },
  {
    id: 'MAXICODE',
    name: 'MaxiCode',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    narrow_bar_mm_range: [0.5, 25.0],
    options: [
      { key: 'maxicode_mode', label: '模式', kind: 'select', default: '4', choices: [{ value: '2', label: '模式 2' }, { value: '3', label: '模式 3' }, { value: '4', label: '模式 4' }, { value: '5', label: '模式 5' }] },
      { key: 'maxicode_postal', label: '邮政编码', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
      { key: 'maxicode_country', label: '国家代码', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
      { key: 'maxicode_service', label: '服务类别', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
    ],
  },
  {
    id: 'MICRO_PDF_417',
    name: 'MicroPDF417',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'pdf417_cols', label: '列数', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: '1', label: '1' }, { value: '2', label: '2' }] },
      { key: 'pdf417_rows', label: '行数', kind: 'optional_number', default: null, min: 4, max: 44, step: 1 },
    ],
  },
  {
    id: 'QR_CODE_MODEL_1',
    name: 'QR Code Model 1',
    group: '2d',
    group_label: '二维条码',
    two_dimensional: true,
    supports_bar_height: false,
    supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: 'L', choices: [{ value: 'L', label: 'L' }, { value: 'H', label: 'H' }] },
      { key: 'qr_version', label: '符号尺寸', kind: 'optional_number', default: null, min: 1, max: 14, step: 1 },
    ],
  },
];

test('新建条码对象保持默认属性兼容旧版本', () => {
  const doc = newDocument();
  const obj = createObject('barcode', doc, { symbology: 'CODE_128', text: 'ASSET-001' });
  assert.equal(obj.scale, 3);
  assert.equal(obj.bar_height, 60);
  assert.equal(obj.include_text, false);
  assert.equal(obj.size_mode, undefined);
  assert.deepEqual(barcodeApiPayload(obj, obj.text, { dpi: 360, barcodeTypes: CATALOG_FIXTURE }), {
    symbology: 'CODE_128',
    text: 'ASSET-001',
    scale: 3,
    height: 60,
    include_text: false,
  });
});

test('旧模板与旧草稿的条码对象无新字段时仍通过文档校验并生成原样请求', () => {
  const legacyDoc = {
    schema_version: 1,
    width_mm: 60,
    height_mm: 24,
    dpi: 360,
    type_id: 'barcode',
    objects: [
      {
        id: 'legacy-bc-1',
        type: 'barcode',
        x_mm: 2,
        y_mm: 2,
        width_mm: 40,
        height_mm: 18,
        rotation: 0,
        locked: false,
        hidden: false,
        symbology: 'CODE_39',
        text: 'OLD-123',
        scale: 2,
        bar_height: 50,
        include_text: false,
      },
    ],
    image_settings: {},
  };
  const validated = validateDocument(legacyDoc);
  assert.equal(validated.objects[0].scale, 2);
  assert.equal(validated.objects[0].bar_height, 50);
  assert.deepEqual(
    barcodeApiPayload(validated.objects[0], 'OLD-123', { dpi: 360, barcodeTypes: CATALOG_FIXTURE }),
    { symbology: 'CODE_39', text: 'OLD-123', scale: 2, height: 50, include_text: false },
  );
});

test('属性面板字段严格按后端 catalog 动态显示与隐藏', () => {
  const c128 = visibleBarcodeFields({ symbology: 'CODE_128', size_mode: 'px' }, CATALOG_FIXTURE);
  assert.deepEqual(c128, ['symbology', 'text', 'size_mode', 'scale', 'bar_height', 'include_text']);

  const c39 = visibleBarcodeFields({ symbology: 'CODE_39', size_mode: 'mm' }, CATALOG_FIXTURE);
  assert.deepEqual(c39, ['symbology', 'text', 'size_mode', 'narrow_bar_mm', 'bar_height_mm', 'include_text', 'check_digit', 'wide_ratio']);

  const qr = visibleBarcodeFields({ symbology: 'QR_CODE', size_mode: 'px' }, CATALOG_FIXTURE);
  assert.deepEqual(qr, ['symbology', 'text', 'size_mode', 'scale', 'qr_ec_level', 'qr_version', 'charset']);
  assert.ok(!qr.includes('bar_height') && !qr.includes('include_text') && !qr.includes('check_digit'));

  const databar = visibleBarcodeFields({ symbology: 'GS1_DATABAR_EXPANDED_STACKED', size_mode: 'mm' }, CATALOG_FIXTURE);
  assert.deepEqual(databar, [
    'symbology', 'text', 'size_mode', 'narrow_bar_mm', 'bar_height_mm', 'include_text',
    'check_digit', 'prepend_ai01', 'stacked_segments',
  ]);

  const pdf = visibleBarcodeFields({ symbology: 'PDF_417', size_mode: 'mm' }, CATALOG_FIXTURE);
  assert.ok(!pdf.includes('bar_height_mm'));
  assert.ok(pdf.includes('pdf417_cols') && pdf.includes('pdf417_rows') && pdf.includes('pdf417_compact'));
});

test('切换码制会清理不适用选项，防止把旧码制参数发往后端', () => {
  const obj = {
    symbology: 'QR_CODE',
    text: '设备01',
    scale: 3,
    bar_height: 60,
    include_text: false,
    qr_ec_level: 'H',
    qr_version: 5,
    charset: 'GB2312',
  };
  applySymbologySwitch(obj, 'CODABAR', CATALOG_FIXTURE);
  assert.equal(obj.symbology, 'CODABAR');
  assert.equal(obj.qr_ec_level, undefined);
  assert.equal(obj.qr_version, undefined);
  assert.equal(obj.charset, undefined);

  obj.nw7_start_code = 'T';
  obj.nw7_stop_code = '*';
  obj.check_digit = true;
  obj.wide_ratio = '3.0';
  obj.include_text = true;
  assert.deepEqual(barcodeApiPayload(obj, '12345', { dpi: 300, barcodeTypes: CATALOG_FIXTURE }), {
    symbology: 'CODABAR',
    text: '12345',
    scale: 3,
    height: 60,
    include_text: true,
    check_digit: true,
    wide_ratio: 3,
    nw7_start_code: 'T',
    nw7_stop_code: '*',
  });

  applySymbologySwitch(obj, 'DATA_MATRIX', CATALOG_FIXTURE);
  assert.equal(obj.include_text, false);
  assert.equal(obj.nw7_start_code, undefined);
  assert.equal(obj.wide_ratio, undefined);
  assert.equal(obj.check_digit, undefined);
});

test('按毫米模式按当前 DPI 量化并拒绝非法条码扩展字段', () => {
  const metrics = quantizeBarcodeMetrics(
    { symbology: 'CODE_128', size_mode: 'mm', narrow_bar_mm: 0.254, bar_height_mm: 10.16 },
    300,
    CATALOG_FIXTURE,
  );
  assert.equal(metrics.modulePx, 3);
  assert.equal(metrics.heightPx, 120);

  const payload = barcodeApiPayload(
    {
      symbology: 'GS1_DATABAR_EXPANDED_STACKED',
      size_mode: 'mm',
      narrow_bar_mm: 0.34,
      bar_height_mm: 12,
      include_text: true,
      prepend_ai01: true,
      stacked_segments: '6',
    },
    '900123456789083103001750',
    { dpi: 300, barcodeTypes: CATALOG_FIXTURE },
  );
  assert.deepEqual(payload, {
    symbology: 'GS1_DATABAR_EXPANDED_STACKED',
    text: '900123456789083103001750',
    dpi: 300,
    narrow_bar_mm: 0.34,
    bar_height_mm: 12,
    include_text: true,
    prepend_ai01: true,
    stacked_segments: 6,
  });

  const doc = newDocument();
  doc.objects.push(createObject('barcode', doc, { symbology: 'GS1_DATABAR_EXPANDED_STACKED', stacked_segments: 5 }));
  assert.throws(() => validateDocument(doc), /偶数/);

  const badRatio = newDocument();
  badRatio.objects.push(createObject('barcode', badRatio, { symbology: 'CODE_39', wide_ratio: 4.5 }));
  assert.throws(() => validateDocument(badRatio), /宽窄比/);

  const badMode = newDocument();
  badMode.objects.push(createObject('barcode', badMode, { symbology: 'CODE_128', size_mode: 'in' }));
  assert.throws(() => validateDocument(badMode), /条码尺寸模式无效/);
});

test('分组下拉与属性面板 HTML 仅按 catalog 渲染', () => {
  const esc = (v) => String(v ?? '');
  const html = groupedBarcodeSelectHtml(CATALOG_FIXTURE, 'QR_CODE', esc);
  assert.match(html, /optgroup label="一维条码"/);
  assert.match(html, /optgroup label="GS1 DataBar"/);
  assert.match(html, /optgroup label="二维条码"/);

  const qrPanel = renderBarcodePropertiesHtml(
    { symbology: 'QR_CODE', text: '测试', scale: 3, bar_height: 60, include_text: false },
    { barcodeTypes: CATALOG_FIXTURE, dpi: 360, esc, info: () => '', tip: () => '' },
  );
  assert.match(qrPanel, /data-ed-prop="qr_ec_level"/);
  assert.match(qrPanel, /data-ed-prop="charset"/);
  assert.doesNotMatch(qrPanel, /data-ed-prop="bar_height"/);
  assert.doesNotMatch(qrPanel, /data-ed-prop="include_text"/);
  assert.equal(barcodeOptionsFor('QR_CODE', CATALOG_FIXTURE).options.length, 3);
});

test('尺寸不足或非方形分辨率无法对齐整数像素时阻止打印（含 DataBar 与毫米模式）', () => {
  // Too narrow for a 348x119 DataBar Omnidirectional image -> multiplier 0 (blocks print).
  assert.equal(
    barcodeRenderMultiplier(300, 120, 348, 119, { sizeMode: 'px', effectiveScale: 3, feedDpi: 360, headDpi: 360 }),
    0,
  );
  // Exact fit in mm mode -> multiplier 1; 1 px short -> 0.
  assert.equal(
    barcodeRenderMultiplier(348, 119, 348, 119, { sizeMode: 'mm', effectiveScale: 3, feedDpi: 300, headDpi: 300 }),
    1,
  );
  assert.equal(
    barcodeRenderMultiplier(347, 119, 348, 119, { sizeMode: 'mm', effectiveScale: 3, feedDpi: 300, headDpi: 300 }),
    0,
  );
  // Non-square DPI (180/360 = 0.5) with odd scale 3 -> unit 1.5 requires even multiplier (2 fits, 1 blocked).
  assert.equal(
    barcodeRenderMultiplier(400, 200, 300, 100, { sizeMode: 'px', effectiveScale: 3, feedDpi: 180, headDpi: 360 }),
    0,
  );
  assert.equal(
    barcodeRenderMultiplier(700, 220, 300, 100, { sizeMode: 'px', effectiveScale: 3, feedDpi: 180, headDpi: 360 }),
    2,
  );
});

test('新增五种二维码制按目录动态展示选项并校验参数边界', () => {
  const esc = (v) => String(v ?? '');
  // MaxiCode Mode 4 hides postal/country/service and omits stale carrier fields from API payload.
  const maxi4 = {
    symbology: 'MAXICODE',
    text: 'HELLO',
    scale: 3,
    maxicode_mode: '4',
    maxicode_postal: '99999',
  };
  assert.deepEqual(
    visibleBarcodeFields(maxi4, CATALOG_FIXTURE),
    ['symbology', 'text', 'size_mode', 'scale', 'maxicode_mode'],
  );
  assert.deepEqual(
    barcodeApiPayload(maxi4, 'HELLO', { dpi: 300, barcodeTypes: CATALOG_FIXTURE }),
    { symbology: 'MAXICODE', text: 'HELLO', scale: 3, include_text: false, maxicode_mode: 4 },
  );

  // MaxiCode Mode 2 reveals carrier fields and includes them in API payload and rendered HTML.
  const maxi2 = {
    symbology: 'MAXICODE',
    text: 'MSG',
    scale: 3,
    maxicode_mode: '2',
    maxicode_postal: '99999',
    maxicode_country: '840',
    maxicode_service: '001',
  };
  assert.ok(visibleBarcodeFields(maxi2, CATALOG_FIXTURE).includes('maxicode_postal'));
  assert.deepEqual(
    barcodeApiPayload(maxi2, 'MSG', { dpi: 300, barcodeTypes: CATALOG_FIXTURE }),
    {
      symbology: 'MAXICODE',
      text: 'MSG',
      scale: 3,
      include_text: false,
      maxicode_mode: 2,
      maxicode_postal: '99999',
      maxicode_country: '840',
      maxicode_service: '001',
    },
  );
  const maxiHtml = renderBarcodePropertiesHtml(maxi2, {
    barcodeTypes: CATALOG_FIXTURE,
    dpi: 300,
    esc,
    info: () => '',
    tip: () => '',
  });
  assert.match(maxiHtml, /data-ed-prop="maxicode_postal"/);

  // Switching from MaxiCode to rMQR strips MaxiCode fields.
  applySymbologySwitch(maxi2, 'RMQR_CODE', CATALOG_FIXTURE);
  assert.equal(maxi2.maxicode_mode, undefined);
  assert.equal(maxi2.maxicode_postal, undefined);

  // Switching across QR/PDF variants drops out-of-range shared options and clamps MaxiCode mm width.
  const qrToMicro = { symbology: 'QR_CODE', text: '123', qr_ec_level: 'H', qr_version: 20 };
  applySymbologySwitch(qrToMicro, 'MICRO_QR_CODE', CATALOG_FIXTURE);
  assert.equal(qrToMicro.qr_ec_level, undefined);
  assert.equal(qrToMicro.qr_version, undefined);

  const qrToRmqr = { symbology: 'QR_CODE', text: '123', qr_ec_level: 'L' };
  applySymbologySwitch(qrToRmqr, 'RMQR_CODE', CATALOG_FIXTURE);
  assert.equal(qrToRmqr.qr_ec_level, undefined);

  const pdfToMicro = { symbology: 'PDF_417', text: '123', pdf417_cols: 10, pdf417_rows: 60 };
  applySymbologySwitch(pdfToMicro, 'MICRO_PDF_417', CATALOG_FIXTURE);
  assert.equal(pdfToMicro.pdf417_cols, undefined);
  assert.equal(pdfToMicro.pdf417_rows, undefined);

  const qrMmToMaxi = { symbology: 'QR_CODE', text: '123', size_mode: 'mm', narrow_bar_mm: 0.25 };
  applySymbologySwitch(qrMmToMaxi, 'MAXICODE', CATALOG_FIXTURE);
  assert.equal(qrMmToMaxi.narrow_bar_mm, 0.5);

  // Document validation enforces symbology-specific limits.
  for (const props of [
    { symbology: 'MICRO_QR_CODE', qr_version: 5 },
    { symbology: 'MICRO_QR_CODE', qr_ec_level: 'H' },
    { symbology: 'MICRO_QR_CODE', qr_version: 1, qr_ec_level: 'L' },
    { symbology: 'MICRO_QR_CODE', qr_version: 2, qr_ec_level: 'Q' },
    { symbology: 'RMQR_CODE', qr_ec_level: 'L' },
    { symbology: 'RMQR_CODE', rmqr_size: 'BAD' },
    { symbology: 'RMQR_CODE', rmqr_size: 'R7x27' },
    { symbology: 'RMQR_CODE', rmqr_size: 'R17x27' },
    { symbology: 'QR_CODE_MODEL_1', qr_version: 15 },
    { symbology: 'MICRO_PDF_417', pdf417_cols: 5 },
    { symbology: 'MAXICODE', maxicode_mode: 6 },
    { symbology: 'MAXICODE', size_mode: 'mm', narrow_bar_mm: 0.3 },
  ]) {
    const doc = newDocument();
    doc.objects.push(createObject('barcode', doc, props));
    assert.throws(() => validateDocument(doc), `expected error for ${JSON.stringify(props)}`);
  }
});
