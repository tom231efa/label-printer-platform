import { useMemo, useState } from "react";
import {
  createSnippetFromSelection,
  createUnifiedSnippetStore,
  placeUnifiedSnippet,
  type UnifiedSnippet,
  UnifiedSnippetError,
} from "../../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import {
  BICOLOR_PALETTE,
  type UnifiedTextAlign,
  type UnifiedTextCommonFields,
} from "../../../model/index.ts";
import {
  selectUnifiedGroups,
  selectUnifiedObjects,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  type UnifiedObjectBatchUpdate,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { HomeArrangeGroup } from "./HomeArrangeGroup.tsx";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonFontMenu } from "./RibbonFontMenu.tsx";
import { RibbonIcon, type RibbonIconName } from "./RibbonIcons.tsx";
import type { UnifiedRibbonTabContext } from "./types.ts";

const FULL_COLOR_SWATCHES = [
  "#000000",
  "#4A4A4A",
  "#FFFFFF",
  "#D62828",
  "#E67E22",
  "#F1C40F",
  "#1E8449",
  "#138D75",
  "#0F6CBD",
  "#283593",
  "#6C3483",
  "#C2185B",
] as const;

const FONT_SIZE_PRESETS_MM = [2, 2.5, 3, 4, 5, 6, 8, 10, 12] as const;

const TEXT_ALIGN_ITEMS: readonly {
  readonly value: UnifiedTextAlign;
  readonly icon: RibbonIconName;
  readonly labelKey: string;
}[] = [
  { value: "left", icon: "alignLeft", labelKey: "ribbon.align.left" },
  { value: "center", icon: "alignCenter", labelKey: "ribbon.align.centerX" },
  { value: "right", icon: "alignRight", labelKey: "ribbon.align.right" },
  { value: "justify", icon: "alignJustify", labelKey: "uRibbon.home.alignJustify" },
];

export function HomeTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, colorMode, actions, availableFonts, onError, onNotify } = ctx;
  const objects = useUnifiedEditorStore(selectUnifiedObjects, store);
  const groups = useUnifiedEditorStore(selectUnifiedGroups, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedGroupIds = useUnifiedEditorStore(selectUnifiedSelectedGroupIds, store);
  const hasClipboard = useUnifiedEditorStore((s) => s.clipboard.objects.length > 0, store);

  const snippetStore = useMemo(() => createUnifiedSnippetStore(), []);
  const [snippets, setSnippets] = useState<readonly UnifiedSnippet[]>(() => snippetStore.list());

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const selectedObjects = useMemo(
    () => objects.filter((o) => selectedSet.has(o.id)),
    [objects, selectedSet],
  );
  const textTargets = useMemo(
    () => selectedObjects.filter((o) => o.type === "text" || o.type === "datetime"),
    [selectedObjects],
  );
  const linkableTargets = useMemo(
    () => selectedObjects.filter((o) => o.type === "text" || o.type === "barcode"),
    [selectedObjects],
  );

  const targetIds = selectedGroupIds.length > 0 ? selectedGroupIds : selectedIds;
  const hasSelection = targetIds.length > 0;
  const hasTextSelection = textTargets.length > 0;
  const canGroup = selectedIds.length >= 2;
  const canUngroup =
    selectedGroupIds.length > 0 || selectedObjects.some((o) => o.parent_id !== null);
  const canDistribute = selectedIds.length >= 3;
  const canEqualize = selectedIds.length >= 2;
  const canFlip = hasSelection && !selectedObjects.some((o) => o.type === "barcode");
  const allLocked =
    selectedGroupIds.length === 1 && selectedGroupIds[0]
      ? Boolean(groups.find((g) => g.id === selectedGroupIds[0])?.locked)
      : selectedObjects.length > 0 && selectedObjects.every((o) => o.locked);
  const canLink = linkableTargets.length >= 2;
  const canUnlink = linkableTargets.some((o) => Boolean(o.link_id));

  const primaryText = textTargets[0] as UnifiedTextCommonFields | undefined;
  const sharedFontFamily = useMemo(() => {
    if (textTargets.length === 0) return null;
    const first = (textTargets[0] as UnifiedTextCommonFields).font_family.trim();
    const firstLower = first.toLowerCase();
    for (let i = 1; i < textTargets.length; i++) {
      const current = (textTargets[i] as UnifiedTextCommonFields).font_family.trim();
      if (current.toLowerCase() !== firstLower) return null;
    }
    return first;
  }, [textTargets]);
  const isMixedFont = textTargets.length > 1 && sharedFontFamily === null;
  const showTextColor = colorMode !== "monochrome";
  const activeColor = primaryText?.color ?? "#000000";
  const palette: readonly string[] =
    colorMode === "bicolor_black_red" ? BICOLOR_PALETTE : FULL_COLOR_SWATCHES;

  const updateTextTargets = (patch: Partial<UnifiedTextCommonFields>) => {
    if (textTargets.length === 0) return;
    const updates: UnifiedObjectBatchUpdate[] = textTargets.map((o) => ({ id: o.id, patch }));
    const res = store.getState().updateObjects(updates);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const stepFontSize = (deltaMm: number) => {
    if (textTargets.length === 0) return;
    const updates: UnifiedObjectBatchUpdate[] = textTargets.map((o) => {
      const curr = o.type === "text" || o.type === "datetime" ? o.font_size_mm : 4;
      const next = Math.max(0.5, Math.min(200, Number((curr + deltaMm).toFixed(2))));
      return { id: o.id, patch: { font_size_mm: next } };
    });
    const res = store.getState().updateObjects(updates);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const reportSnippetError = (err: unknown) => {
    if (err instanceof UnifiedSnippetError) {
      if (err.code === "SNIPPET_OBJECT_LIMIT_EXCEEDED") {
        onError(translateUnifiedStoreError("OBJECTS_COUNT_EXCEEDED"));
        return;
      }
      if (err.code === "SNIPPET_SELECTION_EMPTY") {
        onError(translateUnifiedStoreError("EMPTY_SELECTION"));
        return;
      }
    }
    onError(t("uRibbon.home.snippetFailed"));
  };

  const handleSaveSnippet = () => {
    if (!hasSelection) return;
    try {
      const created = createSnippetFromSelection(store.getState().document, targetIds);
      snippetStore.add(created);
      setSnippets(snippetStore.list());
      onNotify?.(t("uRibbon.home.snippetSaved"));
    } catch (err: unknown) {
      reportSnippetError(err);
    }
  };

  const handleInsertSnippet = (snippet: UnifiedSnippet) => {
    const state = store.getState();
    try {
      const placed = placeUnifiedSnippet(state.document, snippet, { adaptColorMode: true });
      const res = store.getState().insertSnippet(placed);
      if (!res.ok) {
        onError(translateUnifiedStoreError(res.code));
      }
    } catch (err: unknown) {
      reportSnippetError(err);
    }
  };

  const finishMenuAction = (close: () => void) => {
    close();
    returnRibbonFocusToCanvas();
  };

  return (
    <>
      <div className={styles.group}>
        <RibbonButton
          icon="cut"
          label={t("uRibbon.home.cut")}
          disabled={!hasSelection}
          onClick={() => {
            const res = store.getState().cutObjects(targetIds);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-cut"
        />
        <RibbonButton
          icon="copy"
          label={t("uRibbon.home.copy")}
          disabled={!hasSelection}
          onClick={() => {
            const res = store.getState().copyObjects(targetIds);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-copy"
        />
        <RibbonButton
          icon="paste"
          label={t("uRibbon.home.paste")}
          disabled={!hasClipboard}
          onClick={() => {
            const res = store.getState().pasteObjects();
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-paste"
        />
        <RibbonButton
          icon="duplicate"
          label={t("uRibbon.home.duplicate")}
          disabled={!hasSelection}
          onClick={() => {
            const res = store.getState().duplicateObjects(targetIds);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-duplicate"
        />
        <RibbonButton
          icon="trash"
          label={t("uRibbon.home.delete")}
          variant="danger"
          disabled={!hasSelection}
          onClick={() => {
            const res = store.getState().removeObjects(targetIds);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-delete"
        />
      </div>

      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="fontFamily"
              label={t("uRibbon.home.fontFamily")}
              disabled={!hasTextSelection}
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-home-font"
              data-mixed={isMixedFont ? "true" : "false"}
            />
          )}
        >
          {(close) => (
            <RibbonFontMenu
              availableFonts={availableFonts}
              actions={actions}
              isMixedFont={isMixedFont}
              sharedFontFamily={sharedFontFamily}
              onChooseFont={(family) => {
                updateTextTargets({ font_family: family });
                finishMenuAction(close);
              }}
              onClose={close}
            />
          )}
        </PopoverMenu>

        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="fontSize"
              label={t("uRibbon.home.fontSize")}
              disabled={!hasTextSelection}
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-home-font-size"
            />
          )}
        >
          {(close) => (
            <>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="ribbon-home-font-inc"
                onClick={() => {
                  stepFontSize(0.5);
                  finishMenuAction(close);
                }}
              >
                <RibbonIcon name="zoomIn" size={14} />
                <span>{t("uRibbon.home.fontIncrease")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="ribbon-home-font-dec"
                onClick={() => {
                  stepFontSize(-0.5);
                  finishMenuAction(close);
                }}
              >
                <RibbonIcon name="zoomOut" size={14} />
                <span>{t("uRibbon.home.fontDecrease")}</span>
              </button>
              <hr className={popoverMenuStyles.divider} />
              {FONT_SIZE_PRESETS_MM.map((sizeMm) => (
                <button
                  key={sizeMm}
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid={`ribbon-home-size-${sizeMm}`}
                  onClick={() => {
                    updateTextTargets({ font_size_mm: sizeMm });
                    finishMenuAction(close);
                  }}
                >
                  <span className={styles.menuCheckSlot}>
                    {primaryText && Math.abs(primaryText.font_size_mm - sizeMm) < 0.05 && (
                      <RibbonIcon name="check" size={13} />
                    )}
                  </span>
                  <span>{sizeMm} mm</span>
                </button>
              ))}
            </>
          )}
        </PopoverMenu>

        <RibbonButton
          icon="bold"
          label={t("uRibbon.home.bold")}
          disabled={!hasTextSelection}
          active={Boolean(primaryText?.bold)}
          onClick={() => updateTextTargets({ bold: !primaryText?.bold })}
          data-testid="ribbon-home-bold"
        />
        <RibbonButton
          icon="italic"
          label={t("uRibbon.home.italic")}
          disabled={!hasTextSelection}
          active={Boolean(primaryText?.italic)}
          onClick={() => updateTextTargets({ italic: !primaryText?.italic })}
          data-testid="ribbon-home-italic"
        />
        <RibbonButton
          icon="underline"
          label={t("uRibbon.home.underline")}
          disabled={!hasTextSelection}
          active={Boolean(primaryText?.underline)}
          onClick={() => updateTextTargets({ underline: !primaryText?.underline })}
          data-testid="ribbon-home-underline"
        />
        <RibbonButton
          icon="strikethrough"
          label={t("uRibbon.home.strike")}
          disabled={!hasTextSelection}
          active={Boolean(primaryText?.strike)}
          onClick={() => updateTextTargets({ strike: !primaryText?.strike })}
          data-testid="ribbon-home-strike"
        />

        {showTextColor && (
          <PopoverMenu
            panelClassName={styles.swatchPopover}
            trigger={({ toggle, open }) => (
              <RibbonButton
                icon="textColor"
                label={t("uRibbon.home.textColor")}
                disabled={!hasTextSelection}
                active={open}
                swatchColor={activeColor}
                trailingChevron
                onClick={toggle}
                data-testid="ribbon-home-text-color"
              />
            )}
          >
            {(close) => (
              <div
                className={palette.length <= 3 ? styles.swatchGridCompact : styles.swatchGrid}
                data-testid="ribbon-home-color-palette"
              >
                {palette.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    className={styles.swatchCell}
                    style={{ backgroundColor: hex }}
                    aria-label={hex}
                    aria-pressed={activeColor.toUpperCase() === hex.toUpperCase()}
                    data-testid={`ribbon-home-swatch-${hex.slice(1)}`}
                    onClick={() => {
                      updateTextTargets({ color: hex });
                      finishMenuAction(close);
                    }}
                  />
                ))}
              </div>
            )}
          </PopoverMenu>
        )}

        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="alignLeft"
              label={t("uRibbon.home.textAlign")}
              disabled={!hasTextSelection}
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-home-text-align"
            />
          )}
        >
          {(close) =>
            TEXT_ALIGN_ITEMS.map((item) => (
              <button
                key={item.value}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-home-text-align-${item.value}`}
                onClick={() => {
                  updateTextTargets({ align: item.value });
                  finishMenuAction(close);
                }}
              >
                <RibbonIcon name={item.icon} size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>
        <RibbonButton
          icon="textVertical"
          label={t("uRibbon.home.vertical")}
          disabled={!hasTextSelection}
          active={Boolean(primaryText?.vertical)}
          onClick={() => updateTextTargets({ vertical: !primaryText?.vertical })}
          data-testid="ribbon-home-vertical"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="group"
          label={t("uRibbon.home.group")}
          disabled={!canGroup}
          onClick={() => {
            const res = store.getState().createGroup(selectedIds);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-group"
        />
        <RibbonButton
          icon="ungroup"
          label={t("uRibbon.home.ungroup")}
          disabled={!canUngroup}
          onClick={() => {
            const res = store.getState().ungroupSelection();
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-ungroup"
        />
      </div>

      <HomeArrangeGroup
        store={store}
        selectedIds={selectedIds}
        selectedGroupIds={selectedGroupIds}
        hasSelection={hasSelection}
        hasAnyObjects={objects.length > 0}
        canDistribute={canDistribute}
        canEqualize={canEqualize}
        canFlip={canFlip}
        allLocked={allLocked}
        onError={onError}
      />

      <div className={styles.group}>
        <RibbonButton
          icon="link"
          label={t("uRibbon.home.link")}
          disabled={!canLink}
          onClick={() => {
            const res = store.getState().linkObjects(linkableTargets.map((o) => o.id));
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-link"
        />
        <RibbonButton
          icon="unlink"
          label={t("uRibbon.home.unlink")}
          disabled={!canUnlink}
          onClick={() => {
            const res = store.getState().unlinkObjects(linkableTargets.map((o) => o.id));
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-home-unlink"
        />

        <PopoverMenu
          align="right"
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="snippet"
              label={t("uRibbon.home.snippets")}
              showLabel
              active={open}
              trailingChevron
              onClick={() => {
                setSnippets(snippetStore.list());
                toggle();
              }}
              data-testid="ribbon-home-snippets"
            />
          )}
        >
          {(close) => (
            <>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                disabled={!hasSelection}
                data-testid="ribbon-home-snippet-save"
                onClick={() => {
                  handleSaveSnippet();
                  finishMenuAction(close);
                }}
              >
                <RibbonIcon name="save" size={14} />
                <span>{t("uRibbon.home.snippetSave")}</span>
              </button>
              <hr className={popoverMenuStyles.divider} />
              {snippets.length === 0 ? (
                <div className={styles.menuEmptyNote}>{t("uRibbon.home.snippetEmpty")}</div>
              ) : (
                snippets.slice(0, 12).map((snip) => (
                  <button
                    key={snip.id}
                    type="button"
                    role="menuitem"
                    className={popoverMenuStyles.menuItem}
                    data-testid={`ribbon-home-snippet-item-${snip.id}`}
                    onClick={() => {
                      handleInsertSnippet(snip);
                      finishMenuAction(close);
                    }}
                  >
                    <RibbonIcon name="snippet" size={14} />
                    <span>{snip.name}</span>
                  </button>
                ))
              )}
            </>
          )}
        </PopoverMenu>
      </div>
    </>
  );
}
