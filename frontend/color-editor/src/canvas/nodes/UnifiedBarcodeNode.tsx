import type Konva from "konva";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Group, Text as KonvaText, Rect, Shape } from "react-konva";
import { t } from "../../i18n/zh-CN.ts";
import {
  type BarcodeBitmapMetrics,
  doesBarcodeExceedCanvas,
  type UnifiedBarcodeObject,
  type UnifiedCanvasSpec,
  type UnifiedColorMode,
} from "../../model/index.ts";
import { editorBarcode, type MonoBarcodeSpec } from "../../shared-mono/index.ts";
import {
  clearBarcodeBitmapMetrics,
  getBarcodeBitmapMetrics,
  registerBarcodeBitmapMetrics,
  resolveUnifiedObjectBoundText,
} from "../../store/index.ts";
import {
  type BarcodeImageLoader,
  type BarcodeImageResult,
  computeUnifiedNodeBoxTransform,
  drawUnifiedBarcodeInLocalBox,
  isUnifiedAdditivePointerEvent,
  projectUnifiedBarcodeToMono,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
  type UnifiedDataRenderContext,
} from "../mono-bridge/index.ts";
import {
  type CanvasNodeRenderIssueHandler,
  type CanvasRenderIssue,
  normalizeBarcodeRenderError,
  safeCanvasSceneDraw,
} from "./node-render-fallback.ts";

export interface UnifiedBarcodeNodeProps extends UnifiedBaseNodeProps<UnifiedBarcodeObject> {
  readonly effectiveObjectOverride?: UnifiedBarcodeObject;
  readonly barcodeExceedsCanvasOverride?: boolean;
  readonly barcodeLoader?: BarcodeImageLoader;
  readonly barcodeTypes?: MonoBarcodeSpec[];
  readonly barcodeResult?: BarcodeImageResult | null;
  readonly dataContext?: UnifiedDataRenderContext;
  readonly dpi?: number;
  readonly feedDpi?: number;
  readonly headDpi?: number;
  readonly canvasSpec?: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm"> &
    Partial<Pick<UnifiedCanvasSpec, "length_mode" | "orientation">>;
  readonly onImageLoaded?: (key: string) => void;
  readonly onRenderIssue?: CanvasNodeRenderIssueHandler;
}

interface LoadedBarcodeState {
  readonly key: string;
  readonly result: BarcodeImageResult;
}

interface BarcodeIssuePayload {
  readonly code: string;
  readonly message: string;
}

interface LoadErrorState {
  readonly key: string;
  readonly issue: BarcodeIssuePayload;
}

const EMPTY_BARCODE_TYPES: MonoBarcodeSpec[] = [];

function resolveEffectiveBarcodeFeedDpi(
  colorMode: UnifiedColorMode,
  headDpi: number,
  feedDpi: number | undefined,
): number {
  if (colorMode !== "monochrome") return headDpi;
  if (!Number.isFinite(feedDpi) || !feedDpi || feedDpi <= 0) return headDpi;
  const ratio = feedDpi / headDpi;
  // Monochrome thermal heads use harmonic feed/head ratios (0.5x fast, 1x standard, 2x high-res).
  // Non-harmonic ratios (such as VC-500W 317/320 or 264/320) cannot align to integer modules.
  if (Math.abs(ratio * 2 - Math.round(ratio * 2)) <= 1e-6) {
    return feedDpi;
  }
  return headDpi;
}

function readBarcodeSourceSize(result: BarcodeImageResult): { width: number; height: number } {
  const img = result.image as {
    naturalWidth?: number;
    naturalHeight?: number;
    width?: number;
    height?: number;
  };
  const width = Math.max(0, Math.round(img.naturalWidth || img.width || result.width || 0));
  const height = Math.max(0, Math.round(img.naturalHeight || img.height || result.height || 0));
  return { width, height };
}

export function UnifiedBarcodeNode({
  object,
  effectiveObjectOverride,
  barcodeExceedsCanvasOverride,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  barcodeLoader,
  barcodeTypes = EMPTY_BARCODE_TYPES,
  barcodeResult = null,
  dataContext,
  dpi = 360,
  feedDpi,
  headDpi,
  canvasSpec,
  onImageLoaded,
  onRenderIssue,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedBarcodeNodeProps) {
  const effectiveObject = effectiveObjectOverride ?? object;
  const state = resolveUnifiedNodeState(object, groups);
  const box = computeUnifiedNodeBoxTransform(effectiveObject, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);
  const resolvedHeadDpi =
    Number.isFinite(headDpi) && headDpi && headDpi > 0
      ? headDpi
      : Number.isFinite(dpi) && dpi > 0
        ? dpi
        : 360;
  const resolvedFeedDpi = resolveEffectiveBarcodeFeedDpi(colorMode, resolvedHeadDpi, feedDpi);

  const { payload, payloadKey, hasContent, payloadError } = useMemo(() => {
    const monoObj = projectUnifiedBarcodeToMono(object);
    const bound = resolveUnifiedObjectBoundText(object, {
      row: dataContext?.row,
      sequence: dataContext?.sequence,
      index: dataContext?.index,
    });
    const trimmed = String(bound ?? "");
    const contentPresent = trimmed.trim().length > 0;
    try {
      const nextPayload = editorBarcode.barcodeApiPayload(monoObj, trimmed, {
        dpi: resolvedHeadDpi,
        barcodeTypes,
      });
      return {
        payload: nextPayload,
        payloadKey: JSON.stringify(nextPayload),
        hasContent: contentPresent,
        payloadError: null as BarcodeIssuePayload | null,
      };
    } catch (error) {
      return {
        payload: null,
        payloadKey: "",
        hasContent: contentPresent,
        payloadError: normalizeBarcodeRenderError(error),
      };
    }
  }, [
    object,
    dataContext?.row,
    dataContext?.sequence,
    dataContext?.index,
    resolvedHeadDpi,
    barcodeTypes,
  ]);

  const payloadRef = useRef(payload);
  payloadRef.current = payload;
  const onImageLoadedRef = useRef(onImageLoaded);
  onImageLoadedRef.current = onImageLoaded;
  const onRenderIssueRef = useRef(onRenderIssue);
  onRenderIssueRef.current = onRenderIssue;

  const [loaded, setLoaded] = useState<LoadedBarcodeState | null>(null);
  const [loadError, setLoadError] = useState<LoadErrorState | null>(null);

  useEffect(() => {
    if (barcodeResult || !hasContent || !barcodeLoader || !payloadRef.current) {
      setLoadError((prev) => (prev?.key === payloadKey ? null : prev));
      return;
    }
    let cancelled = false;
    const controller = new AbortController();

    barcodeLoader(payloadRef.current, controller.signal)
      .then((result) => {
        if (cancelled) return;
        setLoadError((prev) => (prev?.key === payloadKey ? null : prev));
        setLoaded({ key: payloadKey, result });
        onImageLoadedRef.current?.(object.id);
      })
      .catch((error) => {
        if (cancelled || controller.signal.aborted) return;
        setLoaded((prev) => (prev?.key === payloadKey ? null : prev));
        setLoadError({ key: payloadKey, issue: normalizeBarcodeRenderError(error) });
      });

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [barcodeResult, hasContent, barcodeLoader, payloadKey, object.id]);

  const activeResult =
    barcodeResult ?? (hasContent && loaded?.key === payloadKey ? loaded.result : null);
  const activeLoadError =
    !barcodeResult && hasContent && loadError?.key === payloadKey ? loadError.issue : null;

  const loadedMetrics = useMemo((): BarcodeBitmapMetrics | null => {
    if (!activeResult) return null;
    const dims = readBarcodeSourceSize(activeResult);
    if (dims.width <= 0 || dims.height <= 0) return null;
    return {
      widthPx: dims.width,
      heightPx: dims.height,
      effectiveScale: activeResult.effectiveScale || object.scale || 3,
      effectiveHeightPx: activeResult.effectiveHeight ?? object.bar_height ?? 60,
      headDpi: resolvedHeadDpi,
      feedDpi: resolvedFeedDpi,
    };
  }, [activeResult, object.scale, object.bar_height, resolvedHeadDpi, resolvedFeedDpi]);

  useEffect(() => {
    if (loadedMetrics) {
      registerBarcodeBitmapMetrics(object.id, loadedMetrics, payloadKey || undefined);
    }
  }, [object.id, loadedMetrics, payloadKey]);

  useEffect(() => {
    return () => {
      clearBarcodeBitmapMetrics(object.id);
    };
  }, [object.id]);

  const exceedsCanvas = useMemo(() => {
    if (barcodeExceedsCanvasOverride !== undefined) return barcodeExceedsCanvasOverride;
    if (!loadedMetrics || !canvasSpec || object.table_group) return false;
    const isAutoLength = canvasSpec.length_mode === "auto";
    const portrait = canvasSpec.orientation === "portrait";
    const limitCanvas = isAutoLength
      ? {
          width_mm: portrait ? canvasSpec.width_mm : 1000,
          height_mm: portrait ? 1000 : canvasSpec.height_mm,
        }
      : canvasSpec;
    return doesBarcodeExceedCanvas(
      loadedMetrics.widthPx,
      loadedMetrics.heightPx,
      object.rotation_deg,
      resolvedHeadDpi,
      limitCanvas,
    );
  }, [
    barcodeExceedsCanvasOverride,
    loadedMetrics,
    canvasSpec,
    object.table_group,
    object.rotation_deg,
    resolvedHeadDpi,
  ]);

  const placementError = useMemo((): BarcodeIssuePayload | null => {
    if (!activeResult) return null;
    if (!loadedMetrics) {
      return {
        code: "barcode_render_invalid",
        message: t("unified.canvas.barcodeInvalid"),
      };
    }
    if (exceedsCanvas) {
      return {
        code: "barcode_exceeds_label",
        message: t("unified.canvas.barcodeExceedsLabel"),
      };
    }
    if (effectiveObjectOverride !== undefined && !object.table_group) {
      const boxWPx = (effectiveObject.width_mm * resolvedHeadDpi) / 25.4;
      const boxHPx = (effectiveObject.height_mm * resolvedHeadDpi) / 25.4;
      const needsExpansion =
        boxWPx + 1e-4 < loadedMetrics.widthPx || boxHPx + 1e-4 < loadedMetrics.heightPx;
      if (needsExpansion) {
        const registered = getBarcodeBitmapMetrics(object.id);
        if (
          !registered ||
          registered.widthPx !== loadedMetrics.widthPx ||
          registered.heightPx !== loadedMetrics.heightPx ||
          registered.headDpi !== loadedMetrics.headDpi ||
          registered.feedDpi !== loadedMetrics.feedDpi
        ) {
          // Wait for the runtime metrics registry to propagate through resolveEffectiveDocumentLayout.
          return null;
        }
      }
    }
    try {
      const monoObj = projectUnifiedBarcodeToMono(effectiveObject);
      editorBarcode.barcodeRenderPlacement(monoObj, loadedMetrics.widthPx, loadedMetrics.heightPx, {
        sizeMode: effectiveObject.size_mode === "mm" ? "mm" : "px",
        effectiveScale: loadedMetrics.effectiveScale,
        feedDpi: resolvedFeedDpi,
        headDpi: resolvedHeadDpi,
      });
      return null;
    } catch (error) {
      return normalizeBarcodeRenderError(error);
    }
  }, [
    activeResult,
    loadedMetrics,
    exceedsCanvas,
    effectiveObjectOverride,
    object.id,
    object.table_group,
    effectiveObject,
    resolvedFeedDpi,
    resolvedHeadDpi,
  ]);

  const activeIssue = state.visible ? (payloadError ?? activeLoadError ?? placementError) : null;
  const activeIssueCode = activeIssue?.code ?? null;
  const activeIssueMessage = activeIssue?.message ?? null;

  useEffect(() => {
    const issue: CanvasRenderIssue | null =
      activeIssueCode && activeIssueMessage
        ? {
            code: activeIssueCode,
            severity: "error",
            message: activeIssueMessage,
            targetObjectId: object.id,
          }
        : null;
    onRenderIssueRef.current?.(object.id, issue);
  }, [object.id, activeIssueCode, activeIssueMessage]);

  useEffect(() => {
    return () => {
      onRenderIssueRef.current?.(object.id, null);
    };
  }, [object.id]);

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  const placeholderText = activeIssue?.message ?? t("unified.canvas.barcodePending");

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      if (!activeResult) return;
      safeCanvasSceneDraw(
        konvaCtx._context,
        box.widthPx,
        box.heightPx,
        () => {
          drawUnifiedBarcodeInLocalBox(
            konvaCtx._context,
            effectiveObject,
            colorMode,
            activeResult.image,
            box.widthPx,
            box.heightPx,
            pxPerMm,
            {
              effectiveScale: activeResult.effectiveScale,
              feedDpi: resolvedFeedDpi,
              headDpi: resolvedHeadDpi,
            },
          );
        },
        { fallbackLabel: placeholderText },
      );
    },
    [
      activeResult,
      effectiveObject,
      colorMode,
      box.widthPx,
      box.heightPx,
      pxPerMm,
      resolvedFeedDpi,
      resolvedHeadDpi,
      placeholderText,
    ],
  );

  const hitFunc = useCallback(
    (konvaCtx: Konva.Context, shape: Konva.Shape) => {
      konvaCtx.beginPath();
      konvaCtx.rect(0, 0, Math.max(6, box.widthPx), Math.max(6, box.heightPx));
      konvaCtx.closePath();
      konvaCtx.fillStrokeShape(shape);
    },
    [box.widthPx, box.heightPx],
  );

  if (!state.visible) return null;

  const canRenderBitmap = Boolean(activeResult) && !activeIssue;

  return (
    <Group
      ref={refCallback}
      id={object.id}
      name={`node-unified-barcode-${object.id}`}
      x={box.centerX}
      y={box.centerY}
      width={box.widthPx}
      height={box.heightPx}
      offsetX={box.offsetX}
      offsetY={box.offsetY}
      rotation={object.rotation_deg}
      opacity={opacity}
      draggable={canDrag}
      listening={interactive}
      onMouseDown={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onSelect(object.id, isUnifiedAdditivePointerEvent(e));
      }}
      onTap={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onSelect(object.id, false);
      }}
      onDragStart={(e) => {
        if (!canDrag) return;
        onDragStart(object.id, e.target);
      }}
      onDragMove={(e) => {
        if (!canDrag) return;
        onDragMove(object.id, e.target);
      }}
      onDragEnd={(e) => {
        if (!canDrag) return;
        onDragEnd(object.id, e.target);
      }}
    >
      {canRenderBitmap ? (
        <Shape width={box.widthPx} height={box.heightPx} sceneFunc={sceneFunc} hitFunc={hitFunc} />
      ) : (
        <>
          <Rect
            width={Math.max(6, box.widthPx)}
            height={Math.max(6, box.heightPx)}
            fill="#F8F9FA"
            stroke="#868E96"
            strokeWidth={1}
            dash={[4, 3]}
          />
          <KonvaText
            width={Math.max(6, box.widthPx)}
            height={Math.max(6, box.heightPx)}
            text={placeholderText}
            fontSize={Math.max(9, Math.min(13, Math.floor(box.heightPx * 0.35)))}
            fill="#495057"
            align="center"
            verticalAlign="middle"
            listening={false}
          />
        </>
      )}
    </Group>
  );
}
