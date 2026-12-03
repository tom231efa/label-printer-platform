import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';

const POPCOUNT = new Uint8Array(256);
for (let i = 0; i < 256; i += 1) {
  let v = i;
  let c = 0;
  while (v) {
    c += v & 1;
    v >>= 1;
  }
  POPCOUNT[i] = c;
}

function decodePackBits(buf, start, len) {
  const out = [];
  let i = start;
  const end = Math.min(buf.length, start + len);
  while (i < end) {
    const header = buf.readInt8(i);
    i += 1;
    if (header >= 0) {
      const count = header + 1;
      for (let k = 0; k < count && i < end; k += 1) {
        out.push(buf[i]);
        i += 1;
      }
    } else if (header >= -127) {
      const count = 1 - header;
      if (i >= end) break;
      const val = buf[i];
      i += 1;
      for (let k = 0; k < count; k += 1) out.push(val);
    }
  }
  return out;
}

function popcountBytes(bytes) {
  let total = 0;
  for (let i = 0; i < bytes.length; i += 1) total += POPCOUNT[bytes[i]];
  return total;
}

/** Counts exact black and red ink dots encoded on the Brother QL TCP wire. */
export function countQlWireDots(buf) {
  let i = 0;
  let compressed = false;
  let blackDots = 0;
  let redDots = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b) {
      if (i + 3 > buf.length) break;
      if (buf[i + 1] === 0x69) {
        const cmd = buf[i + 2];
        let len = 3;
        if (cmd === 0x7a) len = 13;
        else if (cmd === 0x64) len = 5;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b) len = 4;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) break;
      compressed = buf[i + 1] === 0x02;
      i += 2;
    } else if (b === 0x67 || b === 0x77) {
      if (i + 3 > buf.length) break;
      const channel = buf[i + 1];
      const n = buf[i + 2];
      if (i + 3 + n > buf.length) break;
      const decoded = compressed ? decodePackBits(buf, i + 3, n) : buf.subarray(i + 3, i + 3 + n);
      const dots = popcountBytes(decoded);
      if (b === 0x77 && channel === 0x02) redDots += dots;
      else blackDots += dots;
      i += 3 + n;
    } else if (b === 0x5a) {
      i += 1;
    } else if (b === 0x0c || b === 0x1a) {
      break;
    } else {
      i += 1;
    }
  }
  return { blackDots, redDots, totalDots: blackDots + redDots };
}

/** Counts exact black ink dots encoded on the Brother PT (`brother_raster`) TCP wire. */
export function countPtWireDots(buf) {
  let i = 0;
  let compressed = false;
  let blackDots = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b) {
      if (i + 3 > buf.length) break;
      if (buf[i + 1] === 0x69) {
        const cmd = buf[i + 2];
        let len = 3;
        if (cmd === 0x7a) len = 13;
        else if (cmd === 0x64) len = 5;
        else if (cmd === 0x4c) len = 6;
        else if (cmd === 0x43) len = 7;
        else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b || cmd === 0x70) len = 4;
        i += len;
      } else {
        i += 2;
      }
    } else if (b === 0x4d) {
      if (i + 2 > buf.length) break;
      compressed = buf[i + 1] === 0x02;
      i += 2;
    } else if (b === 0x47) {
      if (i + 3 > buf.length) break;
      const n = buf.readUInt16LE(i + 1);
      if (i + 3 + n > buf.length) break;
      const decoded = compressed ? decodePackBits(buf, i + 3, n) : buf.subarray(i + 3, i + 3 + n);
      blackDots += popcountBytes(decoded);
      i += 3 + n;
    } else if (b === 0x5a) {
      i += 1;
    } else if (b === 0x0c || b === 0x1a) {
      break;
    } else {
      i += 1;
    }
  }
  return { blackDots, totalDots: blackDots };
}

/** Counts exact ink dots in Epson ESC/LW raster packets (`1B 2E 00 v h 01 hLo hHi <stride bytes>`). */
export function countEpsonWireDots(buf) {
  let i = 0;
  let blackDots = 0;
  while (i < buf.length) {
    if (buf[i] === 0x1b && i + 1 < buf.length) {
      if (buf[i + 1] === 0x7b && i + 3 <= buf.length) {
        const len = buf[i + 2];
        i += 3 + len;
        continue;
      }
      if (buf[i + 1] === 0x2e && i + 8 <= buf.length && buf[i + 2] === 0x00 && buf[i + 5] === 0x01) {
        const height = buf.readUInt16LE(i + 6);
        const stride = Math.ceil(height / 8);
        if (i + 8 + stride <= buf.length) {
          blackDots += popcountBytes(buf.subarray(i + 8, i + 8 + stride));
          i += 8 + stride;
          continue;
        }
      }
    }
    i += 1;
  }
  return { blackDots, totalDots: blackDots };
}

function extractJobList(data) {
  if (Array.isArray(data)) return data;
  if (Array.isArray(data?.items)) return data.items;
  if (Array.isArray(data?.jobs)) return data.jobs;
  return [];
}

export async function waitForJobSettled(server, jobId, timeoutMs = 15_000) {
  const deadline = Date.now() + timeoutMs;
  let lastStatus = 'unknown';
  while (Date.now() < deadline) {
    const res = await server.apiJson('/api/jobs?limit=50');
    const found = (res.ok ? extractJobList(res.data) : []).find((j) => j.id === jobId);
    if (found?.status) {
      lastStatus = found.status;
      if (
        lastStatus === 'completed' ||
        lastStatus === 'succeeded' ||
        lastStatus === 'failed' ||
        lastStatus === 'needs_review' ||
        lastStatus === 'cancelled'
      ) {
        return found;
      }
    }
    await new Promise((r) => setTimeout(r, 80));
  }
  throw new Error(`Job ${jobId} did not settle in time (last=${lastStatus})`);
}

export async function submitAndCountWireDots(server, printerId, adapter, pagesBase64, settings, label) {
  if (adapter === 'brother_ql') server.fleet.ql.drainCapturedPages();
  const previewRes = await server.apiJson('/api/print/preview', {
    method: 'POST',
    body: {
      printer_id: printerId,
      pages_base64: pagesBase64,
      copies: 1,
      settings,
    },
  });
  assert.equal(
    previewRes.ok,
    true,
    `preview (${label}) failed: ${previewRes.status} ${JSON.stringify(previewRes.data)}`,
  );
  const preview = previewRes.data;

  const submitRes = await server.apiJson('/api/jobs/native', {
    method: 'POST',
    body: {
      printer_id: printerId,
      name: label,
      pages_base64: pagesBase64,
      copies: 1,
      settings: preview.effective_settings || settings,
      media_signature: preview.media_signature ?? null,
      target_fingerprint: preview.target_fingerprint ?? null,
      idempotency_key: randomUUID(),
    },
  });
  assert.equal(
    submitRes.ok,
    true,
    `submit (${label}) failed: ${submitRes.status} ${JSON.stringify(submitRes.data)}`,
  );
  const job = await waitForJobSettled(server, submitRes.data.job.id);
  assert.ok(
    job.status === 'completed' || job.status === 'succeeded',
    `job (${label}) status=${job.status} error=${job.last_error ?? job.error ?? ''}`,
  );

  if (adapter === 'brother_ql') {
    const captured = server.fleet.ql.drainCapturedPages();
    assert.equal(captured.length, pagesBase64.length, `QL captured page count mismatch (${label})`);
    const perPage = captured.map((b) => countQlWireDots(b).totalDots);
    return { perPage, minDots: Math.min(...perPage) };
  }
  if (adapter === 'brother_raster') {
    const sim = printerId === server.printers.pt12.id ? server.fleet.pt12 : server.fleet.pt;
    const raw = sim.getLastPageBytes();
    assert.ok(raw && raw.length > 0, `PT captured 0 bytes (${label})`);
    const dots = countPtWireDots(raw).totalDots;
    return { perPage: [dots], minDots: dots };
  }
  if (adapter === 'epson_labelworks') {
    const raw = server.fleet.epson.getLastJobBytes();
    assert.ok(raw && raw.length > 0, `Epson captured 0 bytes (${label})`);
    const dots = countEpsonWireDots(raw).totalDots;
    return { perPage: [dots], minDots: dots };
  }
  if (adapter === 'brother_vc500w') {
    const stats = server.fleet.vc.getLastRgbStats();
    return { perPage: [stats.nonWhitePixels], minDots: stats.nonWhitePixels };
  }
  throw new Error(`Unsupported adapter ${adapter}`);
}

export async function runFrontendExport(page, cfg) {
  return page.evaluate(async (input) => {
    const { createDefaultUnifiedDocument, createUnifiedObject, exportUnifiedPages } =
      globalThis.__UI3_TEXT__;
    const doc = createDefaultUnifiedDocument({
      colorMode: input.colorMode,
      widthMm: input.widthMm,
      heightMm: input.heightMm,
      dpi: input.dpi,
    });
    doc.canvas.length_mode = input.lengthMode ?? 'fixed';
    doc.canvas.margins_mm = input.marginsMm ?? { top: 0, right: 0, bottom: 0, left: 0 };
    if (input.labelShape !== undefined) {
      doc.canvas.label_shape = input.labelShape;
    }
    for (const spec of input.objects) {
      doc.objects.push(createUnifiedObject('shape', doc, spec));
    }
    const services =
      input.colorMode === 'monochrome' && input.rasterizeMonochrome
        ? {
            convertMonochromeImage: async (pngBase64, settings) =>
              globalThis.__r3cConvertMono(pngBase64, settings),
          }
        : {};
    try {
      const batch = await exportUnifiedPages(
        doc,
        {},
        {
          capabilities: input.capabilities ?? null,
          profile: input.profile ?? null,
          tiling: input.tiling ?? null,
          rasterizeMonochrome: Boolean(input.rasterizeMonochrome),
        },
        services,
      );
      return {
        allowed: true,
        pagesBase64: batch.pages.map((p) => p.pngBase64),
        warnings: batch.warnings,
        pageMeta: batch.pages.map((p) => ({
          widthPx: p.widthPx,
          heightPx: p.heightPx,
          tileNumber: p.tileNumber,
          totalTiles: p.totalTiles,
        })),
      };
    } catch (err) {
      return {
        allowed: false,
        error: err instanceof Error ? err.message : String(err),
        pagesBase64: [],
        warnings: [],
        pageMeta: [],
      };
    }
  }, cfg);
}

export async function probeAndCaps(server, printerId) {
  const probeRes = await server.apiJson(`/api/printers/${encodeURIComponent(printerId)}/probe`, {
    method: 'POST',
  });
  assert.equal(probeRes.ok, true, `probe failed for ${printerId}: ${probeRes.status}`);
  const capsRes = await server.apiJson(
    `/api/printers/${encodeURIComponent(printerId)}/print-capabilities`,
  );
  assert.equal(capsRes.ok, true, `caps failed for ${printerId}: ${capsRes.status}`);
  const caps = capsRes.data;
  const modeId = caps.default_settings?.mode || caps.modes?.[0]?.id;
  const profile = (caps.modes || []).find((m) => m.id === modeId) || caps.modes?.[0];
  assert.ok(profile, `missing profile for ${printerId}`);
  return { caps, profile, settings: caps.default_settings || { mode: modeId } };
}

/** Runs the 168-sample cross-mode Chromium pixel matrix across 7 consumable shapes × 3 modes × 2 length modes × 4 placements. */
export async function runCrossModeChromiumMatrix(page, seed) {
  return page.evaluate(async (seedVal) => {
    const {
      createDefaultUnifiedDocument,
      createUnifiedObject,
      exportUnifiedPages,
      compileFinalOutputMask,
      countCanvasInkPixels,
    } = globalThis.__UI3_TEXT__;

    let s = (seedVal ^ 0x9e3779b9) >>> 0;
    const rnd = () => {
      s = (s + 0x6d2b79f5) >>> 0;
      let t = Math.imul(s ^ (s >>> 15), 1 | s);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    const rng = (lo, hi) => Math.round((lo + rnd() * (hi - lo)) * 20) / 20;

    const shapes = [
      {
        id: 'continuous',
        w: 50,
        h: 24,
        shape: null,
        noPrint: () => ({ x: 10, y: 28, w: 8, h: 4 }),
        crossing: () => ({ x: 46, y: 8, w: 10, h: 6 }),
        inside: () => ({ x: rng(8, 24), y: rng(5, 12), w: 10, h: 6 }),
      },
      {
        id: 'fixed_diecut',
        w: 60,
        h: 29,
        shape: { kind: 'rectangular' },
        noPrint: () => ({ x: 65, y: 8, w: 6, h: 6 }),
        crossing: () => ({ x: 56, y: 8, w: 8, h: 6 }),
        inside: () => ({ x: rng(8, 30), y: rng(6, 14), w: 10, h: 6 }),
      },
      {
        id: 'round_24',
        w: 24,
        h: 24,
        shape: { kind: 'round' },
        noPrint: () => ({ x: rng(0.3, 1.0), y: rng(0.3, 1.0), w: 1.5, h: 1.5 }),
        crossing: () => ({ x: 1.5, y: 1.5, w: 7, h: 7 }),
        inside: () => ({ x: rng(7, 10), y: rng(7, 10), w: 5, h: 5 }),
      },
      {
        id: 'oval_38x25',
        w: 38.1,
        h: 25.4,
        shape: { kind: 'oval' },
        noPrint: () => ({ x: rng(0.3, 1.5), y: rng(0.3, 1.2), w: 2.0, h: 2.0 }),
        crossing: () => ({ x: 1.5, y: 1.5, w: 10, h: 8 }),
        inside: () => ({ x: rng(12, 18), y: rng(8, 12), w: 8, h: 6 }),
      },
      {
        id: 'self_lam',
        w: 45,
        h: 20,
        shape: {
          kind: 'self_laminating',
          laminate_zone: { region: { cross_start_mm: 8.4 }, outside_printable: false },
        },
        noPrint: () => ({ x: rng(6, 20), y: rng(10, 14), w: 8, h: 4 }),
        crossing: () => ({ x: 10, y: 4, w: 10, h: 8 }),
        inside: () => ({ x: rng(6, 22), y: rng(1, 3), w: 10, h: 4 }),
      },
      {
        id: 'flag_tube',
        w: 45,
        h: 21,
        shape: { kind: 'flag' },
        noPrint: () => ({ x: 50, y: 6, w: 6, h: 6 }),
        crossing: () => ({ x: 41, y: 6, w: 8, h: 6 }),
        inside: () => ({ x: rng(6, 20), y: rng(4, 10), w: 10, h: 6 }),
      },
      {
        id: 'cd_dvd_58',
        w: 58,
        h: 58,
        shape: { kind: 'round', center_hole: { diameter_mm: 22 } },
        noPrint: () => ({ x: 26, y: 26, w: 6, h: 6 }),
        crossing: () => ({ x: 36, y: 26, w: 8, h: 6 }),
        inside: () => ({ x: 42, y: 26, w: 6, h: 6 }),
      },
    ];

    const colorModes = ['monochrome', 'bicolor_black_red', 'full_color'];
    const lengthModes = ['fixed', 'auto'];
    const placements = ['noPrint', 'crossing', 'inside', 'mixed'];

    let total = 0;
    let allowed = 0;
    let blocked = 0;
    let mixedWarned = 0;
    const failures = [];

    const colorForMode = (m) =>
      m === 'monochrome' ? '#000000' : m === 'bicolor_black_red' ? '#D62828' : '#1D4ED8';

    for (const sh of shapes) {
      for (const colorMode of colorModes) {
        for (const lengthMode of lengthModes) {
          for (const placement of placements) {
            total += 1;
            const doc = createDefaultUnifiedDocument({
              colorMode,
              widthMm: sh.w,
              heightMm: sh.h,
              dpi: 150,
            });
            doc.canvas.length_mode = lengthMode;
            doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
            doc.canvas.bleed_mm = 0;
            doc.canvas.label_shape = sh.shape;
            const fill = colorForMode(colorMode);
            const pushBox = (id, b) =>
              doc.objects.push(
                createUnifiedObject('shape', doc, {
                  id,
                  shape_kind: 'rect',
                  x_mm: b.x,
                  y_mm: b.y,
                  width_mm: b.w,
                  height_mm: b.h,
                  fill_pattern: 'solid',
                  fill_color: fill,
                  stroke_width_mm: 0,
                }),
              );

            if (placement === 'mixed') {
              pushBox('ok', sh.inside());
              pushBox('lost', sh.noPrint());
            } else {
              pushBox('obj', sh[placement]());
            }

            const isFixedDieCut = sh.id !== 'continuous' && sh.id !== 'self_lam';
            const fakeProfile = isFixedDieCut
              ? {
                  id: sh.id,
                  label: sh.id,
                  feed_dpi: 150,
                  head_dpi: 150,
                  printable_height_points: Math.round((sh.h * 150) / 25.4),
                  tape_width_mm: Math.round(sh.h),
                  min_length_dots: Math.round((sh.w * 150) / 25.4),
                  max_length_dots: Math.round((sh.w * 150) / 25.4),
                  min_margin_dots: 0,
                  max_margin_dots: 0,
                  margin_dots: 0,
                  media_shape: 'die_cut',
                  upright_bitmap: false,
                  label_shape: sh.shape,
                }
              : null;
            const fakeCaps = fakeProfile ? { adapter: 'brother_ql', native: true } : null;

            try {
              const batch = await exportUnifiedPages(doc, {}, {
                capabilities: fakeCaps,
                profile: fakeProfile,
                rasterizeMonochrome: false,
              });
              allowed += 1;
              if (placement === 'noPrint') {
                failures.push({
                  case: `${sh.id}/${colorMode}/${lengthMode}/${placement}`,
                  reason: 'noPrint placement was unexpectedly ALLOWED',
                });
              }
              if (placement === 'mixed') {
                if (batch.warnings.includes('部分对象已完全超出可打印区')) {
                  mixedWarned += 1;
                } else {
                  failures.push({
                    case: `${sh.id}/${colorMode}/${lengthMode}/${placement}`,
                    reason: `missing fully-clipped warning, got ${JSON.stringify(batch.warnings)}`,
                  });
                }
              }
              for (const p of batch.pages) {
                const img = new Image();
                img.src = `data:image/png;base64,${p.pngBase64}`;
                await img.decode();
                const c = document.createElement('canvas');
                c.width = img.naturalWidth;
                c.height = img.naturalHeight;
                const ctx = c.getContext('2d', { willReadFrequently: true });
                ctx.drawImage(img, 0, 0);
                const mask = compileFinalOutputMask({
                  wireWidthPx: c.width,
                  wireHeightPx: c.height,
                  widthMm: p.widthMm,
                  heightMm: p.heightMm,
                  orientation: 'landscape',
                  labelShape: sh.shape,
                  profile: fakeProfile,
                  capabilities: fakeCaps,
                });
                const ink = countCanvasInkPixels(c, colorMode, { mask }).inkPixels;
                if (ink <= 0) {
                  failures.push({
                    case: `${sh.id}/${colorMode}/${lengthMode}/${placement}`,
                    reason: 'emitted page has 0 masked ink pixels!',
                  });
                }
              }
            } catch (err) {
              blocked += 1;
              if (placement !== 'noPrint') {
                failures.push({
                  case: `${sh.id}/${colorMode}/${lengthMode}/${placement}`,
                  reason: `unexpectedly BLOCKED: ${err instanceof Error ? err.message : String(err)}`,
                });
              }
            }
          }
        }
      }
    }

    return { total, allowed, blocked, mixedWarned, failures };
  }, seed);
}
