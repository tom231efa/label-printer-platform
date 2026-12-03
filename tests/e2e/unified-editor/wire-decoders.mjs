// Pure binary wire-format decoders and bitmap geometry analyzers for loopback mock printers
// (Epson LabelWorks ESC/P raster, Brother PT raster, Brother QL mono/two-color raster, Brother VC-500W XML+RGB24).

/** Decodes Brother TIFF PackBits (`M 02`) compressed raster bytes into a fixed-length line. */
export function decodePackBits(buf, expectedLen) {
  const out = new Uint8Array(expectedLen);
  let i = 0;
  let o = 0;
  while (i < buf.length && o < expectedLen) {
    const hdr = buf[i++];
    if (hdr <= 0x7f) {
      const count = hdr + 1;
      for (let k = 0; k < count && i < buf.length && o < expectedLen; k += 1) {
        out[o++] = buf[i++];
      }
    } else if (hdr >= 0x81) {
      const count = 257 - hdr;
      const val = i < buf.length ? buf[i++] : 0;
      for (let k = 0; k < count && o < expectedLen; k += 1) {
        out[o++] = val;
      }
    }
  }
  return out;
}

/**
 * Decodes an Epson LabelWorks TCP raster job (`ESC { ... }` commands + `ESC .` column packets).
 * Returns top-to-bottom `(x, y)` binary ink bitmap (`1` = ink, `0` = blank) where `y = 0` is the
 * top edge of the input PNG (`pin = height - 1 - y`).
 */
export function decodeEpsonWire(bytes) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes);
  let i = 0;
  let declaredWidth = 0;
  let leadingBlankT = 0;
  let wireHeight = 0;
  let cutParams = null;
  let density = null;
  const columns = [];

  while (i < buf.length) {
    if (buf[i] === 0x1b && i + 2 < buf.length && buf[i + 1] === 0x7b) {
      // Command frame: 0x1b '{' <len> <opcode> <params...> <checksum> '}'
      const frameLen = buf[i + 2];
      if (frameLen < 3 || i + 3 + frameLen > buf.length) break;
      const opcode = buf[i + 3];
      const params = buf.subarray(i + 4, i + 3 + frameLen - 2);
      if (opcode === 0x4c && params.length >= 4) {
        declaredWidth = params.readUInt32LE(0);
      } else if (opcode === 0x54 && params.length >= 2) {
        leadingBlankT = params.readUInt16LE(0);
      } else if (opcode === 0x43) {
        cutParams = Array.from(params);
      } else if (opcode === 0x44 && params.length >= 1) {
        density = params[0] - 5;
      }
      i += 3 + frameLen;
      continue;
    }
    if (buf[i] === 0x1b && i + 8 <= buf.length && buf[i + 1] === 0x2e) {
      // Raster column: 0x1b '.' 0 0 0 1 <hLo> <hHi> <stride bytes>
      const h = buf.readUInt16LE(i + 6);
      const stride = Math.ceil(h / 8);
      if (i + 8 + stride > buf.length) break;
      wireHeight = h;
      columns.push(buf.subarray(i + 8, i + 8 + stride));
      i += 8 + stride;
      continue;
    }
    i += 1;
  }

  const width = columns.length;
  const height = wireHeight;
  const bitmap = new Uint8Array(width * height);
  for (let x = 0; x < width; x += 1) {
    const col = columns[x];
    for (let y = 0; y < height; y += 1) {
      const pin = height - 1 - y;
      const bit = (col[pin >> 3] & (0x80 >> (pin & 7))) !== 0;
      if (bit) bitmap[y * width + x] = 1;
    }
  }
  return {
    width,
    height,
    declaredWidth,
    leadingBlankT,
    cutParams,
    density,
    bitmap,
  };
}

/**
 * Decodes one Brother PT raster page (`ESC i z/M/A/K/d`, `M`, `G`/`Z` raster lines).
 * `wireBitmap` holds the raw transmitted lines; `physicalBitmap` applies the printer's hardware
 * horizontal mirror (`ESC i M` bit 7 = `0x80`) so callers can inspect physical tape output directly.
 */
export function decodeBrotherPtWire(
  bytes,
  { printablePins = 320, rightMargin = 128, lineBytes = 70 } = {},
) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes);
  let i = 0;
  let declaredWidth = 0;
  let variousMode = 0;
  let advancedMode = 0;
  let marginDots = 0;
  let compression = 0;
  const lines = [];

  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;

  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b && i + 3 <= buf.length && buf[i + 1] === 0x69) {
      const cmd = buf[i + 2];
      if (cmd === 0x7a && i + 13 <= buf.length) {
        declaredWidth = buf.readUInt32LE(i + 7);
        i += 13;
      } else if (cmd === 0x4d && i + 4 <= buf.length) {
        variousMode = buf[i + 3];
        i += 4;
      } else if (cmd === 0x4b && i + 4 <= buf.length) {
        advancedMode = buf[i + 3];
        i += 4;
      } else if (cmd === 0x64 && i + 5 <= buf.length) {
        marginDots = buf.readUInt16LE(i + 3);
        i += 5;
      } else if (cmd === 0x4c && i + 6 <= buf.length) {
        i += 6;
      } else if (cmd === 0x43 && i + 7 <= buf.length) {
        i += 7;
      } else if (
        (cmd === 0x61 || cmd === 0x21 || cmd === 0x41 || cmd === 0x70) &&
        i + 4 <= buf.length
      ) {
        i += 4;
      } else {
        i += 3;
      }
      continue;
    }
    if (b === 0x4d && i + 2 <= buf.length) {
      compression = buf[i + 1];
      i += 2;
      continue;
    }
    if (b === 0x47 && i + 3 <= buf.length) {
      const n = buf.readUInt16LE(i + 1);
      if (i + 3 + n > buf.length) break;
      const raw = buf.subarray(i + 3, i + 3 + n);
      lines.push(compression === 0x02 ? decodePackBits(raw, lineBytes) : raw);
      i += 3 + n;
      continue;
    }
    if (b === 0x5a) {
      lines.push(new Uint8Array(lineBytes));
      i += 1;
      continue;
    }
    if (b === 0x0c || b === 0x1a) break;
    i += 1;
  }

  const width = lines.length;
  const height = printablePins;
  const wireBitmap = new Uint8Array(width * height);
  for (let x = 0; x < width; x += 1) {
    const line = lines[x];
    for (let y = 0; y < height; y += 1) {
      const pin = rightMargin + y;
      const byteIdx = pin >> 3;
      if (byteIdx < line.length && (line[byteIdx] & (0x80 >> (pin & 7))) !== 0) {
        wireBitmap[y * width + x] = 1;
      }
    }
  }
  const hardwareMirror = (variousMode & 0x80) !== 0;
  const autoCut = (variousMode & 0x40) !== 0;
  const physicalBitmap = hardwareMirror
    ? flipBitmapHorizontal(wireBitmap, width, height)
    : wireBitmap;

  return {
    width,
    height,
    declaredWidth,
    variousMode,
    advancedMode,
    hardwareMirror,
    autoCut,
    marginDots,
    compression,
    wireBitmap,
    physicalBitmap,
  };
}

/**
 * Decodes one Brother QL raster page (monochrome `g`/`Z` or two-color `w 01` + `w 02`).
 * QL always applies mirroring in software, so `blackBitmap`/`redBitmap` directly represent physical ink.
 */
export function decodeBrotherQlWire(
  bytes,
  { printablePins = 696, rightMargin = 12, lineBytes = 90 } = {},
) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes);
  let i = 0;
  let declaredWidth = 0;
  let variousMode = 0;
  let expandedMode = 0;
  let marginDots = 0;
  let compression = 0;
  const blackLines = [];
  const redLines = [];

  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;

  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b && i + 3 <= buf.length && buf[i + 1] === 0x69) {
      const cmd = buf[i + 2];
      if (cmd === 0x7a && i + 13 <= buf.length) {
        declaredWidth = buf.readUInt32LE(i + 7);
        i += 13;
      } else if (cmd === 0x4d && i + 4 <= buf.length) {
        variousMode = buf[i + 3];
        i += 4;
      } else if (cmd === 0x4b && i + 4 <= buf.length) {
        expandedMode = buf[i + 3];
        i += 4;
      } else if (cmd === 0x64 && i + 5 <= buf.length) {
        marginDots = buf.readUInt16LE(i + 3);
        i += 5;
      } else if (
        (cmd === 0x61 || cmd === 0x21 || cmd === 0x41) &&
        i + 4 <= buf.length
      ) {
        i += 4;
      } else {
        i += 3;
      }
      continue;
    }
    if (b === 0x4d && i + 2 <= buf.length) {
      compression = buf[i + 1];
      i += 2;
      continue;
    }
    if (b === 0x67 && i + 3 <= buf.length) {
      const n = buf[i + 2];
      if (i + 3 + n > buf.length) break;
      const raw = buf.subarray(i + 3, i + 3 + n);
      blackLines.push(compression === 0x02 ? decodePackBits(raw, lineBytes) : raw);
      i += 3 + n;
      continue;
    }
    if (b === 0x77 && i + 3 <= buf.length) {
      const plane = buf[i + 1];
      const n = buf[i + 2];
      if (i + 3 + n > buf.length) break;
      const raw = buf.subarray(i + 3, i + 3 + n);
      const line = compression === 0x02 ? decodePackBits(raw, lineBytes) : raw;
      if (plane === 0x01) blackLines.push(line);
      else if (plane === 0x02) redLines.push(line);
      i += 3 + n;
      continue;
    }
    if (b === 0x5a) {
      blackLines.push(new Uint8Array(lineBytes));
      i += 1;
      continue;
    }
    if (b === 0x0c || b === 0x1a) break;
    i += 1;
  }

  const twoColor = (expandedMode & 0x01) !== 0;
  const width = blackLines.length;
  const height = printablePins;
  const blackBitmap = new Uint8Array(width * height);
  const redBitmap = new Uint8Array(width * height);
  for (let x = 0; x < width; x += 1) {
    const bl = blackLines[x];
    const rl = redLines[x];
    for (let y = 0; y < height; y += 1) {
      const pin = rightMargin + y;
      const byteIdx = pin >> 3;
      const mask = 0x80 >> (pin & 7);
      if (bl && byteIdx < bl.length && (bl[byteIdx] & mask) !== 0) {
        blackBitmap[y * width + x] = 1;
      }
      if (rl && byteIdx < rl.length && (rl[byteIdx] & mask) !== 0) {
        redBitmap[y * width + x] = 1;
      }
    }
  }

  return {
    width,
    height,
    declaredWidth,
    twoColor,
    autoCut: (variousMode & 0x40) !== 0,
    marginDots,
    compression,
    blackBitmap,
    redBitmap,
  };
}

/** Parses Brother VC-500W `<print>` XML control fields + raw RGB24 buffer. */
export function decodeVc500wWire(job) {
  if (!job || typeof job.xml !== 'string') {
    throw new Error('Missing VC-500W wire job capture');
  }
  const tag = (name) => {
    const m = job.xml.match(new RegExp(`<${name}>([^<]*)</${name}>`));
    return m ? m[1].trim() : null;
  };
  const width = Number(tag('width') || 0);
  const height = Number(tag('height') || 0);
  const datasize = Number(tag('datasize') || 0);
  return {
    mode: tag('mode'),
    speed: Number(tag('speed') || 0),
    lpi: Number(tag('lpi') || 0),
    width,
    height,
    datasize,
    cutmode: tag('cutmode'),
    brightness: tag('brightness'),
    red: tag('color_balance_red'),
    green: tag('color_balance_green'),
    blue: tag('color_balance_blue'),
    rgb: Buffer.isBuffer(job.rgb) ? job.rgb : Buffer.from(job.rgb || []),
  };
}

export function flipBitmapHorizontal(bm, w, h) {
  const out = new Uint8Array(w * h);
  for (let y = 0; y < h; y += 1) {
    const row = y * w;
    for (let x = 0; x < w; x += 1) {
      out[row + (w - 1 - x)] = bm[row + x];
    }
  }
  return out;
}

export function rotateBitmap90Cw(bm, w, h) {
  // (x, y) in w*h -> (x' = h - 1 - y, y' = x) in h*w
  const outW = h;
  const outH = w;
  const out = new Uint8Array(outW * outH);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      out[x * outW + (h - 1 - y)] = bm[y * w + x];
    }
  }
  return { bitmap: out, width: outW, height: outH };
}

export function rotateBitmap90Ccw(bm, w, h) {
  // (x, y) in w*h -> (x' = y, y' = w - 1 - x) in h*w
  const outW = h;
  const outH = w;
  const out = new Uint8Array(outW * outH);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      out[(w - 1 - x) * outW + y] = bm[y * w + x];
    }
  }
  return { bitmap: out, width: outW, height: outH };
}

export function flipRgbHorizontal(rgb, w, h) {
  const out = Buffer.allocUnsafe(w * h * 3);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const s = (y * w + x) * 3;
      const d = (y * w + (w - 1 - x)) * 3;
      out[d] = rgb[s];
      out[d + 1] = rgb[s + 1];
      out[d + 2] = rgb[s + 2];
    }
  }
  return out;
}

export function rotateRgb90Ccw(rgb, w, h) {
  const outW = h;
  const outH = w;
  const out = Buffer.allocUnsafe(outW * outH * 3);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const s = (y * w + x) * 3;
      const d = ((w - 1 - x) * outW + y) * 3;
      out[d] = rgb[s];
      out[d + 1] = rgb[s + 1];
      out[d + 2] = rgb[s + 2];
    }
  }
  return { rgb: out, width: outW, height: outH };
}

/** Crops leading `padCols` columns from a bitmap (verifying they are all blank). */
export function stripLeadingBlankColumns(bm, w, h, padCols) {
  if (padCols <= 0) return { bitmap: bm, width: w, height: h, padInk: 0 };
  let padInk = 0;
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < padCols; x += 1) {
      if (bm[y * w + x]) padInk += 1;
    }
  }
  const outW = w - padCols;
  const out = new Uint8Array(outW * h);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < outW; x += 1) {
      out[y * outW + x] = bm[y * w + (x + padCols)];
    }
  }
  return { bitmap: out, width: outW, height: outH, padInk };
}

/** Computes spatial ink statistics on a binary bitmap. */
export function bitmapInkStats(bm, w, h) {
  let inkCount = 0;
  let minX = w;
  let maxX = -1;
  let minY = h;
  let maxY = -1;
  let sumX = 0;
  let sumY = 0;
  let leftHalfInk = 0;
  let rightHalfInk = 0;
  let topHalfInk = 0;
  let bottomHalfInk = 0;
  let borderInk = 0;
  const midX = w / 2;
  const midY = h / 2;
  const borderBand = Math.max(4, Math.round(Math.min(w, h) * 0.08));

  for (let y = 0; y < h; y += 1) {
    const row = y * w;
    for (let x = 0; x < w; x += 1) {
      if (!bm[row + x]) continue;
      inkCount += 1;
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
      sumX += x;
      sumY += y;
      if (x < midX) leftHalfInk += 1;
      else rightHalfInk += 1;
      if (y < midY) topHalfInk += 1;
      else bottomHalfInk += 1;
      if (x < borderBand || x >= w - borderBand || y < borderBand || y >= h - borderBand) {
        borderInk += 1;
      }
    }
  }
  return {
    inkCount,
    totalPixels: w * h,
    minX: inkCount ? minX : -1,
    maxX,
    minY: inkCount ? minY : -1,
    maxY,
    centroidX: inkCount ? sumX / inkCount : -1,
    centroidY: inkCount ? sumY / inkCount : -1,
    leftHalfInk,
    rightHalfInk,
    topHalfInk,
    bottomHalfInk,
    borderInk,
  };
}

/** Computes spatial color/ink statistics on an RGB24 buffer (white = `#FFFFFF`). */
export function rgbInkStats(rgb, w, h) {
  let nonWhiteCount = 0;
  let redDominantCount = 0;
  let blueDominantCount = 0;
  let sumX = 0;
  let sumY = 0;
  let leftHalfInk = 0;
  let rightHalfInk = 0;
  let topHalfInk = 0;
  let bottomHalfInk = 0;
  const midX = w / 2;
  const midY = h / 2;

  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const o = (y * w + x) * 3;
      const r = rgb[o];
      const g = rgb[o + 1];
      const b = rgb[o + 2];
      if (r >= 242 && g >= 242 && b >= 242) continue;
      nonWhiteCount += 1;
      sumX += x;
      sumY += y;
      if (x < midX) leftHalfInk += 1;
      else rightHalfInk += 1;
      if (y < midY) topHalfInk += 1;
      else bottomHalfInk += 1;
      if (r >= 140 && r - Math.max(g, b) >= 50) redDominantCount += 1;
      if (b >= 140 && b - Math.max(r, g) >= 50) blueDominantCount += 1;
    }
  }
  return {
    nonWhiteCount,
    redDominantCount,
    blueDominantCount,
    totalPixels: w * h,
    centroidX: nonWhiteCount ? sumX / nonWhiteCount : -1,
    centroidY: nonWhiteCount ? sumY / nonWhiteCount : -1,
    leftHalfInk,
    rightHalfInk,
    topHalfInk,
    bottomHalfInk,
  };
}

/** Pixel-wise difference summary between two equal-sized binary bitmaps. */
export function bitmapDiff(a, b) {
  if (a.length !== b.length) {
    throw new Error(`Bitmap length mismatch: ${a.length} vs ${b.length}`);
  }
  let diffPixels = 0;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) diffPixels += 1;
  }
  return {
    diffPixels,
    totalPixels: a.length,
    diffRatio: a.length > 0 ? diffPixels / a.length : 0,
  };
}
