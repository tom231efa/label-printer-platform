// Screen-only tape & ink colour preview for the label editor canvas.
// All colour resolution and pixel tinting live here so `renderDocument()` output for printing,
// monochrome preview, PNG export and PDF export stays bit-for-bit unchanged.
import { parseHexRgb, rgbLuminance } from './editor-overlay-palette.js';
import { describeColours, lookFrom } from './supply-art.js';

export const DEFAULT_TAPE_PREVIEW = Object.freeze({
  active: false,
  isClear: false,
  darkSurface: false,
  tapeRgb: '#ffffff',
  inkRgb: '#000000',
  finish: 'plain',
  checkerLight: Object.freeze([245, 247, 250]),
  checkerDark: Object.freeze([227, 232, 238]),
  label: '',
});

function normalizeHex(hex) {
  return String(hex || '').trim().toLowerCase();
}

function isUsableColor(entry) {
  if (!entry || typeof entry !== 'object') return false;
  if (entry.finish === 'other' || entry.finish === 'special') return false;
  return parseHexRgb(entry.rgb) !== null;
}

function blendRgb(base, tint, alpha) {
  const inv = 1 - alpha;
  return [
    Math.round(base[0] * inv + tint[0] * alpha),
    Math.round(base[1] * inv + tint[1] * alpha),
    Math.round(base[2] * inv + tint[2] * alpha),
  ];
}

function extractLook(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const standard = lookFrom(raw);
  if (standard) return standard;
  if (raw.tape || raw.text) {
    return {
      kind: raw.kind || 'tape',
      kindName: raw.kind_name || null,
      widthMm: Number.isFinite(raw.width_mm) ? raw.width_mm : null,
      tape: raw.tape || null,
      text: raw.text || null,
    };
  }
  return null;
}

/**
 * Resolves the screen canvas colour palette from the selected printer and its loaded consumable.
 * Returns `DEFAULT_TAPE_PREVIEW` (`active: false`) when preview is disabled, no printer is selected,
 * the printer is disabled or offline, or consumable colours are unreported / special / "other".
 */
export function resolveTapePreview({ printer = null, capabilities = null, look = null, enabled = true } = {}) {
  if (!enabled) return DEFAULT_TAPE_PREVIEW;
  if (printer) {
    if (printer.enabled === false || printer.status === 'offline') return DEFAULT_TAPE_PREVIEW;
  }

  let resolvedLook = extractLook(look);
  if (!resolvedLook && printer) {
    resolvedLook = extractLook(printer.supply);
  }
  if (!resolvedLook && capabilities?.loaded_media?.appearance) {
    const capMatchesPrinter = !printer || !capabilities.printer_id || capabilities.printer_id === printer.id;
    if (capMatchesPrinter) resolvedLook = extractLook(capabilities.loaded_media.appearance);
  }
  if (!resolvedLook) return DEFAULT_TAPE_PREVIEW;

  const validTape = isUsableColor(resolvedLook.tape) ? resolvedLook.tape : null;
  const validText = isUsableColor(resolvedLook.text) ? resolvedLook.text : null;
  if (!validTape && !validText) return DEFAULT_TAPE_PREVIEW;

  const finish = validTape ? (validTape.finish || 'plain') : 'plain';
  const isClear = finish === 'clear' || finish === 'matte_clear';
  const tapeRgb = validTape ? normalizeHex(validTape.rgb) : '#ffffff';
  const tapeVec = parseHexRgb(tapeRgb) || [255, 255, 255];

  let inkRgb;
  if (validText) {
    inkRgb = normalizeHex(validText.rgb);
    // Avoid invisible white-on-white when only white text is known without a tape colour.
    if (!validTape && rgbLuminance(parseHexRgb(inkRgb)) > 0.92) return DEFAULT_TAPE_PREVIEW;
  } else {
    inkRgb = !isClear && rgbLuminance(tapeVec) < 0.35 ? '#ffffff' : '#000000';
  }
  const inkVec = parseHexRgb(inkRgb) || [0, 0, 0];
  const label = describeColours({ tape: validTape, text: validText });

  // Standard white-on-black / white-paper black-ink needs no screen tinting pass.
  const isStandardWhiteBlack = !isClear
    && tapeRgb === '#ffffff'
    && (inkRgb === '#000000' || inkRgb === '#111111');
  if (isStandardWhiteBlack) {
    return {
      ...DEFAULT_TAPE_PREVIEW,
      label,
    };
  }

  // Light ink (e.g. white text on clear tape) uses a slightly deeper pale checkerboard so text stays readable.
  const lightInkOnClear = isClear && rgbLuminance(inkVec) > 0.82;
  const baseLight = lightInkOnClear ? [216, 222, 230] : [245, 247, 250];
  const baseDark = lightInkOnClear ? [196, 204, 214] : [227, 232, 238];
  const tintWeight = lightInkOnClear ? 0.18 : (finish === 'matte_clear' ? 0.22 : 0.28);

  return {
    active: true,
    isClear,
    darkSurface: !isClear && rgbLuminance(tapeVec) < 0.35,
    tapeRgb,
    inkRgb,
    finish,
    checkerLight: blendRgb(baseLight, tapeVec, tintWeight),
    checkerDark: blendRgb(baseDark, tapeVec, tintWeight),
    label,
  };
}

/**
 * Pure pixel mapper for monochrome thermal tape preview.
 * Maps white pixels (no ink) to the tape ground (solid colour or pale checkerboard for clear tapes),
 * black pixels (full ink) to the tape's text/ink colour, and intermediate luminance linearly.
 * Does not mutate the input buffer.
 */
export function tintMonochromeBuffer(rgba, width, height, preview, { cellPx = 8 } = {}) {
  const w = Math.trunc(Number(width));
  const h = Math.trunc(Number(height));
  if (!rgba || w < 1 || h < 1 || rgba.length !== w * h * 4) {
    throw new Error('画布数据无效');
  }
  const out = new Uint8ClampedArray(rgba);
  if (!preview?.active) return out;

  const ink = parseHexRgb(preview.inkRgb) || [0, 0, 0];
  const inkR = ink[0], inkG = ink[1], inkB = ink[2];

  if (preview.isClear) {
    const cell = Math.max(2, Math.round(Number(cellPx) || 8));
    const c0 = preview.checkerLight || [245, 247, 250];
    const c1 = preview.checkerDark || [227, 232, 238];
    for (let y = 0; y < h; y++) {
      const cy = Math.floor(y / cell);
      const rowOffset = y * w;
      for (let x = 0; x < w; x++) {
        const o = (rowOffset + x) * 4;
        const luma = (77 * out[o] + 150 * out[o + 1] + 29 * out[o + 2] + 128) >> 8;
        const inkAmt = 255 - luma;
        const bg = ((Math.floor(x / cell) + cy) & 1) === 0 ? c0 : c1;
        const r = bg[0] * luma + inkR * inkAmt + 128;
        const g = bg[1] * luma + inkG * inkAmt + 128;
        const b = bg[2] * luma + inkB * inkAmt + 128;
        out[o] = (r + (r >> 8)) >> 8;
        out[o + 1] = (g + (g >> 8)) >> 8;
        out[o + 2] = (b + (b >> 8)) >> 8;
        out[o + 3] = 255;
      }
    }
    return out;
  }

  const bg = parseHexRgb(preview.tapeRgb) || [255, 255, 255];
  const bgR = bg[0], bgG = bg[1], bgB = bg[2];
  const len = out.length;
  for (let o = 0; o < len; o += 4) {
    const luma = (77 * out[o] + 150 * out[o + 1] + 29 * out[o + 2] + 128) >> 8;
    const inkAmt = 255 - luma;
    const r = bgR * luma + inkR * inkAmt + 128;
    const g = bgG * luma + inkG * inkAmt + 128;
    const b = bgB * luma + inkB * inkAmt + 128;
    out[o] = (r + (r >> 8)) >> 8;
    out[o + 1] = (g + (g >> 8)) >> 8;
    out[o + 2] = (b + (b >> 8)) >> 8;
    out[o + 3] = 255;
  }
  return out;
}

/**
 * Draws the rendered monochrome `sourceCanvas` onto the screen `targetCanvas`, applying tape
 * background and ink colour mapping when `preview.active` is true.
 */
export function paintCanvasWithTapePreview(targetCanvas, sourceCanvas, preview, { cssWidth = null } = {}) {
  const width = sourceCanvas.width;
  const height = sourceCanvas.height;
  targetCanvas.width = width;
  targetCanvas.height = height;
  const targetCtx = targetCanvas.getContext('2d');
  if (!preview?.active) {
    targetCtx.drawImage(sourceCanvas, 0, 0);
    return;
  }
  const sourceCtx = sourceCanvas.getContext('2d', { willReadFrequently: true });
  if (typeof sourceCtx?.getImageData !== 'function' || typeof targetCtx?.putImageData !== 'function') {
    targetCtx.drawImage(sourceCanvas, 0, 0);
    return;
  }
  const imageData = sourceCtx.getImageData(0, 0, width, height);
  const cellPx = Number.isFinite(cssWidth) && cssWidth > 0 ? Math.max(4, Math.round((8 * width) / cssWidth)) : 8;
  const tinted = tintMonochromeBuffer(imageData.data, width, height, preview, { cellPx });
  imageData.data.set(tinted);
  targetCtx.putImageData(imageData, 0, 0);
}
