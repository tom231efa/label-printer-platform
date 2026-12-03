// Overlay colours for the editor canvas, chosen from the tape and ink colours of the loaded supply.
// No imports: the document model's guide code uses this without pulling in page helpers.

const HEX_RE = /^#([0-9a-f]{6})$/i;

/** Parses a 6-digit `#rrggbb` hex colour into `[r, g, b]`, or null when invalid. */
export function parseHexRgb(hex) {
  const m = HEX_RE.exec(String(hex || '').trim());
  if (!m) return null;
  const v = parseInt(m[1], 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}

/** Relative BT.601 luminance in `[0, 1]`. */
export function rgbLuminance(rgb) {
  if (!Array.isArray(rgb) || rgb.length < 3) return 1;
  return (0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]) / 255;
}

/**
 * Overlay guide colours tuned for light or dark tape backgrounds so grid lines, margins,
 * ruler guides, selection handles and the inline text editor remain legible on black, navy or
 * dark red tapes.
 */
export function overlayPalette(preview) {
  const validTape = preview?.active && !preview.isClear && parseHexRgb(preview.tapeRgb) ? preview.tapeRgb : null;
  const validInk = preview?.active && parseHexRgb(preview.inkRgb) ? preview.inkRgb : null;
  if (preview?.darkSurface) {
    const inlineBg = validTape || '#1f1f1f';
    const bgLuma = rgbLuminance(parseHexRgb(inlineBg));
    const inkLuma = validInk ? rgbLuminance(parseHexRgb(validInk)) : 1;
    const inlineFg = validInk && Math.abs(inkLuma - bgLuma) >= 0.35 ? validInk : '#ffffff';
    return {
      grid: 'rgba(255,255,255,0.16)',
      marginMask: 'rgba(255,255,255,0.08)',
      marginStroke: 'rgba(142,195,245,0.78)',
      guideStroke: 'rgba(220,220,220,0.7)',
      guideText: 'rgba(235,235,235,0.85)',
      rulerGuide: 'rgba(125,211,252,0.92)',
      rulerGuideActive: '#bae6fd',
      rulerGuidePreview: '#6cb8ff',
      rulerGuideLocked: 'rgba(214,211,209,0.78)',
      selection: '#6cb8ff',
      locked: '#c8c6c4',
      marqueeFill: 'rgba(108,184,255,0.18)',
      inlineBg,
      inlineFg,
      inlineBorder: '#6cb8ff',
      inlineShadow: '0 2px 10px rgba(0,0,0,0.45), 0 0 0 1px rgba(255,255,255,0.22)',
    };
  }
  const lightInkOnClear = Boolean(preview?.active && preview.isClear && validInk && rgbLuminance(parseHexRgb(validInk)) > 0.82);
  const inlineBg = lightInkOnClear ? '#475569' : preview?.isClear ? '#f1f5f9' : (validTape || '#ffffff');
  const bgLuma = rgbLuminance(parseHexRgb(inlineBg));
  const inkLuma = validInk ? rgbLuminance(parseHexRgb(validInk)) : 0;
  const inlineFg = validInk && Math.abs(inkLuma - bgLuma) >= 0.25 ? validInk : (lightInkOnClear ? '#ffffff' : '#000000');
  return {
    grid: '#0f6cbd26',
    marginMask: 'rgba(15,108,189,0.045)',
    marginStroke: '#0f6cbd88',
    guideStroke: '#8a8886',
    guideText: '#616161',
    rulerGuide: '#0ea5e9cc',
    rulerGuideActive: '#0078d4',
    rulerGuidePreview: '#0f6cbd',
    rulerGuideLocked: '#8a8886aa',
    selection: '#0f6cbd',
    locked: '#8a8886',
    marqueeFill: '#0f6cbd1a',
    inlineBg,
    inlineFg,
    inlineBorder: '#0f6cbd',
    inlineShadow: '0 2px 8px rgba(0,0,0,0.18)',
  };
}
