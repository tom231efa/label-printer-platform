import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import type { AlignmentKind, UnifiedEditorStoreApi, ZOrderAction } from "../../../store/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonIcon, type RibbonIconName } from "./RibbonIcons.tsx";

const OBJECT_ALIGN_ITEMS: readonly {
  readonly kind: AlignmentKind;
  readonly icon: RibbonIconName;
  readonly labelKey: string;
}[] = [
  { kind: "left", icon: "alignObjLeft", labelKey: "ribbon.align.left" },
  { kind: "center_x", icon: "alignObjCenterX", labelKey: "ribbon.align.centerX" },
  { kind: "right", icon: "alignObjRight", labelKey: "ribbon.align.right" },
  { kind: "top", icon: "alignObjTop", labelKey: "ribbon.align.top" },
  { kind: "center_y", icon: "alignObjCenterY", labelKey: "ribbon.align.centerY" },
  { kind: "bottom", icon: "alignObjBottom", labelKey: "ribbon.align.bottom" },
];

const ORDER_ITEMS: readonly {
  readonly action: ZOrderAction;
  readonly icon: RibbonIconName;
  readonly labelKey: string;
}[] = [
  { action: "front", icon: "front", labelKey: "ribbon.order.front" },
  { action: "forward", icon: "forward", labelKey: "ribbon.order.forward" },
  { action: "backward", icon: "backward", labelKey: "ribbon.order.backward" },
  { action: "back", icon: "back", labelKey: "ribbon.order.back" },
];

export interface HomeArrangeGroupProps {
  readonly store: UnifiedEditorStoreApi;
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly hasSelection: boolean;
  readonly hasAnyObjects: boolean;
  readonly canDistribute: boolean;
  readonly canEqualize: boolean;
  readonly canFlip: boolean;
  readonly allLocked: boolean;
  readonly onError: (message: string) => void;
}

export function HomeArrangeGroup({
  store,
  selectedIds,
  selectedGroupIds,
  hasSelection,
  hasAnyObjects,
  canDistribute,
  canEqualize,
  canFlip,
  allLocked,
  onError,
}: HomeArrangeGroupProps) {
  const finishMenuAction = (close: () => void) => {
    close();
    returnRibbonFocusToCanvas();
  };

  const handleOrder = (action: ZOrderAction) => {
    const state = store.getState();
    const res =
      selectedGroupIds.length === 1 && selectedGroupIds[0]
        ? state.moveGroupZOrder(selectedGroupIds[0], action)
        : state.reorderObjects(selectedIds, action);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleRotate = (deltaDeg: number) => {
    const res = store.getState().rotateObjects(selectedIds, deltaDeg);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleFlip = (axis: "x" | "y") => {
    const res = store.getState().flipObjects(selectedIds, axis);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleToggleLock = () => {
    const state = store.getState();
    const res =
      selectedGroupIds.length === 1 && selectedGroupIds[0]
        ? state.setGroupLocked(selectedGroupIds[0], !allLocked)
        : state.setObjectsLocked(selectedIds, !allLocked);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  return (
    <div className={styles.group}>
      <PopoverMenu
        trigger={({ toggle, open }) => (
          <RibbonButton
            icon="arrange"
            label={t("uRibbon.home.align")}
            showLabel
            disabled={!hasSelection}
            active={open}
            trailingChevron
            onClick={toggle}
            data-testid="ribbon-home-align"
          />
        )}
      >
        {(close) => (
          <>
            {OBJECT_ALIGN_ITEMS.map((item) => (
              <button
                key={item.kind}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-home-align-${item.kind}`}
                onClick={() => {
                  const res = store.getState().alignObjects(selectedIds, item.kind);
                  if (!res.ok) onError(translateUnifiedStoreError(res.code));
                  finishMenuAction(close);
                }}
              >
                <RibbonIcon name={item.icon} size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))}
            <hr className={popoverMenuStyles.divider} />
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canDistribute}
              data-testid="ribbon-home-distribute-h"
              onClick={() => {
                const res = store.getState().distributeObjects(selectedIds, "horizontal");
                if (!res.ok) onError(translateUnifiedStoreError(res.code));
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="distributeH" size={15} />
              <span>{t("ribbon.distribute.horizontal")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canDistribute}
              data-testid="ribbon-home-distribute-v"
              onClick={() => {
                const res = store.getState().distributeObjects(selectedIds, "vertical");
                if (!res.ok) onError(translateUnifiedStoreError(res.code));
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="distributeV" size={15} />
              <span>{t("ribbon.distribute.vertical")}</span>
            </button>
            <hr className={popoverMenuStyles.divider} />
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canEqualize}
              data-testid="ribbon-home-equal-width"
              onClick={() => {
                const res = store.getState().equalizeObjectSizes(selectedIds, "width");
                if (!res.ok) onError(translateUnifiedStoreError(res.code));
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="equalWidth" size={15} />
              <span>{t("uRibbon.home.equalWidth")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canEqualize}
              data-testid="ribbon-home-equal-height"
              onClick={() => {
                const res = store.getState().equalizeObjectSizes(selectedIds, "height");
                if (!res.ok) onError(translateUnifiedStoreError(res.code));
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="equalHeight" size={15} />
              <span>{t("uRibbon.home.equalHeight")}</span>
            </button>
          </>
        )}
      </PopoverMenu>

      <PopoverMenu
        trigger={({ toggle, open }) => (
          <RibbonButton
            icon="layers"
            label={t("uRibbon.home.order")}
            showLabel
            disabled={!hasSelection}
            active={open}
            trailingChevron
            onClick={toggle}
            data-testid="ribbon-home-order"
          />
        )}
      >
        {(close) =>
          ORDER_ITEMS.map((item) => (
            <button
              key={item.action}
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid={`ribbon-home-order-${item.action}`}
              onClick={() => {
                handleOrder(item.action);
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name={item.icon} size={15} />
              <span>{t(item.labelKey)}</span>
            </button>
          ))
        }
      </PopoverMenu>

      <PopoverMenu
        trigger={({ toggle, open }) => (
          <RibbonButton
            icon="rotateRight"
            label={t("uRibbon.home.transform")}
            tooltip={t("uRibbon.home.transformTip")}
            disabled={!hasSelection}
            active={open}
            trailingChevron
            onClick={toggle}
            data-testid="ribbon-home-transform"
          />
        )}
      >
        {(close) => (
          <>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="ribbon-home-rotate-left"
              onClick={() => {
                handleRotate(-90);
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="rotateLeft" size={15} />
              <span>{t("inspector.common.rotateLeft")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="ribbon-home-rotate-right"
              onClick={() => {
                handleRotate(90);
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="rotateRight" size={15} />
              <span>{t("inspector.common.rotateRight")}</span>
            </button>
            <hr className={popoverMenuStyles.divider} />
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canFlip}
              data-testid="ribbon-home-flip-x"
              onClick={() => {
                handleFlip("x");
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="flipH" size={15} />
              <span>{t("inspector.common.flipX")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={!canFlip}
              data-testid="ribbon-home-flip-y"
              onClick={() => {
                handleFlip("y");
                finishMenuAction(close);
              }}
            >
              <RibbonIcon name="flipV" size={15} />
              <span>{t("inspector.common.flipY")}</span>
            </button>
          </>
        )}
      </PopoverMenu>

      <RibbonButton
        icon={allLocked ? "unlock" : "lock"}
        label={allLocked ? t("sidebar.layers.unlock") : t("sidebar.layers.lock")}
        disabled={!hasSelection}
        active={allLocked}
        onClick={handleToggleLock}
        data-testid="ribbon-home-lock"
      />

      <RibbonButton
        icon="selectAll"
        label={t("ribbon.selectAll")}
        disabled={!hasAnyObjects}
        onClick={() => store.getState().selectAll()}
        data-testid="ribbon-home-select-all"
      />
    </div>
  );
}
