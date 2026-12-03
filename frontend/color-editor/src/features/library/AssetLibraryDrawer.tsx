import { useState } from "react";
import {
  isStickerAvailableInMode,
  type UnifiedFrameScope,
  type UnifiedSymbolLibrary,
  type UnifiedSymbolLoader,
} from "../../assets/unified-catalog.ts";
import { t } from "../../i18n/index.ts";
import type { LabelShape } from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import {
  selectUnifiedColorMode,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { BackgroundDrawer } from "./BackgroundDrawer.tsx";
import { FramesDrawer } from "./FramesDrawer.tsx";
import styles from "./LibraryDrawers.module.css";
import type { LibraryColorModeTransitionRequest, LibraryUploadedImage } from "./library-types.ts";
import { StickersDrawer } from "./StickersDrawer.tsx";
import { SymbolsDrawer } from "./SymbolsDrawer.tsx";

export type AssetLibraryTabId = "background" | "frames" | "stickers" | "symbols";

export interface AssetLibraryDrawerProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly activeTab?: AssetLibraryTabId;
  readonly defaultTab?: AssetLibraryTabId;
  readonly onActiveTabChange?: (tab: AssetLibraryTabId) => void;
  readonly frameInitialScope?: UnifiedFrameScope;
  readonly unit?: LengthUnit;
  readonly labelShape?: LabelShape | null;
  readonly replaceStickerObjectId?: string | null;
  readonly replaceSymbolObjectId?: string | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLibrary?: UnifiedSymbolLibrary | null;
  readonly onUploadBackgroundImage?: (file: File) => Promise<LibraryUploadedImage>;
  readonly onOpenBackgroundCropModal?: () => void;
  readonly onRequestColorModeChange?: (request: LibraryColorModeTransitionRequest) => void;
  readonly onAssetApplied?: () => void;
  readonly onError?: (message: string) => void;
}

const ALL_TABS: readonly { readonly id: AssetLibraryTabId; readonly labelKey: string }[] = [
  { id: "background", labelKey: "uLib.drawer.background" },
  { id: "frames", labelKey: "uLib.drawer.frames" },
  { id: "stickers", labelKey: "uLib.drawer.stickers" },
  { id: "symbols", labelKey: "uLib.drawer.symbols" },
];

/**
 * Combined asset selection drawer hosting Background, Frames, Stickers, and Symbols.
 * Designed to mount directly inside `UnifiedEditorShell.slots.leftDrawer`.
 */
export function AssetLibraryDrawer({
  store = unifiedEditorStore,
  activeTab: controlledTab,
  defaultTab = "symbols",
  onActiveTabChange,
  frameInitialScope = "page",
  unit,
  labelShape,
  replaceStickerObjectId = null,
  replaceSymbolObjectId = null,
  symbolLoader = null,
  symbolLibrary = null,
  onUploadBackgroundImage,
  onOpenBackgroundCropModal,
  onRequestColorModeChange,
  onAssetApplied,
  onError,
}: AssetLibraryDrawerProps) {
  const [internalTab, setInternalTab] = useState<AssetLibraryTabId>(defaultTab);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const showStickersTab = isStickerAvailableInMode(colorMode) || controlledTab === "stickers";

  const activeTab = controlledTab ?? internalTab;
  const selectTab = (next: AssetLibraryTabId) => {
    if (controlledTab === undefined) setInternalTab(next);
    onActiveTabChange?.(next);
  };

  const visibleTabs = ALL_TABS.filter((tab) => tab.id !== "stickers" || showStickersTab);

  return (
    <div className={styles.drawer} data-testid="asset-library-drawer" data-active-tab={activeTab}>
      <div
        role="tablist"
        className={styles.drawerTabs}
        style={{ gridTemplateColumns: `repeat(${String(visibleTabs.length)}, minmax(0, 1fr))` }}
      >
        {visibleTabs.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={activeTab === item.id}
            className={styles.drawerTabBtn}
            data-testid={`asset-drawer-tab-${item.id}`}
            onClick={() => selectTab(item.id)}
          >
            {t(item.labelKey)}
          </button>
        ))}
      </div>

      {activeTab === "background" && (
        <BackgroundDrawer
          store={store}
          onUploadImage={onUploadBackgroundImage}
          onOpenBackgroundCropModal={onOpenBackgroundCropModal}
          onRequestColorModeChange={onRequestColorModeChange}
          onError={onError}
        />
      )}
      {activeTab === "frames" && (
        <FramesDrawer
          store={store}
          initialScope={frameInitialScope}
          unit={unit}
          labelShape={labelShape}
          onInsertedObject={() => onAssetApplied?.()}
          onError={onError}
        />
      )}
      {activeTab === "stickers" && (
        <StickersDrawer
          store={store}
          replaceObjectId={replaceStickerObjectId}
          onApplied={() => onAssetApplied?.()}
          onRequestColorModeChange={onRequestColorModeChange}
          onError={onError}
        />
      )}
      {activeTab === "symbols" && (
        <SymbolsDrawer
          store={store}
          symbolLoader={symbolLoader}
          symbolLibrary={symbolLibrary}
          replaceObjectId={replaceSymbolObjectId}
          onApplied={() => onAssetApplied?.()}
          onError={onError}
        />
      )}
    </div>
  );
}
