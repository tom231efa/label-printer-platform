import test from 'node:test';
import assert from 'node:assert/strict';
import { KIND_TEXT, describeLook, lookFrom, lookOfCombination, lookOfPrinter, setSupplies, supplyArt } from '../web/supply-art.js';

const brother = {
  manufacturer: 'Brother', adapter: 'brother_raster',
  tape_colors: [
    { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
    { code: 3, name: '透明', rgb: '#eefbfe', finish: 'clear' },
    { code: 2, name: '其他', rgb: '#fffefe', finish: 'other' },
    { code: 35, name: '缎面金', rgb: '#fddc77', finish: 'metallic' },
  ],
  text_colors: [{ code: 8, name: '黑色', rgb: '#000000', finish: 'plain' }, { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' }],
  kinds: [{ code: 1, kind: 'tape', name: '覆膜带' }, { code: 4, kind: 'fabric', name: '布带' }, { code: 17, kind: 'tube', name: '热缩管 2:1' }],
  combinations: [{ id: 'BlackOnWhite', text: 8, tape: 1, kind: 'tape', family: '标准' }],
  media: [],
};

test('耗材外观取自服务器按设备状态给出的结果，未回报的颜色不臆造', () => {
  const white = brother.tape_colors[0], black = brother.text_colors[0];
  const look = lookOfPrinter({ supply: { kind: 'tape', kind_name: '覆膜带', width_mm: 12, tape: white, text: black } });
  assert.deepEqual([look.kind, look.widthMm, look.tape.rgb, look.text.rgb], ['tape', 12, '#ffffff', '#000000']);
  assert.equal(describeLook(look), '12 mm · 覆膜带 · 白底 / 黑色字');
  // A status without colours is drawn as a tape of that width only.
  const bare = lookFrom({ kind: 'tape', kind_name: null, width_mm: 18, tape: null, text: null });
  assert.deepEqual([bare.widthMm, bare.tape, bare.text], [18, null, null]);
  assert.equal(describeLook(bare), '18 mm · 标签带');
  assert.equal(describeLook(lookFrom({ kind: 'tube', kind_name: '热缩管 2:1', width_mm: 11.7, tape: white, text: null })), '11.7 mm · 热缩管 2:1 · 白色');
  // Printers without a native status have no look.
  assert.equal(lookOfPrinter({ supply: null }), null); assert.equal(lookOfPrinter({}), null); assert.equal(lookFrom({ kind: 'tape' }), null);
});

test('耗材图按材质与颜色绘制，标识互不冲突并转义文本', () => {
  setSupplies({ manufacturers: [brother], note: '' });
  const plain = supplyArt(lookOfCombination(brother, brother.combinations[0]));
  assert.match(plain, /^<svg class="supply-art"[^>]* viewBox="0 0 120 48" width="120" height="48\.0" role="img" aria-label="12 mm · 标签带 · 白底 \/ 黑色字">/);
  assert.match(plain, /fill="#ffffff"\/>/); assert.match(plain, /fill="#000000"[^>]*>Abc<\/text>/); assert.match(plain, /-gloss\)"\/>/);
  // Each drawing owns its gradient and clip identifiers.
  const ids = (svg) => [...svg.matchAll(/ id="([^"]+)"/g)].map((m) => m[1]);
  const second = supplyArt(lookOfCombination(brother, brother.combinations[0]), { width: 48 });
  assert.equal(ids(plain).filter((id) => ids(second).includes(id)).length, 0);
  assert.match(second, /width="48" height="19\.2"/);
  const clear = supplyArt({ kind: 'tape', widthMm: 12, tape: brother.tape_colors[1], text: brother.text_colors[1] });
  assert.match(clear, /-check\)"\/>/); assert.match(clear, /fill-opacity="\.45"/); assert.match(clear, /stroke-dasharray/);
  // White text on a clear tape keeps an outline.
  assert.match(clear, /paint-order="stroke"/); assert.doesNotMatch(plain, /paint-order/);
  assert.match(supplyArt({ kind: 'tape', widthMm: 24, tape: brother.tape_colors[3], text: brother.text_colors[0] }), /-sheen\)"\/>/);
  const fabric = supplyArt({ kind: 'fabric', widthMm: 12, tape: brother.tape_colors[0], text: brother.text_colors[0] });
  assert.match(fabric, /-weave\)"\/>/);
  const tube = supplyArt({ kind: 'tube', widthMm: 11.7, tape: brother.tape_colors[0], text: brother.text_colors[0] });
  assert.match(tube, /<ellipse /); assert.match(tube, /-round\)"\/>/);
  // An unreported colour is drawn neutral and hatched, never as a guessed colour, and without sample text.
  for (const unknown of [supplyArt({ kind: 'tape', widthMm: 12, tape: null, text: null }), supplyArt({ kind: 'tape', widthMm: 12, tape: brother.tape_colors[2], text: brother.text_colors[0] })]) {
    assert.match(unknown, /-hatch\)"\/>/); assert.match(unknown, /fill="#d5d9df"|fill="#fffefe"/); assert.doesNotMatch(unknown, /<text|\?/);
  }
  // Wider tapes are drawn taller, within the box.
  const height = (mm) => Number(/M10 ([\d.]+) H108/.exec(supplyArt({ kind: 'tape', widthMm: mm, tape: brother.tape_colors[0], text: null }))[1]);
  assert.ok(height(3.5) > height(12) && height(12) > height(36) && height(50) >= 3);
  assert.match(supplyArt({ kind: 'tape', widthMm: 12, tape: brother.tape_colors[0], text: brother.text_colors[0] }, { sample: '<b>', label: 'a"b' }), /aria-label="a&quot;b".*&lt;b&gt;<\/text>/s);
});

test('V-16: 深底深字耗材图使用高对比度浅色描边（对比度 >= 4.5:1），不退化为纯黑块', () => {
  const wcagLum = (hex) => {
    const ch = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
    const lin = ch.map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  };
  const contrast = (a, b) => {
    const [hi, lo] = [wcagLum(a), wcagLum(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const blackOnBlack = supplyArt({
    kind: 'tape',
    widthMm: 12,
    tape: { code: 9, name: '黑色', rgb: '#000000', finish: 'plain' },
    text: { code: 8, name: '黑色', rgb: '#000000', finish: 'plain' },
  });
  const textMatch = blackOnBlack.match(/<text\b[^>]*>/);
  assert.ok(textMatch, 'expected <text> element');
  const strokeMatch = textMatch[0].match(/stroke="(#[0-9a-fA-F]{6})"/);
  assert.ok(strokeMatch, 'dark-on-dark supply art must have text stroke');
  assert.match(textMatch[0], /paint-order="stroke"/);
  const ratio = contrast('#000000', strokeMatch[1]);
  assert.ok(ratio >= 4.5, `dark-on-dark stroke ${strokeMatch[1]} contrast is ${ratio.toFixed(2)}:1, expected >= 4.5:1`);

  // Light-on-light also preserves high contrast dark stroke
  const whiteOnWhite = supplyArt({
    kind: 'tape',
    widthMm: 12,
    tape: { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
    text: { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
  });
  const lightStroke = whiteOnWhite.match(/<text\b[^>]*stroke="(#[0-9a-fA-F]{6})"/);
  assert.ok(lightStroke, 'light-on-light supply art must have text stroke');
  assert.ok(contrast('#ffffff', lightStroke[1]) >= 4.5);
});

test('专用形状的耗材各画各的轮廓，都有中文名，无颜色时不画问号', () => {
  const white = brother.tape_colors[0], black = brother.text_colors[0], dark = { code: 9, name: '黑色', rgb: '#1d232b', finish: 'plain' };
  const art = (kind, widthMm, tape = white, text = black) => supplyArt({ kind, widthMm, tape, text });
  const count = (svg, re) => (svg.match(re) || []).length;
  const hole = /<circle data-part="hole"[^>]* fill="#efe9da"/g, fold = /data-part="fold"/g;
  // Folder tape: a fold along the tape and a shaded back half, the sample on the front half.
  const folder = art('folder', 24);
  assert.equal(count(folder, fold), 1); assert.match(folder, /data-part="fold" d="M10 ([\d.]+) L110 \1"/); assert.match(folder, /fill-opacity="\.08"/);
  assert.ok(Number(/<text x="[\d.]+" y="([\d.]+)"/.exec(folder)[1]) < 24);
  // Wristband: one strap with a narrow tail at each end and three fastening holes.
  const wristband = art('wristband', 25);
  assert.equal(count(wristband, hole), 3); assert.match(wristband, /<path d="M[\d.]+ [\d.]+ H38 C41 /);
  // Price tag: deep notches on both edges at the fold, two tags on the liner.
  const tag = art('price_tag', 57);
  assert.equal(count(tag, fold), 2); assert.equal(count(tag, / A[\d.]+ [\d.]+ 0 0 0 /g), 4);
  // Glasses: a small label folded at the centre with its back half turned away.
  const glasses = art('glasses', 35);
  assert.equal(count(glasses, /data-part="flap"/g), 2); assert.equal(count(glasses, fold), 2);
  // Self-expiring: stripes along the lower part of each label.
  const expiring = art('self_expiring', 47);
  assert.equal(count(expiring, /data-part="expiry"[^>]*-expire\)"/g), 2); assert.match(expiring, /<pattern id="[^"]+-expire"/);
  assert.doesNotMatch(art('tape', 12), /-expire"/);
  // Oval and round die-cuts; centre hole is drawn only when centerHoleMm is provided.
  assert.equal(count(art('die_cut_oval', 25.4), /<ellipse /g), 2);
  const disc = supplyArt({ kind: 'die_cut_round', widthMm: 58.3, centerHoleMm: 22, tape: white, text: black });
  const roundLargeNoHole = art('die_cut_round', 58);
  const round = art('die_cut_round', 24);
  assert.equal(count(disc, hole), 2);
  assert.equal(count(roundLargeNoHole, hole), 0);
  assert.equal(count(round, hole), 0);
  assert.equal(count(round, /<circle /g), 2);
  const lookedDisc = lookFrom({ kind: 'die_cut_round', width_mm: 58.3, center_hole_no_print_mm: 22, tape: white, text: black });
  assert.equal(lookedDisc.centerHoleMm, 22);
  assert.equal(count(supplyArt(lookedDisc), hole), 2);
  // Liner-backed kinds drop the tape outline; folder tape keeps it.
  for (const svg of [wristband, tag, glasses, expiring, disc]) assert.match(svg, /<path d="[^"]+" fill="#efe9da"\/>/);
  // Dark labels get a light fold line.
  assert.match(art('price_tag', 57, dark, white), /data-part="fold"[^>]* stroke="#ffffff"/);
  for (const kind of ['folder', 'wristband', 'price_tag', 'glasses', 'self_expiring', 'die_cut_oval', 'die_cut_round']) {
    assert.match(KIND_TEXT[kind], /^[\u4e00-\u9fa5]+$/, kind);
    assert.match(art(kind, 24), /<text /, kind);
    const unknown = supplyArt({ kind, widthMm: 24, tape: null, text: null });
    assert.doesNotMatch(unknown, /<text|\?/, kind);
    assert.match(unknown, /fill="#d5d9df"/, kind);
  }
  assert.deepEqual([KIND_TEXT.wristband, KIND_TEXT.price_tag, KIND_TEXT.glasses, KIND_TEXT.self_expiring, KIND_TEXT.die_cut_oval], ['腕带', '价签', '眼镜标签', '自失效标签', '椭圆模切标签']);
});
