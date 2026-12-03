// Illustrations of consumables, drawn by the platform. Colours come from the server catalogue
// (GET /api/supplies); no vendor artwork is stored or served.
import { esc } from './ui.js';

let catalogue = { manufacturers: [], note: '' };
export function setSupplies(value) { catalogue = value && Array.isArray(value.manufacturers) ? value : { manufacturers: [], note: '' }; }
export const supplies = () => catalogue;
const byCode = (list, code) => (Number.isInteger(code) && list?.find((entry) => entry.code === code)) || null;

export const KIND_TEXT = { tape: '标签带', fabric: '布带', ribbon: '缎带', flexible: '柔性标识带', tube: '热缩管', pvc_tube: 'PVC 套管', flag: '模切旗帜', self_laminating: '自覆膜带', stencil: '模板带', die_cut: '模切标签', die_cut_round: '圆形模切标签', die_cut_oval: '椭圆模切标签', folder: '文件夹标签', wristband: '腕带', price_tag: '价签', glasses: '眼镜标签', self_expiring: '自失效标签' };

/**
 * The look the server derives from a device status (`supply` of a printer, `appearance` of its loaded
 * media) in the form the drawing takes: `{ kind, kindName, widthMm, tape, text }`. Colours are
 * catalogue entries, or null where the device reports none.
 */
export function lookFrom(value) {
  if (!value || !Number.isFinite(value.width_mm)) return null;
  const centerHoleMm = Number.isFinite(value.center_hole_no_print_mm) && value.center_hole_no_print_mm > 0 ? value.center_hole_no_print_mm : null;
  return { kind: value.kind || 'tape', kindName: value.kind_name || null, widthMm: value.width_mm, centerHoleMm, tape: value.tape || null, text: value.text || null };
}
export const lookOfPrinter = (printer) => lookFrom(printer?.supply);

/** The look of a catalogue colour pair on a tape of the given width. */
export function lookOfCombination(maker, combination, widthMm = 12) {
  return { kind: combination.kind, kindName: null, widthMm, tape: byCode(maker.tape_colors, combination.tape), text: byCode(maker.text_colors, combination.text) };
}

// Catalogue entries that are not colours take no "底" / "字" suffix.
const NOT_A_COLOUR = /^(其他|不兼容|模板带|清洁带)/;
/** "白色" → "白底", "白色（热缩管）" → "白底（热缩管）", "透明" → "透明底". */
function tapeGround(name) {
  if (NOT_A_COLOUR.test(name)) return name;
  const [, base, note = ''] = name.match(/^([^（]*)(（.*）)?$/) || [null, name];
  return `${base.replace(/色$/, '')}底${note}`;
}
/** Tape and text colour of a look in words, e.g. "白底 / 黑色字"; the tape colour alone stays "白色". */
export function describeColours(look) {
  const tape = look?.tape?.name, text = look?.text?.name;
  if (!tape) return '';
  if (!text) return tape;
  return `${tapeGround(tape)} / ${text}${NOT_A_COLOUR.test(text) ? '' : '字'}`;
}
export function describeLook(look) {
  if (!look) return '';
  return [`${look.widthMm} mm`, look.kindName || KIND_TEXT[look.kind] || '', describeColours(look)].filter(Boolean).join(' · ');
}

let serial = 0;
const TOOTH = 2.4;
const luminance = (rgb) => { const v = parseInt(String(rgb).slice(1), 16); return (0.299 * (v >> 16) + 0.587 * ((v >> 8) & 255) + 0.114 * (v & 255)) / 255; };
function zigzag(x, top, bottom, direction) {
  const steps = Math.max(2, Math.round((bottom - top) / TOOTH)), step = (bottom - top) / steps;
  let d = '';
  for (let i = 1; i <= steps; i += 1) d += ` L${(x + (i % 2 ? direction * 1.6 : 0)).toFixed(2)} ${(top + step * i).toFixed(2)}`;
  return d;
}
/** Outline of the consumable inside a 120 × 48 box: `[path, x of the text centre, text width]`. */
function outline(kind, y, h) {
  const b = y + h, m = y + h / 2;
  switch (kind) {
    case 'fabric': return [`M10 ${y} H110${zigzag(110, y, b, 1)} H10${zigzag(10, b, y, -1)} Z`, 60, 92];
    case 'ribbon': return [`M8 ${y} H112 L105 ${m} L112 ${b} H8 L15 ${m} Z`, 60, 82];
    case 'tube': case 'pvc_tube': return [`M14 ${y} H106 A4 ${h / 2} 0 0 1 106 ${b} H14 A4 ${h / 2} 0 0 1 14 ${y} Z`, 58, 80];
    case 'flag': return [`M30 ${y} H108 a2 2 0 0 1 2 2 V${b - 2} a2 2 0 0 1 -2 2 H30 Z`, 70, 70];
    default: return [`M10 ${y} H108 a2 2 0 0 1 2 2 V${b - 2} a2 2 0 0 1 -2 2 H10 a2 2 0 0 1 -2 -2 V${y + 2} a2 2 0 0 1 2 -2 Z`, 60, 92];
  }
}

// Cut labels come on a backing liner: the drawing is the liner with two labels (or one strap) on it.
const ON_LINER = new Set(['die_cut', 'die_cut_round', 'die_cut_oval', 'wristband', 'price_tag', 'glasses', 'self_expiring']);
const LINER = '#efe9da', EDGE = ' stroke="currentColor" stroke-opacity=".22" stroke-width=".6"';
const f = (n) => Number(n.toFixed(2));
const corners = (r) => [`a${r} ${r} 0 0 1 ${r} ${r}`, `a${r} ${r} 0 0 1 -${r} ${r}`, `a${r} ${r} 0 0 1 -${r} -${r}`, `a${r} ${r} 0 0 1 ${r} -${r}`];
// Fold lines are light on a dark label and dark on a light one.
const crease = (base) => (luminance(base) < 0.45 ? ' stroke="#ffffff" stroke-opacity=".6"' : ' stroke="#1f2630" stroke-opacity=".45"');
const foldLine = (x1, y1, x2, y2, base) => `<path data-part="fold" d="M${f(x1)} ${f(y1)} L${f(x2)} ${f(y2)}" fill="none"${crease(base)} stroke-width=".7" stroke-dasharray="2 1.4"/>`;

/**
 * The cut labels of a liner-backed kind: `{ marks, x, y, th, room }`, i.e. the shapes and where the
 * sample text fits (centre, height and width available). Shapes are a sketch of the kind's most
 * telling feature, not to scale.
 */
function onLiner(kind, y, h, mm, base, id, centerHoleMm) {
  const m = y + h / 2, fill = ` fill="${esc(base)}"`, lh = h - 6, top = y + 3, bottom = top + lh;
  const [ne, se, sw, nw] = corners(1.5);
  const pair = (draw) => [36, 84].map(draw).join('');
  switch (kind) {
    case 'die_cut_round': {
      // Draw a centre hole only when the supply explicitly reports a centre-hole diameter.
      const r = Math.max(4, lh / 2), holeMm = Number(centerHoleMm);
      const hole = Number.isFinite(holeMm) && holeMm > 0 ? Math.min(r * 0.6, Math.max(r * 0.2, r * (holeMm / Math.max(mm, holeMm)))) : 0;
      const marks = pair((cx) => `<circle cx="${cx}" cy="${f(m)}" r="${f(r)}"${fill}${EDGE}/>${hole ? `<circle data-part="hole" cx="${cx}" cy="${f(m)}" r="${f(hole)}" fill="${LINER}"${EDGE}/>` : ''}`);
      return hole ? { marks, x: 36, y: m - (r + hole) / 2, th: r - hole, room: r * 1.2 } : { marks, x: 36, y: m, th: h, room: r * 1.3 };
    }
    case 'die_cut_oval': {
      const ry = Math.max(4, lh / 2), rx = Math.min(23, ry * 1.5);
      return { marks: [34, 86].map((cx) => `<ellipse cx="${cx}" cy="${f(m)}" rx="${f(rx)}" ry="${f(ry)}"${fill}${EDGE}/>`).join(''), x: 34, y: m, th: h, room: rx * 1.35 };
    }
    case 'wristband': {
      // A printed panel between a leading tail with fastening holes and a shorter trailing tail.
      const t = (h - 4) * 0.62, yt = m - t / 2, yb = m + t / 2, e = t / 2, hi = y + 2, lo = y + h - 2;
      const d = `M${f(10 + e)} ${f(yt)} H38 C41 ${f(yt)} 40 ${f(hi)} 43 ${f(hi)} H95 C98 ${f(hi)} 97 ${f(yt)} 100 ${f(yt)} H${f(110 - e)} A${f(e)} ${f(e)} 0 0 1 ${f(110 - e)} ${f(yb)} H100 C97 ${f(yb)} 98 ${f(lo)} 95 ${f(lo)} H43 C40 ${f(lo)} 41 ${f(yb)} 38 ${f(yb)} H${f(10 + e)} A${f(e)} ${f(e)} 0 0 1 ${f(10 + e)} ${f(yt)} Z`;
      const holes = [18, 24, 30].map((cx) => `<circle data-part="hole" cx="${cx}" cy="${f(m)}" r="${f(Math.min(1.5, t * 0.13))}" fill="${LINER}"${EDGE}/>`).join('');
      return { marks: `<path d="${d}"${fill}${EDGE}/>${holes}`, x: 69, y: m, th: h - 4, room: 48 };
    }
    case 'price_tag': {
      // Two panels joined by a narrow bridge: deep notches on both edges at the centre fold.
      const lw = Math.min(34, lh * 0.72), a = lw * 5 / 26, nd = lh * 20.5 / 57;
      const marks = pair((cx) => {
        const x0 = cx - lw / 2, x1 = cx + lw / 2;
        const d = `M${f(x0 + 1.5)} ${f(top)} H${f(cx - a)} V${f(top + nd - a)} A${f(a)} ${f(a)} 0 0 0 ${f(cx + a)} ${f(top + nd - a)} V${f(top)} H${f(x1 - 1.5)} ${ne} V${f(bottom - 1.5)} ${se} H${f(cx + a)} V${f(bottom - nd + a)} A${f(a)} ${f(a)} 0 0 0 ${f(cx - a)} ${f(bottom - nd + a)} V${f(bottom)} H${f(x0 + 1.5)} ${sw} V${f(top + 1.5)} ${nw} Z`;
        return `<path d="${d}"${fill}${EDGE}/>${foldLine(cx, top + nd, cx, bottom - nd, base)}`;
      });
      return { marks, x: 36, y: m, th: lh * 0.3, room: lw };
    }
    case 'glasses': {
      // A small label folded at the centre, its back half shown turned away.
      const lw = Math.min(40, lh * 0.9), inset = Math.min(2.4, lh * 0.08), flap = lw * 0.41;
      const marks = pair((cx) => {
        const back = `M${f(cx)} ${f(top)} L${f(cx + flap)} ${f(top + inset)} V${f(bottom - inset)} L${f(cx)} ${f(bottom)} Z`;
        return `<path d="M${f(cx)} ${f(top)} H${f(cx - lw / 2 + 1.5)} a1.5 1.5 0 0 0 -1.5 1.5 V${f(bottom - 1.5)} a1.5 1.5 0 0 0 1.5 1.5 H${f(cx)} Z"${fill}${EDGE}/><path d="${back}"${fill}${EDGE}/><path data-part="flap" d="${back}" fill="#000000" fill-opacity=".14"/><path data-part="fold" d="M${f(cx)} ${f(top)} V${f(bottom)}"${crease(base)} stroke-width=".7"/>`;
      });
      return { marks, x: 36 - lw / 4, y: m, th: lh, room: lw * 0.37 };
    }
    case 'self_expiring': {
      // Stripes that show once the label has expired, along its lower part.
      const hi = y + 2, sh = h - 4, s = hi + sh * 0.6;
      const marks = [14, 62].map((x0) => `<rect x="${x0}" y="${hi}" width="42" height="${sh}" rx="2.5"${fill}${EDGE}/><path data-part="expiry" d="M${x0} ${f(s)} H${x0 + 42} V${f(hi + sh - 2.5)} a2.5 2.5 0 0 1 -2.5 2.5 H${x0 + 2.5} a2.5 2.5 0 0 1 -2.5 -2.5 Z" fill="url(#${id}-expire)"/>`).join('');
      return { marks, x: 35, y: hi + sh * 0.3, th: sh * 0.55, room: 36 };
    }
    default:
      return { marks: [14, 62].map((x) => `<rect x="${x}" y="${y + 2}" width="42" height="${h - 4}" rx="2.5"${fill}${EDGE}/>`).join(''), x: 36, y: m, th: h, room: 92 };
  }
}

/**
 * SVG markup of a consumable. `look` is what `lookOfPrinter` or `lookOfCombination` returns; `width`
 * is the rendered width in CSS pixels (the drawing keeps its 5:2 proportion).
 */
export function supplyArt(look, { width = 120, sample = 'Abc', label = '' } = {}) {
  const id = `supply-art-${serial += 1}`, kind = look?.kind || 'tape';
  const mm = Number(look?.widthMm) || 12, thin = kind === 'pvc_tube';
  const h = Math.min(42, Math.max(thin ? 6 : 9, 7 + mm * 0.72)), y = (48 - h) / 2;
  const finish = look?.tape ? look.tape.finish : 'other', base = look?.tape?.rgb || '#d5d9df';
  const clear = finish === 'clear' || finish === 'matte_clear', unknown = finish === 'other' || finish === 'special';
  const [d, centre, room] = outline(kind, y, h), liner = ON_LINER.has(kind);
  // Folder tape folds along its length over the tab; the sample sits on the front half.
  const centerHoleMm = look?.centerHoleMm ?? look?.center_hole_no_print_mm ?? null;
  const place = liner ? onLiner(kind, y, h, mm, base, id, centerHoleMm)
    : kind === 'folder' ? { marks: `<rect x="8" y="${y + h / 2}" width="104" height="${h / 2}" fill="#000000" fill-opacity=".08" clip-path="url(#${id}-clip)"/>${foldLine(10, y + h / 2, 110, y + h / 2, base)}`, x: centre, y: y + h * 0.27, th: h * 0.46, room }
      : { marks: '', x: kind === 'self_laminating' ? 31 : centre, y: y + h / 2, th: h, room };
  // An unknown colour is drawn neutral and hatched, without sample text.
  const letters = unknown ? '' : sample, size = Math.min(15, place.th * 0.62, place.room / (letters.length * 0.62 || 1));
  const ink = unknown || look?.text?.finish === 'other' ? null : look?.text?.rgb || null;
  // Light text on a light or clear tape keeps a thin outline; light text on clear uses a dark checker ground.
  const darkCheck = Boolean(clear && ink && luminance(ink) > 0.78);
  const darkBase = !clear && luminance(base) < 0.45;
  const faint = ink && (darkCheck || Math.abs(luminance(ink) - (clear ? 0.9 : luminance(base))) < 0.25);
  const layers = [];
  if (clear) layers.push(`<path d="${d}" fill="url(#${id}-check)"/>`);
  layers.push(`<path d="${d}" fill="${esc(base)}"${clear ? ' fill-opacity=".45"' : ''}/>`);
  if (unknown) layers.push(`<path d="${d}" fill="url(#${id}-hatch)"/>`);
  if (kind === 'fabric') layers.push(`<path d="${d}" fill="url(#${id}-weave)"/>`);
  if (kind === 'self_laminating') layers.push(`<rect x="52" y="${y}" width="60" height="${h}" fill="url(#${id}-check)" clip-path="url(#${id}-clip)"/>`, `<rect x="52" y="${y}" width="60" height="${h}" fill="#ffffff" fill-opacity=".35" clip-path="url(#${id}-clip)"/>`);
  if (finish === 'metallic' || kind === 'ribbon') layers.push(`<path d="${d}" fill="url(#${id}-sheen)"/>`);
  if (finish === 'fluorescent') layers.push(`<path d="${d}" fill="url(#${id}-glow)"/>`);
  if (kind === 'tube' || kind === 'pvc_tube') layers.push(`<path d="${d}" fill="url(#${id}-round)"/>`, `<ellipse cx="106" cy="${y + h / 2}" rx="3" ry="${Math.max(1, h / 2 - 1.2)}" fill="#1f2630" fill-opacity=".55"/>`);
  else if (finish === 'plain' || finish === 'fluorescent' || clear && finish !== 'matte_clear') layers.push(`<path d="${d}" fill="url(#${id}-gloss)"/>`);
  if (kind === 'flag') layers.unshift(`<rect x="24" y="3" width="7" height="42" rx="3.5" fill="#8b95a3"/><rect x="25.5" y="3" width="2" height="42" rx="1" fill="#ffffff" fill-opacity=".35"/>`);
  if (liner) layers.splice(0, layers.length, `<path d="${d}" fill="${LINER}"/>`);
  layers.push(place.marks);
  const strokeAttr = faint
    ? (darkCheck
      ? ' stroke="#1f2630" stroke-opacity=".8" stroke-width="1.1" paint-order="stroke"'
      : darkBase
        ? ' stroke="#e5eaf0" stroke-opacity=".95" stroke-width="1.3" paint-order="stroke"'
        : ' stroke="#2b3340" stroke-opacity=".8" stroke-width=".9" paint-order="stroke"')
    : '';
  const text = ink && letters ? `<text x="${f(place.x)}" y="${f(place.y)}" text-anchor="middle" dominant-baseline="central" font-family="'Segoe UI','Noto Sans SC',system-ui,sans-serif" font-weight="700" font-size="${size.toFixed(1)}" fill="${esc(ink)}"${strokeAttr} clip-path="url(#${id}-clip)">${esc(letters)}</text>` : '';
  const checkBg = darkCheck ? '#323a45' : '#ffffff';
  const checkFg = darkCheck ? '#485362' : '#cfd5dd';
  return `<svg class="supply-art" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 48" width="${width}" height="${(width * 0.4).toFixed(1)}" role="img" aria-label="${esc(label || describeLook(look) || '耗材')}"><defs>
<clipPath id="${id}-clip"><path d="${d}"/></clipPath>
<pattern id="${id}-check" width="8" height="8" patternUnits="userSpaceOnUse"><rect width="8" height="8" fill="${checkBg}"/><path d="M0 0h4v4H0zM4 4h4v4H4z" fill="${checkFg}"/></pattern>
<pattern id="${id}-hatch" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="2.2" height="6" fill="#7b8696" fill-opacity=".28"/></pattern>
<pattern id="${id}-weave" width="3" height="3" patternUnits="userSpaceOnUse"><path d="M0 .5h3M.5 0v3" stroke="#000000" stroke-opacity=".11" stroke-width=".5"/><path d="M0 2h3M2 0v3" stroke="#ffffff" stroke-opacity=".22" stroke-width=".5"/></pattern>
<linearGradient id="${id}-gloss" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff" stop-opacity=".5"/><stop offset=".42" stop-color="#ffffff" stop-opacity="0"/><stop offset="1" stop-color="#000000" stop-opacity=".1"/></linearGradient>
<linearGradient id="${id}-sheen" x1="0" y1="0" x2="1" y2=".35"><stop offset="0" stop-color="#000000" stop-opacity=".12"/><stop offset=".3" stop-color="#ffffff" stop-opacity=".6"/><stop offset=".5" stop-color="#000000" stop-opacity=".1"/><stop offset=".72" stop-color="#ffffff" stop-opacity=".42"/><stop offset="1" stop-color="#000000" stop-opacity=".16"/></linearGradient>
<radialGradient id="${id}-glow" cx=".5" cy=".5" r=".7"><stop offset="0" stop-color="#ffffff" stop-opacity=".4"/><stop offset="1" stop-color="#ffffff" stop-opacity="0"/></radialGradient>
<linearGradient id="${id}-round" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000000" stop-opacity=".1"/><stop offset=".22" stop-color="#ffffff" stop-opacity=".6"/><stop offset=".5" stop-color="#ffffff" stop-opacity="0"/><stop offset="1" stop-color="#000000" stop-opacity=".3"/></linearGradient>
${kind === 'self_expiring' ? `<pattern id="${id}-expire" width="4" height="4" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="1.7" height="4" fill="#d8402f" fill-opacity=".75"/></pattern>\n` : ''}</defs>${layers.join('')}${liner ? '' : `<path d="${d}" fill="none" stroke="currentColor" stroke-opacity=".3" stroke-width=".8"${clear ? ' stroke-dasharray="2.5 1.8"' : ''}/>`}${text}</svg>`;
}
