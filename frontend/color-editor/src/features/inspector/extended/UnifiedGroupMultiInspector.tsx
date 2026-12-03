import type {
  BarcodeSymbologyLike,
  UnifiedGroupNode,
  UnifiedObject,
} from "../../../model/index.ts";
import type { LengthUnit } from "../../../shared-mono/editor-page.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import type { CoreFontActions, CoreFontOption } from "../core/index.ts";
import {
  UnifiedGroupInspector,
  type UnifiedGroupInspectorProps,
} from "./UnifiedGroupInspector.tsx";
import {
  UnifiedMultiSelectInspector,
  type UnifiedMultiSelectInspectorProps,
} from "./UnifiedMultiSelectInspector.tsx";

export {
  UnifiedGroupInspector,
  type UnifiedGroupInspectorProps,
  UnifiedMultiSelectInspector,
  type UnifiedMultiSelectInspectorProps,
};

export interface UnifiedGroupMultiInspectorProps {
  readonly store: UnifiedEditorStoreApi;
  readonly group?: UnifiedGroupNode | null;
  readonly objects?: readonly UnifiedObject[];
  readonly selectedGroupIds?: readonly string[];
  readonly unit?: LengthUnit;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly onNotice?: (message: string) => void;
  readonly onError?: (message: string) => void;
}

export function UnifiedGroupMultiInspector({
  store,
  group = null,
  objects = [],
  selectedGroupIds = [],
  unit = "mm",
  headDpi,
  feedDpi,
  barcodeTypes,
  customFonts,
  fontActions,
  onNotice,
  onError,
}: UnifiedGroupMultiInspectorProps) {
  if (group) {
    return (
      <UnifiedGroupInspector
        store={store}
        group={group}
        unit={unit}
        headDpi={headDpi}
        feedDpi={feedDpi}
        barcodeTypes={barcodeTypes}
        onNotice={onNotice}
        onError={onError}
      />
    );
  }
  return (
    <UnifiedMultiSelectInspector
      store={store}
      objects={objects}
      selectedGroupIds={selectedGroupIds}
      unit={unit}
      headDpi={headDpi}
      feedDpi={feedDpi}
      barcodeTypes={barcodeTypes}
      customFonts={customFonts}
      fontActions={fontActions}
      onError={onError}
    />
  );
}
