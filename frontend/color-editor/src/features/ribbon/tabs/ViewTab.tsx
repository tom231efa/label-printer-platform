import { useState } from "react";
import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import { selectUnifiedZoom, useUnifiedEditorStore } from "../../../store/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedRibbonTabContext } from "./types.ts";

const ZOOM_FACTOR = 1.2;
const GRID_STEP_PRESETS_MM = [0.5, 1, 2, 5, 10] as const;
const MIN_GRID_STEP_MM = 0.2;
const MAX_GRID_STEP_MM = 20;

function clampGridStepMm(raw: number): number | null {
  if (!Number.isFinite(raw)) return null;
  const clamped = Math.max(MIN_GRID_STEP_MM, Math.min(MAX_GRID_STEP_MM, raw));
  return Number(clamped.toFixed(2));
}

function GridStepPopoverContent({
  gridStepMm,
  onSelectStep,
  onClose,
}: {
  readonly gridStepMm: number;
  readonly onSelectStep: (stepMm: number) => void;
  readonly onClose: () => void;
}) {
  const [draft, setDraft] = useState(() => String(gridStepMm));

  const commitDraft = (closeAfter: boolean) => {
    const parsed = clampGridStepMm(Number(draft));
    if (parsed !== null) {
      onSelectStep(parsed);
      setDraft(String(parsed));
    } else {
      setDraft(String(gridStepMm));
    }
    if (closeAfter) {
      onClose();
      returnRibbonFocusToCanvas();
    }
  };

  return (
    <>
      {GRID_STEP_PRESETS_MM.map((step) => (
        <button
          key={step}
          type="button"
          role="menuitem"
          className={popoverMenuStyles.menuItem}
          data-testid={`ribbon-view-grid-step-${step}`}
          onClick={() => {
            onSelectStep(step);
            onClose();
            returnRibbonFocusToCanvas();
          }}
        >
          <span className={styles.menuCheckSlot}>
            {Math.abs(gridStepMm - step) < 0.01 && <RibbonIcon name="check" size={13} />}
          </span>
          <span>{step} mm</span>
        </button>
      ))}
      <hr className={popoverMenuStyles.divider} />
      <label className={styles.menuInlineField}>
        <span>{t("uRibbon.view.gridStepCustom")}</span>
        <input
          type="number"
          className={styles.menuNumberInput}
          min={MIN_GRID_STEP_MM}
          max={MAX_GRID_STEP_MM}
          step={0.2}
          value={draft}
          aria-label={t("uRibbon.view.gridStep")}
          data-testid="ribbon-view-grid-step-input"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => commitDraft(false)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commitDraft(true);
            }
          }}
        />
        <span>mm</span>
      </label>
    </>
  );
}

export function ViewTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, actions, onOpenShortcutsModal, onError } = ctx;
  const zoom = useUnifiedEditorStore(selectUnifiedZoom, store);
  const showRulers = useUnifiedEditorStore((s) => s.showRulers, store);
  const showGrid = useUnifiedEditorStore((s) => s.showGrid, store);
  const gridStepMm = useUnifiedEditorStore((s) => s.gridStepMm, store);
  const snapEnabled = useUnifiedEditorStore((s) => s.snapEnabled, store);
  const showGuides = useUnifiedEditorStore((s) => s.showGuides, store);
  const showGuideRegions = useUnifiedEditorStore((s) => s.showGuideRegions, store);
  const tapePreviewEnabled = useUnifiedEditorStore((s) => s.tapePreviewEnabled, store);
  const guidesLocked = useUnifiedEditorStore((s) => s.document.guides_locked, store);
  const guideCount = useUnifiedEditorStore((s) => s.document.guides.length, store);

  const toggleDisplay = (
    patch: Parameters<ReturnType<typeof store.getState>["setCanvasDisplayOptions"]>[0],
  ) => {
    store.getState().setCanvasDisplayOptions(patch);
  };

  return (
    <>
      <div className={styles.group}>
        <RibbonButton
          icon="zoomOut"
          label={t("uRibbon.view.zoomOut")}
          onClick={() => store.getState().setZoom(zoom / ZOOM_FACTOR)}
          data-testid="ribbon-view-zoom-out"
        />
        <button
          type="button"
          className={styles.zoomPercentBtn}
          title={t("uRibbon.view.zoomReset")}
          aria-label={t("uRibbon.view.zoomReset")}
          onClick={() => store.getState().setZoom(1)}
          data-testid="ribbon-view-zoom-reset"
        >
          {Math.round(zoom * 100)}%
        </button>
        <RibbonButton
          icon="zoomIn"
          label={t("uRibbon.view.zoomIn")}
          onClick={() => store.getState().setZoom(zoom * ZOOM_FACTOR)}
          data-testid="ribbon-view-zoom-in"
        />
        <RibbonButton
          icon="fit"
          label={t("uRibbon.view.zoomFit")}
          showLabel
          onClick={() => {
            if (actions.onFitCanvas) actions.onFitCanvas();
            else store.getState().resetViewport();
          }}
          data-testid="ribbon-view-zoom-fit"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="ruler"
          label={t("uRibbon.view.rulers")}
          showLabel
          active={showRulers}
          onClick={() => toggleDisplay({ showRulers: !showRulers })}
          data-testid="ribbon-view-rulers"
        />
        <RibbonButton
          icon="grid"
          label={t("uRibbon.view.grid")}
          showLabel
          active={showGrid}
          onClick={() => toggleDisplay({ showGrid: !showGrid })}
          data-testid="ribbon-view-grid"
        />
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="gridSpacing"
              label={t("uRibbon.view.gridStep")}
              showLabel
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-view-grid-step"
            />
          )}
        >
          {(close) => (
            <GridStepPopoverContent
              gridStepMm={gridStepMm}
              onSelectStep={(step) => toggleDisplay({ gridStepMm: step })}
              onClose={close}
            />
          )}
        </PopoverMenu>
        <RibbonButton
          icon="snap"
          label={t("uRibbon.view.snap")}
          showLabel
          active={snapEnabled}
          onClick={() => toggleDisplay({ snapEnabled: !snapEnabled })}
          data-testid="ribbon-view-snap"
        />
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="guides"
              label={t("uRibbon.view.guides")}
              showLabel
              active={open || showGuides}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-view-guides"
            />
          )}
        >
          {(close) => (
            <>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="ribbon-view-guides-toggle"
                onClick={() => {
                  toggleDisplay({ showGuides: !showGuides });
                  close();
                }}
              >
                <span className={styles.menuCheckSlot}>
                  {showGuides && <RibbonIcon name="check" size={13} />}
                </span>
                <span>{t("uRibbon.view.guides")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="ribbon-view-guides-lock"
                onClick={() => {
                  const res = store.getState().setGuidesLocked(!guidesLocked);
                  if (!res.ok) onError(translateUnifiedStoreError(res.code));
                  close();
                }}
              >
                <span className={styles.menuCheckSlot}>
                  {guidesLocked && <RibbonIcon name="check" size={13} />}
                </span>
                <span>{t("uRibbon.view.guidesLock")}</span>
              </button>
              <hr className={popoverMenuStyles.divider} />
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                disabled={guideCount === 0}
                data-testid="ribbon-view-guides-clear"
                onClick={() => {
                  const res = store.getState().clearGuides();
                  if (!res.ok) onError(translateUnifiedStoreError(res.code));
                  close();
                }}
              >
                <RibbonIcon name="trash" size={14} />
                <span>{t("uRibbon.view.guidesClear")}</span>
              </button>
            </>
          )}
        </PopoverMenu>
        <RibbonButton
          icon="guideRegions"
          label={t("uRibbon.view.guideRegions")}
          showLabel
          active={showGuideRegions}
          onClick={() => toggleDisplay({ showGuideRegions: !showGuideRegions })}
          data-testid="ribbon-view-guide-regions"
        />
        <RibbonButton
          icon="tapePreview"
          label={t("uRibbon.view.tapePreview")}
          tooltip={t("uRibbon.design.tapePreviewTip")}
          showLabel
          active={tapePreviewEnabled}
          onClick={() => toggleDisplay({ tapePreviewEnabled: !tapePreviewEnabled })}
          data-testid="ribbon-view-tape-preview"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="resetLayout"
          label={t("uRibbon.view.resetLayout")}
          showLabel
          onClick={() => actions.onResetLayout?.()}
          data-testid="ribbon-view-reset-layout"
        />
        <RibbonButton
          icon="fonts"
          label={t("uRibbon.view.fonts")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenFontManager?.()}
          data-testid="ribbon-view-fonts"
        />
        <RibbonButton
          icon="settings"
          label={t("uRibbon.view.userDefaults")}
          tooltip={t("uRibbon.view.userDefaultsTip")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenUserDefaults?.()}
          data-testid="ribbon-view-user-defaults"
        />
        <RibbonButton
          icon="keyboard"
          label={t("uRibbon.view.shortcuts")}
          showLabel
          returnFocusToCanvas={false}
          onClick={() => {
            if (actions.onOpenShortcutsHelp) actions.onOpenShortcutsHelp();
            else onOpenShortcutsModal();
          }}
          data-testid="ribbon-view-shortcuts"
        />
      </div>
    </>
  );
}
