import type Konva from "konva";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Group, Rect, Shape } from "react-konva";
import { t } from "../../i18n/zh-CN.ts";
import type { UnifiedImageObject } from "../../model/index.ts";
import type {
  AssetImageLoader,
  DecodedImageEntry,
  DecodedImageSource,
  ImageCache,
} from "../image-cache.ts";
import {
  computeUnifiedNodeBoxTransform,
  drawUnifiedImageOnContext,
  isUnifiedAdditivePointerEvent,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  shouldUseInlineOriginalForMonoImage,
  type UnifiedBaseNodeProps,
} from "../mono-bridge/index.ts";
import { useAssetImage } from "../use-asset-image.ts";
import {
  type CanvasNodeRenderIssueHandler,
  type CanvasRenderIssue,
  safeCanvasSceneDraw,
} from "./node-render-fallback.ts";

export type InlineImageDecoder = (
  source: string,
  signal?: AbortSignal,
) => Promise<DecodedImageSource>;

export interface UnifiedImageNodeProps extends UnifiedBaseNodeProps<UnifiedImageObject> {
  readonly imageCache: ImageCache;
  readonly imageLoader?: AssetImageLoader;
  readonly inlineDecoder?: InlineImageDecoder;
  readonly bicolorSimulation?: boolean;
  readonly onImageLoaded?: (key: string) => void;
  readonly onRenderIssue?: CanvasNodeRenderIssueHandler;
}

/** Deterministic compact cache key for legacy v1 inline image data URLs. */
export function computeInlineImageCacheKey(inlineSource: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < inlineSource.length; i += 1) {
    hash ^= inlineSource.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return `inline:${(hash >>> 0).toString(16)}:${String(inlineSource.length)}`;
}

function defaultDecodeInlineImage(source: string): Promise<DecodedImageSource> {
  if (typeof Image === "undefined") {
    return Promise.reject(new Error("INLINE_IMAGE_DECODE_UNSUPPORTED"));
  }
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.decoding = "async";
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("INLINE_IMAGE_DECODE_FAILED"));
    img.src = source;
  });
}

export function UnifiedImageNode({
  object,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  imageCache,
  imageLoader,
  inlineDecoder,
  bicolorSimulation = false,
  onImageLoaded,
  onRenderIssue,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedImageNodeProps) {
  const state = resolveUnifiedNodeState(object, groups);
  const box = computeUnifiedNodeBoxTransform(object, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);

  const assetResult = useAssetImage(object.asset_id, imageCache, imageLoader, onImageLoaded);
  const inlineSource = !object.asset_id
    ? ((shouldUseInlineOriginalForMonoImage(object, colorMode)
        ? (object.inline_original ?? object.inline_source)
        : object.inline_source) ?? null)
    : null;
  const inlineKey = useMemo(
    () => (inlineSource ? computeInlineImageCacheKey(inlineSource) : null),
    [inlineSource],
  );

  const clearVersion = useSyncExternalStore(
    imageCache.subscribeClear,
    imageCache.getClearVersion,
    imageCache.getClearVersion,
  );
  const [inlineEntry, setInlineEntry] = useState<DecodedImageEntry | null>(() =>
    inlineKey ? (imageCache.get(inlineKey) ?? null) : null,
  );
  const [inlineErrorKey, setInlineErrorKey] = useState<string | null>(null);
  const onRenderIssueRef = useRef(onRenderIssue);
  onRenderIssueRef.current = onRenderIssue;

  useEffect(() => {
    void clearVersion;
    if (!inlineSource || !inlineKey) {
      setInlineEntry(null);
      setInlineErrorKey(null);
      return;
    }

    const immediate = imageCache.get(inlineKey);
    if (immediate) {
      setInlineEntry(immediate);
      setInlineErrorKey(null);
      return;
    }

    let cancelled = false;
    const controller = new AbortController();
    const decoder = inlineDecoder ?? defaultDecodeInlineImage;

    imageCache
      .load(inlineKey, (_key, signal) => decoder(inlineSource, signal), controller.signal)
      .then((entry) => {
        if (cancelled) return;
        setInlineEntry(entry);
        setInlineErrorKey(null);
        onImageLoaded?.(inlineKey);
      })
      .catch(() => {
        if (cancelled || controller.signal.aborted) return;
        setInlineEntry(null);
        setInlineErrorKey(inlineKey);
      });

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [inlineSource, inlineKey, imageCache, inlineDecoder, onImageLoaded, clearVersion]);

  const activeEntry = object.asset_id ? assetResult.entry : inlineEntry;
  const sourceKey = object.asset_id ?? inlineKey ?? object.id;
  const sourceWidth = activeEntry ? activeEntry.width || object.natural_width : 0;
  const sourceHeight = activeEntry ? activeEntry.height || object.natural_height : 0;
  const hasValidBitmap = Boolean(activeEntry) && sourceWidth > 0 && sourceHeight > 0;
  const hasImageError =
    state.visible &&
    ((Boolean(object.asset_id) && assetResult.status === "error") ||
      (Boolean(inlineKey) && inlineErrorKey === inlineKey) ||
      (Boolean(activeEntry) && !hasValidBitmap));

  useEffect(() => {
    const issue: CanvasRenderIssue | null = hasImageError
      ? {
          code: "image_invalid",
          severity: "warning",
          message: t("unified.canvas.imageInvalid"),
          targetObjectId: object.id,
        }
      : null;
    onRenderIssueRef.current?.(object.id, issue);
  }, [object.id, hasImageError]);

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

  const imageInvalidLabel = t("unified.canvas.imageInvalid");

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      if (!activeEntry || !hasValidBitmap) return;
      safeCanvasSceneDraw(
        konvaCtx._context,
        box.widthPx,
        box.heightPx,
        () => {
          drawUnifiedImageOnContext(
            konvaCtx._context,
            object,
            colorMode,
            activeEntry.source,
            sourceKey,
            box.widthPx,
            box.heightPx,
            {
              sourceWidth,
              sourceHeight,
              bicolorSimulation,
            },
          );
        },
        { fallbackLabel: imageInvalidLabel },
      );
    },
    [
      activeEntry,
      hasValidBitmap,
      object,
      colorMode,
      sourceKey,
      box.widthPx,
      box.heightPx,
      sourceWidth,
      sourceHeight,
      bicolorSimulation,
      imageInvalidLabel,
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

  return (
    <Group
      ref={refCallback}
      id={object.id}
      name={`node-unified-image-${object.id}`}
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
      <Group
        x={box.flipOffsetX}
        y={box.flipOffsetY}
        scaleX={box.flipScaleX}
        scaleY={box.flipScaleY}
      >
        {hasValidBitmap ? (
          <Shape
            width={box.widthPx}
            height={box.heightPx}
            sceneFunc={sceneFunc}
            hitFunc={hitFunc}
          />
        ) : (
          <Rect
            width={Math.max(6, box.widthPx)}
            height={Math.max(6, box.heightPx)}
            fill="#F1F3F5"
            stroke="#ADB5BD"
            strokeWidth={1}
            dash={[4, 3]}
          />
        )}
      </Group>
    </Group>
  );
}
