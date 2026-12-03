import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  migrateV1ToV3,
  resolveLabelShapeCanvasGeometry,
  type UnifiedDocument,
  validateUnifiedDocument,
} from "../../model/index.ts";
import type { MonoBarcodeSpec } from "../../shared-mono/editor-barcode.ts";
import {
  cableLayout,
  EQUIPMENT_TEMPLATES,
  type EquipmentTemplateSpec,
  equipmentManagementLayout,
  findSelfLamPreset,
  findTubePreset,
  findWirePreset,
  layoutContentBox,
  PUNCHDOWN_BLOCK_TYPES,
  type PunchdownBlockTypeSpec,
  RIBBON_DEFAULTS,
  ribbonRepeatLayout,
  sanitizeLayoutMargins,
} from "../../shared-mono/editor-layouts.ts";
import { areAllMarginsEqual } from "../../shared-mono/editor-margins.ts";
import {
  createObject,
  type MarginContextLike,
  type MonoDocument,
} from "../../shared-mono/editor-model.ts";
import {
  defaultMarginsForDevice,
  deviceMarginSpec,
  documentOrientation,
  MM_PER_INCH,
} from "../../shared-mono/editor-page.ts";
import type { UnifiedEditorStoreApi, UnifiedMutationResult } from "../../store/index.ts";
import {
  buildMixLengthDataset,
  DEFAULT_MIX_LINES,
  MIX_LENGTH_COLUMN,
  parseMixLengthLines,
} from "./layout-catalog.ts";
import type {
  LayoutApplyResult,
  LayoutBarcodeTypeOption,
  LayoutGenerationOptions,
  LayoutStyleSpec,
  LayoutWizardParams,
} from "./layout-types.ts";
import {
  clampMarginsInsideCanvas,
  extractContextDeviceLabelShape,
  isDeviceProfileMatchedForStyle,
} from "./special-shape-geometry.ts";
import { buildSpecialShapeLayout } from "./special-shape-layouts.ts";

export type RuntimeEquipmentTemplate = EquipmentTemplateSpec;
export type RuntimePunchdownBlockType = PunchdownBlockTypeSpec;

export const RUNTIME_EQUIPMENT_TEMPLATES: readonly EquipmentTemplateSpec[] = EQUIPMENT_TEMPLATES;
export const RUNTIME_PUNCHDOWN_BLOCK_TYPES: readonly PunchdownBlockTypeSpec[] =
  PUNCHDOWN_BLOCK_TYPES;

/**
 * Fallback barcode metadata used by `asset` and `barcode` layouts when the host has not yet
 * fetched `/api/barcodes`.
 */
export const DEFAULT_LAYOUT_BARCODE_TYPES: readonly LayoutBarcodeTypeOption[] = Object.freeze([
  { id: "QR_CODE", name: "QR Code", two_dimensional: true, options: [] },
  {
    id: "CODE_128",
    name: "Code 128",
    two_dimensional: false,
    supports_check_digit: true,
    options: ["check_digit"],
  },
]);

function normalizeBarcodeTypesForMono(
  barcodeTypes?: readonly LayoutBarcodeTypeOption[],
): MonoBarcodeSpec[] {
  const source =
    barcodeTypes && barcodeTypes.length > 0 ? barcodeTypes : DEFAULT_LAYOUT_BARCODE_TYPES;
  return source.map((item) => {
    const rawOpts = Array.isArray(item.options) ? item.options : [];
    const optionKeys = rawOpts
      .map((opt) => (typeof opt === "string" ? opt : opt?.key))
      .filter((k): k is string => Boolean(k));
    return {
      id: item.id,
      name: item.name ?? item.id,
      two_dimensional: Boolean(item.two_dimensional),
      supports_check_digit: Boolean(
        item.supports_check_digit || optionKeys.includes("check_digit"),
      ),
      options: optionKeys,
    } as unknown as MonoBarcodeSpec;
  });
}

function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

export function createDefaultLayoutParams(initialMixLines?: string): LayoutWizardParams {
  return {
    text: t("uLayout.defaultText"),
    mixLines:
      initialMixLines && initialMixLines.trim().length > 0 ? initialMixLines : DEFAULT_MIX_LINES,
    count: 6,
    pitch: 12,
    separator: "frame",
    textDirection: "horizontal",
    reverse: false,
    ratios: "",
    gap1Every: 0,
    gap1Mm: 0,
    gap2Every: 0,
    gap2Mm: 0,
    blockType: "4pair",
    sequenceType: "horizontal",
    moduleWidth: 100,
    startValue: 1,
    startValue2: null,
    wirePreset: "custom",
    wrapMode: "diameter",
    diameter: 8,
    circumference: 25.13,
    overlap: 3,
    wrapRepeat: true,
    repeatCount: 3,
    wrapOrientation: "horizontal",
    flagPreset: "custom",
    flagLayout: "aa",
    flagLength: 25,
    flagWrap: 20,
    flagSeparator: "none",
    textB: "",
    selfLamPreset: "sl_custom",
    printableRatio: 45,
    slLengthMm: 53.9,
    selfLamRepeat: false,
    tubePreset: "tube_custom",
    tubeLength: 40,
    tubeAutoLength: false,
    ribbonLength: RIBBON_DEFAULTS.defaultLengthMm,
    ribbonInterval: RIBBON_DEFAULTS.defaultIntervalMm,
    ribbonFontSize: null,
    assetVariant: "em_01",
    assetIncludeBarcode: false,
    assetCheckDigit: false,
    roundPreset: "24dia",
    glassesPreset: "35x21glasses",
    specialSubtitle: "",
    specialShowBorder: true,
    specialIncludeQr: true,
    specialInvertBack: true,
    folderWidthMm: 18,
    folderLengthMm: 60,
  };
}

/** Applies dependent default auto-fill rules matching `web/label-style-params.js::syncLayoutPresetControl`. */
export function applyLayoutPresetChange(
  prev: LayoutWizardParams,
  field: "wirePreset" | "flagPreset" | "selfLamPreset" | "tubePreset" | "assetVariant",
  value: string,
): LayoutWizardParams {
  if (field === "wirePreset") {
    const preset = findWirePreset(value);
    if (!preset) return { ...prev, wirePreset: value };
    return {
      ...prev,
      wirePreset: value,
      diameter: preset.diameterMm,
      circumference: preset.circumferenceMm ?? round2(preset.diameterMm * Math.PI),
      overlap: preset.overlapMm ?? prev.overlap,
    };
  }
  if (field === "flagPreset") {
    const preset = findWirePreset(value);
    if (!preset) return { ...prev, flagPreset: value };
    const extra = preset.vendor === "brother" ? 4 : 0;
    return {
      ...prev,
      flagPreset: value,
      flagWrap: round2(preset.diameterMm * Math.PI + extra),
    };
  }
  if (field === "selfLamPreset") {
    const preset = findSelfLamPreset(value);
    if (!preset) return { ...prev, selfLamPreset: value };
    return {
      ...prev,
      selfLamPreset: value,
      printableRatio: preset.printableRatio ?? prev.printableRatio,
      slLengthMm: preset.widthMm ?? prev.slLengthMm,
    };
  }
  if (field === "tubePreset") {
    const preset = findTubePreset(value);
    if (!preset) return { ...prev, tubePreset: value };
    return {
      ...prev,
      tubePreset: value,
      tubeLength: preset.widthMm ?? prev.tubeLength,
    };
  }
  const tpl = RUNTIME_EQUIPMENT_TEMPLATES.find((item) => item.id === value);
  return {
    ...prev,
    assetVariant: value,
    assetIncludeBarcode: tpl ? tpl.defaultBarcode : prev.assetIncludeBarcode,
  };
}

/** Adjusts style-specific defaults when switching between styles. */
export function syncParamsForSelectedStyle(
  prev: LayoutWizardParams,
  _styleId: string,
): LayoutWizardParams {
  return prev;
}

/** Projects a v3 `UnifiedDocument` into the v1 `MonoDocument` seed expected by `shared-mono` builders. */
export function projectUnifiedToMonoSeed(baseDoc: UnifiedDocument): MonoDocument {
  return {
    schema_version: 1,
    width_mm: baseDoc.canvas.width_mm,
    height_mm: baseDoc.canvas.height_mm,
    dpi: baseDoc.canvas.dpi,
    type_id: baseDoc.canvas.type_id,
    orientation: baseDoc.canvas.orientation,
    length_mode: baseDoc.canvas.length_mode,
    margins_mm: { ...baseDoc.canvas.margins_mm },
    margin_uniform: baseDoc.canvas.margin_uniform,
    objects: [],
    table_groups: [],
    image_settings: JSON.parse(JSON.stringify(baseDoc.image_settings)),
    sequence: JSON.parse(JSON.stringify(baseDoc.sequence)),
    guides: baseDoc.guides.map((g) => ({ ...g })),
    guides_locked: baseDoc.guides_locked,
    guide_regions: [],
    mirror_output: baseDoc.mirror_output,
  } as MonoDocument;
}

/**
 * Re-attaches active v3 document capabilities (`color_mode`, `background`, `page_frame`,
 * `print_prefs`, `image_settings`, `sequence`, `guides`, `mirror_output`, `canvas.bleed_mm`)
 * to a migrated v3 layout document so it stays valid in all 3 color modes while preserving
 * both existing `guides` and generated `guide_regions`.
 */
function adaptMigratedLayoutToBaseDoc(
  migrated: UnifiedDocument,
  baseDoc: UnifiedDocument,
): UnifiedDocument {
  return {
    ...migrated,
    color_mode: baseDoc.color_mode,
    canvas: {
      ...migrated.canvas,
      bleed_mm: baseDoc.canvas.bleed_mm,
    },
    background: JSON.parse(JSON.stringify(baseDoc.background)),
    page_frame: baseDoc.page_frame ? JSON.parse(JSON.stringify(baseDoc.page_frame)) : null,
    image_settings: JSON.parse(JSON.stringify(baseDoc.image_settings)),
    sequence: JSON.parse(JSON.stringify(baseDoc.sequence)),
    guides: baseDoc.guides.map((g) => ({ ...g })),
    guides_locked: baseDoc.guides_locked,
    mirror_output: baseDoc.mirror_output,
    print_prefs: JSON.parse(JSON.stringify(baseDoc.print_prefs)),
  };
}

const CABLE_SPECIALTY_IDS = new Set(["diecut_flag", "self_laminating", "heat_shrink", "pvc_tube"]);

/**
 * Synchronizes cable specialty layouts (`diecut_flag`, `self_laminating`, `heat_shrink`, `pvc_tube`)
 * with the active device `PrintProfile` (exact DPI, printable cross height, fixed feed length,
 * device margins, and contract `label_shape`) whenever the loaded supply matches the style.
 */
function syncMatchedCableSpecialtyDoc(
  doc: MonoDocument,
  styleId: string,
  context: MarginContextLike | null | undefined,
): void {
  if (!CABLE_SPECIALTY_IDS.has(styleId)) return;
  if (!isDeviceProfileMatchedForStyle(styleId, context)) {
    if (styleId === "diecut_flag") {
      doc.dpi = 360;
      doc.label_shape = {
        kind: "flag",
        tails: { trailing_mm: 40, trailing_width_mm: 7 },
        folds: [
          {
            position_axis: "cross",
            position_ratio: 0.5,
            style: "fold",
            invert_back_panel: true,
          },
        ],
      };
    }
    return;
  }
  const profile = context?.profile;
  const capabilities = context?.capabilities;
  if (!profile || !capabilities) return;

  const orientation = documentOrientation(doc) === "portrait" ? "portrait" : "landscape";
  const spec = deviceMarginSpec(capabilities, profile);
  const crossMm = (profile.printable_height_points * MM_PER_INCH) / profile.head_dpi;
  doc.dpi = profile.head_dpi;
  if (orientation === "portrait") {
    doc.width_mm = crossMm;
    if (
      spec.fixedLength &&
      typeof spec.fixedFinalLengthMm === "number" &&
      spec.fixedFinalLengthMm > 0
    ) {
      doc.height_mm = spec.fixedFinalLengthMm;
      doc.length_mode = "fixed";
    }
  } else {
    doc.height_mm = crossMm;
    if (
      spec.fixedLength &&
      typeof spec.fixedFinalLengthMm === "number" &&
      spec.fixedFinalLengthMm > 0
    ) {
      doc.width_mm = spec.fixedFinalLengthMm;
      doc.length_mode = "fixed";
    }
  }

  const rawMargins = defaultMarginsForDevice(capabilities, profile, orientation);
  doc.margins_mm = clampMarginsInsideCanvas(rawMargins, doc.width_mm, doc.height_mm);
  doc.margin_uniform = areAllMarginsEqual(doc.margins_mm);

  const deviceShape = extractContextDeviceLabelShape(context);
  if (deviceShape) {
    doc.label_shape = deviceShape;
    // Keep self-laminating text strictly above the device's non-printable transparent strip.
    if (styleId === "self_laminating" && orientation === "landscape") {
      const geom = resolveLabelShapeCanvasGeometry(deviceShape, {
        widthMm: doc.width_mm,
        heightMm: doc.height_mm,
        orientation,
      });
      if (geom.laminateZone && !geom.laminateZone.outsidePrintable) {
        const lamTop = geom.laminateZone.rect.yMm;
        const box = layoutContentBox(doc, context);
        const safeTop = box.y_mm;
        const safeBottom = Math.max(safeTop + 0.8, lamTop - 0.25);
        const textObjs = doc.objects.filter((o) => o.type === "text");
        if (textObjs.length > 0 && safeBottom > safeTop) {
          const padY = Math.min(0.3, Math.max(0, (safeBottom - safeTop - 0.6) / 6));
          const availH = Math.max(0.5, safeBottom - safeTop - padY * 2);
          const rowH = availH / textObjs.length;
          const fontSize = Math.max(0.5, Math.min(3, rowH / 1.35));
          for (let i = 0; i < textObjs.length; i += 1) {
            const obj = textObjs[i];
            if (!obj) continue;
            obj.y_mm = round2(safeTop + padY + i * rowH);
            obj.height_mm = round2(rowH);
            obj.font_size_mm = round2(fontSize);
          }
        }
        const lamGuide = doc.guide_regions?.find((r) => r.name === "透明覆膜区");
        if (lamGuide) {
          lamGuide.y_mm = round2(lamTop);
          lamGuide.height_mm = round2(Math.max(0.2, doc.height_mm - lamTop));
        }
      }
    }
  }
}

/**
 * Pure layout generator for all 22 styles (`general` + 21 professional styles).
 * Directly delegates complex layouts to `shared-mono/editor-layouts.ts` (`ribbonRepeatLayout`,
 * `equipmentManagementLayout`, `cableLayout`) and standard layouts to `shared-mono` primitives,
 * then migrates via `migrateV1ToV3` and validates against `validateUnifiedDocument`.
 */
export function generateUnifiedLayoutDocument(
  baseDoc: UnifiedDocument,
  style: LayoutStyleSpec | null | undefined,
  options: LayoutGenerationOptions = {},
): LayoutApplyResult {
  if (!style) throw new Error(t("uLayout.err.notLoaded"));

  const seed = projectUnifiedToMonoSeed(baseDoc);
  const text = options.text?.trim() ? options.text : t("uLayout.defaultText");
  const barcodeTypes = normalizeBarcodeTypesForMono(options.barcodeTypes);
  const context = options.context ?? null;

  let v1Doc: MonoDocument | null = null;
  let dataset: LayoutApplyResult["dataset"] = null;
  let enableAutoRowLength = false;
  let openDataImport = false;
  let toastMessage = t("uLayout.toast.applied");

  if (style.id === "ribbon_repeat" || style.layout === "ribbon") {
    v1Doc = ribbonRepeatLayout(seed, style, {
      text,
      totalLengthMm: options.ribbonLength ?? RIBBON_DEFAULTS.defaultLengthMm,
      intervalMm: options.ribbonInterval ?? RIBBON_DEFAULTS.defaultIntervalMm,
      fontSizeMm: options.ribbonFontSize ?? null,
      context,
    });
    toastMessage = t("uLayout.toast.ribbonApplied", { count: v1Doc.objects.length });
  } else if (style.id === "asset") {
    v1Doc = equipmentManagementLayout(seed, style, {
      variant: options.assetVariant ?? "em_01",
      includeBarcode: options.assetIncludeBarcode,
      checkDigit: Boolean(options.assetCheckDigit),
      barcodeTypes,
      context,
    });
  } else {
    const isFlag = style.id === "cable_flag" || style.id === "diecut_flag";
    const wirePreset = isFlag ? (options.flagPreset ?? options.wirePreset) : options.wirePreset;
    const wrapRepeat =
      style.id === "self_laminating"
        ? Boolean(options.selfLamRepeat ?? options.wrapRepeat)
        : options.wrapRepeat;

    const special = buildSpecialShapeLayout(seed, style, options, text);
    if (special) {
      v1Doc = special;
    } else {
      const advanced = cableLayout(seed, style, {
        ...options,
        text,
        wirePreset,
        wrapRepeat,
        context,
      });
      if (advanced) {
        syncMatchedCableSpecialtyDoc(advanced, style.id, context);
        v1Doc = advanced;
      }
    }
  }

  if (!v1Doc) {
    const doc = projectUnifiedToMonoSeed(baseDoc);
    const prevPortrait = documentOrientation(doc) === "portrait";
    let portrait = prevPortrait;
    if (style.id === "vertical_text" || style.id === "import_vertical") {
      doc.orientation = "portrait";
      portrait = true;
    } else if (style.id === "import_horizontal" || style.id === "mix_length") {
      doc.orientation = "landscape";
      portrait = false;
    }
    if (portrait !== prevPortrait && doc.margins_mm) {
      const m = doc.margins_mm;
      doc.margins_mm = { top: m.left, bottom: m.right, left: m.top, right: m.bottom };
    }

    doc.width_mm = portrait ? style.height_mm : style.width_mm;
    doc.height_mm = portrait ? style.width_mm : style.height_mm;
    doc.type_id = style.id;
    doc.length_mode = style.id === "mix_length" ? "auto" : "fixed";
    doc.objects = [];
    doc.guide_regions = [];
    doc.table_groups = [];
    sanitizeLayoutMargins(doc);

    const box = layoutContentBox(doc, context);
    const { x_mm: bx, y_mm: by, width_mm: bw, height_mm: bh } = box;

    const pushText = (
      x: number,
      y: number,
      width: number,
      height: number,
      content: string,
      size: number,
      extra: Record<string, unknown> = {},
    ) => {
      doc.objects.push(
        createObject("text", doc, {
          x_mm: x,
          y_mm: y,
          width_mm: Math.max(0.2, width),
          height_mm: Math.max(0.2, height),
          text: content,
          font_size_mm: Math.max(0.5, size),
          align: "center",
          ...extra,
        }),
      );
    };

    if (style.id === "mix_length") {
      const lines = parseMixLengthLines(options.mixLines ?? DEFAULT_MIX_LINES);
      dataset = buildMixLengthDataset(lines);
      enableAutoRowLength = true;
      const th = Math.min(8, bh);
      pushText(
        bx,
        by + (bh - th) / 2,
        bw,
        th,
        `{{${MIX_LENGTH_COLUMN}}}`,
        Math.min(4, Math.min(bw, bh) / 4, th / 1.3),
        { valign: "middle", text_box_mode: "auto_length" },
      );
      toastMessage = t("uLayout.toast.mixApplied", { count: lines.length });
    } else if (style.id === "vertical_text" || style.id === "import_vertical") {
      pushText(bx, by, bw, bh, text, Math.min(4, Math.min(bw, bh) / 3.5), {
        vertical: true,
        valign: "middle",
      });
      if (style.id === "import_vertical") {
        openDataImport = true;
        toastMessage = t("uLayout.toast.importPrompt");
      }
    } else if (style.id === "import_horizontal") {
      const th = Math.min(8, bh);
      pushText(bx, by + (bh - th) / 2, bw, th, text, Math.min(4, Math.min(bw, bh) / 4, th / 1.3), {
        valign: "middle",
      });
      openDataImport = true;
      toastMessage = t("uLayout.toast.importPrompt");
    } else if (style.id === "barcode") {
      const sym = barcodeTypes.find((item) => item.two_dimensional) ?? barcodeTypes[0];
      const gap = Math.min(2, Math.max(0.5, (portrait ? bh : bw) * 0.05));
      const maxSide = portrait
        ? Math.min(23, bw, Math.max(0, bh - gap - 2))
        : Math.min(23, bh, Math.max(0, bw - gap - 4));
      const hasBarcode = Boolean(sym && maxSide >= 2);
      if (hasBarcode && sym) {
        const bcX = portrait ? bx + (bw - maxSide) / 2 : bx;
        const bcY = portrait ? by : by + (bh - maxSide) / 2;
        doc.objects.push(
          createObject("barcode", doc, {
            x_mm: bcX,
            y_mm: bcY,
            width_mm: maxSide,
            height_mm: maxSide,
            text: "标签编号",
            symbology: String(sym.id),
            scale: 2,
          }),
        );
      }
      if (portrait) {
        const ty = hasBarcode ? by + maxSide + gap : by;
        const th = Math.max(0.5, by + bh - ty);
        pushText(bx, ty, bw, th, "标签名称\n标签编号", Math.min(3, th / 2.6), {
          valign: "middle",
        });
      } else {
        const tx = hasBarcode ? bx + maxSide + gap : bx;
        const tw = Math.max(0.5, bx + bw - tx);
        const th = Math.min(16, bh);
        pushText(tx, by + (bh - th) / 2, tw, th, "标签名称\n标签编号", Math.min(3, th / 2.6), {
          valign: "middle",
        });
      }
    } else if (style.id === "address") {
      const padX = Math.min(2, Math.max(0, (bw - 2) / 4));
      const padY = Math.min(1, Math.max(0, (bh - 2) / 4));
      const aw = Math.max(0.5, bw - padX * 2);
      const ah = Math.max(0.5, bh - padY * 2);
      pushText(bx + padX, by + padY, aw, ah, "收件人\n详细地址\n联系方式", Math.min(4, ah / 3.8), {
        valign: "middle",
      });
    } else {
      const th = Math.min(8, bh);
      pushText(bx, by + (bh - th) / 2, bw, th, text, Math.min(4, Math.min(bw, bh) / 4, th / 1.3), {
        valign: "middle",
      });
    }
    v1Doc = doc;
  }

  const migrated = migrateV1ToV3(v1Doc);
  const adapted = adaptMigratedLayoutToBaseDoc(migrated, baseDoc);
  const validation = validateUnifiedDocument(adapted);
  if (!validation.valid) {
    const first = validation.issues[0];
    throw new Error(first ? translateUnifiedStoreError(first.code) : t("uLayout.err.invalid"));
  }

  return {
    document: adapted,
    styleId: style.id,
    dataset,
    enableAutoRowLength,
    openDataImport,
    toastMessage,
  };
}

function failAndCancel(store: UnifiedEditorStoreApi, res: UnifiedMutationResult<unknown>): never {
  store.getState().cancelTransaction();
  if (!res.ok) {
    throw new Error(translateUnifiedStoreError(res.code));
  }
  throw new Error(t("uLayout.err.commitFailed"));
}

/**
 * Generates a v3 layout document and commits it to `UnifiedEditorStore` in a SINGLE
 * undoable transaction, preserving `color_mode`, `background`, `page_frame`, `guides`,
 * `print_prefs`, `sequence`, and `image_settings`.
 */
export function applyUnifiedLayoutToStore(
  store: UnifiedEditorStoreApi,
  style: LayoutStyleSpec | null | undefined,
  options: LayoutGenerationOptions = {},
): LayoutApplyResult {
  const baseDoc = store.getState().document;
  const result = generateUnifiedLayoutDocument(baseDoc, style, options);
  const generated = result.document;

  const beginRes = store.getState().beginTransaction(`apply_layout:${result.styleId}`);
  if (!beginRes.ok) {
    throw new Error(translateUnifiedStoreError(beginRes.code));
  }

  try {
    // Unlock any locked groups or objects before replacing canvas content.
    for (const grp of store.getState().document.groups) {
      if (grp.locked) {
        const res = store.getState().setGroupLocked(grp.id, false);
        if (!res.ok) failAndCancel(store, res);
      }
    }
    const lockedObjIds = store
      .getState()
      .document.objects.filter((o) => o.locked)
      .map((o) => o.id);
    if (lockedObjIds.length > 0) {
      const res = store.getState().setObjectsLocked(lockedObjIds, false);
      if (!res.ok) failAndCancel(store, res);
    }

    // Clear existing tables and remaining objects (pruning groups automatically).
    const existingTableIds = store.getState().document.table_groups.map((tbl) => tbl.id);
    for (const tableId of existingTableIds) {
      const res = store.getState().removeTable(tableId);
      if (!res.ok) failAndCancel(store, res);
    }
    const remainingObjIds = store.getState().document.objects.map((o) => o.id);
    if (remainingObjIds.length > 0) {
      const res = store.getState().removeObjects(remainingObjIds);
      if (!res.ok) failAndCancel(store, res);
    }

    // Apply canvas dimensions, margins, orientation, and type_id (keep fixed until objects added).
    const canvasRes = store.getState().updateCanvas({
      width_mm: generated.canvas.width_mm,
      height_mm: generated.canvas.height_mm,
      dpi: generated.canvas.dpi,
      type_id: generated.canvas.type_id,
      orientation: generated.canvas.orientation,
      length_mode: "fixed",
      margin_preset: generated.canvas.margin_preset,
      margins_mm: { ...generated.canvas.margins_mm },
      margin_uniform: generated.canvas.margin_uniform,
      bleed_mm: generated.canvas.bleed_mm,
      // A layout defines the canvas anew: take its shape, or drop a shape left by an earlier one.
      label_shape: generated.canvas.label_shape,
    });
    if (!canvasRes.ok) failAndCancel(store, canvasRes);

    // Apply generated guide regions while preserving existing user guides untouched.
    const guideRegRes = store.getState().setGuideRegions(generated.guide_regions);
    if (!guideRegRes.ok) failAndCancel(store, guideRegRes);

    for (const obj of generated.objects) {
      const addRes = store.getState().addObject(obj, { select: false });
      if (!addRes.ok) failAndCancel(store, addRes);
    }

    if (generated.canvas.length_mode === "auto") {
      const modeRes = store.getState().updateCanvas({ length_mode: "auto" });
      if (!modeRes.ok) failAndCancel(store, modeRes);
    }

    store.getState().clearSelection();
    const commitRes = store.getState().commitTransaction();
    if (!commitRes.ok) {
      throw new Error(translateUnifiedStoreError(commitRes.code));
    }

    return {
      ...result,
      document: store.getState().document,
    };
  } catch (error) {
    if (store.getState().transactionSnapshot !== null) {
      store.getState().cancelTransaction();
    }
    throw error;
  }
}
