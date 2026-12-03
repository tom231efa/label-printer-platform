import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  colorContrastRatio,
  type LabelShape,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedValidationIssue,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  type ColorCapabilityMismatch,
  computeRotatedObjectBoundsMm,
  type EffectiveBarcodeMetricInput,
  type EffectiveDocumentLayoutResult,
  evaluateDocumentBoundsIssues,
  resolveUnifiedSafeAreaBoxMm,
  type TextSizeMeasureOptions,
} from "../../store/index.ts";
import {
  collectShapeAndRegionIssues,
  filterRegularMarginOverflowIds,
} from "../../store/unified-shape-issues.ts";
import type {
  ColorCompatibilityIssueInput,
  StatusIssueInput,
  StatusIssueItem,
  StatusIssueSeverity,
  StatusIssueSource,
  StatusIssuesSummary,
} from "./types.ts";

const BARCODE_MIN_CONTRAST_RATIO = 4.5;

interface BoundsMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

/** Computes axis-aligned bounding box of a rotated object in mm. */
export function rotatedObjectBoundsMm(obj: UnifiedObject): BoundsMm {
  return computeRotatedObjectBoundsMm(obj);
}

export interface CollectDocumentIssuesOptions {
  readonly missingFonts?: readonly string[];
  readonly onUploadMissingFont?: () => void;
  readonly validationIssues?: readonly UnifiedValidationIssue[];
  /** Active device supply shape; overrides `doc.canvas.label_shape` when provided. */
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  /** Active data-merge/sequence context used to evaluate auto-sized text/datetime printed bounds. */
  readonly dataContext?: TextSizeMeasureOptions;
  /** Optional pre-resolved canonical per-record effective layout (including dynamic barcode sizes). */
  readonly resolvedLayout?: EffectiveDocumentLayoutResult | null;
  /** Optional runtime barcode bitmap metrics map when `resolvedLayout` is not supplied. */
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
}

/**
 * Inspects a unified v3 document and collects concise blocking/actionable warnings:
 * paper edge overflow, inside-margin overflow, low-contrast colored barcodes, missing fonts,
 * and optional validation errors.
 */
export function collectDocumentIssues(
  doc: UnifiedDocument,
  options: CollectDocumentIssuesOptions = {},
): StatusIssueItem[] {
  const items: StatusIssueItem[] = [];

  if (options.validationIssues) {
    for (let idx = 0; idx < options.validationIssues.length; idx += 1) {
      const issue = options.validationIssues[idx];
      if (!issue) continue;
      items.push({
        id: `doc:validation:${issue.code}:${String(idx)}`,
        code: issue.code,
        severity: "error",
        source: "document",
        message: translateUnifiedStoreError(issue.code),
      });
    }
  }

  const safeArea =
    options.resolvedLayout &&
    options.labelShape === undefined &&
    options.uprightBitmap === undefined
      ? options.resolvedLayout.safeArea
      : resolveUnifiedSafeAreaBoxMm(doc, options.capabilities, options.profile, {
          labelShape: options.labelShape,
          uprightBitmap: options.uprightBitmap,
        });
  const boundsEval = evaluateDocumentBoundsIssues(doc, options.dataContext, {
    safeArea,
    capabilities: options.capabilities,
    profile: options.profile,
    resolvedLayout: options.resolvedLayout ?? null,
    barcodeMetricsById: options.barcodeMetricsById ?? null,
  });
  const {
    paperOverflowIds,
    marginOverflowIds: rawMarginOverflowIds,
    textFitIssues,
    effectiveVisibleObjects: visibleObjects,
    effectiveDocument,
    toleranceMm,
  } = boundsEval;
  const marginOverflowIds = filterRegularMarginOverflowIds(
    effectiveDocument,
    rawMarginOverflowIds,
    visibleObjects,
    safeArea,
    toleranceMm,
    options.dataContext,
    boundsEval.trailingFeedRelaxed,
  );

  let paperIdx = 0;
  for (const objId of paperOverflowIds) {
    items.push({
      id: paperIdx === 0 ? "doc:paper_overflow" : `doc:paper_overflow:${objId}`,
      code: "paper_overflow",
      severity: "warning",
      source: "document",
      message: t("issues.doc.paperOverflow"),
      targetObjectId: objId,
    });
    paperIdx += 1;
  }

  let marginIdx = 0;
  for (const objId of marginOverflowIds) {
    items.push({
      id: marginIdx === 0 ? "doc:margin_overflow" : `doc:margin_overflow:${objId}`,
      code: "margin_overflow",
      severity: "warning",
      source: "document",
      message: t("issues.doc.marginOverflow"),
      targetObjectId: objId,
    });
    marginIdx += 1;
  }

  const fitCodeCount = new Map<string, number>();
  for (const fit of textFitIssues) {
    const seen = fitCodeCount.get(fit.code) ?? 0;
    fitCodeCount.set(fit.code, seen + 1);
    items.push({
      id: seen === 0 ? `doc:${fit.code}` : `doc:${fit.code}:${fit.objectId}`,
      code: fit.code,
      severity: "warning",
      source: "document",
      message: t(fit.messageKey),
      targetObjectId: fit.objectId,
    });
  }

  items.push(
    ...collectShapeAndRegionIssues(effectiveDocument, visibleObjects, paperOverflowIds, {
      labelShape: options.labelShape,
      uprightBitmap: options.uprightBitmap,
      safeAreaMarginsMm: safeArea.guide,
      dataContext: options.dataContext,
    }),
  );

  const bgHex = doc.background.kind === "color" ? doc.background.color : "#FFFFFF";
  for (const obj of visibleObjects) {
    if (obj.type !== "barcode") continue;
    const ratio = colorContrastRatio(obj.color, bgHex);
    if (ratio !== null && ratio < BARCODE_MIN_CONTRAST_RATIO) {
      items.push({
        id: "doc:barcode_low_contrast",
        code: "barcode_low_contrast",
        severity: "warning",
        source: "document",
        message: t("issues.doc.barcodeLowContrast"),
        targetObjectId: obj.id,
      });
      break;
    }
  }

  const missingFonts = (options.missingFonts ?? []).filter((name) => name.trim().length > 0);
  if (missingFonts.length > 0) {
    items.push({
      id: "doc:missing_fonts",
      code: "missing_fonts",
      severity: "warning",
      source: "document",
      message: t("issues.doc.missingFonts"),
      actions: options.onUploadMissingFont
        ? [
            {
              id: "upload-missing-font",
              label: t("issues.action.uploadFont"),
              onClick: options.onUploadMissingFont,
            },
          ]
        : undefined,
    });
  }

  return items;
}

/**
 * Converts a color compatibility warning from `features/color-mode/` (`controller.compatibility.issue`)
 * or a store-level `colorCapabilityMismatch` into a normalized status issue item.
 */
export function buildColorCompatibilityIssue(
  controllerIssue?: ColorCompatibilityIssueInput | null,
  storeMismatch?: ColorCapabilityMismatch | null,
  onResolveColorMismatch?: () => void,
): StatusIssueItem | null {
  if (controllerIssue) {
    const message = t(controllerIssue.messageKey).trim();
    if (!message) return null;
    return {
      id: `color:${controllerIssue.code}`,
      code: controllerIssue.code,
      severity: controllerIssue.severity,
      source: "color",
      message,
      actions: onResolveColorMismatch
        ? [
            {
              id: "switch-color-mode",
              label: t("issues.action.switchMode"),
              onClick: onResolveColorMismatch,
            },
          ]
        : undefined,
    };
  }

  if (storeMismatch) {
    return {
      id: "color:color_exceeds_supply",
      code: "color_exceeds_supply",
      severity: "warning",
      source: "color",
      message: t("colorMode.issue.exceedsSupply"),
      actions: onResolveColorMismatch
        ? [
            {
              id: "switch-color-mode",
              label: t("issues.action.switchMode"),
              onClick: onResolveColorMismatch,
            },
          ]
        : undefined,
    };
  }

  return null;
}

/** Normalizes caller-supplied string or structured issue inputs. */
export function normalizeExternalIssues(
  inputs: readonly StatusIssueInput[] | undefined,
  defaultSource: StatusIssueSource,
  idPrefix: string,
): StatusIssueItem[] {
  if (!inputs || inputs.length === 0) return [];
  const items: StatusIssueItem[] = [];

  for (let i = 0; i < inputs.length; i += 1) {
    const raw = inputs[i];
    if (typeof raw === "string") {
      const message = raw.trim();
      if (!message) continue;
      items.push({
        id: `${idPrefix}:${String(i)}`,
        severity: "warning",
        source: defaultSource,
        message,
      });
      continue;
    }

    if (!raw || typeof raw !== "object") continue;
    const resolvedMessage = (
      raw.message !== undefined ? raw.message : raw.messageKey ? t(raw.messageKey) : ""
    ).trim();
    if (!resolvedMessage) continue;

    const severity: StatusIssueSeverity =
      raw.severity === "error" ? "error" : raw.severity === "info" ? "info" : "warning";
    const source: StatusIssueSource = raw.source ?? defaultSource;
    const actions = raw.actions?.filter((a) =>
      Boolean(a?.label && typeof a.onClick === "function"),
    );
    const confirm =
      raw.confirm && raw.confirm.label.trim().length > 0
        ? {
            label: raw.confirm.label.trim(),
            checked: Boolean(raw.confirm.checked),
            onChange: raw.confirm.onChange,
          }
        : null;

    items.push({
      id: raw.id ?? (raw.code ? `${source}:${raw.code}` : `${idPrefix}:${String(i)}`),
      code: raw.code,
      category: raw.category,
      action: raw.action,
      severity,
      source,
      message: resolvedMessage,
      targetObjectId: raw.targetObjectId,
      actions: actions && actions.length > 0 ? actions : undefined,
      confirm,
    });
  }

  return items;
}

const SEVERITY_ORDER: Readonly<Record<StatusIssueSeverity, number>> = {
  error: 0,
  warning: 1,
  info: 2,
};

/** Deduplicates issues (by code or severity+message) and orders errors, warnings, then infos. */
export function normalizeAndSortStatusIssues(
  items: readonly StatusIssueItem[],
): readonly StatusIssueItem[] {
  const result: StatusIssueItem[] = [];
  const indexByKey = new Map<string, number>();

  for (const item of items) {
    const message = item.message.trim();
    if (!message) continue;
    const targetScope = item.targetObjectId ? `\0target:${item.targetObjectId}` : "";
    const dedupeKey = item.code
      ? `${item.severity}\0code:${item.code}${targetScope}`
      : `${item.severity}\0msg:${message}${targetScope}`;

    const existingIdx = indexByKey.get(dedupeKey);
    if (existingIdx !== undefined) {
      const existing = result[existingIdx];
      if (existing) {
        result[existingIdx] = {
          ...existing,
          category: existing.category ?? item.category,
          action: existing.action ?? item.action,
          targetObjectId: existing.targetObjectId ?? item.targetObjectId,
          confirm: existing.confirm ?? item.confirm ?? null,
          actions:
            existing.actions && existing.actions.length > 0
              ? existing.actions
              : item.actions && item.actions.length > 0
                ? item.actions
                : undefined,
        };
      }
      continue;
    }

    indexByKey.set(dedupeKey, result.length);
    result.push({ ...item, message });
  }

  return result.sort((a, b) => SEVERITY_ORDER[a.severity] - SEVERITY_ORDER[b.severity]);
}

/** Computes counts, tone, and unconfirmed-confirmation signature for the `!` issue drawer. */
export function summarizeStatusIssues(items: readonly StatusIssueItem[]): StatusIssuesSummary {
  const normalized = normalizeAndSortStatusIssues(items);
  let errorCount = 0;
  let warningCount = 0;
  let infoCount = 0;
  const unconfirmedKeys: string[] = [];

  for (const item of normalized) {
    if (item.severity === "error") errorCount += 1;
    else if (item.severity === "info") infoCount += 1;
    else warningCount += 1;
    if (item.confirm && !item.confirm.checked) {
      unconfirmedKeys.push(`${item.message}\0${item.confirm.label}`);
    }
  }

  const tone =
    errorCount > 0 ? "error" : warningCount > 0 ? "warning" : infoCount > 0 ? "info" : "none";

  return {
    items: normalized,
    count: normalized.length,
    errorCount,
    warningCount,
    infoCount,
    tone,
    hasUnconfirmedConfirm: unconfirmedKeys.length > 0,
    unconfirmedKey: unconfirmedKeys.join("\n"),
  };
}

export interface AggregateStatusIssuesParams {
  readonly document: UnifiedDocument;
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly colorCompatibilityIssue?: ColorCompatibilityIssueInput | null;
  readonly colorCapabilityMismatch?: ColorCapabilityMismatch | null;
  readonly onResolveColorMismatch?: () => void;
  readonly deviceIssues?: readonly StatusIssueInput[];
  readonly externalIssues?: readonly StatusIssueInput[];
  readonly missingFonts?: readonly string[];
  readonly onUploadMissingFont?: () => void;
  readonly validationIssues?: readonly UnifiedValidationIssue[];
  readonly dataContext?: TextSizeMeasureOptions;
  readonly resolvedLayout?: EffectiveDocumentLayoutResult | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
}

/** Aggregates all document, color compatibility, device, and external alerts into one summary. */
export function aggregateStatusIssues(params: AggregateStatusIssuesParams): StatusIssuesSummary {
  const combined: StatusIssueItem[] = [];

  const colorIssue = buildColorCompatibilityIssue(
    params.colorCompatibilityIssue,
    params.colorCapabilityMismatch,
    params.onResolveColorMismatch,
  );
  if (colorIssue) {
    combined.push(colorIssue);
  }

  combined.push(
    ...collectDocumentIssues(params.document, {
      labelShape: params.labelShape,
      uprightBitmap: params.uprightBitmap,
      capabilities: params.capabilities,
      profile: params.profile,
      missingFonts: params.missingFonts,
      onUploadMissingFont: params.onUploadMissingFont,
      validationIssues: params.validationIssues,
      dataContext: params.dataContext,
      resolvedLayout: params.resolvedLayout,
      barcodeMetricsById: params.barcodeMetricsById,
    }),
  );
  combined.push(...normalizeExternalIssues(params.deviceIssues, "device", "device"));
  combined.push(...normalizeExternalIssues(params.externalIssues, "print", "ext"));

  return summarizeStatusIssues(combined);
}
