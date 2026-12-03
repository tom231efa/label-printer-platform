// Real-Chromium harness for Suite 2 ("设置跟随"): bundles the production print/export pipeline
// via Vite/Rolldown and provides document builders, job polling, and PNG/orientation helpers.
import { createRequire } from 'node:module';
import path from 'node:path';
import { REPO_ROOT } from '../../pixel-parity/harness.mjs';
import { rotateBitmap90Ccw, rotateBitmap90Cw, rotateRgb90Ccw } from './wire-decoders.mjs';

const PKG_ROOT = path.join(REPO_ROOT, 'frontend', 'color-editor');
const WEB_ROOT = path.join(REPO_ROOT, 'web');
const VIRTUAL_ENTRY_ID = 'virtual:r3c-settings-follow-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

function buildEntrySource() {
  const imp = (rel) => JSON.stringify(path.join(PKG_ROOT, rel));
  return `
import { createUnifiedAssetRegistry } from ${imp('src/assets/unified-catalog.ts')};
import {
  computeUnifiedExportPreviewSummary,
  exportUnifiedPng,
} from ${imp('src/canvas/export/index.ts')};
import {
  buildInitialDraftSettings,
  prepareUnifiedPreview,
  resolveEffectivePrintSettings,
  serializeSettingsForBackend,
} from ${imp('src/features/print-dialog/index.ts')};
import { resolveEffectivePrintProfile } from ${imp('src/app/unified-paper-sync-helpers.ts')};
import { createDefaultUnifiedDocument } from ${imp('src/model/index.ts')};
import { computeSyncedDeviceMarginMm } from ${imp('src/store/unified-paper-sync.ts')};

const DEFAULT_RANGE = {
  copies: 1,
  range_mode: "current",
  row_start: 1,
  row_end: null,
  range_every: 1,
  include_hidden: false,
  copies_column: "",
  serial_count: 1,
  reset_after_print: false,
  reset_per_record: false,
  auto_row_length: false,
  job_title: "r3c-settings-follow",
};
const DEFAULT_TILING = {
  enabled: false,
  width_mm: 50,
  height_mm: 50,
  overlap_mm: 0,
  selected_tiles: null,
};
const DEFAULT_POOL = {
  strategy: "first_available",
  candidateIds: [],
  priority: 50,
  split: false,
};

function createHttpHost(origin, adminToken, recorder) {
  const api = async (apiPath, { method = "GET", body = undefined } = {}) => {
    const res = await globalThis.__r3cApiFetch({
      url: origin + apiPath,
      method,
      adminToken,
      body,
    });
    if (!res.ok) {
      throw new Error((res.data && (res.data.error || res.data.message)) || ("HTTP " + res.status + " on " + apiPath));
    }
    return res.data;
  };

  return {
    getPrintCapabilities: (printerId) =>
      api("/api/printers/" + encodeURIComponent(printerId) + "/print-capabilities"),
    convertMonochromeImage: (input) =>
      api("/api/images/monochrome", { method: "POST", body: input }),
    previewPrint: (input) => {
      recorder.previewRequests.push(structuredClone(input));
      return api("/api/print/preview", { method: "POST", body: input });
    },
    submitNativeJob: (input) => {
      recorder.submitRequests.push(structuredClone(input));
      return api("/api/jobs/native", { method: "POST", body: input });
    },
  };
}

function encodeBytesBase64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

async function decodePngPixels(base64, mode = "binary", threshold = 140) {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  const blob = new Blob([bytes], { type: "image/png" });
  const bmp = await createImageBitmap(blob);
  const canvas = document.createElement("canvas");
  canvas.width = bmp.width;
  canvas.height = bmp.height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(bmp, 0, 0);
  bmp.close();
  const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
  if (mode === "rgb") {
    const out = new Uint8Array(canvas.width * canvas.height * 3);
    for (let i = 0, o = 0; i < data.length; i += 4, o += 3) {
      out[o] = data[i];
      out[o + 1] = data[i + 1];
      out[o + 2] = data[i + 2];
    }
    return { width: canvas.width, height: canvas.height, rgbBase64: encodeBytesBase64(out) };
  }
  if (mode === "bicolor") {
    const black = new Uint8Array(canvas.width * canvas.height);
    const red = new Uint8Array(canvas.width * canvas.height);
    for (let p = 0; p < black.length; p += 1) {
      const r = data[p * 4];
      const g = data[p * 4 + 1];
      const b = data[p * 4 + 2];
      if (r >= 128 && g < 128 && b < 128 && r - Math.max(g, b) >= 64) {
        red[p] = 1;
      } else {
        const lum = (299 * r + 587 * g + 114 * b + 500) / 1000;
        if (lum < 128) black[p] = 1;
      }
    }
    return {
      width: canvas.width,
      height: canvas.height,
      blackBase64: encodeBytesBase64(black),
      redBase64: encodeBytesBase64(red),
    };
  }
  const bm = new Uint8Array(canvas.width * canvas.height);
  for (let p = 0; p < bm.length; p += 1) {
    const lum = (299 * data[p * 4] + 587 * data[p * 4 + 1] + 114 * data[p * 4 + 2]) / 1000;
    if (lum < threshold) bm[p] = 1;
  }
  return { width: canvas.width, height: canvas.height, bitmapBase64: encodeBytesBase64(bm) };
}

async function runPreviewAndSubmit({
  origin,
  adminToken,
  printer,
  capabilities,
  doc,
  draftOverrides = {},
  submit = true,
  decodeMode = "binary",
  decodeThreshold = 140,
}) {
  const recorder = { previewRequests: [], submitRequests: [] };
  const host = createHttpHost(origin, adminToken, recorder);
  const canonicalDoc = {
    ...doc,
    sequence: createDefaultUnifiedDocument({ colorMode: doc.color_mode }).sequence,
  };
  const initialDraft = buildInitialDraftSettings(printer, capabilities, canonicalDoc);
  const initialProfile = resolveEffectivePrintProfile(capabilities, initialDraft, printer);
  const syncedMargin = computeSyncedDeviceMarginMm(canonicalDoc, capabilities, initialProfile);
  const settings = {
    ...initialDraft,
    ...(syncedMargin !== null ? { margin_mm: syncedMargin } : {}),
    ...draftOverrides,
  };
  const profile = resolveEffectivePrintProfile(capabilities, settings, printer);
  const effective = resolveEffectivePrintSettings({
    doc: canonicalDoc,
    draft: settings,
    printer,
    capabilities,
    profile,
  });

  const exportServices = {
    assets: createUnifiedAssetRegistry(),
    convertMonochromeImage: (pngBase64, monoSettings) =>
      host.convertMonochromeImage({ payload_base64: pngBase64, settings: monoSettings }),
  };

  const canvasExport = await exportUnifiedPng(canonicalDoc, {
    useDeviceResolution: false,
    targetSpec: {
      feed_dpi: profile?.feed_dpi ?? canonicalDoc.canvas.dpi,
      head_dpi: profile?.head_dpi ?? canonicalDoc.canvas.dpi,
      dots_per_mm: (profile?.head_dpi ?? canonicalDoc.canvas.dpi) / 25.4,
      mirrorOutput: canonicalDoc.mirror_output,
      rasterizeMonochrome: canonicalDoc.color_mode === "monochrome",
    },
    dataContext: { row: {}, index: 0, now: new Date("2026-06-15T10:00:00Z") },
    services: exportServices,
    download: false,
  });
  const canvasPngBytes = new Uint8Array(await canvasExport.blob.arrayBuffer());
  const canvasDecoded = await decodePngPixels(
    encodeBytesBase64(canvasPngBytes),
    decodeMode,
    decodeThreshold,
  );

  const prepared = await prepareUnifiedPreview({
    doc: canonicalDoc,
    printer,
    printers: [printer],
    capabilities,
    capabilitiesById: new Map([[printer.id, capabilities]]),
    settings,
    range: { ...DEFAULT_RANGE },
    tiling: { ...DEFAULT_TILING },
    pool: { ...DEFAULT_POOL },
    host,
    exportServices,
  });

  const backendPreviewB64 = prepared.pages[0]?.pngBase64 || "";
  const backendPreviewDecoded = backendPreviewB64
    ? await decodePngPixels(backendPreviewB64, decodeMode, decodeThreshold)
    : null;

  let job = null;
  if (submit && prepared.nativeRequest) {
    const idempotencyKey = "r3c-" + Date.now() + "-" + Math.random().toString(36).slice(2, 10);
    const submitRes = await host.submitNativeJob({
      ...prepared.nativeRequest,
      idempotency_key: idempotencyKey,
    });
    job = submitRes.job || submitRes;
  }

  return {
    effective,
    previewRequest: recorder.previewRequests[0] || null,
    submitRequest: recorder.submitRequests[0] || null,
    preparedMeta: {
      totalSourcePages: prepared.totalSourcePages,
      totalOutputPages: prepared.totalOutputPages,
      rotatePreviewForPortrait: Boolean(prepared.rotatePreviewForPortrait),
      effectiveSettings: prepared.effectiveSettings,
      pageWidthPx: prepared.pages[0]?.widthPx ?? 0,
      pageHeightPx: prepared.pages[0]?.heightPx ?? 0,
    },
    canvasDecoded,
    backendPreviewDecoded,
    jobId: job?.id || null,
  };
}

globalThis.__R3C_SETTINGS_FOLLOW__ = {
  createDefaultUnifiedDocument,
  buildInitialDraftSettings,
  serializeSettingsForBackend,
  resolveEffectivePrintSettings,
  computeUnifiedExportPreviewSummary,
  runPreviewAndSubmit,
};
`;
}

let cachedBundle = null;

/** Builds (and caches) the ESM browser bundle containing the production print & export pipeline. */
export async function getSettingsFollowBundle() {
  if (cachedBundle) return cachedBundle;
  const req = createRequire(path.join(PKG_ROOT, 'package.json'));
  const { build } = req('vite');
  const entrySource = buildEntrySource();
  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: PKG_ROOT,
    plugins: [
      {
        name: 'virtual-r3c-settings-follow',
        resolveId(id) {
          return id === VIRTUAL_ENTRY_ID ? RESOLVED_VIRTUAL_ID : null;
        },
        load(id) {
          return id === RESOLVED_VIRTUAL_ID ? entrySource : null;
        },
      },
    ],
    resolve: { alias: { '@mono': WEB_ROOT } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: 'es2022',
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: { format: 'es', codeSplitting: false },
      },
    },
  });
  for (const item of Array.isArray(output) ? output : [output]) {
    if ('output' in item) {
      for (const chunk of item.output) {
        if (chunk.type === 'chunk' && chunk.isEntry) {
          cachedBundle = chunk.code;
          return cachedBundle;
        }
      }
    }
  }
  throw new Error('Failed to bundle R3c settings-follow harness');
}

/** Builds an asymmetric shadowed-`F` v3 UnifiedDocument for mirror and page-settings matrix tests. */
export function makeAsymmetricFDoc({
  colorMode = 'monochrome',
  widthMm = 50,
  heightMm = 20.32,
  orientation = 'landscape',
  dpi = 300,
  mirrorOutput = false,
  lengthMode = 'fixed',
  marginMm = 2,
  invert = false,
  pageFrame = null,
  cutLines = [],
  background = { kind: 'color', color: '#FFFFFF' },
  printPrefs = null,
  textColor = '#000000',
  withRedAccent = false,
  withShadow = true,
} = {}) {
  const isPortrait = orientation === 'portrait';
  const docW = isPortrait ? heightMm : widthMm;
  const docH = isPortrait ? widthMm : heightMm;
  const textObj = {
    id: 'obj-f-main',
    type: 'text',
    name: 'Shadowed F',
    parent_id: null,
    x_mm: Number((docW * 0.14).toFixed(2)),
    y_mm: Number((docH * 0.16).toFixed(2)),
    width_mm: Number((docW * 0.42).toFixed(2)),
    height_mm: Number((docH * 0.56).toFixed(2)),
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: 'F',
    font_family: 'Noto Sans SC',
    font_size_mm: Number(Math.max(6, Math.min(docW, docH) * 0.46).toFixed(2)),
    bold: true,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: 'left',
    valign: 'top',
    baseline: 'standard',
    vertical: false,
    line_height: 1.15,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: 'straight',
    arc_degrees: 120,
    arc_radius_mm: 20,
    text_box_mode: 'fixed_frame',
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: false,
    thousand_sep: false,
    color: textColor,
    invert_text: false,
    background_fill: 'transparent',
    background_color: '#FFFFFF',
    mono_effect: withShadow && colorMode === 'monochrome' ? 'shadow' : 'none',
    mono_shadow: withShadow && colorMode === 'monochrome',
    mono_shadow_x_mm: 1.4,
    mono_shadow_y_mm: 1.2,
    outline_width_mm: 0.3,
    color_deco:
      withShadow && colorMode === 'full_color'
        ? {
            style: 'shadow',
            stroke_color: '#000000',
            stroke_width_mm: 0.3,
            shadow_color: '#333333',
            shadow_opacity: 0.9,
            shadow_blur_mm: 0,
            shadow_offset_x_mm: 1.4,
            shadow_offset_y_mm: 1.2,
          }
        : {
            style: 'none',
            stroke_color: '#000000',
            stroke_width_mm: 0,
            shadow_color: '#000000',
            shadow_opacity: 0,
            shadow_blur_mm: 0,
            shadow_offset_x_mm: 0,
            shadow_offset_y_mm: 0,
          },
  };

  const objects = [textObj];
  if (withRedAccent) {
    objects.push({
      id: 'obj-red-bar',
      type: 'shape',
      name: 'Left Red Accent',
      parent_id: null,
      x_mm: Number((docW * 0.1).toFixed(2)),
      y_mm: Number((docH * 0.72).toFixed(2)),
      width_mm: Number((docW * 0.24).toFixed(2)),
      height_mm: Number((docH * 0.14).toFixed(2)),
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: 'rect',
      arc_kind: 'open',
      fill_color: '#D62828',
      fill_pattern: 'solid',
      stroke_color: '#D62828',
      stroke_width_mm: 0,
      line_style: 'solid',
      dash: [],
      radius_mm: 0,
      sides: 5,
      star: false,
      star_ratio: 50,
      start_angle: 0,
      end_angle: 360,
    });
  }

  return {
    schema_version: 3,
    color_mode: colorMode,
    canvas: {
      width_mm: docW,
      height_mm: docH,
      dpi,
      type_id: 'custom',
      orientation,
      length_mode: lengthMode,
      margin_preset: 'custom',
      margins_mm: { top: marginMm, right: marginMm, bottom: marginMm, left: marginMm },
      margin_uniform: true,
      bleed_mm: colorMode === 'full_color' ? 0.508 : 0,
      cut_lines: cutLines,
    },
    background,
    page_frame: pageFrame,
    groups: [],
    objects,
    table_groups: [],
    image_settings: {
      algorithm: 'threshold',
      threshold: 140,
      brightness: 0,
      contrast: 1,
      gamma: 1,
      invert,
      sharpen: 0,
      adaptive_window: 15,
      adaptive_k: 0.2,
      auto_contrast: false,
    },
    sequence: {
      enabled: false,
      field: '序号',
      mode: 'numeric',
      radix: 10,
      start: 1,
      start_text: '1',
      step: 1,
      digits: 3,
      zero_fill: true,
      thousand_sep: false,
      limit: '',
      format: '',
      prefix: '',
      suffix: '',
      repeat: 1,
      alpha_start: 'A',
      substring_template: '',
      substring_start: 1,
      substring_length: 1,
      substring_kind: 'numeric',
      segments: [],
      continue_offset: 0,
      reset_after_print: false,
    },
    guides: [],
    guides_locked: false,
    guide_regions: [],
    mirror_output: mirrorOutput,
    print_prefs: printPrefs ?? {
      mode: 'vivid',
      brightness: 0,
      color_balance: [0, 0, 0],
      cut_mode: 'full',
    },
  };
}

/** Orients a mono/bicolor/RGB backend or wire bitmap back into logical canvas coordinates. */
export function orientWireToCanvas(bm, w, h, orientation, kind) {
  if (kind === 'vc500w') {
    return orientation === 'landscape' ? rotateRgb90Ccw(bm, w, h) : { rgb: bm, width: w, height: h };
  }
  if (orientation !== 'portrait') return { bitmap: bm, width: w, height: h };
  return kind === 'ql_bicolor' ? rotateBitmap90Ccw(bm, w, h) : rotateBitmap90Cw(bm, w, h);
}

/** Polls `/api/jobs?limit=50` until the native job finishes (`completed`) or fails. */
export async function pollJobCompleted(server, jobId, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let lastStatus = 'unknown';
  while (Date.now() < deadline) {
    const res = await server.apiJson('/api/jobs?limit=50');
    const list = Array.isArray(res.data)
      ? res.data
      : Array.isArray(res.data?.items)
        ? res.data.items
        : Array.isArray(res.data?.jobs)
          ? res.data.jobs
          : [];
    const found = res.ok ? list.find((j) => j.id === jobId) : null;
    if (found) {
      lastStatus = found.status;
      if (lastStatus === 'completed') return found;
      if (lastStatus === 'failed' || lastStatus === 'cancelled' || lastStatus === 'needs_review') {
        throw new Error(`Job ${jobId} ended with ${lastStatus}: ${JSON.stringify(found)}`);
      }
    }
    await new Promise((resolve) => setTimeout(resolve, 80));
  }
  throw new Error(`Timed out waiting for job ${jobId} (lastStatus=${lastStatus})`);
}

/** Parses width and height directly from a PNG file buffer's IHDR chunk. */
export function parsePngIhdr(buf) {
  const b = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
  if (b.length < 24 || b.readUInt32BE(0) !== 0x89504e47) {
    throw new Error('Invalid PNG header');
  }
  return {
    width: b.readUInt32BE(16),
    height: b.readUInt32BE(20),
  };
}

/** Base64 -> Uint8Array helper in Node. */
export function b64ToBytes(b64) {
  return new Uint8Array(Buffer.from(b64, 'base64'));
}
