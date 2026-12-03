// Illustrations for the cut mode print settings. Every drawing shows the same strip of three labels coming
// out of the printer and changes only how it is cut, so the pictures can be compared side by side. All are
// flat drawings. Original art built from the label style parts; no vendor image is used, copied or traced.
import { C, LABEL_STROKE, n, rect, line, path, chars } from './label-style-art-parts.js';
import { esc } from './ui.js';

// The strip lies on one row of a 96 × 40 grid.
const TOP = 11, BOTTOM = 29, MID = 20, R = 1.5, TEXT = 10;
const LETTERS = ['A', 'B', 'C'];

/** Outline of a piece of strip from x0 to x1; `open` leaves the right end without an edge. */
function pieceOutline(x0, x1, open = false) {
  const leftEnd = `H${x0 + R}Q${x0} ${TOP} ${x0} ${TOP + R}V${BOTTOM - R}Q${x0} ${BOTTOM} ${x0 + R} ${BOTTOM}`;
  if (open) return `M${x1} ${TOP}${leftEnd}H${x1}`;
  return `M${x1 - R} ${TOP}${leftEnd}H${x1 - R}Q${x1} ${BOTTOM} ${x1} ${BOTTOM - R}V${TOP + R}Q${x1} ${TOP} ${x1 - R} ${TOP}Z`;
}

/** A boundary between two labels on one uncut piece: faint and dashed, never mistaken for a cut. */
const divider = (x) => line(n(x), TOP + 3.5, n(x), BOTTOM - 3.5, C.edge, 0.8, ' stroke-dasharray="1.2 1.8" stroke-opacity=".7"');

/**
 * A piece of strip from x0 to x1 holding labels whose centres are `centres`, with faint boundaries at
 * `bounds`. `open` makes the right end run on into the printer.
 */
function piece(x0, x1, centres, bounds = [], open = false) {
  const d = pieceOutline(x0, x1, open);
  return path(d, C.face) + path(d, 'none', C.accent, LABEL_STROKE)
    + bounds.map(divider).join('') + centres.map(([x, text]) => chars(n(x), MID, text, TEXT)).join('');
}

/**
 * A half cut between two labels on one piece: a bold dashed line right across the strip. Only the labels
 * are cut, the backing paper under them stays whole, so the outline of the piece runs on unbroken.
 * Square-ended dashes of 3 with gaps of 2 fill the strip's height of 18 exactly, ending on both edges.
 */
const halfCutLine = (x) => line(n(x), TOP, n(x), BOTTOM, C.accent, 1.6, ' stroke-dasharray="3 2" stroke-linecap="butt"');

/** The cutter's mark: a small blade pointing down at the cut, tip at (x, y). */
const blade = (x, y = TOP - 2) => path(`M${n(x - 2.8)} ${n(y - 4.6)}H${n(x + 2.8)}L${n(x)} ${n(y)}Z`, C.accent, C.accent, 1);

/** Even split of [x0, x1] into `count` labels: their centres and the boundaries between them. */
function split(x0, x1, count) {
  const w = (x1 - x0) / count;
  return {
    centres: Array.from({ length: count }, (_, i) => x0 + w * (i + 0.5)),
    bounds: Array.from({ length: count - 1 }, (_, i) => x0 + w * (i + 1)),
  };
}
const named = (centres) => centres.map((x, i) => [x, LETTERS[i]]);

// --- The printer exit ------------------------------------------------------------------------------

// The printer stands on the right and feeds the strip out to the left, so label A came out first and
// label C, nearest the exit, was printed last.
const BODY_X = 77, SLOT_X = 78, SLOT_W = 3;
const printer = () => rect(BODY_X, 4, 15, 32, { r: 3, fill: C.body, stroke: C.shade, width: 1.2 })
  + rect(SLOT_X, 8, SLOT_W, 24, { r: 1, fill: C.hole })
  + rect(85, 9, 4, 4, { r: 1, fill: C.shade });

/** The finished labels of the end-of-job pictures: A, B and C on one uncut piece from x = 5 to 68. */
const FINISHED_END = 68, STUB = 75.5;
const finished = (x1, open) => {
  const { centres, bounds } = split(5, FINISHED_END, 3);
  return piece(5, x1, named(centres), bounds, open);
};

// --- Scenes ----------------------------------------------------------------------------------------

// The flat strips share one layout: three 22-wide labels from x = 9 to 87, cut 6 apart.
const W = 22, GAP = 6, X0 = 9;
const left = (i) => X0 + i * (W + GAP);

const SCENES = {
  // Every label cut off on its own.
  full: () => [0, 1, 2].map((i) => piece(left(i), left(i) + W, [[left(i) + W / 2, LETTERS[i]]])).join('')
    + [1, 2].map((i) => blade(left(i) - GAP / 2)).join(''),

  // Cut after every second label: A and B stay together, C starts the next group, which runs on.
  interval() {
    const x0 = 5, w = 25, cut = x0 + 2 * w, next = cut + GAP, end = next + w, tail = 93;
    const fade = 'cut-interval-tail';
    const defs = `<defs><linearGradient id="${fade}" gradientUnits="userSpaceOnUse" x1="${end}" y1="0" x2="${tail}" y2="0">`
      + `<stop offset="0" stop-color="${C.accent}"/><stop offset="1" stop-color="${C.accent}" stop-opacity="0"/></linearGradient>`
      + `<linearGradient id="${fade}-face" gradientUnits="userSpaceOnUse" x1="${end}" y1="0" x2="${tail}" y2="0">`
      + `<stop offset="0" stop-color="${C.face}"/><stop offset="1" stop-color="${C.face}" stop-opacity="0"/></linearGradient></defs>`;
    const runOn = `M${end} ${TOP}H${tail}M${end} ${BOTTOM}H${tail}`;
    return defs + piece(x0, cut, named([x0 + w / 2, x0 + w * 1.5]), [x0 + w])
      + rect(end - 0.5, TOP, tail - end + 0.5, BOTTOM - TOP, { fill: `url(#${fade}-face)` })
      + path(runOn, 'none', `url(#${fade})`, LABEL_STROKE)
      + piece(next, end, [[next + w / 2, LETTERS[2]]], [], true)
      + divider(end) + blade(cut + GAP / 2);
  },

  // The backing paper stays whole; only the labels on it are cut, so each one peels off by itself.
  half() {
    const { centres, bounds } = split(X0, X0 + 3 * W + 2 * GAP, 3);
    return piece(X0, X0 + 3 * W + 2 * GAP, named(centres)) + bounds.map((x) => halfCutLine(x) + blade(x)).join('');
  },

  // One unbroken piece: the labels are only told apart by faint boundaries.
  none() {
    const { centres, bounds } = split(X0, X0 + 3 * W + 2 * GAP, 3);
    return piece(X0, X0 + 3 * W + 2 * GAP, named(centres), bounds);
  },

  // After the last label the strip is cut at the exit and the finished piece comes away.
  end_cut: () => printer() + finished(FINISHED_END, false)
    + piece(STUB, SLOT_X + SLOT_W, [], [], true) + blade((FINISHED_END + STUB) / 2),

  // After the last label the strip is left joined to the printer.
  end_keep: () => printer() + finished(SLOT_X + SLOT_W, true),
};

/** Ids that have a dedicated illustration. */
export const CUT_MODE_ART_IDS = Object.freeze(Object.keys(SCENES));

/** An empty piece of strip, for modes without a drawing of their own. */
const placeholder = () => path(pieceOutline(X0, X0 + 3 * W + 2 * GAP), C.face, C.edge, 1, ' stroke-dasharray="2 1.5"');

/** Inline SVG markup explaining a cut mode. Unknown ids get an empty-tape placeholder. */
export function cutModeArt(id, { title = '' } = {}) {
  const scene = Object.hasOwn(SCENES, id) ? SCENES[id] : placeholder;
  return `<svg class="cut-mode-art" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 40" width="96" height="40" role="img" aria-label="${esc(title || '切割方式')}" focusable="false" stroke-linecap="round" stroke-linejoin="round">${scene()}</svg>`;
}
