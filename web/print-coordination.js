// Keeps print settings consistent without asking the user: options that exclude each other follow the
// latest change, and settings a device cannot take are dropped when the target device changes.
// Only combinations the server already rejects are resolved here; what depends on the loaded tape stays
// with the server-side repair (`source: 'current'`).
import { adaptBrotherSettings, coordinateBrotherSettings, isBrotherExtraAdapter } from './print-settings-brother.js';

/** Options only one vendor implements, as declared by the capability table in src/print_profiles.rs. */
export const VENDOR_ONLY = {
  brother_raster: { name: 'Brother', fields: ['chain_print', 'special_tape_no_cut'] },
  brother_ql: { name: 'Brother', fields: ['media_code', 'cut_at_end', 'two_color', 'bicolor_dither'] },
  brother_ql2: { name: 'Brother', fields: ['media_code', 'density', 'cut_at_end', 'custom_record', 'two_color', 'bicolor_dither'] },
  brother_fbpl: { name: 'Brother', fields: ['label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm', 'gap_offset_mm', 'speed_ips', 'density', 'rotate_180', 'thermal_mode', 'post_print', 'backfeed_after_cut', 'fbpl_quality', 'rfid_media'] },
  brother_tdrj: { name: 'Brother', fields: ['media_code', 'cut_at_end', 'peeler', 'rotate_180', 'wait_sec', 'media_block_base64', 'label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm', 'gap_offset_mm'] },
  brother_vc500w: { name: 'Brother', fields: ['brightness', 'color_balance'] },
  epson_labelworks: { name: 'Epson', fields: ['density', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop', 'die_cut_width_offset', 'die_cut_length_offset', 'pre_print_cut'] },
};
const FLAGS = ['half_cut', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop', 'chain_print', 'special_tape_no_cut', 'mirror', 'reverse_order', 'collate', 'acknowledge_media_recommendations'];
const COLOR_OPTIONAL_KEYS = ['two_color', 'bicolor_dither', 'brightness', 'color_balance'];
const CUT_PHASE_ADAPTERS = new Set(['brother_raster', 'epson_labelworks']);
const EPSON_PRECUT_UNSUPPORTED_MEDIA = new Set([84, 85, 86, 87, 88, 96, 97, 98, 146, 147, 150, 151]);

/** Whether Epson "打印前裁切" is supported for the active capabilities, selected media, and cut mode. */
export function isEpsonPrePrintCutSupported(capabilities, settings) {
  if (capabilities?.adapter !== 'epson_labelworks') return false;
  if (!capabilities?.fields?.pre_print_cut?.supported) return false;
  if (settings?.cut_mode === 'none') return false;
  const expected = settings?.expected_media_type;
  if (expected === null || expected === undefined) return true;
  const choices = capabilities?.fields?.expected_media_type?.values;
  const matched = Array.isArray(choices) ? choices.find((item) => item?.value === expected) : null;
  if (matched && typeof matched.pre_print_cut_supported === 'boolean') {
    return matched.pre_print_cut_supported;
  }
  return !EPSON_PRECUT_UNSUPPORTED_MEDIA.has(expected);
}

function recorder(settings) {
  const next = structuredClone(settings), adjusted = [];
  return {
    next, adjusted,
    set(field, value) { if (next[field] !== value) { adjusted.push({ field, from: next[field], to: value }); next[field] = value; } },
  };
}
/** The full-cut policy to fall back to when the current one is excluded: per label when the device allows it. */
function cuttingMode(fields) {
  const values = fields.cut_mode?.values || [];
  return ['each_label', 'after_job', 'every_n'].find((value) => values.includes(value)) ?? null;
}
function interval(fields) {
  const field = fields.cut_every_n || {}, min = Number.isSafeInteger(field.min) ? field.min : 1, max = Number.isSafeInteger(field.max) ? field.max : 2;
  return Math.max(min, Math.min(max, 2));
}

function pruneCutPhase(settings, adapter = null) {
  if (!Object.hasOwn(settings, 'cut_first_group_n')) return;
  const first = settings.cut_first_group_n;
  const n = settings.cut_every_n;
  if ((adapter && !CUT_PHASE_ADAPTERS.has(adapter)) || settings.cut_mode !== 'every_n' || !Number.isSafeInteger(n) || !Number.isSafeInteger(first) || first < 1 || first >= n) {
    delete settings.cut_first_group_n;
  }
}

/**
 * Applies the consequences of the user changing `changed`. The changed field always keeps its new value;
 * the options it excludes give way. Returns the settings and what else was adjusted.
 */
export function coordinatePrintSettings(settings, capabilities, changed) {
  const { next, adjusted, set } = recorder(settings), fields = capabilities?.fields || {}, supported = (key) => !!fields[key]?.supported;
  const cut = (mode) => { set('cut_mode', mode); set('cut_every_n', mode === 'every_n' ? next.cut_every_n ?? interval(fields) : null); };
  if (next.cut_mode === 'every_n' && next.cut_every_n === null) set('cut_every_n', interval(fields));
  if (next.cut_mode !== 'every_n' && next.cut_every_n !== null) set('cut_every_n', null);

  if (capabilities?.adapter === 'brother_raster') {
    // "No cut" for special tape excludes full cut, half cut and chain printing.
    if (next.special_tape_no_cut && (next.cut_mode !== 'none' || next.half_cut || next.chain_print)) {
      if (changed === 'special_tape_no_cut') { cut('none'); set('half_cut', false); set('chain_print', false); }
      else if (['cut_mode', 'half_cut', 'chain_print'].includes(changed)) set('special_tape_no_cut', false);
    }
    // Chain printing holds the last label back, so it cannot also be cut off when the job ends.
    if (next.chain_print && next.cut_mode === 'after_job') {
      const other = ['each_label', 'every_n'].find((value) => fields.cut_mode?.values?.includes(value));
      if (changed === 'cut_mode') set('chain_print', false);
      else if (changed === 'chain_print' && other) cut(other);
    }
    // Without a full cut and without chaining the printer runs in its no-cut mode, which has no half cut.
    if (next.cut_mode === 'none' && !next.chain_print && next.half_cut) {
      if (changed === 'half_cut' && cuttingMode(fields)) cut(cuttingMode(fields));
      else if (['cut_mode', 'chain_print'].includes(changed)) set('half_cut', false);
    }
  }
  if (capabilities?.adapter === 'epson_labelworks') {
    // Continuous half cut is a variant of half cut.
    if (next.half_cut_continuous && !next.half_cut) {
      if (changed === 'half_cut_continuous' && supported('half_cut')) set('half_cut', true);
      else if (changed === 'half_cut') set('half_cut_continuous', false);
    }
    // Half cut is only defined together with a cut per label or at the end of the job.
    if (next.half_cut && ['every_n', 'none'].includes(next.cut_mode)) {
      const allowed = ['each_label', 'after_job'].find((value) => fields.cut_mode?.values?.includes(value));
      if (['half_cut', 'half_cut_continuous'].includes(changed) && allowed) cut(allowed);
      else if (changed === 'cut_mode') { set('half_cut', false); set('half_cut_continuous', false); }
    }
    // Drop stop is only allowed with a cut per label and no half cut.
    if (next.drop_stop && (next.cut_mode !== 'each_label' || next.half_cut)) {
      if (changed === 'drop_stop') {
        if (fields.cut_mode?.values?.includes('each_label')) cut('each_label');
        set('half_cut', false);
        set('half_cut_continuous', false);
      } else if (['cut_mode', 'half_cut', 'half_cut_continuous'].includes(changed)) {
        set('drop_stop', false);
      }
    }
    if (!isEpsonPrePrintCutSupported(capabilities, next) && Object.hasOwn(next, 'pre_print_cut')) {
      adjusted.push({ field: 'pre_print_cut', from: next.pre_print_cut, to: undefined });
      delete next.pre_print_cut;
    }
  }
  if (isBrotherExtraAdapter(capabilities?.adapter)) {
    coordinateBrotherSettings(next, capabilities, changed, { set, cut });
  }
  pruneCutPhase(next, capabilities?.adapter);
  return { settings: next, adjusted };
}

/**
 * Makes settings carried over from another device acceptable to this one: unsupported options are switched
 * off and out-of-range values fall back to the device default. Used when the target printer changes.
 */
export function adaptPrintSettings(settings, capabilities) {
  const { next, adjusted, set } = recorder(settings), fields = capabilities?.fields || {};
  if (!capabilities?.native) return { settings: next, adjusted };
  for (const key of FLAGS) if (next[key] && !fields[key]?.supported) set(key, false);
  if (next.mode !== 'default' && !fields.mode?.values?.includes(next.mode)) set('mode', 'default');
  if (!fields.cut_mode?.values?.includes(next.cut_mode)) { const mode = cuttingMode(fields) ?? fields.cut_mode?.values?.[0]; if (mode) set('cut_mode', mode); }
  for (const key of ['density', 'margin_mm', 'cut_every_n']) {
    const value = next[key], field = fields[key];
    if (value === null || (key === 'margin_mm' && ['brother_ql', 'brother_ql2'].includes(capabilities.adapter))) continue;
    if (!field?.supported) {
      if (!(Number.isFinite(field?.fixed) && Math.abs(value - field.fixed) <= 1e-3)) set(key, null);
    } else if (!Number.isFinite(field.min) || !Number.isFinite(field.max) || value < field.min || value > field.max) {
      set(key, null);
    }
  }
  if (next.expected_media_type !== null && !fields.expected_media_type?.values?.some((item) => item.value === next.expected_media_type)) set('expected_media_type', null);
  for (const key of ['die_cut_width_offset', 'die_cut_length_offset']) {
    if (!Object.hasOwn(next, key) || next[key] === null || next[key] === undefined) continue;
    const field = fields[key];
    if (capabilities.adapter !== 'epson_labelworks' || !field?.supported) {
      adjusted.push({ field: key, from: next[key], to: undefined });
      delete next[key];
    } else {
      const min = Number.isFinite(field.min) ? Math.trunc(field.min) : -5;
      const max = Number.isFinite(field.max) ? Math.trunc(field.max) : 5;
      const step = Number.isFinite(field.step) && field.step >= 1 ? Math.trunc(field.step) : 1;
      const rawDef = Number.isFinite(field.default) ? Math.trunc(field.default) : 0;
      const defVal = rawDef >= min && rawDef <= max ? rawDef : Math.max(min, Math.min(max, 0));
      const valid = Number.isSafeInteger(next[key]) && next[key] >= min && next[key] <= max
        && (step <= 1 || (next[key] - min) % step === 0 || next[key] === defVal);
      if (!valid) set(key, Object.is(defVal, -0) ? 0 : defVal);
    }
  }
  if (Object.hasOwn(next, 'pre_print_cut') && next.pre_print_cut !== null && next.pre_print_cut !== undefined) {
    if (!isEpsonPrePrintCutSupported(capabilities, next)) {
      adjusted.push({ field: 'pre_print_cut', from: next.pre_print_cut, to: undefined });
      delete next.pre_print_cut;
    }
  }
  for (const key of COLOR_OPTIONAL_KEYS) {
    if (!Object.hasOwn(next, key)) continue;
    const field = fields[key];
    if (!field?.supported) {
      adjusted.push({ field: key, from: next[key], to: undefined });
      delete next[key];
    } else if (key === 'brightness' && next[key] != null) {
      const min = Number.isFinite(field.min) ? field.min : -3, max = Number.isFinite(field.max) ? field.max : 3;
      if (!Number.isSafeInteger(next[key]) || next[key] < min || next[key] > max) set(key, 0);
    } else if (key === 'color_balance' && next[key] != null) {
      const min = Number.isFinite(field.min) ? field.min : -3, max = Number.isFinite(field.max) ? field.max : 3;
      if (!Array.isArray(next[key]) || next[key].length !== 3 || next[key].some((v) => !Number.isSafeInteger(v) || v < min || v > max)) set(key, [0, 0, 0]);
    }
  }
  if (fields.collate?.fixed) set('collate', true);
  adaptBrotherSettings(next, capabilities, set);
  // Dropping an option can leave its partner without a meaning; settle those the same way a user change would.
  let current = next;
  for (const { field } of [...adjusted]) {
    const result = coordinatePrintSettings(current, capabilities, field);
    for (const item of result.adjusted) { const earlier = adjusted.find((entry) => entry.field === item.field); if (earlier) earlier.to = item.to; else adjusted.push(item); }
    current = result.settings;
  }
  const recordSet = (field, value) => {
    if (current[field] === value) return;
    const earlier = adjusted.find((entry) => entry.field === field);
    if (earlier) earlier.to = value; else adjusted.push({ field, from: current[field], to: value });
    current[field] = value;
  };
  if (capabilities.adapter === 'brother_raster') {
    if (current.special_tape_no_cut && (current.cut_mode !== 'none' || current.half_cut || current.chain_print)) {
      if (current.cut_mode !== 'none') recordSet('special_tape_no_cut', false);
      else { recordSet('half_cut', false); recordSet('chain_print', false); }
    }
    if (current.chain_print && current.cut_mode === 'after_job') recordSet('chain_print', false);
    if (current.cut_mode === 'none' && !current.chain_print && current.half_cut && current.expected_media_type !== 18) {
      const cutFallback = cuttingMode(fields);
      if (cutFallback) recordSet('cut_mode', cutFallback);
      else recordSet('half_cut', false);
    }
  }
  // Switching from Brother half-cut + chain (cut_mode=none) to Epson drops chain_print,
  // leaving half_cut paired with cut_mode=none which Epson rejects; promote to after_job when allowed.
  if (capabilities.adapter === 'epson_labelworks') {
    if (current.half_cut && ['every_n', 'none'].includes(current.cut_mode)) {
      const allowed = ['after_job', 'each_label'].find((value) => fields.cut_mode?.values?.includes(value));
      if (allowed) {
        recordSet('cut_mode', allowed);
        recordSet('cut_every_n', null);
      } else {
        recordSet('half_cut', false);
        recordSet('half_cut_continuous', false);
      }
    }
    if (current.half_cut_continuous && !current.half_cut) recordSet('half_cut_continuous', false);
    if (current.drop_stop && (current.cut_mode !== 'each_label' || current.half_cut)) recordSet('drop_stop', false);
    if (!isEpsonPrePrintCutSupported(capabilities, current) && Object.hasOwn(current, 'pre_print_cut')) {
      const earlier = adjusted.find((entry) => entry.field === 'pre_print_cut');
      if (earlier) earlier.to = undefined;
      else adjusted.push({ field: 'pre_print_cut', from: current.pre_print_cut, to: undefined });
      delete current.pre_print_cut;
    }
  }
  if (current.cut_mode === 'every_n' && current.cut_every_n === null) { const value = interval(fields); adjusted.push({ field: 'cut_every_n', from: null, to: value }); current.cut_every_n = value; }
  pruneCutPhase(current, capabilities.adapter);
  return { settings: current, adjusted: adjusted.filter((item) => item.from !== item.to) };
}

/** Splits the supported option keys into the ones every device has and the ones specific to this vendor. */
export function vendorFields(capabilities) {
  const vendor = VENDOR_ONLY[capabilities?.adapter];
  return { vendor: vendor?.name ?? '', only: vendor ? vendor.fields.filter((key) => capabilities.fields?.[key]?.supported) : [] };
}

// --- Unified cut-mode UI mapping (UI layer <-> PrintSettings fields) ---

export const CUT_STYLES = Object.freeze(['full', 'interval', 'half', 'none']);
export const CUT_STYLE_LABELS = Object.freeze({ full: '全切', interval: '间隔', half: '半切', none: '不切割' });
export const CUT_STYLE_HINTS = Object.freeze({
  full: '每张标签后全切',
  interval: '每 N 张全切一次',
  half: '标签间半切，保留底纸',
  none: '标签间不切割',
});

// Brother media types that require special_tape_no_cut and prohibit machine cuts / chain print:
// 4 = fabric, 17 (0x11) = heat-shrink 2:1, 21 (0x15) = satin, 23 (0x17) = heat-shrink 3:1.
const BROTHER_MANUAL_CUT_MEDIA = new Set([4, 17, 21, 23]);

function isBrotherManualCut(capabilities, settings) {
  if (capabilities?.adapter !== 'brother_raster') return false;
  const cutValues = capabilities.fields?.cut_mode?.values || [];
  if (!cutValues.includes('each_label') && !cutValues.includes('after_job')) return true;
  const material = capabilities.loaded_media?.media_type ?? settings?.expected_media_type ?? null;
  return BROTHER_MANUAL_CUT_MEDIA.has(material);
}

/**
 * Reports whether "结束后切断标签带" can be enabled (`canEndCut`) and disabled (`canEndKeep`)
 * for a given `(capabilities, style)`. The toggle is shown only when both are true (`canToggle`).
 */
export function cutUiEndCutSupport(capabilities, style, settings = null) {
  const fields = capabilities?.fields || {};
  const cutValues = fields.cut_mode?.values || [];
  const adapter = capabilities?.adapter;
  let canEndCut = false;
  let canEndKeep = false;
  if (adapter === 'brother_raster') {
    const manualOnly = isBrotherManualCut(capabilities, settings);
    const canChain = Boolean(fields.chain_print?.supported) && !manualOnly;
    if (style === 'full') {
      canEndCut = cutValues.includes('each_label') && !manualOnly;
      canEndKeep = canEndCut && canChain;
    } else if (style === 'interval') {
      canEndCut = cutValues.includes('every_n') && Boolean(fields.cut_every_n?.supported) && !manualOnly;
      canEndKeep = canEndCut && canChain;
    } else if (style === 'half') {
      const canHalf = Boolean(fields.half_cut?.supported) && !manualOnly;
      canEndCut = canHalf && cutValues.includes('after_job');
      canEndKeep = canHalf && cutValues.includes('none') && canChain;
    } else if (style === 'none') {
      canEndCut = cutValues.includes('after_job') && !manualOnly;
      canEndKeep = cutValues.includes('none');
    }
  } else if (adapter === 'brother_ql' || adapter === 'brother_ql2' || adapter === 'brother_tdrj') {
    const canToggleEnd = Boolean(fields.cut_at_end?.supported);
    if (style === 'full') {
      canEndCut = cutValues.includes('each_label');
      canEndKeep = canEndCut && canToggleEnd;
    } else if (style === 'interval') {
      canEndCut = cutValues.includes('every_n') && Boolean(fields.cut_every_n?.supported);
      canEndKeep = canEndCut && canToggleEnd;
    } else if (style === 'none') {
      canEndCut = (adapter === 'brother_ql' || adapter === 'brother_ql2') && cutValues.includes('after_job');
      canEndKeep = cutValues.includes('none');
    }
  } else if (adapter === 'epson_labelworks') {
    if (style === 'full') {
      canEndCut = cutValues.includes('each_label');
      canEndKeep = false;
    } else if (style === 'interval') {
      canEndCut = cutValues.includes('every_n') && Boolean(fields.cut_every_n?.supported);
      canEndKeep = false;
    } else if (style === 'half') {
      canEndCut = Boolean(fields.half_cut?.supported) && cutValues.includes('after_job');
      canEndKeep = false;
    } else if (style === 'none') {
      canEndCut = cutValues.includes('after_job');
      canEndKeep = cutValues.includes('none');
    }
  } else {
    canEndCut = (style === 'full' && cutValues.includes('each_label'))
      || (style === 'interval' && cutValues.includes('every_n') && Boolean(fields.cut_every_n?.supported))
      || (style === 'half' && Boolean(fields.half_cut?.supported) && cutValues.includes('after_job'))
      || (style === 'none' && cutValues.includes('after_job'));
    canEndKeep = style === 'none' && cutValues.includes('none');
  }
  return {
    canEndCut,
    canEndKeep,
    canToggle: canEndCut && canEndKeep,
    defaultEndCut: canEndCut,
  };
}

/** Lists the cut styles supported by this device/media and returns end-cut support lookup. */
export function cutUiCapabilities(capabilities, settings = null) {
  const styles = CUT_STYLES.filter((style) => {
    const support = cutUiEndCutSupport(capabilities, style, settings);
    return support.canEndCut || support.canEndKeep;
  });
  return {
    styles,
    endCutFor: (style) => cutUiEndCutSupport(capabilities, style, settings),
  };
}

/**
 * Reverse-maps any stored `PrintSettings` (including legacy drafts, last-used settings, and
 * auto-configuration proposals) to the UI state `{ style, endCut, exact }`.
 * `exact` is false when a legacy or contradictory combination was merged deterministically.
 */
export function cutUiFromSettings(settings, capabilities = null) {
  if (!settings || typeof settings !== 'object') return { style: 'full', endCut: true, exact: true };
  const adapter = capabilities?.adapter;
  const fields = capabilities?.fields || {};
  const cutMode = settings.cut_mode || 'each_label';
  const halfCut = Boolean(settings.half_cut);
  const halfCont = Boolean(settings.half_cut_continuous);
  const chain = Boolean(settings.chain_print);
  const special = Boolean(settings.special_tape_no_cut);

  if (special) {
    const exact = cutMode === 'none' && !halfCut && !chain && !halfCont;
    return { style: 'none', endCut: false, exact };
  }
  if (cutMode === 'each_label') {
    const endCut = (adapter === 'brother_ql' || adapter === 'brother_ql2' || adapter === 'brother_tdrj') ? (settings.cut_at_end !== false) : adapter === 'epson_labelworks' ? true : !chain;
    const exact = !halfCut && !halfCont && (adapter !== 'epson_labelworks' || !chain);
    return { style: 'full', endCut, exact };
  }
  if (cutMode === 'every_n') {
    const endCut = (adapter === 'brother_ql' || adapter === 'brother_ql2' || adapter === 'brother_tdrj') ? (settings.cut_at_end !== false) : adapter === 'epson_labelworks' ? true : !chain;
    const exact = !halfCut && !halfCont && (adapter !== 'epson_labelworks' || !chain);
    return { style: 'interval', endCut, exact };
  }
  if (cutMode === 'after_job') {
    if (halfCut) {
      const endCut = adapter === 'epson_labelworks' ? true : !chain;
      const expectedCont = adapter === 'epson_labelworks' ? Boolean(fields.half_cut_continuous?.supported) : false;
      const exact = !chain && (adapter ? halfCont === expectedCont : true);
      return { style: 'half', endCut, exact };
    }
    const endCut = adapter === 'epson_labelworks' ? true : !chain;
    const exact = !chain && !halfCont;
    return { style: 'none', endCut, exact };
  }
  // cutMode === 'none'
  if (halfCut) {
    if (adapter === 'epson_labelworks') {
      // Epson CutNotCut prohibits half-cut; keep the no-cut policy.
      return { style: 'none', endCut: false, exact: false };
    }
    // Brother half-cut with chain (cut_mode=none, chain_print=true) is exact; without chain is invalid/merged.
    if (adapter === 'brother_raster' || chain) {
      return { style: 'half', endCut: false, exact: chain && !halfCont };
    }
    return { style: 'none', endCut: false, exact: false };
  }
  const exact = !halfCont && (adapter !== 'epson_labelworks' || !chain);
  return { style: 'none', endCut: false, exact };
}

/**
 * Forward-maps `{ style, endCut, everyN }` to the underlying `PrintSettings` fields for the
 * current adapter/capabilities without changing the HTTP API schema.
 */
export function applyCutUiToSettings(settings, capabilities, { style, endCut, everyN } = {}) {
  const { next, adjusted, set } = recorder(settings);
  const fields = capabilities?.fields || {};
  const adapter = capabilities?.adapter;
  const currentUi = cutUiFromSettings(settings, capabilities);
  const resolvedStyle = CUT_STYLES.includes(style) ? style : currentUi.style;
  const support = cutUiEndCutSupport(capabilities, resolvedStyle, settings);
  const requestedEndCut = endCut === undefined ? support.defaultEndCut : Boolean(endCut);
  const resolvedEndCut = requestedEndCut
    ? (support.canEndCut ? true : false)
    : (support.canEndKeep ? false : true);
  const resolvedInterval = () => {
    const field = fields.cut_every_n || {};
    const min = Number.isSafeInteger(field.min) ? field.min : 1;
    const max = Number.isSafeInteger(field.max) ? field.max : 1000;
    const candidate = everyN ?? next.cut_every_n;
    if (Number.isSafeInteger(candidate) && candidate >= 1) return Math.max(min, Math.min(max, candidate));
    return interval(fields);
  };

  if (adapter === 'brother_raster') {
    const manualOnly = isBrotherManualCut(capabilities, settings);
    const canChain = Boolean(fields.chain_print?.supported) && !manualOnly;
    set('half_cut_continuous', false);
    if (resolvedStyle === 'full') {
      set('cut_mode', 'each_label');
      set('cut_every_n', null);
      set('half_cut', false);
      set('chain_print', !resolvedEndCut);
      set('special_tape_no_cut', false);
    } else if (resolvedStyle === 'interval') {
      set('cut_mode', 'every_n');
      set('cut_every_n', resolvedInterval());
      set('half_cut', false);
      set('chain_print', !resolvedEndCut);
      set('special_tape_no_cut', false);
    } else if (resolvedStyle === 'half') {
      set('cut_mode', resolvedEndCut ? 'after_job' : 'none');
      set('cut_every_n', null);
      set('half_cut', true);
      set('chain_print', !resolvedEndCut);
      set('special_tape_no_cut', false);
    } else if (resolvedEndCut) {
      set('cut_mode', 'after_job');
      set('cut_every_n', null);
      set('half_cut', false);
      set('chain_print', false);
      set('special_tape_no_cut', false);
    } else if (canChain) {
      set('cut_mode', 'none');
      set('cut_every_n', null);
      set('half_cut', false);
      set('chain_print', true);
      set('special_tape_no_cut', false);
    } else {
      set('cut_mode', 'none');
      set('cut_every_n', null);
      set('half_cut', false);
      set('chain_print', false);
      set('special_tape_no_cut', Boolean(fields.special_tape_no_cut?.supported));
    }
  } else if (adapter === 'brother_ql' || adapter === 'brother_ql2' || adapter === 'brother_tdrj') {
    set('chain_print', false);
    set('special_tape_no_cut', false);
    set('half_cut', false);
    set('half_cut_continuous', false);
    const canCut = fields.cut_mode?.supported !== false;
    const hasEndFlag = adapter === 'brother_ql' || fields.cut_at_end?.supported;
    if (canCut && resolvedStyle === 'full') {
      set('cut_mode', 'each_label');
      set('cut_every_n', null);
      if (hasEndFlag) set('cut_at_end', resolvedEndCut);
      if (adapter === 'brother_tdrj' && next.peeler) set('peeler', false);
    } else if (canCut && resolvedStyle === 'interval') {
      set('cut_mode', 'every_n');
      set('cut_every_n', resolvedInterval());
      if (hasEndFlag) set('cut_at_end', resolvedEndCut);
      if (adapter === 'brother_tdrj' && next.peeler) set('peeler', false);
    } else {
      const canAfterJob = (adapter === 'brother_ql' || adapter === 'brother_ql2') && resolvedEndCut && Boolean(fields.cut_mode?.values?.includes('after_job'));
      set('cut_mode', canAfterJob ? 'after_job' : 'none');
      set('cut_every_n', null);
      if (adapter === 'brother_ql' || (adapter === 'brother_ql2' && fields.cut_at_end?.supported)) set('cut_at_end', canAfterJob ? true : false);
      else delete next.cut_at_end;
    }
  } else if (adapter === 'epson_labelworks') {
    set('chain_print', false);
    set('special_tape_no_cut', false);
    if (resolvedStyle === 'full') {
      set('cut_mode', 'each_label');
      set('cut_every_n', null);
      set('half_cut', false);
      set('half_cut_continuous', false);
    } else if (resolvedStyle === 'interval') {
      set('cut_mode', 'every_n');
      set('cut_every_n', resolvedInterval());
      set('half_cut', false);
      set('half_cut_continuous', false);
      set('drop_stop', false);
    } else if (resolvedStyle === 'half') {
      set('cut_mode', 'after_job');
      set('cut_every_n', null);
      set('half_cut', true);
      set('half_cut_continuous', Boolean(fields.half_cut_continuous?.supported));
      set('drop_stop', false);
    } else {
      set('cut_mode', resolvedEndCut ? 'after_job' : 'none');
      set('cut_every_n', null);
      set('half_cut', false);
      set('half_cut_continuous', false);
      set('drop_stop', false);
    }
    if (!isEpsonPrePrintCutSupported(capabilities, next) && Object.hasOwn(next, 'pre_print_cut')) {
      adjusted.push({ field: 'pre_print_cut', from: next.pre_print_cut, to: undefined });
      delete next.pre_print_cut;
    }
  } else {
    if (resolvedStyle === 'full') {
      set('cut_mode', 'each_label'); set('cut_every_n', null); set('half_cut', false);
    } else if (resolvedStyle === 'interval') {
      set('cut_mode', 'every_n'); set('cut_every_n', resolvedInterval()); set('half_cut', false);
    } else if (resolvedStyle === 'half') {
      set('cut_mode', 'after_job'); set('cut_every_n', null); set('half_cut', true);
    } else {
      set('cut_mode', resolvedEndCut ? 'after_job' : 'none'); set('cut_every_n', null); set('half_cut', false);
    }
  }
  if (next.cut_every_n !== settings?.cut_every_n) delete next.cut_first_group_n;
  pruneCutPhase(next, adapter);
  return {
    settings: next,
    adjusted,
    ui: { style: resolvedStyle, endCut: resolvedEndCut },
  };
}
