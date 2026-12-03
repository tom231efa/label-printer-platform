import { useEffect, useMemo, useSyncExternalStore } from "react";
import {
  isEffectivelyVisible,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
} from "../../model/index.ts";
import {
  editorBarcode,
  type MonoBarcodeSpec,
  type MonoObject,
  type PrintModeProfile,
} from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  getBarcodeBitmapMetrics,
  getBarcodeBitmapMetricsByPayloadKey,
  getBarcodeMetricsRevision,
  registerBarcodePayloadMetrics,
  resolveUnifiedObjectBoundText,
  subscribeBarcodeMetricsRevision,
} from "../../store/index.ts";

export interface ThumbBarcodeGenerateResult {
  readonly width: number;
  readonly height: number;
  readonly effective_scale?: number;
  readonly effective_height?: number;
}

export type ThumbBarcodeMetricsLoader = (
  payload: Record<string, unknown>,
  signal?: AbortSignal,
) => Promise<ThumbBarcodeGenerateResult>;

export interface UseThumbBarcodeMetricsParams {
  readonly document: UnifiedDocument;
  readonly profile?: PrintModeProfile | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly barcodeLoader?: ThumbBarcodeMetricsLoader | null;
  readonly barcodeTypes?: readonly MonoBarcodeSpec[];
}

export interface UseThumbBarcodeMetricsResult {
  readonly barcodeMetricsById: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  /** True when an auto-length document contains visible standalone barcodes awaiting real metrics. */
  readonly hasPendingAutoLengthBarcode: boolean;
}

const inFlightPayloadFetches = new Map<string, Promise<void>>();

function buildBarcodePayloadForThumb(
  obj: UnifiedBarcodeObject,
  boundText: string,
  dpi: number,
  barcodeTypes: readonly MonoBarcodeSpec[],
): Record<string, unknown> | null {
  if (!boundText.trim() || !obj.symbology) return null;
  const flatOptions: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(obj.options)) {
    if (v !== undefined) flatOptions[k] = v;
  }
  const monoLike = {
    ...flatOptions,
    id: obj.id,
    type: "barcode",
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation: obj.rotation_deg,
    text: obj.content,
    symbology: obj.symbology,
    size_mode: obj.size_mode,
    scale: obj.scale,
    bar_height: obj.bar_height,
    ...(obj.narrow_bar_mm !== undefined ? { narrow_bar_mm: obj.narrow_bar_mm } : {}),
    ...(obj.bar_height_mm !== undefined ? { bar_height_mm: obj.bar_height_mm } : {}),
    include_text: obj.include_text,
  } as unknown as MonoObject;
  try {
    return editorBarcode.barcodeApiPayload(monoLike, boundText, {
      dpi,
      barcodeTypes: barcodeTypes as MonoBarcodeSpec[],
    }) as unknown as Record<string, unknown>;
  } catch {
    return null;
  }
}

/**
 * Supplies runtime barcode bitmap metrics to `DocumentThumbSvg` so auto-length thumbnails compute
 * true effective page lengths (R4 Should-Fix #1).
 *
 * Resolution order per visible standalone barcode:
 * 1. Explicit `barcodeMetricsById` prop;
 * 2. Shared payload-keyed runtime cache (populated by live canvas or earlier thumbnail loads);
 * 3. Runtime object-ID registry (`registerBarcodeBitmapMetrics`).
 *
 * If an auto-length document still has unmeasured barcodes, `hasPendingAutoLengthBarcode` is true
 * so the caller renders the stored design frame as placeholder (never collapsing to 8 / 12.7 mm)
 * and updates as soon as metrics arrive via registry or `barcodeLoader`.
 */
export function useThumbBarcodeMetrics({
  document: doc,
  profile = null,
  barcodeMetricsById = null,
  barcodeLoader = null,
  barcodeTypes = [],
}: UseThumbBarcodeMetricsParams): UseThumbBarcodeMetricsResult {
  const revision = useSyncExternalStore(
    subscribeBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
  );

  const targetHeadDpi =
    profile?.head_dpi && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
      ? profile.head_dpi
      : doc.canvas.dpi || 300;
  const targetFeedDpi =
    doc.color_mode === "monochrome" &&
    profile?.feed_dpi &&
    Number.isFinite(profile.feed_dpi) &&
    profile.feed_dpi > 0
      ? profile.feed_dpi
      : targetHeadDpi;

  const analysis = useMemo(() => {
    void revision;
    const resolved = new Map<string, EffectiveBarcodeMetricInput>();
    const missing: Array<{
      readonly obj: UnifiedBarcodeObject;
      readonly payloadKey: string;
      readonly payload: Record<string, unknown>;
    }> = [];

    for (const obj of doc.objects) {
      if (obj.type !== "barcode" || obj.table_group || !isEffectivelyVisible(doc, obj)) continue;
      const boundText = resolveUnifiedObjectBoundText(obj, {
        row: {},
        sequence: doc.sequence,
        index: 0,
      });
      if (!boundText.trim() || !obj.symbology) continue;

      const payload = buildBarcodePayloadForThumb(obj, boundText, targetHeadDpi, barcodeTypes);
      const payloadKey = payload ? JSON.stringify(payload) : "";
      const rawMetric =
        barcodeMetricsById?.get(obj.id) ??
        (payloadKey ? getBarcodeBitmapMetricsByPayloadKey(payloadKey) : null) ??
        getBarcodeBitmapMetrics(obj.id);

      if (rawMetric && rawMetric.widthPx > 0 && rawMetric.heightPx > 0) {
        resolved.set(
          obj.id,
          obj.size_mode !== "mm"
            ? { ...rawMetric, headDpi: targetHeadDpi, feedDpi: targetFeedDpi }
            : rawMetric,
        );
      } else if (payload && payloadKey) {
        missing.push({ obj, payloadKey, payload });
      }
    }

    return {
      resolved: resolved.size > 0 ? resolved : null,
      missing,
      hasPendingAutoLengthBarcode: doc.canvas.length_mode === "auto" && missing.length > 0,
    };
  }, [barcodeMetricsById, barcodeTypes, doc, revision, targetFeedDpi, targetHeadDpi]);

  useEffect(() => {
    if (!barcodeLoader || analysis.missing.length === 0) return;
    if (doc.canvas.length_mode !== "auto") return;
    const controller = new AbortController();

    for (const item of analysis.missing) {
      if (getBarcodeBitmapMetricsByPayloadKey(item.payloadKey)) continue;
      if (inFlightPayloadFetches.has(item.payloadKey)) continue;
      const task = barcodeLoader(item.payload, controller.signal)
        .then((res) => {
          const widthPx = Math.max(0, Math.round(Number(res.width) || 0));
          const heightPx = Math.max(0, Math.round(Number(res.height) || 0));
          if (widthPx > 0 && heightPx > 0) {
            registerBarcodePayloadMetrics(item.payloadKey, {
              widthPx,
              heightPx,
              effectiveScale: Number(res.effective_scale) || item.obj.scale || 3,
              effectiveHeightPx: Number(res.effective_height) || item.obj.bar_height || 60,
              headDpi: targetHeadDpi,
              feedDpi: targetFeedDpi,
            });
          }
        })
        .catch(() => {
          // Keep design-frame placeholder when offline or barcode service is unavailable.
        })
        .finally(() => {
          inFlightPayloadFetches.delete(item.payloadKey);
        });
      inFlightPayloadFetches.set(item.payloadKey, task);
    }

    return () => {
      controller.abort();
    };
  }, [analysis.missing, barcodeLoader, doc.canvas.length_mode, targetFeedDpi, targetHeadDpi]);

  return {
    barcodeMetricsById: analysis.resolved,
    hasPendingAutoLengthBarcode: analysis.hasPendingAutoLengthBarcode,
  };
}
