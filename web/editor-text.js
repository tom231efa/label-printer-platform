/* All lettering is rendered by the same canvas path used for editing, export and printing.
 * Every text effect produces pure 0/255 monochrome-distinguishable features (1-bit halftone tiles
 * and crisp white knockout halos rather than soft gray alpha/blur). */
import {
  applyTextDisplayTransforms,
  effectiveTextEffect,
  layoutText,
} from './editor-text-layout.js';
import { buildCanvasFont } from './editor-fonts.js';

/** Pure 1-bit pattern tile definition shared by Canvas2D patterns and Node pixel tests. */
export function textPatternTile(kind, cell = 2) {
  const c = Math.max(1, Math.min(32, Math.round(Number(cell) || 2)));
  if (kind === 'stripe') {
    const h = c * 2;
    const pixels = new Int8Array(4 * h).fill(-1);
    for (let y = 0; y < c; y++) for (let x = 0; x < 4; x++) pixels[y * 4 + x] = 1;
    return { width: 4, height: h, pixels };
  }
  // 50% pure-B&W checkerboard for shadow_light and faded text.
  const size = c * 2;
  const pixels = new Int8Array(size * size).fill(-1);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if ((Math.floor(x / c) + Math.floor(y / c)) % 2 === 0) pixels[y * size + x] = 1;
    }
  }
  return { width: size, height: size, pixels };
}

function makeTextPattern(ctx, kind, color, cell) {
  const tile = textPatternTile(kind, cell);
  if (typeof ctx.createPattern === 'function' && globalThis.document?.createElement) {
    const off = globalThis.document.createElement('canvas');
    off.width = tile.width;
    off.height = tile.height;
    const octx = off.getContext('2d');
    octx.fillStyle = color;
    for (let y = 0; y < tile.height; y++) {
      for (let x = 0; x < tile.width; x++) {
        if (tile.pixels[y * tile.width + x] === 1) octx.fillRect(x, y, 1, 1);
      }
    }
    return ctx.createPattern(off, 'repeat');
  }
  return { __pattern: true, kind, color, tile };
}

function setCanvasFont(ctx, object, fontPx) {
  ctx.font = buildCanvasFont(object, fontPx);
}

function resolveColors(object) {
  const invert = !!object.invert_text;
  if (invert) {
    const explicitTransparent = object.background_fill === 'transparent';
    const rawBg = object.background_color && object.background_color.toLowerCase() !== '#ffffff'
      ? object.background_color : '#000000';
    return {
      fg: '#ffffff',
      bg: rawBg,
      fillBg: !explicitTransparent,
    };
  }
  return {
    fg: object.color || '#000000',
    bg: object.background_color || '#ffffff',
    fillBg: object.background_fill === 'solid',
  };
}

function drawGlyphDecorations(ctx, origin, width, fontPx, object, fg) {
  const lineW = Math.max(1, fontPx / 18);
  const gap = Math.max(2, lineW * 2.2);
  ctx.strokeStyle = fg;
  ctx.lineWidth = lineW;
  if (object.double_underline) {
    const y1 = fontPx * 0.09;
    ctx.beginPath();
    ctx.moveTo(origin, y1); ctx.lineTo(origin + width, y1);
    ctx.moveTo(origin, y1 + gap); ctx.lineTo(origin + width, y1 + gap);
    ctx.stroke();
  } else if (object.underline) {
    ctx.beginPath();
    ctx.moveTo(origin, fontPx * 0.12); ctx.lineTo(origin + width, fontPx * 0.12);
    ctx.stroke();
  }
  if (object.double_strike) {
    const y1 = -fontPx * 0.24;
    ctx.beginPath();
    ctx.moveTo(origin, y1); ctx.lineTo(origin + width, y1);
    ctx.moveTo(origin, y1 - gap); ctx.lineTo(origin + width, y1 - gap);
    ctx.stroke();
  } else if (object.strike) {
    ctx.beginPath();
    ctx.moveTo(origin, -fontPx * 0.30); ctx.lineTo(origin + width, -fontPx * 0.30);
    ctx.stroke();
  }
}

function glyph(ctx, char, x, baseline, fontPx, object, sx, sy, scale, colors, effect, centered = false) {
  ctx.save();
  ctx.translate(x, baseline);
  ctx.scale(sx, sy);
  const width = ctx.measureText(char).width;
  const origin = centered ? -width / 2 : 0;
  const { fg, bg } = colors;
  const outlinePx = Math.max(1, Number(object.outline_width_mm ?? 0.3) * scale);
  const dotCell = Math.max(1, Math.round(scale / 6));
  const stripeBand = Math.max(1, Math.round(fontPx / 7));

  const drawShadowPass = (light) => {
    const ox = (Number(object.shadow_x_mm ?? (light ? 0.35 : 0.3)) * scale) / Math.max(0.1, sx);
    const oy = (Number(object.shadow_y_mm ?? (light ? 0.35 : 0.3)) * scale) / Math.max(0.1, sy);
    ctx.fillStyle = light ? makeTextPattern(ctx, 'checker', fg, dotCell) : fg;
    ctx.fillText(char, origin + ox, oy);
    if (typeof ctx.strokeText === 'function') {
      ctx.strokeStyle = bg;
      ctx.lineWidth = Math.max(1.2, fontPx / 14);
      ctx.lineJoin = 'round';
      ctx.strokeText(char, origin, 0);
    }
  };

  // Optional stacked shadow for Epson combinations (e.g. hollow + shadow).
  if (object.shadow && effect !== 'shadow' && effect !== 'shadow_light') {
    drawShadowPass(false);
  }

  if (effect === 'shadow') {
    drawShadowPass(false);
    ctx.fillStyle = fg;
    ctx.fillText(char, origin, 0);
  } else if (effect === 'shadow_light') {
    drawShadowPass(true);
    ctx.fillStyle = fg;
    ctx.fillText(char, origin, 0);
  } else if (effect === 'outline') {
    if (typeof ctx.strokeText === 'function') {
      ctx.strokeStyle = fg;
      ctx.lineWidth = outlinePx * 2;
      ctx.lineJoin = 'round';
      ctx.strokeText(char, origin, 0);
    }
    ctx.fillStyle = bg;
    ctx.fillText(char, origin, 0);
  } else if (effect === 'surround') {
    if (typeof ctx.strokeText === 'function') {
      ctx.strokeStyle = fg;
      ctx.lineWidth = outlinePx * 4.5;
      ctx.lineJoin = 'round';
      ctx.strokeText(char, origin, 0);
      ctx.strokeStyle = bg;
      ctx.lineWidth = outlinePx * 2.2;
      ctx.strokeText(char, origin, 0);
    }
    ctx.fillStyle = fg;
    ctx.fillText(char, origin, 0);
  } else if (effect === 'horizontal_stripe') {
    ctx.fillStyle = makeTextPattern(ctx, 'stripe', fg, stripeBand);
    ctx.fillText(char, origin, 0);
  } else if (effect === 'faded') {
    ctx.fillStyle = makeTextPattern(ctx, 'checker', fg, dotCell);
    ctx.fillText(char, origin, 0);
  } else {
    ctx.fillStyle = fg;
    ctx.fillText(char, origin, 0);
  }

  drawGlyphDecorations(ctx, origin, width, fontPx, object, fg);
  ctx.restore();
}

function drawTextFrame(ctx, effect, drawW, drawH, object, scale, colors) {
  if (effect !== 'frame' && effect !== 'frame_highlight') return;
  const strokePx = Math.max(1, Number(object.outline_width_mm ?? 0.3) * scale);
  const inset = strokePx / 2;
  ctx.save();
  ctx.strokeStyle = colors.fg;
  ctx.fillStyle = colors.fg;
  ctx.lineWidth = strokePx;
  if (effect === 'frame') {
    if (typeof ctx.strokeRect === 'function') {
      ctx.strokeRect(inset, inset, Math.max(1, drawW - strokePx), Math.max(1, drawH - strokePx));
    }
  } else {
    // Epson 外框突出显示: crisp border + solid bottom & right drop-bar highlight.
    const extra = Math.max(2, strokePx * 1.6);
    const boxW = Math.max(1, drawW - extra - strokePx);
    const boxH = Math.max(1, drawH - extra - strokePx);
    if (typeof ctx.strokeRect === 'function') ctx.strokeRect(inset, inset, boxW, boxH);
    if (typeof ctx.fillRect === 'function') {
      ctx.fillRect(extra, drawH - extra, Math.max(1, drawW - extra), extra);
      ctx.fillRect(drawW - extra, extra, extra, Math.max(1, drawH - extra));
    }
  }
  ctx.restore();
}

function arcText(ctx, object, text, width, height, font, spacing, scale, sx, sy, colors, effect) {
  if (text.includes('\n') || object.vertical) return { fits: false, reason: '弧形文字仅支持单行横排' };
  const chars = [...text];
  if (!chars.length) return { fits: true };
  const radius = Number(object.arc_radius_mm || 12) * scale;
  const degrees = Number(object.arc_degrees ?? 120);
  if (!Number.isFinite(radius) || radius <= 0 || !Number.isFinite(degrees) || Math.abs(degrees) < 1 || Math.abs(degrees) > 330) {
    return { fits: false, reason: '弧形半径须大于 0，角度须 1–330°' };
  }
  const span = Math.abs(degrees) * Math.PI / 180;
  const sign = Math.sign(degrees);
  const advances = chars.map((char) => ctx.measureText(char).width * sx);
  const needed = advances.reduce((a, b) => a + b, 0) + Math.max(0, chars.length - 1) * spacing;
  const length = radius * span;
  if (needed > length + 0.5) return { fits: false, reason: '文字超出弧线，请调大半径或缩字' };
  const gap = chars.length > 1 ? spacing + (length - needed) / (chars.length - 1) : 0;
  let cursor = chars.length === 1 ? length / 2 - advances[0] / 2 : 0;
  const positions = chars.map((char, index) => {
    const angle = -span / 2 + (cursor + advances[index] / 2) / radius;
    cursor += advances[index] + gap;
    return { char, width: advances[index], x: radius * Math.sin(angle), y: sign * radius * (1 - Math.cos(angle)), angle: sign * angle };
  });
  const corners = positions.flatMap((p) => [
    [-p.width / 2, -font * sy * 0.9], [p.width / 2, -font * sy * 0.9],
    [-p.width / 2, font * sy * 0.25], [p.width / 2, font * sy * 0.25],
  ].map(([x, y]) => ({
    x: p.x + x * Math.cos(p.angle) - y * Math.sin(p.angle),
    y: p.y + x * Math.sin(p.angle) + y * Math.cos(p.angle),
  })));
  const minX = Math.min(...corners.map((p) => p.x));
  const maxX = Math.max(...corners.map((p) => p.x));
  const minY = Math.min(...corners.map((p) => p.y));
  const maxY = Math.max(...corners.map((p) => p.y));
  const offsetX = (object.align === 'left' ? 0 : object.align === 'right' ? width - (maxX - minX) : (width - maxX + minX) / 2) - minX;
  const offsetY = (height - maxY + minY) / 2 - minY;
  for (const p of positions) {
    ctx.save();
    ctx.translate(offsetX + p.x, offsetY + p.y);
    ctx.rotate(p.angle);
    glyph(ctx, p.char, 0, 0, font, object, sx, sy, scale, colors, effect, true);
    ctx.restore();
  }
  return { fits: maxX - minX <= width + 0.5 && maxY - minY <= height + 0.5 };
}

export function drawText(ctx, object, text, width, height, scale) {
  const sx = Number(object.text_scale_x ?? 1);
  const sy = Number(object.text_scale_y ?? 1);
  if (![sx, sy].every((v) => Number.isFinite(v) && v >= 0.1 && v <= 4)) {
    return { fits: false, reason: '文字比例须为 10%–400%' };
  }
  const colors = resolveColors(object);
  const effect = effectiveTextEffect(object);
  const displayText = applyTextDisplayTransforms(text, object);

  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';

  if (object.text_path === 'arc') {
    const font = Math.max(1, object.font_size_mm * scale);
    const spacing = Number(object.letter_spacing_mm || 0) * scale;
    setCanvasFont(ctx, object, font);
    if (colors.fillBg && typeof ctx.fillRect === 'function') {
      ctx.fillStyle = colors.bg;
      ctx.fillRect(0, 0, width, height);
    }
    const arcRes = arcText(ctx, object, displayText, width, height, font, spacing, scale, sx, sy, colors, effect);
    drawTextFrame(ctx, effect, width, height, object, scale, colors);
    return arcRes;
  }

  const measureCache = new Map();
  const boxCache = new Map();
  let lastFont = -1;
  const ensureFont = (fontPx) => {
    if (fontPx !== lastFont) {
      setCanvasFont(ctx, object, fontPx);
      lastFont = fontPx;
    }
  };
  const measureChar = (ch, fontPx) => {
    const key = `${Math.round(fontPx * 4)}:${ch}`;
    if (measureCache.has(key)) return measureCache.get(key);
    ensureFont(fontPx);
    const w = ctx.measureText(ch).width;
    measureCache.set(key, w);
    return w;
  };
  measureChar.measureBox = (sample, fontPx) => {
    const key = `${Math.round(fontPx * 4)}:${sample}`;
    if (boxCache.has(key)) return boxCache.get(key);
    ensureFont(fontPx);
    const m = ctx.measureText(sample);
    const asc = Number(m?.actualBoundingBoxAscent);
    const desc = Number(m?.actualBoundingBoxDescent);
    const res = Number.isFinite(asc) && Number.isFinite(desc) ? { ascent: asc, descent: desc } : null;
    boxCache.set(key, res);
    return res;
  };

  const layout = layoutText(measureChar, object, text, width, height, scale);
  setCanvasFont(ctx, object, layout.fontPx);

  const drawW = Math.max(width, layout.targetBoxWidthPx);
  const drawH = Math.max(height, layout.targetBoxHeightPx);

  if (colors.fillBg && typeof ctx.fillRect === 'function') {
    ctx.fillStyle = colors.bg;
    ctx.fillRect(0, 0, drawW, drawH);
  }

  const { pad, lines, fontPx, scaleX, scaleY, spacingPx, lineHeightPx, align, valign, maxCharSpacingPx } = layout;
  const availW = Math.max(1, drawW - pad.padX * 2 - pad.extraRight);
  const availH = Math.max(1, drawH - pad.padY * 2 - pad.extraBottom);
  const verticalBaselineOffset = Number.isFinite(layout.verticalBaselineOffsetPx)
    ? layout.verticalBaselineOffsetPx
    : fontPx * scaleY * 0.85;

  if (object.vertical) {
    const totalW = layout.contentWidthPx;
    const startX = pad.padX + (align === 'center' ? Math.max(0, (availW - totalW) / 2) : align === 'right' ? Math.max(0, availW - totalW) : 0);
    lines.forEach((line, column) => {
      const chars = [...line];
      const naturalH = chars.length * fontPx * scaleY + Math.max(0, chars.length - 1) * spacingPx;
      let charStep = fontPx * scaleY + spacingPx;
      if (align === 'justify' && chars.length > 1) {
        let extra = Math.max(0, availH - naturalH) / (chars.length - 1);
        if (maxCharSpacingPx !== null) extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
        charStep = fontPx * scaleY + spacingPx + extra;
      }
      const totalH = chars.length ? (chars.length - 1) * charStep + fontPx * scaleY : 0;
      const startY = pad.padY + (valign === 'middle' ? (availH - totalH) / 2
        : valign === 'bottom' ? Math.max(0, availH - totalH)
          : align === 'center' ? (availH - totalH) / 2
            : align === 'right' ? Math.max(0, availH - totalH) : 0);
      chars.forEach((char, row) => {
        const x = startX + column * lineHeightPx + (fontPx - ctx.measureText(char).width) * scaleX / 2;
        glyph(ctx, char, x, startY + verticalBaselineOffset + row * charStep, fontPx, object, scaleX, scaleY, scale, colors, effect);
      });
    });
  } else {
    const firstY = Number.isFinite(layout.firstBaselineY)
      ? layout.firstBaselineY
      : pad.padY + fontPx * scaleY * 0.85;
    lines.forEach((line, i) => {
      const chars = [...line];
      const naturalW = chars.reduce((s, ch) => s + ctx.measureText(ch).width * scaleX, 0) + Math.max(0, chars.length - 1) * spacingPx;
      let effectiveSpacing = spacingPx;
      if (align === 'justify' && chars.length > 1) {
        let extra = Math.max(0, availW - naturalW) / (chars.length - 1);
        if (maxCharSpacingPx !== null) extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
        effectiveSpacing = spacingPx + extra;
      }
      const lineW = chars.reduce((s, ch) => s + ctx.measureText(ch).width * scaleX, 0) + Math.max(0, chars.length - 1) * effectiveSpacing;
      let cursor = pad.padX + (align === 'center' ? (availW - lineW) / 2 : align === 'right' ? availW - lineW : 0);
      const y = firstY + i * lineHeightPx;
      for (const char of chars) {
        glyph(ctx, char, cursor, y, fontPx, object, scaleX, scaleY, scale, colors, effect);
        cursor += ctx.measureText(char).width * scaleX + effectiveSpacing;
      }
    });
  }

  drawTextFrame(ctx, effect, drawW, drawH, object, scale, colors);
  return { fits: layout.fits, layout };
}
