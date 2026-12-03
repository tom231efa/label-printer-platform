import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type { StorageLike } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import { detectPlatform, getAvailablePresetFonts } from "../../shared-mono/editor-fonts.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import {
  DEFAULT_UNIFIED_FONT_FAMILY,
  getUnifiedFontDisplayLabel,
  selectUnifiedDocument,
  selectUnifiedSelectedIds,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton } from "../../ui/index.ts";
import styles from "./InsertToolsModal.module.css";
import { type UserDefaultsFontOption, UserDefaultsPanels } from "./UserDefaultsPanels.tsx";
import {
  categoryForUnifiedObjectType,
  getUserDefaults,
  hasCustomUserDefaults,
  type RawUserDefaultOverrides,
  readRawUserDefaultOverrides,
  resetUserDefaults,
  type UserDateTimeDefaults,
  type UserDefaultCategory,
  type UserDefaultsBundle,
  type UserShapeDefaults,
  type UserTextDefaults,
  updateUserDefaultsFromUnifiedObject,
  writeRawUserDefaultOverrides,
} from "./user-defaults.ts";

export type { UserDefaultsFontOption };

export interface UserDefaultsModalProps {
  readonly open: boolean;
  readonly store?: UnifiedEditorStoreApi;
  readonly unit?: LengthUnit;
  readonly adapter?: string;
  readonly availableFonts?: readonly UserDefaultsFontOption[];
  readonly storage?: StorageLike | null;
  readonly onClose: () => void;
  readonly onNotify?: (message: string) => void;
}

const CATEGORIES: readonly { readonly id: UserDefaultCategory; readonly labelKey: string }[] = [
  { id: "text", labelKey: "uInsertTools.defaults.tab.text" },
  { id: "shape", labelKey: "uInsertTools.defaults.tab.shape" },
  { id: "datetime", labelKey: "uInsertTools.defaults.tab.datetime" },
];

function buildDisplayDraft(
  bundle: UserDefaultsBundle,
  overrides: RawUserDefaultOverrides,
): UserDefaultsBundle {
  return {
    text: {
      ...bundle.text,
      font_family: overrides.text.font_family ?? DEFAULT_UNIFIED_FONT_FAMILY,
    },
    shape: { ...bundle.shape },
    datetime: {
      ...bundle.datetime,
      font_family: overrides.datetime.font_family ?? DEFAULT_UNIFIED_FONT_FAMILY,
      dt_offset: { ...bundle.datetime.dt_offset },
    },
  };
}

export function UserDefaultsModal({
  open,
  store = unifiedEditorStore,
  unit = "mm",
  adapter = "",
  availableFonts = [],
  storage,
  onClose,
  onNotify,
}: UserDefaultsModalProps) {
  const titleId = useId();
  const uid = useId();
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);

  const selectedCompatibleObject = useMemo(() => {
    if (selectedIds.length !== 1) return null;
    const obj = doc.objects.find((o) => o.id === selectedIds[0]);
    if (!obj) return null;
    return categoryForUnifiedObjectType(obj.type) ? obj : null;
  }, [doc.objects, selectedIds]);

  const [activeTab, setActiveTab] = useState<UserDefaultCategory>(() =>
    selectedCompatibleObject
      ? (categoryForUnifiedObjectType(selectedCompatibleObject.type) ?? "text")
      : "text",
  );
  const [storedOverrides, setStoredOverrides] = useState<RawUserDefaultOverrides>(() =>
    readRawUserDefaultOverrides(storage),
  );
  const [draft, setDraft] = useState<UserDefaultsBundle>(() => {
    const raw = readRawUserDefaultOverrides(storage);
    return buildDisplayDraft(getUserDefaults(storage), raw);
  });
  const [pendingEdits, setPendingEdits] = useState<RawUserDefaultOverrides>({
    text: {},
    shape: {},
    datetime: {},
  });

  const hydrateFromStorage = useCallback(() => {
    const raw = readRawUserDefaultOverrides(storage);
    const merged = getUserDefaults(storage);
    setStoredOverrides(raw);
    setDraft(buildDisplayDraft(merged, raw));
    setPendingEdits({ text: {}, shape: {}, datetime: {} });
  }, [storage]);

  const didMountHydrateRef = useRef(true);
  useEffect(() => {
    if (!open) {
      didMountHydrateRef.current = false;
      return;
    }
    if (didMountHydrateRef.current) {
      didMountHydrateRef.current = false;
      return;
    }
    hydrateFromStorage();
    const selCat = selectedCompatibleObject
      ? categoryForUnifiedObjectType(selectedCompatibleObject.type)
      : null;
    if (selCat) setActiveTab(selCat);
  }, [open, hydrateFromStorage, selectedCompatibleObject]);

  useEffect(() => {
    if (!open) return;
    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      prevFocus?.focus();
    };
  }, [open]);

  const platform = useMemo(() => detectPlatform(), []);
  const fontOptions = useMemo<readonly UserDefaultsFontOption[]>(() => {
    const seen = new Set<string>();
    const list: UserDefaultsFontOption[] = [];
    const push = (family: string, label?: string) => {
      const clean = family.trim();
      if (!clean) return;
      const key = clean.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      list.push({ family: clean, label: label || getUnifiedFontDisplayLabel(clean) });
    };
    push(draft.text.font_family);
    push(draft.datetime.font_family);
    for (const opt of availableFonts) push(opt.family, opt.label);
    for (const preset of getAvailablePresetFonts({ platform })) push(preset.family, preset.label);
    return list;
  }, [availableFonts, draft.datetime.font_family, draft.text.font_family, platform]);

  if (!open) return null;

  const patchText = <K extends keyof UserTextDefaults>(key: K, value: UserTextDefaults[K]) => {
    setDraft((prev) => ({ ...prev, text: { ...prev.text, [key]: value } }));
    setPendingEdits((prev) => ({ ...prev, text: { ...prev.text, [key]: value } }));
  };

  const patchShape = <K extends keyof UserShapeDefaults>(key: K, value: UserShapeDefaults[K]) => {
    setDraft((prev) => ({ ...prev, shape: { ...prev.shape, [key]: value } }));
    setPendingEdits((prev) => ({ ...prev, shape: { ...prev.shape, [key]: value } }));
  };

  const patchDateTime = <K extends keyof UserDateTimeDefaults>(
    key: K,
    value: UserDateTimeDefaults[K],
  ) => {
    setDraft((prev) => ({ ...prev, datetime: { ...prev.datetime, [key]: value } }));
    setPendingEdits((prev) => ({ ...prev, datetime: { ...prev.datetime, [key]: value } }));
  };

  const isCategoryCustomized = (cat: UserDefaultCategory): boolean =>
    Object.keys(storedOverrides[cat]).length > 0 || Object.keys(pendingEdits[cat]).length > 0;

  const hasAnyCustom =
    isCategoryCustomized("text") ||
    isCategoryCustomized("shape") ||
    isCategoryCustomized("datetime") ||
    hasCustomUserDefaults(null, storage);

  const handleCaptureSelected = () => {
    if (!selectedCompatibleObject) return;
    const { category } = updateUserDefaultsFromUnifiedObject(selectedCompatibleObject, storage);
    hydrateFromStorage();
    setActiveTab(category);
    onNotify?.(t("uInsertTools.defaults.captured"));
  };

  const handleResetCategory = () => {
    resetUserDefaults(activeTab, storage);
    hydrateFromStorage();
    onNotify?.(t("uInsertTools.defaults.resetDone"));
  };

  const handleResetAll = () => {
    resetUserDefaults(null, storage);
    hydrateFromStorage();
    onNotify?.(t("uInsertTools.defaults.resetAllDone"));
  };

  const handleSave = () => {
    const nextDt = { ...storedOverrides.datetime, ...pendingEdits.datetime };
    if (typeof nextDt.dt_format === "string" && !nextDt.dt_format.trim()) {
      delete nextDt.dt_format;
    }
    const nextOverrides: RawUserDefaultOverrides = {
      text: { ...storedOverrides.text, ...pendingEdits.text },
      shape: { ...storedOverrides.shape, ...pendingEdits.shape },
      datetime: nextDt,
    };
    writeRawUserDefaultOverrides(nextOverrides, storage);
    onNotify?.(t("uInsertTools.defaults.saved"));
    onClose();
  };

  return (
    <div className={styles.backdrop} data-testid="user-defaults-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uInsertTools.close")}
        onClick={onClose}
      />

      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`${styles.dialog} ${styles.dialogWide}`}
        data-testid="user-defaults-modal"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {t("uInsertTools.defaults.title")}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("uInsertTools.close")}
            size="compact"
            onClick={onClose}
            data-testid="user-defaults-close"
          />
        </div>

        <div className={styles.tabHeader}>
          <div
            className={styles.tabBar}
            role="tablist"
            aria-label={t("uInsertTools.defaults.title")}
          >
            {CATEGORIES.map((cat) => {
              const customized = isCategoryCustomized(cat.id);
              return (
                <button
                  key={cat.id}
                  type="button"
                  role="tab"
                  aria-selected={activeTab === cat.id}
                  className={styles.tabBtn}
                  data-testid={`user-defaults-tab-${cat.id}`}
                  onClick={() => setActiveTab(cat.id)}
                >
                  <span>{t(cat.labelKey)}</span>
                  {customized && (
                    <span className={styles.badge}>{t("uInsertTools.defaults.customized")}</span>
                  )}
                </button>
              );
            })}
          </div>
        </div>

        <div className={styles.body}>
          {selectedCompatibleObject && (
            <div className={styles.captureBanner} data-testid="user-defaults-selected-banner">
              <span>
                {t("uInsertTools.defaults.selectedHint", {
                  name: selectedCompatibleObject.name || selectedCompatibleObject.type,
                })}
              </span>
              <button
                type="button"
                className={`${styles.btn} ${styles.smallBtn}`}
                data-testid="user-defaults-capture-selected-btn"
                onClick={handleCaptureSelected}
              >
                {t("uInsertTools.defaults.useSelected")}
              </button>
            </div>
          )}

          <div className={styles.sectionHeader}>
            <span className={styles.sectionTitle}>
              {t(`uInsertTools.defaults.tab.${activeTab}`)}
            </span>
            <button
              type="button"
              className={`${styles.btn} ${styles.smallBtn}`}
              disabled={!isCategoryCustomized(activeTab)}
              data-testid="user-defaults-reset-cat-btn"
              onClick={handleResetCategory}
            >
              {t("uInsertTools.defaults.resetCategory")}
            </button>
          </div>

          <UserDefaultsPanels
            uid={uid}
            activeTab={activeTab}
            draft={draft}
            unit={unit}
            adapter={adapter}
            fontOptions={fontOptions}
            onPatchText={patchText}
            onPatchShape={patchShape}
            onPatchDateTime={patchDateTime}
          />
        </div>

        <div className={styles.footer}>
          <div className={styles.footerLeft}>
            <button
              type="button"
              className={styles.btn}
              disabled={!hasAnyCustom}
              data-testid="user-defaults-reset-all-btn"
              onClick={handleResetAll}
            >
              {t("uInsertTools.defaults.resetAll")}
            </button>
          </div>
          <button
            type="button"
            className={styles.btn}
            data-testid="user-defaults-cancel-btn"
            onClick={onClose}
          >
            {t("uInsertTools.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            data-testid="user-defaults-save-btn"
            onClick={handleSave}
          >
            {t("uInsertTools.defaults.save")}
          </button>
        </div>
      </div>
    </div>
  );
}
