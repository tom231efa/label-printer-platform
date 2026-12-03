// 2.5D illustrations for the label styles that wrap, loop or sleeve around a cable. Original art.
//
// Projection: each cable is drawn in its own local frame, axis along +x, centred on y = 0, and the frame
// is then turned into place. The +x end faces the viewer: its end face is a full ellipse (width E × height)
// and every ring around the cylinder shows its near half bulging back towards −x. Light comes from the
// upper left of the screen, so the side of a cylinder facing up (or left, on an upright cable) is lit.
import { C, LABEL_STROKE, n, path, line, chars } from './label-style-art-parts.js';

const E = 0.4;
const TONES = {
  cable: [C.cableLight, C.cable, C.cableDark],
  cable2: [C.cable2Light, C.cable2, C.cable2Dark],
  label: [C.face, C.face, C.faceShade],
  metal: [C.body, C.shade, C.hole],
  // A label looped round an upright cable: lit on the left, turning away on the right, then the flat flag.
  loop: { stops: [[0, C.face], ['.55', C.face], ['.85', C.faceShade], [1, C.face]] },
};

/**
 * Shading gradients for one drawing; ids carry the style prefix so many drawings can share a page. A tone
 * is [light, base, dark] shaded across a cylinder lying in its local frame (top lit), or { stops } for a
 * left-to-right ramp in screen space.
 */
function shading(prefix, tones) {
  const stop = ([offset, colour]) => `<stop offset="${offset}" stop-color="${colour}"/>`;
  const defs = Object.entries(tones).map(([name, tone]) => {
    const across = Array.isArray(tone);
    const stops = across ? [[0, tone[1]], ['.3', tone[0]], ['.62', tone[1]], [1, tone[2]]] : tone.stops;
    return `<linearGradient id="${prefix}-${name}" x1="0" y1="0" x2="${across ? 0 : 1}" y2="${across ? 1 : 0}">${stops.map(stop).join('')}</linearGradient>`;
  }).join('');
  return { defs: `<defs>${defs}</defs>`, url: (name) => `url(#${prefix}-${name})` };
}

const frame = (x, y, angle, body) => `<g transform="translate(${x} ${y}) rotate(${angle})">${body}</g>`;
const ellipse = (cx, cy, rx, ry, fill, stroke = '', width = 1) =>
  `<ellipse cx="${n(cx)}" cy="${n(cy)}" rx="${n(rx)}" ry="${n(ry)}" fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${width}"` : ''}/>`;

/** Outline of a cylinder from x0 (far end) to x1 (near end). */
const cylinderPath = (x0, x1, r, y = 0) => {
  const ex = n(E * r), t = n(y - r), u = n(y + r);
  return `M${n(x0)} ${t}H${n(x1)}A${ex} ${n(r)} 0 0 1 ${n(x1)} ${u}H${n(x0)}A${ex} ${n(r)} 0 0 1 ${n(x0)} ${t}Z`;
};

/** The near half of a cylinder between two rings at x = a and x = b. */
const bandPath = (a, b, r) => {
  const ex = n(E * r);
  return `M${n(a)} ${n(-r)}A${ex} ${n(r)} 0 0 0 ${n(a)} ${n(r)}H${n(b)}A${ex} ${n(r)} 0 0 1 ${n(b)} ${n(-r)}Z`;
};

/** A cut cable: shaded body and an end face with the conductor showing. */
function cable(x0, x1, r, fill, tone) {
  return path(cylinderPath(x0, x1, r), fill)
    + ellipse(x1, 0, E * r, r, TONES[tone][0])
    + ellipse(x1, 0, E * r * 0.5, r * 0.5, C.shade);
}

/** A label wrapped round a cylinder of radius r between x = a and x = b. */
const wrappedLabel = (a, b, r, fill) => path(bandPath(a, b, r), fill, C.accent, LABEL_STROKE);

/**
 * A wrapped label whose free end runs along the lower silhouette and whose corner by x = b lifts off in a
 * smooth curl, showing the adhesive side. The band stops short of the corner along the curl's root.
 */
function peelingLabel(a, b, r, fill) {
  const ex = n(E * r), py = n(r - 3.8), px = n(b - E * Math.sqrt(r * r - py * py));
  const root = `Q${b - 4} ${n(r - 0.3)} ${px} ${py}`;
  const band = `M${a} ${-r}A${ex} ${r} 0 0 0 ${a} ${r}H${b - 9}${root}A${ex} ${r} 0 0 1 ${b} ${-r}Z`;
  const curl = `M${b - 9} ${r}C${b - 7} ${n(r + 10)} ${b + 7} ${n(r + 9)} ${px} ${py}Q${b - 4} ${n(r - 0.3)} ${b - 9} ${r}Z`;
  return { band: path(band, fill, C.accent, LABEL_STROKE), curl: path(curl, C.liner, C.accent, LABEL_STROKE) };
}

/**
 * A printed sleeve of radius R from x = a to x = b, slid over a cable; its open near end shows the wall and,
 * when the sleeve is loose, the dark gap round the cable.
 */
const sleeve = (a, b, R, fill, gap = 0) => path(cylinderPath(a, b, R), fill, C.accent, LABEL_STROKE)
  + ellipse(b, 0, E * R, R, C.face, C.accent, LABEL_STROKE) + (gap ? ellipse(b, 0, E * (R - gap), R - gap, C.hole) : '');

/** Laminating film: the accent colour, see-through. */
const film = (d) => path(d, C.accent, C.accent, 1, ' fill-opacity=".24"');

/**
 * Text printed along the axis on a cylinder, on the line `deg` degrees round from the top (90° faces the
 * viewer). The line follows the near-side rings and is squashed as the surface turns away.
 */
function surfaceText(cx, r, deg, text, size) {
  const t = deg * Math.PI / 180, s = Math.sin(t);
  return `<g transform="translate(${n(cx - E * r * s)} ${n(-r * Math.cos(t))}) scale(1 ${n(s)})">${chars(0, 0, text, size)}</g>`;
}

/**
 * A label looped once round an upright cable (centre cx, radius r) between screen rows top and bottom,
 * whose two ends meet on the right at x = joint. `inside` is the far layer's adhesive side seen through the
 * loop's opening (drawn before the cable); `front` and `back` are the near layer's upper and lower edges,
 * run left to right and right to left, for the caller to join through its flag. Rings on an upright cable
 * bulge downwards: its upper end faces the viewer.
 */
function loopParts(cx, r, top, bottom, joint) {
  const ry = n(E * r), k = n(r * 0.55), j = n((joint - cx) * 0.45);
  // From the left silhouette round the near (or far) side to the joint, as a smooth curve.
  const edge = (y, near) => `A${r} ${ry} 0 0 ${near ? 0 : 1} ${cx} ${n(y + (near ? ry : -ry))}`
    + `C${n(cx + k)} ${n(y + (near ? ry : -ry))} ${n(joint - j)} ${y} ${joint} ${y}`;
  const back = (y) => `C${n(joint - j)} ${y} ${n(cx + k)} ${n(y + ry)} ${cx} ${n(y + ry)}A${r} ${ry} 0 0 1 ${n(cx - r)} ${y}`;
  return {
    inside: path(`M${n(cx - r)} ${top}${edge(top, false)}${back(top)}Z`, C.liner, C.accent, 0.8),
    front: `M${n(cx - r)} ${top}${edge(top, true)}`,
    back: back(bottom),
  };
}

/** A label looped on an upright cable and run out into a flag: `flag` continues the outline from the
 * joint's upper end round to its lower end. */
function loopedFlag(g, cx, r, top, bottom, joint, flag, cableArt) {
  const loop = loopParts(cx, r, top, bottom, joint);
  const outline = `${loop.front}${flag}H${joint}${loop.back}Z`;
  return loop.inside + cableArt + path(outline, C.face)
    + path(`${loop.front}V${bottom}${loop.back}Z`, g.url('loop'))
    + path(outline, 'none', C.accent, LABEL_STROKE);
}

/** A small curved arrow in the accent colour, from (x1, y1) bowing through (qx, qy) to (x2, y2). */
function curvedArrow(x1, y1, qx, qy, x2, y2) {
  const dx = x2 - qx, dy = y2 - qy, len = Math.hypot(dx, dy), ux = dx / len, uy = dy / len;
  const head = (s) => `${n(x2 - ux * 4 + s * uy * 3)} ${n(y2 - uy * 4 - s * ux * 3)}`;
  return path(`M${x1} ${y1}Q${qx} ${qy} ${n(x2 - ux * 2)} ${n(y2 - uy * 2)}`, 'none', C.accent, 1.5)
    + path(`M${head(1)}L${x2} ${y2}L${head(-1)}Z`, C.accent, C.accent, 1);
}

// --- Scenes ----------------------------------------------------------------------------------------

export const CABLE_SCENES = {
  cable_wrap() {
    const g = shading('cable_wrap', { cable: TONES.cable2, label: TONES.label });
    const rb = 9, a = -13, b = 12, label = peelingLabel(a, b, rb, g.url('label'));
    // Repeated lines of text follow the curve: each sits on its own line round the cable.
    return g.defs + frame(47, 28, -22, cable(-38, 36, 8.3, g.url('cable'), 'cable2') + label.band
      + [50, 90, 130].map((deg) => surfaceText((a + b) / 2 - 1, rb, deg, '01A', 5.8)).join('') + label.curl);
  },

  cable_flag() {
    const g = shading('cable_flag', { cable: TONES.cable, loop: TONES.loop });
    const top = 17, bottom = 39;
    // The tape runs straight on from the loop: both layers pressed together, square end.
    const flag = `H86Q88 ${top} 88 ${top + 2}V${bottom - 2}Q88 ${bottom} 86 ${bottom}`;
    return g.defs + loopedFlag(g, 19, 6.4, top, bottom, 30, flag, frame(19, 30, -90, cable(-23, 23, 5.4, g.url('cable'), 'cable')))
      + chars(59, 28, '01A', 11);
  },

  diecut_flag() {
    const g = shading('diecut_flag', { cable: TONES.cable2, loop: TONES.loop });
    // The narrow unprinted tail loops round the cable and meets the much wider pre-cut face at its trailing
    // edge. The face is shown open, before folding: a horizontal fold line splits it into a front panel
    // and a back panel printed upside down, so both read upright once folded.
    const top = 25.5, bottom = 34.5, joint = 24, fx = 33, fx2 = 92, fy = 15, fy2 = 45, rk = 2.5, neck = 2;
    const mid = (fy + fy2) / 2, cx = (fx + fx2) / 2;
    const face = `H${fx - neck}Q${fx} ${top} ${fx} ${top - neck}V${fy + rk}Q${fx} ${fy} ${fx + rk} ${fy}`
      + `H${fx2 - rk}Q${fx2} ${fy} ${fx2} ${fy + rk}V${fy2 - rk}Q${fx2} ${fy2} ${fx2 - rk} ${fy2}H${fx + rk}Q${fx} ${fy2} ${fx} ${fy2 - rk}`
      + `V${bottom + neck}Q${fx} ${bottom} ${fx - neck} ${bottom}`;
    return g.defs + loopedFlag(g, 15, 6.4, top, bottom, joint, face, frame(15, 30, -90, cable(-23, 23, 5.4, g.url('cable'), 'cable2')))
      + line(fx + 2, mid, fx2 - 2, mid, C.accent, 1, ' stroke-dasharray="2.6 1.8"')
      + chars(cx, mid - 7.3, '01A', 11)
      + chars(cx, mid + 7.3, '01A', 11, ` transform="rotate(180 ${cx} ${mid + 7.3})"`);
  },

  self_laminating() {
    const g = shading('self_laminating', { cable: TONES.cable, label: TONES.label });
    const r = 8, rb = 8.7, rf = rb, a = -12, b = 12, c = 72 * Math.PI / 180;
    const cy = n(-rf * Math.cos(c)), cs = n(E * rf * Math.sin(c)), ex = n(E * rf), top = n(-rf - 8), lean = 5;
    // Film already wrapped: from the lower silhouette up the near side to the contact line, over the print.
    const stuck = `M${a} ${rf}A${ex} ${rf} 0 0 1 ${n(a - cs)} ${cy}H${n(b - cs)}A${ex} ${rf} 0 0 0 ${b} ${rf}Z`;
    // The rest of the film still stands off the cable: it rises from the contact line, bending back
    // towards the top of the cable, ready to roll over it.
    const side = (x) => `${n(x - cs)} ${cy}C${n(x - cs)} ${n(cy - 7)} ${x + lean - 1} ${n(top + 3)} ${x + lean} ${top}`;
    const loose = `M${side(a)}H${b + lean}`
      + `C${b + lean - 1} ${n(top + 3)} ${n(b - cs)} ${n(cy - 7)} ${n(b - cs)} ${cy}Z`;
    return g.defs + frame(48, 34, -22, cable(-36, 36, r, g.url('cable'), 'cable')
      + wrappedLabel(a, b, rb, g.url('label')) + surfaceText(-0.5, rb, 112, '01A', 7)
      + film(stuck) + film(loose) + line(n(a - cs), cy, n(b - cs), cy, C.accent, 1.3)
      + curvedArrow(b + lean + 2, n(top + 1), b + 15, n(top - 2), b + 15, n(-rf - 2)));
  },

  heat_shrink() {
    const g = shading('heat_shrink', { cable: TONES.cable, tube: TONES.label });
    const r = 4.5, R = 8.5, a = -16, b = 18;
    return g.defs + frame(48, 30, -22, cable(-42, a + 2, r, g.url('cable'), 'cable')
      + sleeve(a, b, R, g.url('tube'), 1.4)
      + cable(b, 40, r, g.url('cable'), 'cable')
      + surfaceText(-1, R, 90, '01A', 8));
  },

  pvc_tube() {
    const g = shading('pvc_tube', { cable: TONES.cable, tube: TONES.label, metal: TONES.metal });
    const R = 5, r = 2.5, a = -15, b = 6;
    return g.defs + [16.5, 30.5, 44.5].map((y, i) => frame(43, y, -10, cable(-36, a + 2, r, g.url('cable'), 'cable')
      + sleeve(a, b, R, g.url('tube'))
      + cable(b, 25, r, g.url('cable'), 'cable')
      + path(cylinderPath(23, 30, 3.1), g.url('metal'))
      + path('M29 -1.7H35V1.7H29Z', C.shade)
      + `<circle cx="38.6" cy="0" r="4" fill="none" stroke="${C.shade}" stroke-width="2.4"/>`
      + surfaceText(-4.5, R, 90, `A0${i + 1}`, 6.6))).join('');
  },
};
