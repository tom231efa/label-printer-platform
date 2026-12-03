import { useMemo } from "react";
import {
  selectUnifiedActiveTable,
  selectUnifiedColorMode,
  selectUnifiedInspectorTarget,
  selectUnifiedObjects,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSingleSelectedGroup,
  selectUnifiedSingleSelectedObject,
  type UnifiedEditorStoreApi,
  type UnifiedInspectorTargetKind,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import type { ExtendedInspectorEnv } from "./extended-types.ts";
import type { UnifiedBarcodeInspectorProps } from "./UnifiedBarcodeInspector.tsx";
import type { UnifiedFrameInspectorProps } from "./UnifiedFrameInspector.tsx";
import type { UnifiedGroupMultiInspectorProps } from "./UnifiedGroupMultiInspector.tsx";
import type { UnifiedStickerInspectorProps } from "./UnifiedStickerInspector.tsx";
import type { UnifiedSymbolInspectorProps } from "./UnifiedSymbolInspector.tsx";
import type { UnifiedTableInspectorProps } from "./UnifiedTableInspector.tsx";
import { type ExtendedInspectorLoader, UnifiedLazyInspectorPanel } from "./unified-lazy-panel.tsx";

const loadBarcodeInspector: ExtendedInspectorLoader<UnifiedBarcodeInspectorProps> = () =>
  import("./UnifiedBarcodeInspector.tsx").then((m) => ({ default: m.UnifiedBarcodeInspector }));

const loadSymbolInspector: ExtendedInspectorLoader<UnifiedSymbolInspectorProps> = () =>
  import("./UnifiedSymbolInspector.tsx").then((m) => ({ default: m.UnifiedSymbolInspector }));

const loadStickerInspector: ExtendedInspectorLoader<UnifiedStickerInspectorProps> = () =>
  import("./UnifiedStickerInspector.tsx").then((m) => ({ default: m.UnifiedStickerInspector }));

const loadFrameInspector: ExtendedInspectorLoader<UnifiedFrameInspectorProps> = () =>
  import("./UnifiedFrameInspector.tsx").then((m) => ({ default: m.UnifiedFrameInspector }));

const loadTableInspector: ExtendedInspectorLoader<UnifiedTableInspectorProps> = () =>
  import("./UnifiedTableInspector.tsx").then((m) => ({ default: m.UnifiedTableInspector }));

const loadGroupMultiInspector: ExtendedInspectorLoader<UnifiedGroupMultiInspectorProps> = () =>
  import("./UnifiedGroupMultiInspector.tsx").then((m) => ({
    default: m.UnifiedGroupMultiInspector,
  }));

export const EXTENDED_INSPECTOR_TARGETS = [
  "barcode",
  "symbol",
  "sticker",
  "frame",
  "table",
  "group",
  "multi",
] as const;

export type ExtendedInspectorTargetKind = (typeof EXTENDED_INSPECTOR_TARGETS)[number];

const EXTENDED_TARGET_SET: ReadonlySet<string> = new Set(EXTENDED_INSPECTOR_TARGETS);

export function isExtendedInspectorTarget(
  target: UnifiedInspectorTargetKind,
): target is ExtendedInspectorTargetKind {
  return EXTENDED_TARGET_SET.has(target);
}

export interface UnifiedExtendedInspectorProps extends ExtendedInspectorEnv {
  readonly store?: UnifiedEditorStoreApi;
}

/**
 * Extended right-pane inspector facade driven by `selectUnifiedInspectorTarget`.
 * Lazy-loads each extended sub-panel (`barcode`, `symbol`, `sticker`, `frame`, `table`,
 * `group`/`multi`) on demand so barcode/QR generation and table-cell editors stay out of
 * the initial entry bundle.
 */
export function UnifiedExtendedInspector({
  store = unifiedEditorStore,
  ...env
}: UnifiedExtendedInspectorProps) {
  const target = useUnifiedEditorStore(selectUnifiedInspectorTarget, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const singleObject = useUnifiedEditorStore(selectUnifiedSingleSelectedObject, store);
  const singleGroup = useUnifiedEditorStore(selectUnifiedSingleSelectedGroup, store);
  const activeTable = useUnifiedEditorStore(selectUnifiedActiveTable, store);
  const allObjects = useUnifiedEditorStore(selectUnifiedObjects, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedGroupIds = useUnifiedEditorStore(selectUnifiedSelectedGroupIds, store);
  const selectedObjects = useMemo(() => {
    if (selectedIds.length === 0) return [];
    const idSet = new Set(selectedIds);
    return allObjects.filter((obj) => idSet.has(obj.id));
  }, [allObjects, selectedIds]);

  switch (target) {
    case "barcode":
      return singleObject?.type === "barcode" ? (
        <UnifiedLazyInspectorPanel
          key="barcode"
          loader={loadBarcodeInspector}
          panelProps={{ store, object: singleObject, colorMode, ...env }}
        />
      ) : null;

    case "symbol":
      return singleObject?.type === "symbol" ? (
        <UnifiedLazyInspectorPanel
          key="symbol"
          loader={loadSymbolInspector}
          panelProps={{ store, object: singleObject, colorMode, ...env }}
        />
      ) : null;

    case "sticker":
      return singleObject?.type === "sticker" ? (
        <UnifiedLazyInspectorPanel
          key="sticker"
          loader={loadStickerInspector}
          panelProps={{ store, object: singleObject, colorMode, ...env }}
        />
      ) : null;

    case "frame":
      return singleObject?.type === "frame" ? (
        <UnifiedLazyInspectorPanel
          key="frame"
          loader={loadFrameInspector}
          panelProps={{ store, object: singleObject, colorMode, ...env }}
        />
      ) : null;

    case "table":
      return activeTable ? (
        <UnifiedLazyInspectorPanel
          key="table"
          loader={loadTableInspector}
          panelProps={{ store, table: activeTable, colorMode, ...env }}
        />
      ) : null;

    case "group":
      return singleGroup ? (
        <UnifiedLazyInspectorPanel
          key="group"
          loader={loadGroupMultiInspector}
          panelProps={{
            store,
            group: singleGroup,
            unit: env.unit,
            headDpi: env.headDpi,
            feedDpi: env.feedDpi,
            barcodeTypes: env.barcodeTypes,
            onNotice: env.onNotice,
            onError: env.onError,
          }}
        />
      ) : null;

    case "multi":
      return (
        <UnifiedLazyInspectorPanel
          key="multi"
          loader={loadGroupMultiInspector}
          panelProps={{
            store,
            objects: selectedObjects,
            selectedGroupIds,
            unit: env.unit,
            headDpi: env.headDpi,
            feedDpi: env.feedDpi,
            barcodeTypes: env.barcodeTypes,
            customFonts: env.customFonts,
            fontActions: env.fontActions,
            onError: env.onError,
          }}
        />
      );

    default:
      return null;
  }
}
