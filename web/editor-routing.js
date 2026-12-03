// Pure unified editor routing, color mode recommendation, legacy redirect, and compatibility rules.
import { preferredPrinter } from './printer-linkage.js';

export const COLOR_CAPABILITY = Object.freeze({
  FULL_COLOR: 'full_color_rgb24',
  BICOLOR: 'bicolor_black_red',
  MONOCHROME: 'monochrome_1bit',
});

export const COLOR_MODES = Object.freeze(['full_color', 'bicolor_black_red']);
const UNIFIED_COLOR_MODES = Object.freeze(['monochrome', 'bicolor_black_red', 'full_color']);
/** Single source of truth for the URL query parameter carrying the 1-based recovery start page. */
const RECOVERY_START_PAGE_PARAM = 'resume_page';

function normalizePositiveInt(value) {
  if (typeof value === 'number') {
    return Number.isSafeInteger(value) && value >= 1 ? value : null;
  }
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!/^[1-9]\d*$/.test(trimmed)) return null;
    const parsed = Number(trimmed);
    return Number.isSafeInteger(parsed) && parsed >= 1 ? parsed : null;
  }
  return null;
}

const COLOR_MODE_RANK = Object.freeze({
  monochrome: 0,
  bicolor_black_red: 1,
  full_color: 2,
});

function minColorMode(a, b) {
  return COLOR_MODE_RANK[a] <= COLOR_MODE_RANK[b] ? a : b;
}

/**
 * Returns the live color capability of a printer.
 * Unconfirmed QL 62 mm rolls report `monochrome_1bit` and are never guessed as bicolor.
 */
export function printerColorCapability(printer) {
  const raw = printer?.color_capability || printer?.capabilities?.color_capability;
  if (raw === COLOR_CAPABILITY.FULL_COLOR) return COLOR_CAPABILITY.FULL_COLOR;
  if (raw === COLOR_CAPABILITY.BICOLOR) return COLOR_CAPABILITY.BICOLOR;
  return COLOR_CAPABILITY.MONOCHROME;
}

/** Maps live color capability to the unified editor's document `color_mode`. */
export function colorModeForCapability(capability) {
  if (capability === COLOR_CAPABILITY.FULL_COLOR) return 'full_color';
  if (capability === COLOR_CAPABILITY.BICOLOR) return 'bicolor_black_red';
  return 'monochrome';
}

/**
 * Recommends the initial unified `color_mode` for a printer and optional loaded supply snapshot.
 * Unselected devices, mono rolls (`dk_2205_mono`), and unconfirmed 62 mm QL rolls default to `monochrome`.
 */
function recommendedColorModeForPrinter(printer, supply = null) {
  if (!printer) return 'monochrome';
  const cap = printerColorCapability(printer);
  const rollMediaKind =
    supply?.roll_media_kind ?? printer.roll_media_kind ?? printer.capabilities?.roll_media_kind ?? null;
  const rollMediaConfirmable = Boolean(
    supply?.roll_media_confirmable ??
      printer.roll_media_confirmable ??
      printer.capabilities?.roll_media_confirmable,
  );

  let baseMode;
  if (cap === COLOR_CAPABILITY.FULL_COLOR) {
    baseMode = rollMediaKind === 'dk_2205_mono' ? 'monochrome' : 'full_color';
  } else if (cap === COLOR_CAPABILITY.BICOLOR) {
    baseMode =
      rollMediaKind === 'dk_2205_mono' || (rollMediaConfirmable && rollMediaKind !== 'dk_2251_bicolor')
        ? 'monochrome'
        : 'bicolor_black_red';
  } else {
    baseMode = 'monochrome';
  }

  let supplyColorMode = null;
  if (UNIFIED_COLOR_MODES.includes(supply?.color_mode)) {
    supplyColorMode = supply.color_mode;
  } else if (supply?.two_color_detected === true) {
    supplyColorMode = 'bicolor_black_red';
  } else if (rollMediaKind === 'dk_2205_mono') {
    supplyColorMode = 'monochrome';
  }

  return supplyColorMode ? minColorMode(baseMode, supplyColorMode) : baseMode;
}

/** Whether a printer can be opened in the label editor (RAW TCP is quick-print file only). */
export function canOpenPrinterInEditor(printer) {
  return Boolean(printer && printer.adapter !== 'raw_tcp');
}

/**
 * Builds a normalized hash route.
 * Unified routes always target `#editor` and carry optional `mode=` (`monochrome`/`bicolor_black_red`/`full_color`).
 */
export function buildEditorHash(editorOrOptions = 'unified', maybeOptions = undefined) {
  const isOptionsFirst = editorOrOptions !== null && typeof editorOrOptions === 'object';
  const {
    printerId = null,
    colorMode = null,
    draftId = null,
    templateId = null,
    recoveryJobId = null,
    recoveryStartPage = null,
    startNew = false,
    extraParams = null,
  } = (isOptionsFirst ? editorOrOptions : maybeOptions) || {};

  const params = new URLSearchParams();
  if (printerId) params.set('printer', String(printerId));
  if (UNIFIED_COLOR_MODES.includes(colorMode)) {
    params.set('mode', colorMode);
  }
  if (draftId) params.set('draft', String(draftId));
  if (templateId) params.set('template', String(templateId));
  if (recoveryJobId) {
    params.set('recovery', String(recoveryJobId));
    const startPage = normalizePositiveInt(recoveryStartPage);
    if (startPage !== null) params.set(RECOVERY_START_PAGE_PARAM, String(startPage));
  }
  if (startNew) params.set('new', '1');
  if (Array.isArray(extraParams)) {
    for (const [key, value] of extraParams) params.append(key, value);
  }
  const query = params.toString();
  return query ? `#editor?${query}` : '#editor';
}
buildEditorHash.RECOVERY_START_PAGE_PARAM = RECOVERY_START_PAGE_PARAM;

/** Parses optional hash query parameters shared by `#editor` and legacy `#color-editor`. */
export function parseEditorHashParams(query = '') {
  const raw = String(query || '').replace(/^\?/, '');
  if (!raw) return {};
  const search = new URLSearchParams(raw);
  const params = {};
  const printerId = (search.get('printer') || search.get('printerId') || '').trim();
  const draftId = (search.get('draft') || search.get('draftId') || '').trim();
  const templateId = (search.get('template') || search.get('templateId') || '').trim();
  const recoveryJobId = (
    search.get('recovery') ||
    search.get('recoveryJob') ||
    search.get('recoveryJobId') ||
    ''
  ).trim();
  const recoveryStartPage = normalizePositiveInt(
    search.get(RECOVERY_START_PAGE_PARAM) || search.get('resumePage') || '',
  );
  const colorMode = (search.get('mode') || search.get('colorMode') || '').trim();
  const rawNew = (search.get('new') || '').trim().toLowerCase();
  if (printerId) params.printerId = printerId;
  if (draftId) params.draftId = draftId;
  if (templateId) params.templateId = templateId;
  if (recoveryJobId) params.recoveryJobId = recoveryJobId;
  if (recoveryStartPage !== null) params.recoveryStartPage = recoveryStartPage;
  if (UNIFIED_COLOR_MODES.includes(colorMode)) params.colorMode = colorMode;
  if (rawNew === '1' || rawNew === 'true') params.startNew = true;
  return params;
}

/**
 * Single source of truth for opening the unified editor carrying a specific printer.
 * Always targets `#editor` and recommends `mode=` matching the printer's live color capability and supply.
 */
export function editorRouteForPrinter(printer, { startNew = false, supply = null } = {}) {
  if (!canOpenPrinterInEditor(printer)) {
    return {
      editor: 'unified',
      colorCapability: COLOR_CAPABILITY.MONOCHROME,
      colorMode: 'monochrome',
      printerId: null,
      hash: buildEditorHash('unified', { startNew }),
    };
  }
  const colorCapability = printerColorCapability(printer);
  const colorMode = recommendedColorModeForPrinter(printer, supply);
  return {
    editor: 'unified',
    colorCapability,
    colorMode,
    printerId: printer.id,
    hash: buildEditorHash('unified', { printerId: printer.id, colorMode, startNew }),
  };
}

/**
 * Routes "新建标签" from overview/jobs using the explicitly requested printer or the best ready printer.
 * Always opens unified `#editor` and recommends a default color mode from the chosen device.
 */
export function editorRouteForNewLabel(printers = [], { preferredPrinterId = null } = {}) {
  const list = Array.isArray(printers) ? printers : [];
  const explicit = preferredPrinterId
    ? list.find((p) => p && p.enabled && p.id === preferredPrinterId && canOpenPrinterInEditor(p))
    : null;
  const target = explicit || preferredPrinter(list);
  return editorRouteForPrinter(target, { startNew: true });
}

/**
 * Determines which editor owns a saved draft, template, or job source reference.
 * After Phase 7 cutover, the unified editor handles all v1 (mono), v2 (color), and v3 (unified) documents.
 */
export function editorForDocument(_docOrRecord) {
  return 'unified';
}

/**
 * Routes job recovery ("在编辑页续打", `recovery: true`) or historical job editing ("回到编辑", `recovery: false`)
 * into the unified `#editor`.
 * Prefers `?recovery=<jobId>` (with optional `&resume_page=<n>`) when `recovery` is true, otherwise carries
 * `?draft=` / `?template=` without injecting `mode=` so v1/v2/v3 sources preserve their stored color mode.
 */
export function editorRouteForRecovery(request, printer = null, { recovery = true } = {}) {
  const ref = request?.native?.source_ref || request?.source_ref || null;
  const printerId = request?.printerId || request?.job?.printer_id || request?.printer_id || printer?.id || null;
  const recoveryJobId = recovery
    ? (request?.recoveryJobId || request?.jobId || request?.job_id || request?.job?.id || request?.id || null)
    : null;
  const draftId = request?.draftId || request?.draft_id || ref?.draft_id || null;
  const templateId = request?.templateId || request?.template_id || ref?.template_id || null;
  const recoveryStartPage = recovery
    ? normalizePositiveInt(request?.resumeStartPage ?? request?.recoveryStartPage ?? request?.startPage)
    : null;

  if (recoveryJobId) {
    return {
      editor: 'unified',
      printerId,
      recoveryJobId,
      ...(recoveryStartPage !== null ? { recoveryStartPage } : {}),
      hash: buildEditorHash('unified', { printerId, recoveryJobId, recoveryStartPage }),
    };
  }
  if (draftId || templateId) {
    return {
      editor: 'unified',
      printerId,
      hash: buildEditorHash('unified', { printerId, draftId, templateId }),
    };
  }
  const colorMode = printer && canOpenPrinterInEditor(printer) ? recommendedColorModeForPrinter(printer) : null;
  return {
    editor: 'unified',
    printerId,
    hash: buildEditorHash('unified', { printerId, colorMode }),
  };
}

/**
 * Preferred default printer for monochrome-only pipelines (quick print & legacy mono editor):
 * excludes full-color printers that cannot print 1-bit monochrome while keeping QL bicolor eligible.
 */
export function preferredMonoPrinter(printers = []) {
  const monoCapable = (printers || []).filter(
    (p) => p && p.enabled && p.adapter !== 'raw_tcp' && printerColorCapability(p) !== COLOR_CAPABILITY.FULL_COLOR,
  );
  return preferredPrinter(monoCapable);
}

/**
 * Compatibility verdict when a printer is chosen inside monochrome-only views (quick print / legacy mono editor).
 * - Full-color (VC-500W): cannot print via monochrome quick-print; block print & link to unified `#editor`.
 * - Confirmed bicolor QL: can print black-only normally; optionally link to unified `#editor` in bicolor mode.
 * - Monochrome (including unconfirmed 62 mm QL): normal monochrome printing.
 */
export function monoEditorPrinterSupport(printer) {
  if (!printer) {
    return {
      canPrint: false,
      switchRequired: false,
      suggestColorEditor: false,
      targetEditor: 'unified',
      colorMode: 'monochrome',
      targetHash: null,
      optionTag: '',
      message: '',
      actionLabel: '',
    };
  }
  const cap = printerColorCapability(printer);
  if (cap === COLOR_CAPABILITY.FULL_COLOR) {
    return {
      canPrint: false,
      switchRequired: true,
      suggestColorEditor: true,
      targetEditor: 'unified',
      colorMode: 'full_color',
      targetHash: editorRouteForPrinter(printer).hash,
      optionTag: '彩色',
      message: '彩色请用编辑页',
      actionLabel: '去编辑',
    };
  }
  if (cap === COLOR_CAPABILITY.BICOLOR) {
    return {
      canPrint: true,
      switchRequired: false,
      suggestColorEditor: true,
      targetEditor: 'unified',
      colorMode: 'bicolor_black_red',
      targetHash: editorRouteForPrinter(printer).hash,
      optionTag: '黑红',
      message: '黑红打印请用编辑页',
      actionLabel: '去编辑',
    };
  }
  return {
    canPrint: true,
    switchRequired: false,
    suggestColorEditor: false,
    targetEditor: 'unified',
    colorMode: 'monochrome',
    targetHash: null,
    optionTag: '',
    message: '',
    actionLabel: '',
  };
}

/** Appends a concise capability tag to a printer option label in monochrome dropdowns. */
export function monoPrinterOptionLabel(printer, baseLabel) {
  const tag = monoEditorPrinterSupport(printer).optionTag;
  if (!tag) return baseLabel;
  if (baseLabel.includes(tag)) return baseLabel;
  return baseLabel ? `${baseLabel} · ${tag}` : tag;
}
