import type { BarcodeBitmapMetrics } from "../model/index.ts";

/**
 * Runtime-only (non-serialized) cache of the latest rendered backend bitmap dimensions
 * per standalone barcode object ID. Shared synchronously by effective layout resolution,
 * canvas handle drag, Inspector W/H editing, Fit-to-Print-Area, and Group/Multi-Select scaling
 * without polluting document state.
 */
const runtimeBarcodeMetrics = new Map<string, BarcodeBitmapMetrics>();
const runtimeBarcodeMetricsByPayload = new Map<string, BarcodeBitmapMetrics>();
const MAX_PAYLOAD_METRICS = 256;
const barcodeMetricsListeners = new Set<() => void>();
let barcodeMetricsRevision = 0;

function notifyBarcodeMetricsChanged(): void {
  barcodeMetricsRevision += 1;
  for (const listener of barcodeMetricsListeners) {
    try {
      listener();
    } catch {
      // Ignore individual subscriber errors.
    }
  }
}

function sameMetrics(a: BarcodeBitmapMetrics | undefined, b: BarcodeBitmapMetrics): boolean {
  if (!a) return false;
  return (
    a.widthPx === b.widthPx &&
    a.heightPx === b.heightPx &&
    a.effectiveScale === b.effectiveScale &&
    a.effectiveHeightPx === b.effectiveHeightPx &&
    a.headDpi === b.headDpi &&
    a.feedDpi === b.feedDpi
  );
}

function setPayloadMetricsInternal(payloadKey: string, metrics: BarcodeBitmapMetrics): boolean {
  if (!payloadKey || metrics.widthPx <= 0 || metrics.heightPx <= 0) return false;
  if (sameMetrics(runtimeBarcodeMetricsByPayload.get(payloadKey), metrics)) return false;
  runtimeBarcodeMetricsByPayload.set(payloadKey, metrics);
  if (runtimeBarcodeMetricsByPayload.size > MAX_PAYLOAD_METRICS) {
    const oldest = runtimeBarcodeMetricsByPayload.keys().next().value;
    if (oldest !== undefined) runtimeBarcodeMetricsByPayload.delete(oldest);
  }
  return true;
}

export function registerBarcodeBitmapMetrics(
  objectId: string,
  metrics: BarcodeBitmapMetrics,
  payloadKey?: string,
): void {
  if (!objectId || metrics.widthPx <= 0 || metrics.heightPx <= 0) return;
  const idChanged = !sameMetrics(runtimeBarcodeMetrics.get(objectId), metrics);
  if (idChanged) {
    runtimeBarcodeMetrics.set(objectId, metrics);
  }
  const payloadChanged = payloadKey ? setPayloadMetricsInternal(payloadKey, metrics) : false;
  if (idChanged || payloadChanged) {
    notifyBarcodeMetricsChanged();
  }
}

export function registerBarcodePayloadMetrics(
  payloadKey: string,
  metrics: BarcodeBitmapMetrics,
): void {
  if (setPayloadMetricsInternal(payloadKey, metrics)) {
    notifyBarcodeMetricsChanged();
  }
}

export function getBarcodeBitmapMetrics(objectId: string): BarcodeBitmapMetrics | null {
  return runtimeBarcodeMetrics.get(objectId) ?? null;
}

export function getBarcodeBitmapMetricsByPayloadKey(
  payloadKey: string,
): BarcodeBitmapMetrics | null {
  return runtimeBarcodeMetricsByPayload.get(payloadKey) ?? null;
}

export function getAllBarcodeBitmapMetrics(): ReadonlyMap<string, BarcodeBitmapMetrics> {
  return runtimeBarcodeMetrics;
}

export function clearBarcodeBitmapMetrics(objectId?: string): void {
  if (objectId) {
    if (runtimeBarcodeMetrics.delete(objectId)) {
      notifyBarcodeMetricsChanged();
    }
    return;
  }
  const hadAny = runtimeBarcodeMetrics.size > 0 || runtimeBarcodeMetricsByPayload.size > 0;
  if (hadAny) {
    runtimeBarcodeMetrics.clear();
    runtimeBarcodeMetricsByPayload.clear();
    notifyBarcodeMetricsChanged();
  }
}

export function getBarcodeMetricsRevision(): number {
  return barcodeMetricsRevision;
}

export function subscribeBarcodeMetricsRevision(listener: () => void): () => void {
  barcodeMetricsListeners.add(listener);
  return () => {
    barcodeMetricsListeners.delete(listener);
  };
}
