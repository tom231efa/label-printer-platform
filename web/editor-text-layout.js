// Pure text-box layout, wrapping, shrink-to-fit, drag-box limits and vendor terminology helpers.
// Zero DOM dependencies so every text-box mode and alignment rule can be unit-tested in Node.
//
// Supports Brother P-touch Editor & Epson Label Editor text-box modes and styling:
// - Brother modes: free_size, auto_length, fixed_frame, fixed_frame_wrap, long_text, plus legacy clip.
// - Epson modes: auto-resize text box, fixed-size text box, and drag-box limits (max font/width/spacing, variable length).
// - 1-bit monochrome text effects, double underline/strikethrough, inverted text, background fill,
//   horizontal/vertical alignment, baseline, and thousand separators.

export const TEXT_BOX_MODE_IDS = ['clip', 'free_size', 'auto_length', 'fixed_frame', 'fixed_frame_wrap', 'long_text'];
export const TEXT_EFFECT_IDS = [
  'none', 'shadow', 'shadow_light', 'outline', 'surround',
  'horizontal_stripe', 'frame', 'frame_highlight', 'faded',
];
export const TEXT_ALIGN_IDS = ['left', 'center', 'right', 'justify'];
export const TEXT_VALIGN_IDS = ['top', 'middle', 'bottom'];
export const TEXT_BASELINE_IDS = ['standard', 'center'];
export const TEXT_BG_FILL_IDS = ['transparent', 'solid'];

export const MIN_SHRINK_FONT_MM = 0.5;
export const MAX_FONT_MM = 200;

export function textBoxModesForAdapter(adapter = '') {
  if (adapter === 'epson_labelworks') {
    return [
      { id: 'free_size', label: '自动调整大小文本框', wrap: false, fixFrame: false, tip: '文本框随文字自动调整尺寸' },
      { id: 'fixed_frame_wrap', label: '固定大小自动换行', wrap: true, fixFrame: true, tip: '固定框尺寸，换行并自动缩字' },
      { id: 'fixed_frame', label: '固定大小缩字', wrap: false, fixFrame: true, tip: '保持框尺寸，不换行，超出时自动缩字' },
      { id: 'auto_length', label: '自动长度', wrap: false, fixFrame: false, tip: '保持框高，框宽随文字扩展' },
      { id: 'long_text', label: '长文本', wrap: true, fixFrame: false, tip: '固定框宽，自动换行并向下扩展' },
      { id: 'clip', label: '固定不缩字', wrap: false, fixFrame: true, tip: '保持字号与框尺寸，超出部分裁切' },
    ];
  }
  return [
    { id: 'free_size', label: '自由尺寸', wrap: false, fixFrame: false, tip: '文本框随内容向水平与垂直方向扩展' },
    { id: 'auto_length', label: '自动长度', wrap: false, fixFrame: false, tip: '固定框高，宽随内容扩展' },
    { id: 'fixed_frame', label: '固定框架尺寸', wrap: false, fixFrame: true, tip: '固定宽高不换行，超出时自动缩字' },
    { id: 'fixed_frame_wrap', label: '固定框架尺寸(环绕)', wrap: true, fixFrame: true, tip: '固定宽高并自动换行，超出时自动缩字' },
    { id: 'long_text', label: '长文本', wrap: true, fixFrame: false, tip: '固定宽度并自动换行，高度向下扩展' },
    { id: 'clip', label: '裁剪', wrap: false, fixFrame: true, tip: '保持字号与框尺寸，超出部分裁切' },
  ];
}

export function textEffectsForAdapter(adapter = '') {
  if (adapter === 'epson_labelworks') {
    return [
      { id: 'none', label: '无修饰' },
      { id: 'frame_highlight', label: '外框突出显示' },
      { id: 'outline', label: '空心' },
      { id: 'surround', label: '描边' },
      { id: 'faded', label: '淡化文字' },
      { id: 'shadow', label: '阴影' },
      { id: 'shadow_light', label: '阴影浅' },
      { id: 'horizontal_stripe', label: '横条纹' },
      { id: 'frame', label: '装饰框' },
    ];
  }
  return [
    { id: 'none', label: '无' },
    { id: 'shadow', label: '阴影' },
    { id: 'shadow_light', label: '阴影浅' },
    { id: 'outline', label: '轮廓线' },
    { id: 'surround', label: '包围线' },
    { id: 'horizontal_stripe', label: '横条纹' },
    { id: 'frame', label: '装饰框' },
    { id: 'frame_highlight', label: '外框突出显示' },
    { id: 'faded', label: '淡化文字' },
  ];
}

export function textAlignLabelsForAdapter(adapter = '') {
  return adapter === 'epson_labelworks'
    ? { left: '左对齐', center: '居中', right: '右对齐', justify: '等距对齐' }
    : { left: '左对齐', center: '左右居中', right: '右对齐', justify: '分散对齐' };
}

export function textBoxPresetFlags(mode) {
  const entry = textBoxModesForAdapter('').find((m) => m.id === mode);
  return entry ? { wrap_text: entry.wrap, fix_frame_size: entry.fixFrame } : { wrap_text: false, fix_frame_size: true };
}

export function effectiveTextBoxMode(object) {
  return TEXT_BOX_MODE_IDS.includes(object?.text_box_mode) ? object.text_box_mode : 'clip';
}

export function effectiveTextEffect(object) {
  if (TEXT_EFFECT_IDS.includes(object?.text_effect)) return object.text_effect;
  return object?.shadow ? 'shadow' : 'none';
}

/**
 * Formats pure numeric lines with comma thousand separators.
 * Platform convention: operates line-by-line on exact decimal strings without float conversion;
 * leaves non-numeric text and leading-zero codes (e.g. "001234") untouched.
 */
export function formatThousandSeparator(text) {
  return String(text ?? '').split(/\r?\n/).map((line) => {
    const match = line.match(/^(\s*)([+-]?)(\d+)(\.\d+)?(\s*)$/);
    if (!match) return line;
    const [, lead, sign, intPart, frac = '', trail] = match;
    if (intPart.length <= 3 || /^0\d/.test(intPart)) return line;
    return `${lead}${sign}${intPart.replace(/\B(?=(\d{3})+(?!\d))/g, ',')}${frac}${trail}`;
  }).join('\n');
}

export function applyTextDisplayTransforms(text, object) {
  const raw = String(text ?? '');
  return object?.thousand_sep ? formatThousandSeparator(raw) : raw;
}

export function measureLineWidth(measureChar, line, fontPx, spacingPx, sx) {
  const chars = [...line];
  if (!chars.length) return 0;
  let width = 0;
  for (let i = 0; i < chars.length; i++) {
    width += measureChar(chars[i], fontPx) * sx;
    if (i > 0) width += spacingPx;
  }
  return width;
}

function isWordJoinChar(char) {
  return /[A-Za-z0-9._'-]/.test(char);
}

/**
 * Wraps a single paragraph (no newlines) into lines fitting within `maxWidthPx`.
 * Keeps ASCII words intact when possible, breaks CJK/long tokens cleanly on character boundaries.
 */
export function wrapParagraph(measureChar, paragraph, fontPx, maxWidthPx, spacingPx, sx) {
  if (!paragraph) return [''];
  if (!Number.isFinite(maxWidthPx) || maxWidthPx <= 0) return [paragraph];
  const chars = [...paragraph];
  if (measureLineWidth(measureChar, paragraph, fontPx, spacingPx, sx) <= maxWidthPx + 0.25) {
    return [paragraph];
  }
  // Tokenize into whitespace, Latin word runs, and individual CJK/punctuation characters.
  const tokens = [];
  for (let i = 0; i < chars.length;) {
    if (/\s/.test(chars[i])) {
      tokens.push(chars[i]);
      i++;
    } else if (isWordJoinChar(chars[i])) {
      let end = i + 1;
      while (end < chars.length && isWordJoinChar(chars[end])) end++;
      tokens.push(chars.slice(i, end).join(''));
      i = end;
    } else {
      tokens.push(chars[i]);
      i++;
    }
  }
  const lines = [];
  let current = '';
  const pushCharByChar = (token) => {
    for (const ch of [...token]) {
      const candidate = current ? current + ch : ch;
      if (current && measureLineWidth(measureChar, candidate, fontPx, spacingPx, sx) > maxWidthPx + 0.25) {
        lines.push(current);
        current = ch;
      } else {
        current = candidate;
      }
    }
  };
  for (const token of tokens) {
    if (!current && /^\s+$/.test(token)) continue;
    const candidate = current + token;
    if (measureLineWidth(measureChar, candidate, fontPx, spacingPx, sx) <= maxWidthPx + 0.25) {
      current = candidate;
      continue;
    }
    if (current) {
      lines.push(current.replace(/\s+$/, ''));
      current = '';
      if (/^\s+$/.test(token)) continue;
    }
    if (measureLineWidth(measureChar, token, fontPx, spacingPx, sx) <= maxWidthPx + 0.25) {
      current = token;
    } else {
      pushCharByChar(token);
    }
  }
  if (current || !lines.length) lines.push(current.replace(/\s+$/, ''));
  return lines;
}

export function wrapTextLines(measureChar, text, fontPx, maxWidthPx, spacingPx, sx) {
  const paragraphs = String(text ?? '').split(/\r?\n/);
  const result = [];
  for (const para of paragraphs) {
    result.push(...wrapParagraph(measureChar, para, fontPx, maxWidthPx, spacingPx, sx));
  }
  return result.length ? result : [''];
}

export function framePaddingPx(object, scale) {
  const effect = effectiveTextEffect(object);
  if (effect !== 'frame' && effect !== 'frame_highlight') return { padX: 0, padY: 0, extraRight: 0, extraBottom: 0 };
  const strokePx = Math.max(1, Number(object.outline_width_mm ?? 0.3) * scale);
  const extra = effect === 'frame_highlight' ? Math.max(2, strokePx * 1.6) : 0;
  return { padX: strokePx * 2.2, padY: strokePx * 1.8, extraRight: extra, extraBottom: extra };
}

const CJK_METRIC_RE = /[\u2e80-\uffff]/;
const LATIN_DESCENDER_RE = /[gjpqy,;()[\]{}|]/;

function probeVerticalMetrics(measureChar, lines, fontPx, sy, scale, object) {
  const measureBox = typeof measureChar?.measureBox === 'function' ? measureChar.measureBox : null;
  const readBox = (sample, requireAscent = true) => {
    if (!measureBox || !sample) return null;
    const box = measureBox(sample, fontPx);
    if (!box) return null;
    const asc = Number(box.ascent);
    const desc = Number(box.descent);
    if (!Number.isFinite(asc) || !Number.isFinite(desc)) return null;
    if (requireAscent && asc <= 0) return null;
    if (!requireAscent && asc <= 0 && desc <= 0) return null;
    return { ascent: Math.max(0, asc), descent: Math.max(0, desc) };
  };

  const capBox = readBox('H', true);
  const cjkBox = readBox('永', true);
  const capAsc = capBox ? capBox.ascent : fontPx * 0.73;
  const cjkAsc = cjkBox ? cjkBox.ascent : fontPx * 0.86;
  const cjkDesc = cjkBox ? cjkBox.descent : fontPx * 0.09;

  const firstLine = lines[0] || '';
  const lastLine = lines[lines.length - 1] || '';
  const firstHasCjk = CJK_METRIC_RE.test(firstLine);
  const lastHasCjk = CJK_METRIC_RE.test(lastLine);
  const anyCjk = firstHasCjk || lastHasCjk || lines.some((l) => CJK_METRIC_RE.test(l));

  // Optical vertical bounds: cap-height-to-baseline for Latin (stable across descenders),
  // full ideographic ascent-to-descent for CJK.
  const visualAscPx = (firstHasCjk ? cjkAsc : capAsc) * sy;
  const visualDescPx = (lastHasCjk ? cjkDesc : 0) * sy;

  const lastLineBox = lastLine ? readBox(lastLine, false) : null;
  const lastLineRawDescPx = lastLineBox
    ? lastLineBox.descent * sy
    : (lastHasCjk ? cjkDesc : LATIN_DESCENDER_RE.test(lastLine) ? fontPx * 0.22 : 0) * sy;

  const lineW = Math.max(1, fontPx / 18);
  const ulGap = Math.max(2, lineW * 2.2);
  let underlineDescPx = 0;
  if (object?.double_underline) {
    underlineDescPx = Math.max(fontPx * 0.09 + ulGap + lineW * 0.6, fontPx * 0.24) * sy;
  } else if (object?.underline) {
    underlineDescPx = Math.max(fontPx * 0.12 + lineW * 0.6, fontPx * 0.16) * sy;
  }

  const requiredBottomPx = Math.max(visualDescPx, lastLineRawDescPx, underlineDescPx);
  const extraBottomPx = Math.max(0, requiredBottomPx - visualDescPx);
  const baseVPadPx = (anyCjk ? 0.12 : 0.14) * fontPx * sy;
  const vPadPx = Math.max(
    baseVPadPx,
    extraBottomPx > 0 ? extraBottomPx + 0.04 * fontPx * sy : 0,
    0.05 * scale,
  );

  const cellAscPx = (anyCjk ? cjkAsc : capAsc) * sy;
  const cellDescPx = (anyCjk ? cjkDesc : 0) * sy;
  const verticalBaselineOffsetPx = (fontPx * sy + cellAscPx - cellDescPx) / 2;

  return {
    visualAscPx,
    visualDescPx,
    requiredBottomPx,
    extraBottomPx,
    vPadPx,
    verticalBaselineOffsetPx,
  };
}

function measureBlock(measureChar, lines, fontPx, spacingPx, sx, sy, lineHeightMult, vertical, scale, object) {
  const vMetrics = probeVerticalMetrics(measureChar, lines, fontPx, sy, scale, object);
  if (vertical) {
    const colAdvance = fontPx * sx * lineHeightMult;
    const width = lines.length * colAdvance;
    const height = Math.max(0, ...lines.map((line) => {
      const n = [...line].length;
      return n * fontPx * sy + Math.max(0, n - 1) * spacingPx;
    }));
    return { width, height, visualHeight: height, lineHeightPx: colAdvance, ...vMetrics };
  }
  const lineHeightPx = fontPx * sy * lineHeightMult;
  const width = Math.max(0, ...lines.map((line) => measureLineWidth(measureChar, line, fontPx, spacingPx, sx)));
  const lineSpan = Math.max(0, lines.length - 1) * lineHeightPx;
  const visualHeight = lineSpan + vMetrics.visualAscPx + vMetrics.visualDescPx;
  const fitHeight = lineSpan + vMetrics.visualAscPx + vMetrics.requiredBottomPx;
  return { width, height: fitHeight, visualHeight, lineHeightPx, ...vMetrics };
}

/**
 * Pure deterministic layout engine shared by editor auto-sizing, canvas rendering,
 * auto-length planning, and Node unit tests.
 */
export function layoutText(measureChar, object, rawText, boxW, boxH, scale) {
  const mode = effectiveTextBoxMode(object);
  const displayText = applyTextDisplayTransforms(rawText, object);
  const sx = Number(object.text_scale_x ?? 1);
  const sy = Number(object.text_scale_y ?? 1);
  if (![sx, sy].every((v) => Number.isFinite(v) && v >= 0.1 && v <= 4)) {
    return { fits: false, reason: '文字比例须为 10%–400%', lines: [''], fontPx: 1, fontMm: 1, scaleX: 1, scaleY: 1 };
  }
  const lineHeightMult = Number(object.line_height) || 1.2;
  const vertical = !!object.vertical;
  const drag = object.drag_box && typeof object.drag_box === 'object' ? object.drag_box : null;
  const maxFontMm = Number.isFinite(Number(drag?.max_font_size_mm)) && Number(drag.max_font_size_mm) > 0
    ? Number(drag.max_font_size_mm) : null;
  const maxTextWidthMm = Number.isFinite(Number(drag?.max_text_width_mm)) && Number(drag.max_text_width_mm) > 0
    ? Number(drag.max_text_width_mm) : null;
  const maxCharSpacingMm = Number.isFinite(Number(drag?.max_char_spacing_mm)) && Number(drag.max_char_spacing_mm) >= 0
    ? Number(drag.max_char_spacing_mm) : null;
  const variableLength = !!drag?.variable_length;

  let spacingPx = Number(object.letter_spacing_mm || 0) * scale;
  if (maxCharSpacingMm !== null) spacingPx = Math.min(spacingPx, maxCharSpacingMm * scale);

  const requestedFontMm = Math.max(MIN_SHRINK_FONT_MM, Math.min(MAX_FONT_MM, Number(object.font_size_mm) || 4));
  const cappedFontMm = maxFontMm !== null ? Math.min(requestedFontMm, maxFontMm) : requestedFontMm;
  const baseFontPx = Math.max(1, cappedFontMm * scale);
  const minFontPx = Math.max(1, MIN_SHRINK_FONT_MM * scale);

  const pad = framePaddingPx(object, scale);
  const padW = pad.padX * 2 + pad.extraRight;
  const padH = pad.padY * 2 + pad.extraBottom;
  const innerW = Math.max(1, boxW - padW);
  const innerH = Math.max(1, boxH - padH);
  const widthCapPx = maxTextWidthMm !== null ? Math.max(1, maxTextWidthMm * scale - padW) : null;

  const preset = textBoxPresetFlags(mode);
  const wrapEnabled = typeof object.wrap_text === 'boolean' ? object.wrap_text : preset.wrap_text;
  const fixFrame = typeof object.fix_frame_size === 'boolean' ? object.fix_frame_size : preset.fix_frame_size;
  const keepAspect = object.keep_aspect !== false;
  const align = TEXT_ALIGN_IDS.includes(object.align) ? object.align : 'left';
  const valign = TEXT_VALIGN_IDS.includes(object.valign) ? object.valign : 'top';
  const baseline = TEXT_BASELINE_IDS.includes(object.baseline) ? object.baseline : 'standard';

  const makeLines = (fPx, wLimit, doWrap) => (
    !vertical && doWrap
      ? wrapTextLines(measureChar, displayText, fPx, wLimit, spacingPx, sx)
      : displayText.split(/\r?\n/)
  );
  const measure = (ls, fPx, sxVal = effSx, isVert = vertical) => (
    measureBlock(measureChar, ls, fPx, spacingPx, sxVal, effSy, lineHeightMult, isVert, scale, object)
  );

  let fontPx = baseFontPx;
  let effSx = sx;
  const effSy = sy;
  let lines = displayText.split(/\r?\n/);
  let metrics = measure(lines, fontPx, effSx, vertical);
  let targetBoxW = boxW;
  let targetBoxH = boxH;
  let fits = true;

  // Determine effective expansion/shrink mode.
  const effectiveMode = (fixFrame && ['free_size', 'auto_length', 'long_text'].includes(mode))
    ? (wrapEnabled ? 'fixed_frame_wrap' : 'fixed_frame')
    : mode;

  if (effectiveMode === 'free_size') {
    const wLimit = widthCapPx ?? innerW;
    lines = makeLines(fontPx, wLimit, wrapEnabled);
    metrics = measure(lines, fontPx, effSx, vertical);
    // If drag_box.max_text_width_mm caps width and content still overflows without wrapping, shrink to cap.
    if (widthCapPx !== null && !vertical && !wrapEnabled && metrics.width > widthCapPx + 0.5) {
      if (keepAspect) {
        fontPx = shrinkBinary(minFontPx, baseFontPx, (f) => {
          const m = measure(lines, f, effSx, false);
          return m.width <= widthCapPx + 0.5;
        });
      } else {
        effSx = Math.max(0.1, effSx * (widthCapPx / metrics.width));
      }
      metrics = measure(lines, fontPx, effSx, false);
    }
    targetBoxW = (wrapEnabled && widthCapPx === null && !vertical)
      ? Math.max(boxW, metrics.width + padW + 0.2 * scale)
      : Math.max(1, metrics.width + padW + 0.2 * scale);
    targetBoxH = vertical
      ? Math.max(1, metrics.height + padH + 0.1 * scale)
      : Math.max(1, metrics.visualHeight + metrics.vPadPx * 2 + padH);
    fits = widthCapPx === null || metrics.width <= widthCapPx + 0.5;
  } else if (effectiveMode === 'auto_length') {
    lines = makeLines(fontPx, widthCapPx ?? Infinity, false);
    metrics = measure(lines, fontPx, effSx, vertical);
    // Height is fixed (or width in vertical mode); shrink font if lines exceed the fixed cross axis.
    if (!vertical && metrics.height > innerH + 0.5) {
      fontPx = shrinkBinary(minFontPx, baseFontPx, (f) => {
        const m = measure(lines, f, effSx, false);
        return m.height <= innerH + 0.5;
      });
      metrics = measure(lines, fontPx, effSx, false);
    } else if (vertical && metrics.width > innerW + 0.5) {
      fontPx = shrinkBinary(minFontPx, baseFontPx, (f) => {
        const m = measure(lines, f, effSx, true);
        return m.width <= innerW + 0.5;
      });
      metrics = measure(lines, fontPx, effSx, true);
    }
    if (!vertical && widthCapPx !== null && metrics.width > widthCapPx + 0.5) {
      if (keepAspect) {
        fontPx = shrinkBinary(minFontPx, fontPx, (f) => {
          const m = measure(lines, f, effSx, false);
          return m.width <= widthCapPx + 0.5 && m.height <= innerH + 0.5;
        });
      } else {
        effSx = Math.max(0.1, effSx * (widthCapPx / metrics.width));
      }
      metrics = measure(lines, fontPx, effSx, false);
    }
    targetBoxW = vertical ? boxW : Math.max(1, metrics.width + padW + 0.2 * scale);
    targetBoxH = vertical ? Math.max(1, metrics.height + padH + 0.2 * scale) : boxH;
    fits = vertical
      ? metrics.width <= innerW + 0.5
      : metrics.height <= innerH + 0.5 && (widthCapPx === null || metrics.width <= widthCapPx + 0.5);
  } else if (effectiveMode === 'long_text') {
    const wrapLimit = widthCapPx !== null ? Math.min(innerW, widthCapPx) : innerW;
    lines = makeLines(fontPx, wrapLimit, true);
    metrics = measure(lines, fontPx, effSx, vertical);
    targetBoxW = boxW;
    targetBoxH = vertical
      ? Math.max(1, metrics.height + padH + 0.1 * scale)
      : Math.max(1, metrics.visualHeight + metrics.vPadPx * 2 + padH);
    fits = vertical ? metrics.width <= innerW + 0.5 : metrics.width <= wrapLimit + 0.5;
  } else if (effectiveMode === 'fixed_frame' || effectiveMode === 'fixed_frame_wrap') {
    const doWrap = effectiveMode === 'fixed_frame_wrap' || wrapEnabled;
    const availW = variableLength && widthCapPx !== null ? widthCapPx
      : widthCapPx !== null ? Math.min(innerW, widthCapPx) : innerW;
    lines = makeLines(fontPx, availW, doWrap);
    metrics = measure(lines, fontPx, effSx, vertical);
    const fitsAt = (m, wLimit) => m.width <= wLimit + 0.5 && m.height <= innerH + 0.5;
    if (!fitsAt(metrics, availW)) {
      if (!doWrap && !vertical && !keepAspect) {
        // Compress width first while keeping font height as large as fits innerH.
        if (metrics.height > innerH + 0.5) {
          fontPx = shrinkBinary(minFontPx, baseFontPx, (f) => {
            const m = measure(lines, f, sx, false);
            return m.height <= innerH + 0.5;
          });
          metrics = measure(lines, fontPx, sx, false);
        }
        if (metrics.width > availW + 0.5) {
          effSx = Math.max(0.1, sx * (availW / metrics.width));
          metrics = measure(lines, fontPx, effSx, false);
          if (metrics.width > availW + 0.5) {
            fontPx = shrinkBinary(minFontPx, fontPx, (f) => {
              const m = measure(lines, f, effSx, false);
              return m.width <= availW + 0.5 && m.height <= innerH + 0.5;
            });
            metrics = measure(lines, fontPx, effSx, false);
          }
        }
      } else {
        fontPx = shrinkBinary(minFontPx, baseFontPx, (f) => {
          const testLines = makeLines(f, availW, doWrap);
          const m = measure(testLines, f, effSx, vertical);
          return fitsAt(m, availW);
        });
        lines = makeLines(fontPx, availW, doWrap);
        metrics = measure(lines, fontPx, effSx, vertical);
      }
    }
    if (variableLength && !vertical) {
      targetBoxW = Math.max(1, Math.min(widthCapPx !== null ? widthCapPx + padW : Infinity, metrics.width + padW + 0.2 * scale));
    }
    fits = fitsAt(metrics, availW);
  } else {
    // Legacy 'clip' mode: exact backward-compatible behavior (no silent font shrinking).
    const wrapLimit = widthCapPx !== null ? Math.min(innerW, widthCapPx) : innerW;
    lines = makeLines(fontPx, wrapLimit, wrapEnabled);
    metrics = measure(lines, fontPx, effSx, vertical);
    if (variableLength && !vertical) {
      targetBoxW = Math.max(1, Math.min(widthCapPx !== null ? widthCapPx + padW : Infinity, metrics.width + padW + 0.2 * scale));
      fits = metrics.height <= innerH + 0.5 && (widthCapPx === null || metrics.width <= widthCapPx + 0.5);
    } else {
      fits = metrics.width <= innerW + 0.5 && metrics.height <= innerH + 0.5;
    }
  }

  const drawH = Math.max(boxH, targetBoxH);
  const availH = Math.max(1, drawH - padH);
  let firstBaselineY;
  if (vertical) {
    firstBaselineY = pad.padY + metrics.verticalBaselineOffsetPx;
  } else if (valign === 'middle') {
    firstBaselineY = pad.padY + (availH - metrics.visualHeight) / 2 + metrics.visualAscPx;
  } else if (valign === 'bottom') {
    const slack = Math.max(0, availH - metrics.visualHeight);
    const botPad = Math.min(slack, Math.min(metrics.vPadPx, Math.max(metrics.extraBottomPx, slack / 2)));
    firstBaselineY = pad.padY + availH - botPad - (metrics.visualHeight - metrics.visualAscPx);
  } else {
    const slack = Math.max(0, availH - metrics.visualHeight);
    const topPad = Math.min(metrics.vPadPx, slack / 2);
    firstBaselineY = pad.padY + topPad + metrics.visualAscPx;
  }

  return {
    mode: effectiveMode,
    displayText,
    lines,
    fontPx,
    fontMm: fontPx / scale,
    scaleX: effSx,
    scaleY: effSy,
    spacingPx,
    maxCharSpacingPx: maxCharSpacingMm !== null ? maxCharSpacingMm * scale : null,
    lineHeightPx: metrics.lineHeightPx,
    contentWidthPx: metrics.width,
    contentHeightPx: metrics.height,
    visualAscPx: metrics.visualAscPx,
    visualDescPx: metrics.visualDescPx,
    visualHeightPx: metrics.visualHeight,
    vPadPx: metrics.vPadPx,
    firstBaselineY,
    verticalBaselineOffsetPx: metrics.verticalBaselineOffsetPx,
    targetBoxWidthPx: targetBoxW,
    targetBoxHeightPx: targetBoxH,
    pad,
    align,
    valign,
    baseline,
    fits,
    clipped: !fits,
  };
}

function shrinkBinary(minVal, maxVal, predicate) {
  if (predicate(maxVal)) return maxVal;
  if (!predicate(minVal)) return minVal;
  let lo = minVal, hi = maxVal;
  for (let i = 0; i < 18; i++) {
    const mid = (lo + hi) / 2;
    if (predicate(mid)) lo = mid;
    else hi = mid;
  }
  return lo;
}

/**
 * Computes the largest font size (in mm) that allows `text` to fill `[boxWidthMm, boxHeightMm]`
 * for "Fit to Paper" / "Fit to Print Area".
 */
export function fitTextFontSizeForBox(measureChar, object, rawText, boxWidthMm, boxHeightMm, scale) {
  const displayText = applyTextDisplayTransforms(rawText, object);
  const sx = Number(object.text_scale_x ?? 1);
  const sy = Number(object.text_scale_y ?? 1);
  const lineHeightMult = Number(object.line_height) || 1.2;
  const vertical = !!object.vertical;
  const spacingPx = Number(object.letter_spacing_mm || 0) * scale;
  const pad = framePaddingPx(object, scale);
  const availW = Math.max(1, boxWidthMm * scale - pad.padX * 2 - pad.extraRight);
  const availH = Math.max(1, boxHeightMm * scale - pad.padY * 2 - pad.extraBottom);
  const drag = object.drag_box && typeof object.drag_box === 'object' ? object.drag_box : null;
  const maxMm = Number.isFinite(Number(drag?.max_font_size_mm)) && Number(drag.max_font_size_mm) > 0
    ? Math.min(MAX_FONT_MM, Number(drag.max_font_size_mm)) : MAX_FONT_MM;
  const lines = displayText.split(/\r?\n/);
  const bestPx = shrinkBinary(MIN_SHRINK_FONT_MM * scale, maxMm * scale, (fPx) => {
    const m = measureBlock(measureChar, lines, fPx, spacingPx, sx, sy, lineHeightMult, vertical, scale, object);
    const reqH = vertical ? m.height : m.visualHeight + m.vPadPx * 2;
    return m.width <= availW + 0.25 && reqH <= availH + 0.25;
  });
  return Math.max(MIN_SHRINK_FONT_MM, Math.round((bestPx / scale) * 100) / 100);
}

/** Validates optional text / typography fields on a text or datetime object (legacy objects stay valid). */
export function validateTextFields(o) {
  if (!Number.isFinite(o.font_size_mm) || o.font_size_mm <= 0 || o.font_size_mm > MAX_FONT_MM) {
    throw new Error('字号须为 0–200 mm');
  }
  if (o.text_box_mode != null && !TEXT_BOX_MODE_IDS.includes(o.text_box_mode)) {
    throw new Error('文本框方式无效');
  }
  if (o.text_effect != null && !TEXT_EFFECT_IDS.includes(o.text_effect)) {
    throw new Error('文字效果无效');
  }
  if (o.align != null && !TEXT_ALIGN_IDS.includes(o.align)) {
    throw new Error('水平对齐方式无效');
  }
  if (o.valign != null && !TEXT_VALIGN_IDS.includes(o.valign)) {
    throw new Error('垂直对齐方式无效');
  }
  if (o.baseline != null && !TEXT_BASELINE_IDS.includes(o.baseline)) {
    throw new Error('基线对齐方式无效');
  }
  if (o.background_fill != null && !TEXT_BG_FILL_IDS.includes(o.background_fill)) {
    throw new Error('背景填充方式无效');
  }
  if (o.outline_width_mm != null && (!Number.isFinite(Number(o.outline_width_mm)) || Number(o.outline_width_mm) < 0.1 || Number(o.outline_width_mm) > 2.0)) {
    throw new Error('轮廓粗细须为 0.1–2.0 mm');
  }
  for (const flag of ['double_underline', 'double_strike', 'wrap_text', 'fix_frame_size', 'keep_aspect', 'invert_text', 'thousand_sep']) {
    if (o[flag] != null && typeof o[flag] !== 'boolean') {
      throw new Error('文字选项格式无效');
    }
  }
  if (o.drag_box != null) {
    const d = o.drag_box;
    if (!d || typeof d !== 'object' || Array.isArray(d)) throw new Error('拖曳框设置无效');
    if (d.max_font_size_mm != null && (!Number.isFinite(Number(d.max_font_size_mm)) || Number(d.max_font_size_mm) < 0.5 || Number(d.max_font_size_mm) > MAX_FONT_MM)) {
      throw new Error('最大字号须为 0.5–200 mm');
    }
    if (d.max_text_width_mm != null && (!Number.isFinite(Number(d.max_text_width_mm)) || Number(d.max_text_width_mm) < 1 || Number(d.max_text_width_mm) > 1000)) {
      throw new Error('最大宽度须为 1–1000 mm');
    }
    if (d.max_char_spacing_mm != null && (!Number.isFinite(Number(d.max_char_spacing_mm)) || Number(d.max_char_spacing_mm) < 0 || Number(d.max_char_spacing_mm) > 50)) {
      throw new Error('最大字距须为 0–50 mm');
    }
    if (d.variable_length != null && typeof d.variable_length !== 'boolean') {
      throw new Error('可变长度设置无效');
    }
  }
}
