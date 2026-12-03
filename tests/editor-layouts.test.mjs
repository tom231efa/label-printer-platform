import test from 'node:test';
import assert from 'node:assert/strict';
import {
  BROTHER_AWG_PRESETS,
  BROTHER_CABLE_PRESETS,
  EPSON_WIRE_PRESETS,
  EQUIPMENT_TEMPLATES,
  FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS,
  PANEL_SEPARATORS,
  PUNCHDOWN_BLOCK_TYPES,
  PUNCHDOWN_SEQUENCES,
  RIBBON_DEFAULTS,
  SELF_LAMINATING_PRESETS,
  TEXT_DIRECTIONS,
  WIRE_GAUGE_PRESETS,
  cableLayout,
  equipmentManagementLayout,
  objectBounds,
  ribbonRepeatLayout,
} from '../web/editor-layouts.js';
import { newDocument, validateDocument } from '../web/editor-model.js';
import { contentBox, pageLayoutWarnings, setOrientation } from '../web/editor-page.js';

const BARCODE_TYPES = [
  { id: 'CODE_128', two_dimensional: false, supports_check_digit: true, supports_include_text: true },
  { id: 'QR_CODE', two_dimensional: true, supports_check_digit: false, supports_include_text: false },
];

const TYPES = {
  general: { id: 'general', name: '通用连续标签', category: '常用', width_mm: 50, height_mm: 18, layout: 'standard', origin: 'both', official: {} },
  vertical_text: { id: 'vertical_text', name: '竖写标签', category: '常用', width_mm: 50, height_mm: 18, layout: 'standard', origin: 'epson', official: {} },
  mix_length: { id: 'mix_length', name: '组合长度', category: '常用', width_mm: 50, height_mm: 18, layout: 'standard', origin: 'epson', official: {} },
  ribbon_repeat: { id: 'ribbon_repeat', name: '重复文本', category: '常用', width_mm: 150, height_mm: 12, layout: 'ribbon', origin: 'epson', official: {} },
  asset: { id: 'asset', name: '资产标签', category: '常用', width_mm: 65, height_mm: 24, layout: 'standard', origin: 'epson', official: {} },
  address: { id: 'address', name: '地址标签', category: '常用', width_mm: 90, height_mm: 36, layout: 'standard', origin: 'platform', official: {} },
  barcode: { id: 'barcode', name: '条码标签', category: '常用', width_mm: 60, height_mm: 30, layout: 'standard', origin: 'platform', official: {} },
  die_cut: { id: 'die_cut', name: '模切 / 预切标签', category: '常用', width_mm: 50, height_mm: 30, layout: 'die_cut', origin: 'platform', official: {} },
  cable_wrap: { id: 'cable_wrap', name: '电缆包裹', category: '线缆', width_mm: 50, height_mm: 24, layout: 'wrap', origin: 'both', official: {} },
  cable_flag: { id: 'cable_flag', name: '电缆旗帜', category: '线缆', width_mm: 80, height_mm: 18, layout: 'flag', origin: 'both', official: {} },
  diecut_flag: { id: 'diecut_flag', name: '预切旗帜', category: '线缆', width_mm: 45, height_mm: 21, layout: 'flag', origin: 'brother', official: {} },
  self_laminating: { id: 'self_laminating', name: '自覆膜线缆', category: '线缆', width_mm: 53.9, height_mm: 24, layout: 'self_laminating', origin: 'both', official: {} },
  heat_shrink: { id: 'heat_shrink', name: '热缩套管', category: '线缆', width_mm: 40, height_mm: 18, layout: 'heat_shrink', origin: 'both', official: {} },
  pvc_tube: { id: 'pvc_tube', name: 'PVC 套管', category: '线缆', width_mm: 40, height_mm: 12, layout: 'heat_shrink', origin: 'brother', official: {} },
  faceplate: { id: 'faceplate', name: '面板标识', category: '电气', width_mm: 48, height_mm: 12, layout: 'panel', origin: 'both', official: {} },
  patch_panel: { id: 'patch_panel', name: '配线架', category: '电气', width_mm: 120, height_mm: 18, layout: 'panel', origin: 'both', official: {} },
  punchdown_block: { id: 'punchdown_block', name: '配线块', category: '电气', width_mm: 100, height_mm: 18, layout: 'panel', origin: 'both', official: {} },
  block_66: { id: 'block_66', name: '66 型配线块', category: '电气', width_mm: 100, height_mm: 12, layout: 'panel', origin: 'epson', official: {} },
  terminal_block: { id: 'terminal_block', name: '端子排', category: '电气', width_mm: 100, height_mm: 12, layout: 'terminal', origin: 'brother', official: {} },
  breaker_box: { id: 'breaker_box', name: '断路器面板', category: '电气', width_mm: 100, height_mm: 24, layout: 'panel', origin: 'brother', official: {} },
};

function assertInsideContentBox(doc, label) {
  assert.doesNotThrow(() => validateDocument(doc), `${label} must validate`);
  const box = contentBox(doc);
  assert.ok(doc.objects.length > 0 && doc.objects.length <= 200, `${label} object count=${doc.objects.length}`);
  for (const o of doc.objects) {
    const b = objectBounds(o);
    assert.ok(b.left >= box.x_mm - 1e-4, `${label} ${o.type} left ${b.left} < ${box.x_mm}`);
    assert.ok(b.top >= box.y_mm - 1e-4, `${label} ${o.type} top ${b.top} < ${box.y_mm}`);
    assert.ok(b.right <= box.x_mm + box.width_mm + 1e-4, `${label} ${o.type} right ${b.right} > ${box.x_mm + box.width_mm}`);
    assert.ok(b.bottom <= box.y_mm + box.height_mm + 1e-4, `${label} ${o.type} bottom ${b.bottom} > ${box.y_mm + box.height_mm}`);
  }
  const warns = pageLayoutWarnings(doc);
  assert.equal(warns.some((w) => w.includes('超出')), false, `${label} warnings: ${warns.join('; ')}`);
}

test('线缆缠绕：全部 28 个 Brother/Epson 线规预设、重复开关与横竖方向几何精确', () => {
  assert.equal(BROTHER_AWG_PRESETS.length, 13);
  assert.equal(BROTHER_CABLE_PRESETS.length, 3);
  assert.equal(EPSON_WIRE_PRESETS.length, 12);
  assert.equal(WIRE_GAUGE_PRESETS.length, 28);

  for (const preset of WIRE_GAUGE_PRESETS) {
    const doc = cableLayout(newDocument(), TYPES.cable_wrap, {
      text: 'A-01',
      wirePreset: preset.id,
      wrapRepeat: true,
      repeatCount: 3,
      wrapOrientation: 'horizontal',
    });
    const expectedWidth = Math.round((preset.circumferenceMm + preset.overlapMm) * 100) / 100;
    assert.ok(Math.abs(doc.width_mm - expectedWidth) < 0.02, `${preset.id}: ${doc.width_mm} vs ${expectedWidth}`);
    assert.equal(doc.objects.filter((o) => o.type === 'text').length, 3);
    assert.equal(doc.guide_regions.length, 1);
    assert.equal(doc.guide_regions[0].name, '搭接区');
    assertInsideContentBox(doc, `wrap/${preset.id}`);
  }

  // Repeat off -> single centered text; vertical orientation -> rotation 270.
  const single = cableLayout(newDocument(), TYPES.cable_wrap, {
    text: 'ETH-1', wirePreset: 'cat5_6', wrapRepeat: false,
  });
  assert.equal(single.objects.filter((o) => o.type === 'text').length, 1);
  assertInsideContentBox(single, 'wrap/single');

  const vert = cableLayout(newDocument(), TYPES.cable_wrap, {
    text: 'ETH-2', wirePreset: 'cat6a', wrapRepeat: true, repeatCount: 2, wrapOrientation: 'vertical',
  });
  assert.equal(vert.objects.filter((o) => o.type === 'text').length, 2);
  assert.ok(vert.objects.every((o) => o.rotation === 270));
  assertInsideContentBox(vert, 'wrap/vertical');
});

test('线缆旗帜与预切旗帜：4 种排布（AA/AB/倒置）、全部线规与分隔线几何正确', () => {
  assert.equal(FLAG_LAYOUTS.length, 4);
  for (const fl of FLAG_LAYOUTS) {
    const doc = cableLayout(newDocument(), TYPES.cable_flag, {
      text: 'SW1-P1', textB: 'SRV-01', flagLength: 22, flagWrap: 18, flagLayout: fl.id, flagSeparator: 'dash',
    });
    assert.equal(doc.width_mm, 62);
    const texts = doc.objects.filter((o) => o.type === 'text');
    assert.equal(texts.length, 2);
    assert.equal(texts[0].text, 'SW1-P1');
    assert.equal(texts[0].rotation, 0);
    const wantB = fl.id.startsWith('ab') ? 'SRV-01' : 'SW1-P1';
    const wantRot = fl.id.endsWith('invert') ? 180 : 0;
    assert.equal(texts[1].text, wantB);
    assert.equal(texts[1].rotation, wantRot);
    assert.ok(doc.objects.some((o) => o.type === 'line' && o.line_style === 'dash'));
    assert.equal(doc.guide_regions[0].name, '中间绕线区');
    assert.equal(doc.guide_regions[0].x_mm, 22);
    assert.equal(doc.guide_regions[0].width_mm, 18);
    assertInsideContentBox(doc, `flag/${fl.id}`);
  }

  for (const preset of WIRE_GAUGE_PRESETS) {
    const doc = cableLayout(newDocument(), TYPES.cable_flag, { text: 'F1', wirePreset: preset.id, flagLength: 20 });
    const extra = preset.vendor === 'brother' ? 4 : 0;
    const expectWrap = Math.round((preset.diameterMm * Math.PI + extra) * 100) / 100;
    assert.ok(Math.abs(doc.width_mm - (40 + expectWrap)) < 0.05, `flag/${preset.id} width`);
    assertInsideContentBox(doc, `flag/${preset.id}`);
  }

  // S-02: Die-cut flag (Brother FLe 21x45 mm) folds horizontally (top/bottom faces) with a 7x40 mm
  // non-printable wrap tail and locks to the FLe printable canvas geometry (44.87 x 17.92 mm at 360 dpi).
  const fleContext = {
    capabilities: {
      adapter: 'brother_raster',
      native: true,
      loaded_media: { media_type: 0x13, width_mm: 21, length_mm: 45, appearance: { kind: 'flag', width_mm: 21 } },
      fields: { margin_mm: { supported: true, adjustable: false, fixed: 70 * 25.4 / 360 } },
    },
    profile: {
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 254,
      min_length_dots: 496,
      max_length_dots: 496,
      total_max_length_dots: 636,
      margin_dots: 70,
      min_margin_dots: 70,
      max_margin_dots: 70,
      tape_width_mm: 21,
      cross_min_margin_mm: (21 - 254 * 25.4 / 360) / 2,
    },
  };
  const expectedFleW = Math.round(((496 + 2 * 70) * 25.4 / 360) * 100) / 100; // 44.87 mm
  const expectedFleH = Math.round((254 * 25.4 / 360) * 100) / 100; // 17.92 mm
  for (const fl of FLAG_LAYOUTS) {
    // Even if stale continuous flagLength/flagWrap are passed, FLe stays locked to official geometry.
    const doc = cableLayout(newDocument(), TYPES.diecut_flag, {
      text: 'ETH-A',
      textB: 'ETH-B',
      flagLayout: fl.id,
      flagSeparator: 'dash',
      flagLength: 25,
      flagWrap: 20,
      context: fleContext,
    });
    assert.ok(Math.abs(doc.width_mm - expectedFleW) < 0.05, `diecut_flag/${fl.id} width ${doc.width_mm} vs ${expectedFleW}`);
    assert.ok(Math.abs(doc.height_mm - expectedFleH) < 0.05, `diecut_flag/${fl.id} height ${doc.height_mm} vs ${expectedFleH}`);
    const texts = doc.objects.filter((o) => o.type === 'text');
    assert.equal(texts.length, 2, `diecut_flag/${fl.id} has top & bottom faces`);
    const foldY = doc.height_mm / 2;
    assert.ok(texts[0].y_mm + texts[0].height_mm <= foldY + 0.05, `diecut_flag/${fl.id} top face above horizontal fold`);
    assert.ok(texts[1].y_mm >= foldY - 0.05, `diecut_flag/${fl.id} bottom face below horizontal fold`);
    assert.equal(texts[0].text, 'ETH-A');
    assert.equal(texts[0].rotation, 0);
    const wantB = fl.id.startsWith('ab') ? 'ETH-B' : 'ETH-A';
    const wantRot = fl.id.endsWith('invert') ? 180 : 0;
    assert.equal(texts[1].text, wantB);
    assert.equal(texts[1].rotation, wantRot);
    // Horizontal fold separator line (rotation 0), not vertical.
    const sepLines = doc.objects.filter((o) => o.type === 'line');
    assert.ok(sepLines.length >= 1 && sepLines.every((l) => l.rotation === 0), `diecut_flag/${fl.id} horizontal separator`);
    // Must not emit the wrong vertical center wrap region; emits horizontal fold & 7x40 wrap tail.
    assert.equal(doc.guide_regions.some((r) => r.name === '中间绕线区'), false);
    assert.ok(doc.guide_regions.some((r) => r.name === '水平折痕'), `diecut_flag/${fl.id} horizontal fold guide`);
    const tail = doc.guide_regions.find((r) => r.name === '非打印绕线尾');
    assert.ok(tail && Math.abs(tail.width_mm - 40) < 0.05 && Math.abs(tail.height_mm - 7) < 0.05, `diecut_flag/${fl.id} 7x40mm wrap tail guide`);
    assertInsideContentBox(doc, `diecut_flag/${fl.id}`);
  }
  // Offline (no device context) also defaults to FLe printable canvas (44.87 x 17.92 mm).
  const offlineFle = cableLayout(newDocument(), TYPES.diecut_flag, { text: 'F1', flagLayout: 'aa_invert' });
  assert.ok(Math.abs(offlineFle.width_mm - expectedFleW) < 0.05);
  assert.ok(Math.abs(offlineFle.height_mm - expectedFleH) < 0.05);
  assertInsideContentBox(offlineFle, 'diecut_flag/offline');
});

test('配线架、端子排、断路器、面板与 66 型配线块：分隔样式、反序、倍率、交替间距与方向', () => {
  for (const sep of PANEL_SEPARATORS) {
    const doc = cableLayout(newDocument(), TYPES.patch_panel, {
      text: 'P', count: 6, pitch: 12, separator: sep.id,
    });
    assert.equal(doc.width_mm, 72);
    assert.equal(doc.objects.filter((o) => o.type === 'text').length, 6);
    if (sep.id === 'frame') assert.equal(doc.objects.filter((o) => o.type === 'rect').length, 6);
    else if (sep.id === 'none') assert.equal(doc.objects.filter((o) => o.type !== 'text').length, 0);
    else if (sep.id === 'tic') assert.equal(doc.objects.filter((o) => o.type === 'line').length, 10);
    else if (sep.id === 'bold') assert.ok(doc.objects.some((o) => o.type === 'line' && o.stroke_mm === 0.8));
    else if (sep.id === 'dash') assert.ok(doc.objects.some((o) => o.type === 'line' && o.line_style === 'dash'));
    else if (sep.id === 'line') assert.ok(doc.objects.some((o) => o.type === 'line' && o.line_style === 'solid'));
    assertInsideContentBox(doc, `patch_panel/sep/${sep.id}`);
  }

  // Reverse numbering + non-uniform multipliers (1.0..9.5 step 0.5, matching official software behavior).
  const ratioDoc = cableLayout(newDocument(), TYPES.breaker_box, {
    text: '回路', count: 4, pitch: 10, ratios: '1, 2, 1.5, 1', reverse: true, separator: 'line',
  });
  assert.equal(ratioDoc.width_mm, 55); // (1 + 2 + 1.5 + 1) * 10
  const texts = ratioDoc.objects.filter((o) => o.type === 'text');
  assert.deepEqual(texts.map((t) => t.text), ['回路\n04', '回路\n03', '回路\n02', '回路\n01']);
  assert.ok(texts[1].width_mm > texts[0].width_mm * 1.5);
  assertInsideContentBox(ratioDoc, 'breaker_box/ratios');

  // Alternating Gap 1 & Gap 2 (Epson Patch Panel Interval 1 / Interval 2).
  const gapDoc = cableLayout(newDocument(), TYPES.patch_panel, {
    text: 'LAN', count: 6, pitch: 10, gap1Every: 2, gap1Mm: 4, gap2Every: 2, gap2Mm: 8, separator: 'dash',
  });
  // After port 2 -> +4 mm; after port 4 -> +8 mm => 60 + 4 + 8 = 72 mm
  assert.equal(gapDoc.width_mm, 72);
  assertInsideContentBox(gapDoc, 'patch_panel/gaps');

  // Faceplate, Block-66 and Terminal Block across all 3 text directions.
  for (const id of ['faceplate', 'block_66', 'terminal_block']) {
    for (const dir of TEXT_DIRECTIONS) {
      const doc = cableLayout(newDocument(), TYPES[id], { text: '口', count: 4, pitch: 12, textDirection: dir.id });
      assert.equal(doc.width_mm, 48);
      assertInsideContentBox(doc, `${id}/${dir.id}`);
    }
  }
});

test('110 打孔配线块：5 种线对规格 × 3 种编号走向（水平/主干/无）与双排起始号', () => {
  const expectedCols = { blank: 1, '2pair': 12, '3pair': 8, '4pair': 6, '5pair': 5 };
  for (const bt of PUNCHDOWN_BLOCK_TYPES) {
    for (const seq of PUNCHDOWN_SEQUENCES) {
      const doc = cableLayout(newDocument(), TYPES.punchdown_block, {
        text: '110', moduleWidth: 120, blockType: bt.id, sequenceType: seq.id, startValue: 1,
      });
      assert.equal(doc.width_mm, 120);
      const texts = doc.objects.filter((o) => o.type === 'text');
      const cols = expectedCols[bt.id];
      if (seq.id === 'backbone' && bt.pairs > 0) {
        assert.equal(texts.length, cols * 2 * 2, `${bt.id}/backbone has start & end text per cell`);
        assert.equal(texts[0].text, '1');
        assert.equal(texts[1].text, String(bt.pairs));
      } else {
        assert.equal(texts.length, cols * 2, `${bt.id}/${seq.id}`);
        if (seq.id === 'horizontal') {
          assert.equal(texts[0].text, '1');
          assert.equal(texts[cols].text, String(cols + 1));
        }
      }
      assertInsideContentBox(doc, `punchdown/${bt.id}/${seq.id}`);
    }
  }

  // Independent lower-row startValue2 (Epson 初始值 2).
  const customRow2 = cableLayout(newDocument(), TYPES.punchdown_block, {
    moduleWidth: 100, blockType: '4pair', sequenceType: 'horizontal', startValue: 10, startValue2: 50,
  });
  const t = customRow2.objects.filter((o) => o.type === 'text');
  assert.equal(t[0].text, '10');
  assert.equal(t[6].text, '50');
  assertInsideContentBox(customRow2, 'punchdown/startValue2');
});

test('自覆膜与热缩管/PVC 套管：全部官方预设几何与可打印区', () => {
  for (const preset of SELF_LAMINATING_PRESETS) {
    const doc = cableLayout(newDocument(), TYPES.self_laminating, {
      text: 'CBL-01', selfLamPreset: preset.id, wrapRepeat: true,
    });
    assert.equal(doc.guide_regions.length, 1);
    assert.equal(doc.guide_regions[0].name, '透明覆膜区');
    assert.ok(Math.abs(doc.guide_regions[0].y_mm - doc.height_mm * preset.printableRatio / 100) < 0.01);
    assertInsideContentBox(doc, `self_lam/${preset.id}`);
  }

  for (const preset of HEAT_SHRINK_PRESETS) {
    const type = preset.kind === 'pvc_tube' ? TYPES.pvc_tube : TYPES.heat_shrink;
    const doc = cableLayout(newDocument(), type, { text: 'TUBE-01', tubePreset: preset.id });
    assert.equal(doc.width_mm, preset.widthMm);
    assert.equal(doc.objects.filter((o) => o.type === 'text').length, 1);
    assertInsideContentBox(doc, `tube/${preset.id}`);
  }

  const autoTube = cableLayout(newDocument(), TYPES.heat_shrink, { text: 'AUTO', tubeLength: 45, tubeAutoLength: true });
  assert.equal(autoTube.length_mode, 'auto');
  assertInsideContentBox(autoTube, 'tube/auto');
});

test('L09 缎带重复文本：按总长与间距自动平铺可编辑文本并校验范围', () => {
  const doc = ribbonRepeatLayout(newDocument(), TYPES.ribbon_repeat, {
    text: 'HAPPY', totalLengthMm: 180, intervalMm: 20,
  });
  assert.equal(doc.width_mm, 180);
  assert.equal(doc.type_id, 'ribbon_repeat');
  assert.ok(doc.objects.length >= 3);
  for (let i = 1; i < doc.objects.length; i += 1) {
    const prev = doc.objects[i - 1], cur = doc.objects[i];
    const gap = cur.x_mm - (prev.x_mm + prev.width_mm);
    assert.ok(Math.abs(gap - 20) < 0.01, `interval between copies is 20 mm, got ${gap}`);
  }
  assertInsideContentBox(doc, 'ribbon/default');

  // Tight interval still stays within 200-object cap and inside portrait margins.
  const dense = ribbonRepeatLayout(setOrientation(newDocument(), 'portrait'), TYPES.ribbon_repeat, {
    text: 'A', totalLengthMm: 1000, intervalMm: 0, fontSizeMm: 1.5,
  });
  assert.ok(dense.objects.length <= 200);
  assertInsideContentBox(dense, 'ribbon/dense-portrait');

  assert.throws(() => ribbonRepeatLayout(newDocument(), TYPES.ribbon_repeat, { text: '   ' }), /请输入/);
  assert.throws(() => ribbonRepeatLayout(newDocument(), TYPES.ribbon_repeat, { totalLengthMm: RIBBON_DEFAULTS.minLengthMm - 1 }), /总长度/);
  assert.throws(() => ribbonRepeatLayout(newDocument(), TYPES.ribbon_repeat, { totalLengthMm: 50, intervalMm: 60 }), /间隔/);
});

test('L10 物品管理：6 套原创版式均区分静态标题与可绑定字段，支持条码与多带宽', () => {
  assert.equal(EQUIPMENT_TEMPLATES.length, 6);
  for (const tpl of EQUIPMENT_TEMPLATES) {
    const doc = equipmentManagementLayout(newDocument(), { ...TYPES.asset, height_mm: tpl.heightMm }, {
      variant: tpl.id, includeBarcode: true, checkDigit: true, barcodeTypes: BARCODE_TYPES,
    });
    assert.equal(doc.type_id, 'asset');
    assertInsideContentBox(doc, `em/${tpl.id}`);

    const texts = doc.objects.filter((o) => o.type === 'text');
    const statics = texts.filter((o) => o.name?.startsWith('标题·'));
    const dynamics = texts.filter((o) => o.name?.startsWith('字段·'));
    assert.ok(statics.length >= 1, `${tpl.id} has static headings`);
    assert.ok(dynamics.length >= 1, `${tpl.id} has bindable dynamic fields`);
    for (const s of statics) assert.doesNotMatch(s.text, /\{\{.*\}\}/, `${tpl.id} static heading has no placeholder`);
    for (const d of dynamics) assert.match(d.text, /^\{\{[^}]+\}\}$/, `${tpl.id} dynamic field uses {{字段}}`);

    const barcodes = doc.objects.filter((o) => o.type === 'barcode');
    assert.equal(barcodes.length, 1, `${tpl.id} includes barcode when enabled`);
    assert.equal(barcodes[0].text, '{{管理编号}}');
    if (tpl.barcodeKind === '1d') assert.equal(barcodes[0].check_digit, true);

    // Narrow 12 mm device override & portrait orientation stay valid and inside margins.
    const narrow = equipmentManagementLayout(newDocument(), { ...TYPES.asset, height_mm: 10.58 }, {
      variant: tpl.id, includeBarcode: false, barcodeTypes: BARCODE_TYPES,
    });
    assert.equal(narrow.objects.filter((o) => o.type === 'barcode').length, 0);
    assertInsideContentBox(narrow, `em/${tpl.id}/12mm`);

    const portrait = equipmentManagementLayout(setOrientation(newDocument(), 'portrait'), TYPES.asset, {
      variant: tpl.id, includeBarcode: true, barcodeTypes: BARCODE_TYPES,
    });
    assertInsideContentBox(portrait, `em/${tpl.id}/portrait`);
  }
});
