// Illustrations for the label style gallery. Flat drawings live here; the styles that wrap, loop or
// sleeve around a cable are drawn in 2.5D in label-style-art-cable.js. Every drawing is original art built
// from the shared parts on one 96 × 60 grid; no vendor image is used, copied or traced.
import { C, LABEL_STROKE, LABEL_STYLE_PALETTE, n, rect, line, dot, path, label, textBar, chars, column } from './label-style-art-parts.js';
import { CABLE_SCENES } from './label-style-art-cable.js';
import { esc } from './ui.js';

export { LABEL_STYLE_PALETTE };

// --- Flat parts ------------------------------------------------------------------------------------

/** A label whose bottom-right corner curls up and over, showing the adhesive side. */
function peeledLabel(x, y, w, h, c = 7, r = 2) {
  const R = x + w, B = y + h, at = (u, v) => `${n(R - c * u)} ${n(B - c * v)}`;
  // The fold is a gentle arc across the corner; the curled flap rolls back over it in one round lobe.
  const fold = (to) => `Q${at(0.3, 0.3)} ${to}`;
  const outline = `M${x + r} ${y}H${R - r}Q${R} ${y} ${R} ${y + r}V${n(B - c)}${fold(at(1, 0))}`
    + `H${x + r}Q${x} ${B} ${x} ${B - r}V${y + r}Q${x} ${y} ${x + r} ${y}Z`;
  const flap = `M${at(0, 1)}C${at(0.12, 1.7)} ${at(1.7, 0.12)} ${at(1, 0)}${fold(at(0, 1))}Z`;
  return path(outline, C.face, C.accent, LABEL_STROKE) + path(flap, C.liner, C.accent, LABEL_STROKE);
}

/** A label divided into cells, with optional text per cell (row by row). */
function cellLabel(x, y, w, h, { cols, rows = 1, texts = [], size = 7 }) {
  const cw = w / cols, rh = h / rows;
  let out = label(x, y, w, h, 1.5);
  for (let i = 1; i < cols; i += 1) out += line(+(x + cw * i).toFixed(2), y + 1.5, +(x + cw * i).toFixed(2), y + h - 1.5, C.edge, 1);
  for (let j = 1; j < rows; j += 1) out += line(x + 1.5, +(y + rh * j).toFixed(2), x + w - 1.5, +(y + rh * j).toFixed(2), C.edge, 1);
  texts.forEach((text, k) => {
    const col = k % cols, row = Math.floor(k / cols);
    out += chars(+(x + cw * (col + 0.5)).toFixed(2), +(y + rh * (row + 0.5)).toFixed(2), text, size);
  });
  return out;
}

/** A network jack seen from the front: housing with a keyed opening. */
function jack(x, y, w = 12, h = 11) {
  const ix = x + 2, iy = y + 2, iw = w - 4, ih = h - 4, key = n(iw / 3);
  const opening = `M${ix} ${iy}H${ix + iw}V${iy + ih - 2}H${ix + iw - key}V${iy + ih}H${ix + key}V${iy + ih - 2}H${ix}Z`;
  return rect(x, y, w, h, { r: 1.2, fill: C.shade }) + `<path d="${opening}" fill="${C.hole}"/>`;
}

/** Barcode bars filling the box, from a fixed pattern of module widths. */
function barcode(x, y, w, h) {
  const pattern = [2, 1, 1, 1, 3, 1, 1, 2, 2, 1, 1, 3, 1, 1, 2, 1, 1, 2, 3, 1, 1, 1, 2, 2, 1, 1, 3, 2];
  const total = pattern.reduce((sum, v) => sum + v, 0), unit = w / total;
  let out = '', at = x;
  pattern.forEach((v, i) => {
    if (i % 2 === 0) out += rect(+at.toFixed(2), y, +Math.max(1, v * unit).toFixed(2), h, { fill: C.ink });
    at += v * unit;
  });
  return out;
}

/** A spreadsheet document: header row and a grid. */
function sheet(x, y, w, h) {
  let out = rect(x, y, w, h, { r: 1.5, fill: C.face, stroke: C.edge, width: 1.2 });
  out += rect(x + 0.6, y + 0.6, w - 1.2, 7.4, { r: 1, fill: C.body });
  for (let ry = y + 8; ry < y + h - 4; ry += 8) out += line(x, ry, x + w, ry, C.edge, 1);
  out += line(x + w * 0.38, y, x + w * 0.38, y + h, C.edge, 1);
  return out;
}

/** A pointer arrow in the accent colour. */
const arrow = (x1, x2, y) => line(x1, y, x2 - 3, y, C.accent, 2.4)
  + `<path d="M${x2 - 5} ${y - 4.5}L${x2} ${y}L${x2 - 5} ${y + 4.5}Z" fill="${C.accent}" stroke="${C.accent}" stroke-width="1.2"/>`;

/** Evenly spaced centres of `count` items across [from, to]. */
const spread = (from, to, count) => Array.from({ length: count }, (_, i) => +(from + (to - from) * (i + 0.5) / count).toFixed(2));

// --- Scenes ----------------------------------------------------------------------------------------

const SCENES = {
  general: () => peeledLabel(8, 15, 80, 30, 10) + chars(46, 30, 'ABC', 15),

  vertical_text: () => peeledLabel(37, 5, 22, 50, 6) + column(48, 15, 13, 'ABC', 11),

  mix_length: () => [[7, 40, 'AB'], [23, 80, 'ABCDE'], [39, 60, 'ABC']]
    .map(([y, w, text]) => label(8, y, w, 14) + chars(8 + w / 2, y + 7, text, 9)).join(''),

  ribbon_repeat: () => path('M6 17H90L83 30L90 43H6L13 30Z', C.face, C.accent, LABEL_STROKE)
    + line(12, 20.5, 84, 20.5, C.edge, 0.9) + line(12, 39.5, 84, 39.5, C.edge, 0.9)
    + chars(29, 30, 'ABC', 8.5) + dot(48, 30, 1.4, C.accent) + chars(67, 30, 'ABC', 8.5),

  import_horizontal: () => sheet(6, 8, 28, 44) + arrow(39, 55, 30)
    + ['ABC', 'DEF', 'GHI'].map((text, i) => label(59, 8 + i * 16, 31, 12) + chars(74.5, 14 + i * 16, text, 7.5)).join(''),

  import_vertical: () => sheet(6, 8, 28, 44) + arrow(39, 55, 30)
    + ['ABC', 'DEF', 'GHI'].map((text, i) => label(60 + i * 10.5, 6, 9, 48, 1.5) + column(64.5 + i * 10.5, 17, 13, text, 7.5)).join(''),

  asset: () => label(12, 5, 72, 50, 2.5) + textBar(19, 11.5, 50, 3)
    + line(17, 17, 79, 17, C.edge, 1)
    + [[23, 64], [29, 70], [35, 58]].map(([y, end]) => textBar(19, y, 29, 1.8) + dot(33, y - 1.3, 0.8, C.ink) + dot(33, y + 1.3, 0.8, C.ink) + textBar(37, y, end, 1.8)).join('')
    + barcode(19, 40, 58, 10),

  address: () => label(10, 9, 76, 42, 2.5)
    + textBar(18, 18, 50, 2.8) + textBar(18, 26, 70) + textBar(18, 34, 62) + textBar(18, 42, 42),

  barcode: () => label(10, 9, 76, 42, 2.5) + barcode(18, 15, 60, 21) + chars(48, 43.5, '012345', 7.5, ' letter-spacing="1"'),

  die_cut: () => rect(6, 14, 84, 32, { r: 1.5, fill: C.liner, stroke: C.edge, width: 1 })
    + [10.5, 37, 63.5].map((x) => label(x, 18, 22, 24, 4.5) + textBar(x + 5, 27, x + 17, 2) + textBar(x + 5, 33, x + 13, 2)).join(''),

  faceplate: () => rect(25, 5, 46, 50, { r: 4, fill: C.body, stroke: C.shade, width: 1.2 })
    + dot(48, 8.2, 1.4, C.shade) + dot(48, 51.8, 1.4, C.shade)
    + rect(29.5, 11, 37, 15, { r: 1.5, fill: C.shade })
    + cellLabel(31, 12.5, 34, 12, { cols: 2, texts: ['01', '02'], size: 7.5 })
    + jack(32.5, 31.5, 14, 15) + jack(49.5, 31.5, 14, 15),

  patch_panel: () => rect(6, 9, 84, 42, { r: 2, fill: C.body, stroke: C.shade, width: 1.2 })
    + dot(10.6, 30, 1.6, C.shade) + dot(85.4, 30, 1.6, C.shade)
    + cellLabel(16, 13, 64, 12, { cols: 4, texts: ['01', '02', '03', '04'], size: 7.5 })
    + spread(16, 80, 4).map((cx) => jack(cx - 6.5, 30, 13, 15)).join(''),

  punchdown_block: () => [6, 44].map((y) => rect(8, y, 80, 10, { r: 1.5, fill: C.body, stroke: C.shade, width: 1.2 })
    + spread(8, 88, 3).map((cx) => [-6.3, -2.1, 2.1, 6.3].map((dx) => dot(+(cx + dx).toFixed(2), y + 5, 1.3, C.hole)).join('')).join('')).join('')
    + cellLabel(8, 19.5, 80, 21, { cols: 3, rows: 2, texts: ['01', '02', '03', '04', '05', '06'], size: 7 }),

  block_66: () => [[14, 5], [40, 46]].map(([y, clipY]) => spread(8, 88, 3).map((cx) => [-4, 4]
    .map((dx) => rect(+(cx + dx - 2).toFixed(2), clipY, 4, 9, { r: 1, fill: C.shade })).join('')).join('')
    + rect(8, y, 80, 6, { r: 1.2, fill: C.body, stroke: C.shade, width: 1.2 })).join('')
    + cellLabel(8, 24, 80, 12, { cols: 3, texts: ['01', '02', '03'], size: 7.5 }),

  terminal_block: () => rect(6, 36, 84, 8, { r: 1, fill: C.shade })
    + spread(10, 86, 5).map((cx) => rect(+(cx - 7).toFixed(2), 22, 14, 32, { r: 1.5, fill: C.body, stroke: C.shade, width: 1.2 })
      + `<circle cx="${cx}" cy="30" r="4.2" fill="${C.face}" stroke="${C.shade}" stroke-width="1.2"/>`
      + line(+(cx - 2.4).toFixed(2), 32.4, +(cx + 2.4).toFixed(2), 27.6, C.hole, 1.3)
      + rect(+(cx - 3).toFixed(2), 41, 6, 6, { r: 1, fill: C.hole })).join('')
    + cellLabel(10, 7, 76, 11, { cols: 5, texts: ['1', '2', '3', '4', '5'], size: 7.5 }),

  breaker_box: () => rect(8, 5, 80, 50, { r: 3, fill: 'none', stroke: C.shade, width: 1.2 })
    + cellLabel(14, 10, 68, 10, { cols: 4, texts: ['1', '2', '3', '4'], size: 7 })
    + spread(14, 82, 4).map((cx) => rect(+(cx - 7.5).toFixed(2), 23, 15, 28, { r: 1.5, fill: C.body, stroke: C.shade, width: 1.2 })
      + rect(+(cx - 3).toFixed(2), 29, 6, 15, { r: 1, fill: C.hole })
      + rect(+(cx - 2.2).toFixed(2), 30.2, 4.4, 6, { r: 0.8, fill: C.face })).join(''),

  ...CABLE_SCENES,
};

/** Ids that have a dedicated illustration. */
export const LABEL_STYLE_ART_IDS = Object.freeze(Object.keys(SCENES));

const placeholder = () => label(14, 16, 68, 28, 2.5) + textBar(22, 26, 62, 2) + textBar(22, 34, 50, 2);

/** Inline SVG markup for a label style. Unknown ids get a generic placeholder. */
export function labelStyleArt(id, { title = '' } = {}) {
  const scene = Object.hasOwn(SCENES, id) ? SCENES[id] : placeholder;
  return `<svg class="label-style-art" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 60" width="96" height="60" role="img" aria-label="${esc(title || '标签样式')}" focusable="false" stroke-linecap="round" stroke-linejoin="round">${scene()}</svg>`;
}
