import { t } from "../../i18n/index.ts";
import {
  type LabelShapeProfileLike,
  resolveEffectiveLabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import {
  type EffectiveDocumentLayoutResult,
  evaluateDocumentBoundsIssues,
  resolveUnifiedSafeAreaBoxMm,
} from "../../store/index.ts";
import {
  collectShapeAndRegionIssues,
  filterRegularMarginOverflowIds,
} from "../../store/unified-shape-issues.ts";
import type { UnifiedExportTargetSpec, UnifiedPageDataContext } from "./types.ts";

/**
 * Shared single-source-of-truth bounds warning check for single-page PNG/page export
 * and multi-page batch export across monochrome, bicolor, and full-color pipelines.
 * Uses the exact same `resolveUnifiedSafeAreaBoxMm`, `evaluateDocumentBoundsIssues`,
 * and `collectShapeAndRegionIssues` path as the editor status bar.
 */
export function collectExportBoundsWarnings(
  doc: UnifiedDocument,
  targetSpec: Pick<
    UnifiedExportTargetSpec,
    | "capabilities"
    | "profile"
    | "exactCanvasBounds"
    | "printablePins"
    | "settingsMarginMm"
    | "boundsCapabilities"
    | "boundsProfile"
    | "boundsSettingsMarginMm"
    | "labelShape"
  > = {},
  dataContext: UnifiedPageDataContext = {},
  resolvedLayout?: EffectiveDocumentLayoutResult | null,
): string[] {
  if (targetSpec.exactCanvasBounds) return [];

  const boundsCapabilities =
    targetSpec.boundsCapabilities !== undefined
      ? targetSpec.boundsCapabilities
      : targetSpec.capabilities;
  const boundsProfile =
    targetSpec.boundsProfile !== undefined ? targetSpec.boundsProfile : targetSpec.profile;
  const boundsSettingsMarginMm =
    targetSpec.boundsSettingsMarginMm !== undefined
      ? targetSpec.boundsSettingsMarginMm
      : targetSpec.settingsMarginMm;
  const boundsContextDiffers =
    boundsCapabilities !== targetSpec.capabilities ||
    boundsProfile !== targetSpec.profile ||
    boundsSettingsMarginMm !== targetSpec.settingsMarginMm;

  const effectiveShape =
    targetSpec.labelShape !== undefined
      ? targetSpec.labelShape
      : resolveEffectiveLabelShape({
          profile: (boundsProfile ?? null) as unknown as LabelShapeProfileLike | null,
          adapter: boundsCapabilities?.adapter,
          documentShape: doc.canvas.label_shape,
        }).shape;
  const uprightBitmap = Boolean(boundsProfile?.upright_bitmap);

  const safeArea = resolveUnifiedSafeAreaBoxMm(
    resolvedLayout?.effectiveDocument ?? doc,
    boundsCapabilities,
    boundsProfile,
    {
      printablePins: targetSpec.printablePins,
      settingsMarginMm: boundsSettingsMarginMm,
      labelShape: effectiveShape,
      uprightBitmap,
    },
  );

  const layoutGuideMatches =
    !boundsContextDiffers &&
    Boolean(resolvedLayout) &&
    Math.abs(safeArea.guide.top - (resolvedLayout?.safeArea.guide.top ?? 0)) <= 1e-4 &&
    Math.abs(safeArea.guide.right - (resolvedLayout?.safeArea.guide.right ?? 0)) <= 1e-4 &&
    Math.abs(safeArea.guide.bottom - (resolvedLayout?.safeArea.guide.bottom ?? 0)) <= 1e-4 &&
    Math.abs(safeArea.guide.left - (resolvedLayout?.safeArea.guide.left ?? 0)) <= 1e-4;

  const resolvedDataContext = {
    row: dataContext.row ?? {},
    sequence: dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence,
    index: dataContext.index ?? 0,
    ...(dataContext.now ? { now: dataContext.now } : {}),
  };

  const boundsEval = evaluateDocumentBoundsIssues(doc, resolvedDataContext, {
    safeArea,
    capabilities: boundsCapabilities,
    profile: boundsProfile,
    printablePins: targetSpec.printablePins,
    settingsMarginMm: boundsSettingsMarginMm,
    resolvedLayout: layoutGuideMatches ? (resolvedLayout ?? null) : null,
  });

  const effectiveDoc = boundsEval.effectiveDocument;
  const filteredMarginIds = filterRegularMarginOverflowIds(
    effectiveDoc,
    boundsEval.marginOverflowIds,
    boundsEval.effectiveVisibleObjects,
    safeArea,
    boundsEval.toleranceMm,
    resolvedDataContext,
    boundsEval.trailingFeedRelaxed,
  );

  const warnings: string[] = [];
  const seen = new Set<string>();
  const addWarning = (msg: string) => {
    const trimmed = msg.trim();
    if (!trimmed || seen.has(trimmed)) return;
    seen.add(trimmed);
    warnings.push(trimmed);
  };

  if (boundsEval.paperOverflowObjId) addWarning(t("issues.doc.paperOverflow"));
  if (filteredMarginIds.size > 0) addWarning(t("issues.doc.marginOverflow"));

  const shapeIssues = collectShapeAndRegionIssues(
    effectiveDoc,
    boundsEval.effectiveVisibleObjects,
    boundsEval.paperOverflowIds,
    {
      labelShape: effectiveShape,
      uprightBitmap,
      safeAreaMarginsMm: safeArea.guide,
      dataContext: resolvedDataContext,
    },
  );
  for (const issue of shapeIssues) {
    addWarning(issue.message);
  }
  return warnings;
}
