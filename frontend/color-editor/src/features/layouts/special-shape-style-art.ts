import { LABEL_STYLE_PALETTE } from "../../shared-mono/label-style-art.ts";

const C = LABEL_STYLE_PALETTE;
const LABEL_STROKE = 1.3;
const FONT = 'font-family="sans-serif" font-weight="700"';

function escAttr(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function rect(
  x: number,
  y: number,
  w: number,
  h: number,
  opts: { r?: number; fill?: string; stroke?: string; width?: number; extra?: string } = {},
): string {
  const { r = 0, fill = "none", stroke = "", width = 1, extra = "" } = opts;
  return `<rect x="${x}" y="${y}" width="${w}" height="${h}"${r ? ` rx="${r}"` : ""} fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ""}${extra}/>`;
}

function line(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  stroke: string,
  width = 1,
  extra = "",
): string {
  return `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${stroke}" stroke-width="${width}"${extra}/>`;
}

function circle(
  cx: number,
  cy: number,
  r: number,
  opts: { fill?: string; stroke?: string; width?: number; extra?: string } = {},
): string {
  const { fill = "none", stroke = "", width = 1, extra = "" } = opts;
  return `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ""}${extra}/>`;
}

function ellipse(
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  opts: { fill?: string; stroke?: string; width?: number; extra?: string } = {},
): string {
  const { fill = "none", stroke = "", width = 1, extra = "" } = opts;
  return `<ellipse cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ""}${extra}/>`;
}

function textBar(x1: number, y: number, x2: number, width = 2.2): string {
  return line(x1, y, x2, y, C.ink, width, ' stroke-linecap="round"');
}

function chars(x: number, y: number, text: string, size = 8): string {
  return `<text x="${x}" y="${y}" ${FONT} font-size="${size}" fill="${C.ink}" text-anchor="middle" dominant-baseline="central">${escAttr(text)}</text>`;
}

/** Turns a drawing upside down about (cx, cy): the back panel of a folded label. */
function upsideDown(cx: number, cy: number, inner: string): string {
  return `<g data-part="back" transform="rotate(180 ${cx} ${cy})">${inner}</g>`;
}

/** A small arrowhead outside a label pointing at its fold line. */
function foldMark(tipX: number, y: number, dir: 1 | -1): string {
  const baseX = tipX - dir * 5;
  return `<path d="M${baseX} ${y - 3.5}L${tipX} ${y}L${baseX} ${y + 3.5}Z" fill="${C.accent}"/>`;
}

/** A clock badge: the label stops being valid after a while. */
function timerBadge(cx: number, cy: number, r: number): string {
  return (
    `<g data-part="timer">` +
    circle(cx, cy, r, { fill: C.face, stroke: C.cable2, width: 1.8 }) +
    line(cx, cy, cx, cy - r * 0.63, C.ink, 1.6, ' stroke-linecap="round"') +
    line(
      cx,
      cy,
      +(cx + r * 0.47).toFixed(2),
      +(cy + r * 0.26).toFixed(2),
      C.ink,
      1.6,
      ' stroke-linecap="round"',
    ) +
    circle(cx, cy, 1.1, { fill: C.ink }) +
    "</g>"
  );
}

const FOLD = ' data-part="fold" stroke-dasharray="2.5 2"';

function miniQr(x: number, y: number, size: number): string {
  const cell = +(size / 5).toFixed(2);
  const cells: readonly (readonly [number, number])[] = [
    [0, 0],
    [1, 0],
    [2, 0],
    [0, 1],
    [2, 1],
    [0, 2],
    [1, 2],
    [2, 2],
    [4, 0],
    [4, 1],
    [3, 2],
    [4, 3],
    [1, 4],
    [3, 4],
    [4, 4],
  ];
  return (
    rect(x, y, size, size, { fill: C.face, stroke: C.edge, width: 0.7 }) +
    cells
      .map(([cx, cy]) =>
        rect(
          +(x + cx * cell + 0.3).toFixed(2),
          +(y + cy * cell + 0.3).toFixed(2),
          +(cell - 0.4).toFixed(2),
          +(cell - 0.4).toFixed(2),
          {
            fill: C.ink,
          },
        ),
      )
      .join("")
  );
}

/**
 * Original 96x60 SVG illustrations for special-shape layout styles.
 * Uses only `LABEL_STYLE_PALETTE` colors with transparent background.
 */
const SPECIAL_SHAPE_SCENES: Readonly<Record<string, () => string>> = {
  round_label: () =>
    rect(6, 10, 84, 40, { r: 2, fill: C.liner, stroke: C.edge, width: 1 }) +
    circle(31, 30, 15.5, { fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    chars(31, 30, "ABC", 8.5) +
    circle(65, 30, 15.5, { fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    textBar(57, 27, 73, 2) +
    textBar(60, 33, 70, 1.8),

  cd_dvd_label: () =>
    circle(48, 30, 24.5, { fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    circle(48, 30, 21, { stroke: C.edge, width: 0.8 }) +
    circle(48, 30, 9.5, {
      fill: C.liner,
      stroke: C.edge,
      width: 0.9,
      extra: ' data-part="hole" stroke-dasharray="2.5 2"',
    }) +
    circle(48, 30, 5.2, { fill: C.hole }) +
    textBar(36, 13.5, 60, 2.2) +
    textBar(39, 46.5, 57, 2),

  oval_label: () =>
    rect(8, 9, 80, 42, { r: 2, fill: C.liner, stroke: C.edge, width: 1 }) +
    ellipse(48, 30, 33, 17, { fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    ellipse(48, 30, 29, 13.5, { stroke: C.edge, width: 0.8 }) +
    chars(48, 27.5, "ABC", 9.5) +
    textBar(36, 36, 60, 1.8),

  // Long leading strap, printed panel, short adhesive tail on its backing paper; no holes.
  wristband: () =>
    rect(2, 23, 30, 14, {
      r: 7,
      fill: C.body,
      stroke: C.edge,
      width: 1,
      extra: ' data-part="tail" data-side="leading"',
    }) +
    rect(78, 23, 16, 14, {
      r: 2,
      fill: C.liner,
      stroke: C.edge,
      width: 1,
      extra: ' data-part="tail" data-side="trailing"',
    }) +
    line(84, 25, 84, 35, C.edge, 0.9, ' stroke-dasharray="2 1.8"') +
    rect(28, 17, 52, 26, { r: 2.5, fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    miniQr(32, 23, 14) +
    textBar(50, 26, 75, 2.4) +
    textBar(50, 33.5, 70, 1.8),

  // Horizontal centre fold across a bridge between two round-ended side slots; back upside down.
  price_tag: () =>
    `<path data-part="notched-outline" d="M12.5 10H83.5Q86 10 86 12.5V23.2H72.8A6.8 6.8 0 0 0 72.8 36.8H86V47.5Q86 50 83.5 50H12.5Q10 50 10 47.5V36.8H23.2A6.8 6.8 0 0 0 23.2 23.2H10V12.5Q10 10 12.5 10Z" fill="${C.face}" stroke="${C.accent}" stroke-width="${LABEL_STROKE}" stroke-linejoin="round"/>` +
    line(31, 30, 65, 30, C.accent, 1, FOLD) +
    chars(48, 16.6, "¥99", 9.5) +
    upsideDown(38, 43.4, chars(38, 43.4, "ABC", 8)) +
    miniQr(67.5, 38.8, 9),

  // A small label folded along a horizontal centre line; the back half reads upside down.
  glasses_tag: () =>
    rect(14, 12, 68, 36, { r: 2.5, fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    line(15.5, 30, 80.5, 30, C.accent, 1, FOLD) +
    foldMark(11, 30, 1) +
    foldMark(85, 30, -1) +
    chars(48, 21, "ABC", 10) +
    upsideDown(48, 39, chars(48, 39, "¥299", 9.5)),

  // A plain badge with no zones; the clock says it stops being valid.
  self_expiring: () =>
    rect(10, 8, 72, 44, { r: 3, fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    circle(24, 24, 5, { fill: C.shade }) +
    `<path d="M15.5 39Q24 29.5 32.5 39Z" fill="${C.shade}"/>` +
    textBar(38, 21, 70, 2.6) +
    textBar(38, 29, 64, 1.8) +
    textBar(38, 36, 58, 1.6) +
    textBar(16, 45, 52, 1.6) +
    timerBadge(80, 47, 9.5),

  folder_index: () =>
    `<path d="M10 24H36L42 18H86V52H10Z" fill="${C.body}" stroke="${C.shade}" stroke-width="1.2"/>` +
    rect(24, 8, 48, 24, { r: 2, fill: C.face, stroke: C.accent, width: LABEL_STROKE }) +
    line(25.5, 20, 70.5, 20, C.accent, 1, ' data-part="fold" stroke-dasharray="3 2"') +
    chars(48, 14, "ABC", 8) +
    textBar(35, 26, 61, 1.8),
};

export const SPECIAL_SHAPE_ART_IDS: readonly string[] = Object.freeze(
  Object.keys(SPECIAL_SHAPE_SCENES),
);

/** Returns original 96x60 SVG markup for a special-shape style, or `null` when not a special-shape id. */
export function specialShapeStyleArt(
  styleId: string,
  { title = "" }: { readonly title?: string } = {},
): string | null {
  const draw = SPECIAL_SHAPE_SCENES[styleId];
  if (!draw) return null;
  const labelTitle = title || styleId;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 60" role="img" aria-label="${escAttr(labelTitle)}"><title>${escAttr(labelTitle)}</title>${draw()}</svg>`;
}
