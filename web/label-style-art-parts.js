// Shared colours and drawing parts for the label style illustrations. Every drawing is original art on
// one 96 × 60 grid; no vendor image is used, copied or traced.
import { esc } from './ui.js';

/** The only colours the drawings use. Backgrounds stay transparent: the card supplies them. */
export const LABEL_STYLE_PALETTE = Object.freeze({
  face: '#ffffff', // label surface
  faceShade: '#dfe5ec', // a label surface turning away from the light on a curved object
  edge: '#7a8594', // lines on and around a label: cell dividers, backing paper, documents
  ink: '#242424', // printed text
  liner: '#efe3c8', // backing paper and the adhesive side of a lifted label
  cable: '#4f5b6b', // first cable colour
  cableLight: '#7f8c9d', // its lit side
  cableDark: '#343d49', // its shaded side
  cable2: '#c8691c', // second cable colour
  cable2Light: '#e39552', // its lit side
  cable2Dark: '#91490f', // its shaded side
  body: '#e3e7ec', // device body
  shade: '#8f99a6', // device recesses, rails, outlines and bare metal
  hole: '#4a5462', // device openings: jacks, slots, punch holes, the inside of a tube
  accent: '#0f6cbd', // outline of the label the picture is about, pointers and laminating film
});
export const C = LABEL_STYLE_PALETTE;
export const LABEL_STROKE = 1.3;
const FONT = 'font-family="sans-serif" font-weight="700"';

/** Rounds a coordinate to two decimals so the markup stays short. */
export const n = (v) => +v.toFixed(2);

export const rect = (x, y, w, h, { r = 0, fill = 'none', stroke = '', width = 1, extra = '' } = {}) =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}"${r ? ` rx="${r}"` : ''} fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ''}${extra}/>`;
export const line = (x1, y1, x2, y2, stroke, width = 1, extra = '') =>
  `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${stroke}" stroke-width="${width}"${extra}/>`;
export const dot = (cx, cy, r, fill) => `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${fill}"/>`;
export const path = (d, fill, stroke = '', width = 1, extra = '') =>
  `<path d="${d}" fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ''}${extra}/>`;

/** A label: white face with the accent outline. */
export const label = (x, y, w, h, r = 2) => rect(x, y, w, h, { r, fill: C.face, stroke: C.accent, width: LABEL_STROKE });
/** A line of printed text shown as a bar. */
export const textBar = (x1, y, x2, width = 2.2) => line(x1, y, x2, y, C.ink, width);
/** A few printed characters, centred on (x, y). */
export const chars = (x, y, text, size = 8, extra = '') =>
  `<text x="${x}" y="${y}" ${FONT} font-size="${size}" fill="${C.ink}" text-anchor="middle" dominant-baseline="central"${extra}>${esc(text)}</text>`;
/** Characters stacked from top to bottom, upright. */
export const column = (x, top, step, letters, size) => [...letters].map((c, i) => chars(x, top + i * step, c, size)).join('');
