#!/usr/bin/env node
/**
 * Deterministic generator and byte-for-byte verifier for schema v3 unified-editor
 * contract fixtures under `tests/fixtures/unified-editor/v3/`.
 *
 * Usage:
 *   node tests/fixtures/unified-editor/generate-v3-fixtures.mjs          # write fixtures
 *   node tests/fixtures/unified-editor/generate-v3-fixtures.mjs --check  # verify byte-for-byte
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  STICKERS as COLOR_STICKERS,
  TEMPLATES as COLOR_TEMPLATES,
} from '../../../frontend/color-editor/src/assets/catalog.ts';
import {
  convertDocumentToColorMode,
  createDefaultCropRect,
  createDefaultDateTimeOffset,
  createDefaultImageFilter,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  extractUnifiedAssetReferences,
  migrateV1ToV3,
  migrateV2ToV3,
  removeColorElementsForMode,
  validateUnifiedDocument,
} from '../../../frontend/color-editor/src/model/index.ts';

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, '..', '..', '..');
export const V3_FIXTURE_DIR = path.join(SCRIPT_DIR, 'v3');
export const REGEN_COMMAND = 'node tests/fixtures/unified-editor/generate-v3-fixtures.mjs';

const STICKER_BY_ID = new Map(COLOR_STICKERS.map((s) => [s.id, s]));
const TINY_PNG_DATA_URL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

function makeDowngradeOptions(sourceMode) {
  return {
    stickerDefaultPalette: (stickerId) => {
      const def = STICKER_BY_ID.get(stickerId);
      if (!def) return undefined;
      return sourceMode === 'bicolor_black_red' ? def.bicolorPalette : def.palette;
    },
  };
}

function buildSyntheticContractV3() {
  const doc = createDefaultUnifiedDocument({
    colorMode: 'full_color',
    widthMm: 80,
    heightMm: 40,
    dpi: 300,
    marginPreset: 'small',
  });
  doc.canvas.type_id = 'contract-synthetic-80x40';
  doc.canvas.bleed_mm = 0.5;
  doc.background = {
    kind: 'image',
    asset_id: 'sha256_bg_contract_01',
    fit: 'cover',
    crop_rect: { x: 0.05, y: 0.05, w: 0.9, h: 0.9 },
    filter: { preset: 'vivid', brightness: 5, contrast: 10, saturation: 15 },
    opacity: 0.85,
  };
  doc.page_frame = {
    frame_id: 'frame-corners',
    primary_color: '#2980B9',
    secondary_color: '#F1C40F',
    inset_mm: 1.5,
    stroke_scale: 1.2,
  };
  doc.groups = [
    {
      id: 'grp-outer',
      name: 'Outer Group',
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
    {
      id: 'grp-inner',
      name: 'Inner Group',
      parent_id: 'grp-outer',
      collapsed: false,
      visible: true,
      locked: false,
    },
  ];

  const baseCommon = (id, name, parentId, x, y, w, h) => ({
    id,
    name,
    parent_id: parentId,
    x_mm: x,
    y_mm: y,
    width_mm: w,
    height_mm: h,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
  });

  const textBase = {
    font_family: 'Noto Sans SC',
    font_size_mm: 4,
    bold: true,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: 'left',
    valign: 'middle',
    baseline: 'standard',
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0.2,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: 'straight',
    arc_degrees: 120,
    arc_radius_mm: 15,
    text_box_mode: 'fixed_frame_wrap',
    wrap_text: true,
    fix_frame_size: true,
    keep_aspect: true,
    drag_box: {
      max_font_size_mm: 8,
      max_text_width_mm: 40,
      max_char_spacing_mm: 2,
      variable_length: true,
    },
    thousand_sep: false,
    color: '#2980B9',
    invert_text: false,
    background_fill: 'solid',
    background_color: '#EAF4FC',
    mono_effect: 'none',
    outline_width_mm: 0.3,
    mono_shadow: false,
    mono_shadow_x_mm: 0.5,
    mono_shadow_y_mm: 0.5,
    color_deco: {
      ...createDefaultUnifiedTextDeco(),
      style: 'shadow_outline',
      stroke_color: '#FFFFFF',
      stroke_width_mm: 0.4,
      shadow_color: '#2B2F36',
      shadow_opacity: 0.45,
      shadow_blur_mm: 1,
      shadow_offset_x_mm: 0.5,
      shadow_offset_y_mm: 0.5,
    },
  };

  doc.objects = [
    {
      ...baseCommon('obj-text', 'Header Text', 'grp-outer', 4, 3, 30, 8),
      type: 'text',
      opacity: 0.9,
      link_id: 'lnk-header',
      content: 'Contract {{SN}}',
      ...textBase,
    },
    {
      ...baseCommon('obj-dt', 'DateTime', 'grp-inner', 4, 12, 24, 6),
      type: 'datetime',
      ...textBase,
      color: '#D62828',
      background_fill: 'transparent',
      background_color: '#FFFFFF',
      color_deco: { ...createDefaultUnifiedTextDeco(), style: 'outline', stroke_color: '#FFFFFF' },
      dt_format: 'YYYY-MM-DD HH:mm',
      dt_update_mode: 'manual',
      dt_fixed_value: '2024-02-29 12:30:00',
      dt_offset: { ...createDefaultDateTimeOffset(), days: 7 },
      dt_offset_field: 'EXP_DAYS',
      dt_offset_field_unit: 'days',
      dt_offset_field_sign: 1,
      dt_half_width: true,
    },
    {
      ...baseCommon('obj-bc', 'Barcode', 'grp-outer', 36, 3, 20, 14),
      type: 'barcode',
      content: 'SN-2026-0001',
      symbology: 'PDF_417',
      size_mode: 'mm',
      scale: 2,
      bar_height: 50,
      narrow_bar_mm: 0.3,
      bar_height_mm: 10,
      include_text: true,
      color: '#1B2631',
      options: { pdf417_cols: 6, pdf417_rows: 12, pdf417_ec_level: 2, pdf417_compact: false },
      partial_sequence: { enabled: true, start: 8, length: 4, field: 'SN' },
    },
    {
      ...baseCommon('obj-img-asset', 'Photo Asset', null, 58, 3, 16, 16),
      type: 'image',
      asset_id: 'sha256_obj_contract_02',
      inline_source: null,
      inline_original: null,
      natural_width: 640,
      natural_height: 480,
      fit: 'cover',
      crop_rect: createDefaultCropRect(),
      trim_shape: 'ellipse',
      transparent_bg: false,
      filter: { preset: 'warm_red', brightness: 10, contrast: 5, saturation: -10 },
      bicolor_mode: 'threshold',
      image_settings: {
        algorithm: 'sauvola',
        threshold: 128,
        brightness: 0.1,
        contrast: 1.2,
        gamma: 1.1,
        sharpen: 0.5,
        adaptive_window: 15,
        adaptive_k: 0.2,
        invert: false,
        auto_contrast: true,
        target_width: 600,
        target_height: 400,
        fit: 'contain',
      },
    },
    {
      ...baseCommon('obj-img-inline', 'Inline Image', null, 58, 21, 16, 14),
      type: 'image',
      asset_id: null,
      inline_source: TINY_PNG_DATA_URL,
      inline_original: TINY_PNG_DATA_URL,
      natural_width: 1,
      natural_height: 1,
      fit: 'contain',
      crop_rect: createDefaultCropRect(),
      trim_shape: 'rectangle',
      transparent_bg: true,
      filter: createDefaultImageFilter(),
      bicolor_mode: 'dither',
      image_settings: null,
    },
    {
      ...baseCommon('obj-shape', 'Pattern Rect', null, 4, 20, 18, 12),
      type: 'shape',
      table_group: 'tbl-contract',
      table_cell: { row: 0, col: 0 },
      shape_kind: 'rect',
      radius_mm: 1.5,
      radius_y_mm: 1.5,
      sides: 4,
      star: false,
      star_ratio: 50,
      arc_kind: 'pie',
      start_angle: 0,
      end_angle: 270,
      fill_color: '#E67E22',
      fill_pattern: 'diag_right',
      pattern_color: '#2980B9',
      pattern_bg: 'transparent',
      pattern_spacing_mm: 2,
      stroke_color: '#000000',
      stroke_width_mm: 0.3,
      line_style: 'dash',
      dash: [2, 1],
    },
    {
      ...baseCommon('obj-line', 'Rule', null, 24, 21, 14, 2),
      type: 'line',
      stroke_color: '#8E44AD',
      stroke_width_mm: 0.4,
      line_style: 'dash_dot',
      dash: [3, 1, 1, 1],
      start_cap: 'circle',
      end_cap: 'arrow_filled',
      cap_angle: 30,
      cap_length_mm: 2,
    },
    {
      ...baseCommon('obj-sym', 'Symbol', null, 24, 25, 8, 8),
      type: 'symbol',
      symbol_id: 'arrow-right',
      color: '#27AE60',
    },
    {
      ...baseCommon('obj-stk', 'Sticker', null, 34, 25, 10, 10),
      type: 'sticker',
      sticker_id: 'office-star',
      palette_overrides: { primary: '#E84393', accent: '#F1C40F' },
    },
    {
      ...baseCommon('obj-frm', 'Mono Frame', null, 46, 25, 10, 10),
      type: 'frame',
      frame_id: 'rounded_double',
      stroke_mm: 0.5,
      corner_mm: 2,
      color: '#16A085',
    },
  ];

  doc.table_groups = [
    {
      id: 'tbl-contract',
      name: 'Contract Table',
      rows: 2,
      columns: 2,
      x_mm: 4,
      y_mm: 20,
      width_mm: 36,
      height_mm: 16,
      font_size_mm: 3,
      line_width_mm: 0.25,
      line_style: 'solid',
      line_color: '#2980B9',
      padding_mm: 0.6,
      borders: {
        outer: { style: 'solid', width_mm: 0.4, color: '#D62828' },
        inner_h: { style: 'dash', width_mm: 0.2, color: '#2980B9' },
        inner_v: { style: 'dot', width_mm: 0.2 },
      },
      lock_table_size: true,
      lock_cell_size: false,
      collapsed: false,
      cells: [
        {
          row: 0,
          col: 0,
          rowspan: 1,
          colspan: 1,
          text: 'Text cell with stale image payload ignored for asset extraction',
          kind: 'text',
          image: {
            asset_id: 'sha256_ignored_non_image_cell',
            fit: 'contain',
            flip_x: false,
            flip_y: false,
            transparent_bg: false,
            crop_rect: createDefaultCropRect(),
          },
        },
        {
          row: 0,
          col: 1,
          rowspan: 1,
          colspan: 1,
          text: '2026-06-15',
          kind: 'datetime',
          datetime: {
            dt_format: 'YYYY/MM/DD',
            dt_update_mode: 'at_print',
            dt_fixed_value: '',
            dt_offset: createDefaultDateTimeOffset(),
            dt_offset_field: '',
            dt_offset_field_unit: 'days',
            dt_offset_field_sign: 1,
            dt_half_width: true,
          },
        },
        {
          row: 1,
          col: 0,
          rowspan: 1,
          colspan: 1,
          text: '987654',
          kind: 'barcode',
          barcode: {
            symbology: 'CODE_128',
            size_mode: 'mm',
            scale: 2,
            bar_height: 40,
            narrow_bar_mm: 0.25,
            bar_height_mm: 6,
            include_text: true,
            options: { check_digit: true },
          },
        },
        {
          row: 1,
          col: 1,
          rowspan: 1,
          colspan: 1,
          text: '',
          kind: 'image',
          image: {
            asset_id: 'sha256_cell_contract_03',
            inline_source: null,
            inline_original: null,
            fit: 'contain',
            flip_x: false,
            flip_y: false,
            transparent_bg: false,
            crop_rect: createDefaultCropRect(),
          },
        },
      ],
    },
  ];

  doc.image_settings = {
    algorithm: 'floyd_steinberg',
    threshold: 140,
    brightness: 0.15,
    contrast: 1.1,
    gamma: 1,
    invert: false,
    auto_contrast: true,
    sharpen: 0.4,
    adaptive_window: 15,
    adaptive_k: 0.15,
    target_width: 800,
    target_height: 400,
    fit: 'contain',
  };
  doc.sequence = {
    enabled: true,
    field: 'SN',
    mode: 'segments',
    radix: 10,
    start: 1,
    start_text: '1',
    step: 1,
    digits: 4,
    zero_fill: true,
    thousand_sep: false,
    limit: '9999',
    format: '',
    prefix: 'DEV-',
    suffix: '',
    repeat: 1,
    alpha_start: 'A',
    substring_template: 'ID-001',
    substring_start: 3,
    substring_length: 3,
    substring_kind: 'numeric',
    segments: [
      { kind: 'string', text: 'DEV-' },
      {
        kind: 'numeric',
        radix: 10,
        start: 1,
        start_text: '1',
        step: 1,
        repeat: 1,
        digits: 4,
        zero_fill: true,
        thousand_sep: false,
        limit: '9999',
        format: '',
      },
      { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 2, limit: 'Z' },
      { kind: 'newline' },
    ],
    continue_offset: 5,
    reset_after_print: false,
    reset_per_record: true,
  };
  doc.guides = [
    { id: 'guide-x1', axis: 'x', pos_mm: 20 },
    { id: 'guide-y1', axis: 'y', pos_mm: 20 },
  ];
  doc.guide_regions = [{ x_mm: 4, y_mm: 3, width_mm: 72, height_mm: 34, name: 'Safe Area' }];
  doc.print_prefs = { mode: 'vivid', brightness: 1, color_balance: [1, 0, -1], cut_mode: 'half' };
  return doc;
}

function buildSyntheticTextAutoFitV3() {
  const doc = createDefaultUnifiedDocument({
    colorMode: 'full_color',
    widthMm: 80,
    heightMm: 24,
    dpi: 300,
    marginPreset: 'small',
  });
  doc.canvas.type_id = 'contract-text-autofit-80x24';
  const commonText = {
    parent_id: null,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    font_family: 'Noto Sans SC',
    font_size_mm: 12,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: 'center',
    valign: 'middle',
    baseline: 'standard',
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: 'straight',
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: 'free_size',
    wrap_text: false,
    fix_frame_size: false,
    keep_aspect: true,
    auto_fit: true,
    drag_box: null,
    thousand_sep: false,
    color: '#000000',
    invert_text: false,
    background_fill: 'transparent',
    background_color: '#FFFFFF',
    mono_effect: 'none',
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
  };
  doc.objects = [
    {
      ...commonText,
      id: 'obj-autofit-text',
      type: 'text',
      name: 'AutoFit Text',
      x_mm: 10,
      y_mm: 1,
      width_mm: 60,
      height_mm: 22,
      auto_fit_anchor: { x_mm: 40, y_mm: 12 },
      content: 'AUTO',
    },
    {
      ...commonText,
      id: 'obj-autofit-dt',
      type: 'datetime',
      name: 'AutoFit DateTime',
      x_mm: 1,
      y_mm: 4,
      width_mm: 78,
      height_mm: 16,
      auto_fit_anchor: { x_mm: 40, y_mm: 12 },
      font_size_mm: 8,
      dt_format: 'YYYY-MM-DD',
      dt_update_mode: 'manual',
      dt_fixed_value: '2026-06-15 00:00:00',
      dt_offset: createDefaultDateTimeOffset(),
      dt_offset_field: '',
      dt_offset_field_unit: 'days',
      dt_offset_field_sign: 1,
      dt_half_width: true,
    },
  ];
  return doc;
}

/**
 * Generates all deterministic v3 contract fixtures in memory.
 * Returns `{ files: Map<relPath, jsonText>, entries: ManifestEntry[] }`.
 */
export function buildV3FixtureMap() {
  const files = new Map();
  const entries = [];

  const register = (relFile, doc, meta) => {
    const check = validateUnifiedDocument(doc);
    if (!check.valid) {
      throw new Error(
        `Generated v3 fixture ${relFile} failed frontend validation: ${JSON.stringify(check.issues)}`,
      );
    }
    const assetRefs = extractUnifiedAssetReferences(doc);
    const jsonText = `${JSON.stringify(doc, null, 2)}\n`;
    if (files.has(relFile)) {
      throw new Error(`Duplicate generated fixture path: ${relFile}`);
    }
    files.set(relFile, jsonText);
    entries.push({
      file: relFile,
      source_kind: meta.source_kind,
      source_id: meta.source_id,
      transform: meta.transform,
      color_mode: doc.color_mode,
      object_count: doc.objects.length,
      group_count: doc.groups.length,
      asset_references: assetRefs,
    });
  };

  const registerWithDowngrades = (baseRelNoExt, doc, sourceKind, sourceId) => {
    register(`${baseRelNoExt}.json`, doc, {
      source_kind: sourceKind,
      source_id: sourceId,
      transform: 'direct',
    });

    const opts = makeDowngradeOptions(doc.color_mode);
    const targets =
      doc.color_mode === 'full_color'
        ? [
            { target: 'bicolor_black_red', slug: 'bicolor' },
            { target: 'monochrome', slug: 'mono' },
          ]
        : doc.color_mode === 'bicolor_black_red'
          ? [{ target: 'monochrome', slug: 'mono' }]
          : [];

    for (const { target, slug } of targets) {
      const converted = convertDocumentToColorMode(doc, target, opts).document;
      register(`${baseRelNoExt}--convert-${slug}.json`, converted, {
        source_kind: sourceKind,
        source_id: sourceId,
        transform: `convert_to_${target}`,
      });

      const removed = removeColorElementsForMode(doc, target, opts).document;
      register(`${baseRelNoExt}--remove-${slug}.json`, removed, {
        source_kind: sourceKind,
        source_id: sourceId,
        transform: `remove_to_${target}`,
      });
    }
  };

  const baseManifest = JSON.parse(fs.readFileSync(path.join(SCRIPT_DIR, 'manifest.json'), 'utf8'));

  // 1. 18 v1 golden fixtures
  for (const item of baseManifest.v1) {
    const raw = JSON.parse(fs.readFileSync(path.join(SCRIPT_DIR, item.file), 'utf8'));
    const v3 = migrateV1ToV3(raw);
    const slug = path.basename(item.file, '.json');
    register(`golden-v1/${slug}.json`, v3, {
      source_kind: 'golden_v1',
      source_id: item.id,
      transform: 'migrate_v1',
    });
  }

  // 2. 35 monochrome built-in templates in web/templates-*.json
  const webDir = path.join(REPO_ROOT, 'web');
  const monoFiles = fs
    .readdirSync(webDir)
    .filter((f) => /^templates-.*\.json$/.test(f))
    .sort();
  for (const file of monoFiles) {
    const parsed = JSON.parse(fs.readFileSync(path.join(webDir, file), 'utf8'));
    const list = Array.isArray(parsed) ? parsed : (parsed.templates ?? []);
    const groupSlug = file.replace(/^templates-/, '').replace(/\.json$/, '');
    for (const tpl of list) {
      const v3 = migrateV1ToV3(tpl.document);
      register(`tpl-mono/${groupSlug}-${tpl.id}.json`, v3, {
        source_kind: 'builtin_mono_template',
        source_id: `${groupSlug}:${tpl.id}`,
        transform: 'migrate_v1',
      });
    }
  }

  // 3. 12 v2 golden fixtures + all downgrade directions (convert & remove)
  for (const item of baseManifest.v2) {
    const raw = JSON.parse(fs.readFileSync(path.join(SCRIPT_DIR, item.file), 'utf8'));
    const v3 = migrateV2ToV3(raw);
    const slug = path.basename(item.file, '.json');
    registerWithDowngrades(`golden-v2/${slug}`, v3, 'golden_v2', item.id);
  }

  // 4. 12 built-in color/bicolor templates + all downgrade directions (convert & remove)
  for (const tpl of COLOR_TEMPLATES) {
    let seq = 0;
    const raw = tpl.build(() => `${tpl.id}-obj-${String(++seq)}`);
    const v3 = migrateV2ToV3(raw);
    registerWithDowngrades(`tpl-color/${tpl.id}`, v3, 'builtin_color_template', tpl.id);
  }

  // 5. Synthetic full-feature v3 contract document + downgrades
  registerWithDowngrades(
    'synthetic/full-contract-v3',
    buildSyntheticContractV3(),
    'synthetic_v3',
    'synthetic-full-contract-v3',
  );
  registerWithDowngrades(
    'synthetic/text-autofit-v3',
    buildSyntheticTextAutoFitV3(),
    'synthetic_v3',
    'synthetic-text-autofit-v3',
  );

  entries.sort((a, b) => a.file.localeCompare(b.file));
  const manifestObj = {
    schema_version: 3,
    generator: REGEN_COMMAND,
    count: entries.length,
    fixtures: entries,
  };
  files.set('manifest.json', `${JSON.stringify(manifestObj, null, 2)}\n`);

  return { files, entries };
}

function collectDiskFiles(rootDir, prefix = '') {
  const out = new Map();
  if (!fs.existsSync(rootDir)) return out;
  for (const dirent of fs.readdirSync(rootDir, { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${dirent.name}` : dirent.name;
    const abs = path.join(rootDir, dirent.name);
    if (dirent.isDirectory()) {
      for (const [k, v] of collectDiskFiles(abs, rel)) out.set(k, v);
    } else if (dirent.isFile() && dirent.name.endsWith('.json')) {
      out.set(rel, fs.readFileSync(abs, 'utf8'));
    }
  }
  return out;
}

export function checkV3Fixtures(targetDir = V3_FIXTURE_DIR) {
  const { files: expected } = buildV3FixtureMap();
  const actual = collectDiskFiles(targetDir);
  const missing = [];
  const changed = [];
  const extra = [];

  for (const [rel, content] of expected) {
    if (!actual.has(rel)) missing.push(rel);
    else if (actual.get(rel) !== content) changed.push(rel);
  }
  for (const rel of actual.keys()) {
    if (!expected.has(rel)) extra.push(rel);
  }
  missing.sort();
  changed.sort();
  extra.sort();
  return {
    ok: missing.length === 0 && changed.length === 0 && extra.length === 0,
    expectedCount: expected.size,
    missing,
    changed,
    extra,
  };
}

export function writeV3Fixtures(targetDir = V3_FIXTURE_DIR) {
  const { files, entries } = buildV3FixtureMap();
  const existing = collectDiskFiles(targetDir);
  let totalBytes = 0;

  for (const [rel, content] of files) {
    const abs = path.join(targetDir, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, content, 'utf8');
    totalBytes += Buffer.byteLength(content, 'utf8');
  }

  const stale = [...existing.keys()].filter((rel) => !files.has(rel)).sort();
  return { count: entries.length, fileCount: files.size, totalBytes, stale };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const checkOnly = process.argv.includes('--check');
  if (checkOnly) {
    const res = checkV3Fixtures();
    if (!res.ok) {
      console.error(
        `v3 contract fixtures are out of date. Re-run:\n  ${REGEN_COMMAND}\n` +
          `missing=${res.missing.length} changed=${res.changed.length} extra=${res.extra.length}`,
      );
      if (res.missing.length) console.error('Missing:', res.missing.slice(0, 10));
      if (res.changed.length) console.error('Changed:', res.changed.slice(0, 10));
      if (res.extra.length) console.error('Extra:', res.extra.slice(0, 10));
      process.exit(1);
    }
    console.log(`v3 contract fixtures verified byte-for-byte (${res.expectedCount} files).`);
  } else {
    const res = writeV3Fixtures();
    console.log(
      `Generated ${res.count} v3 fixtures (${res.fileCount} files incl. manifest.json, ` +
        `${(res.totalBytes / 1024).toFixed(1)} KiB).`,
    );
    if (res.stale.length > 0) {
      console.warn('Stale files present in v3/ (remove individually if obsolete):', res.stale);
    }
  }
}
