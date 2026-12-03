import { type KeyboardEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { selectUnifiedCanvas, useUnifiedEditorStore } from "../../store/index.ts";
import { IconButton, NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import { LabelStyleArtPreview } from "./LabelStyleArtPreview.tsx";
import { LayoutParamsForm } from "./LayoutParamsForm.tsx";
import styles from "./LayoutWizardDialog.module.css";
import {
  filterStylesByGalleryTab,
  filterStylesForDevice,
  groupStylesByCategory,
  hasHiddenVendorStylesForDevice,
  mergeLayoutStyleCatalog,
  preferredSpecialtyStyleIds,
  prioritizeStylesForLoadedMedia,
  refineLayoutMediaContext,
  resolveInitialCategoryTarget,
  styleDisplayName,
  styleMediaCompatibility,
  styleTooltip,
  styleVendorBadge,
} from "./layout-catalog.ts";
import {
  applyUnifiedLayoutToStore,
  createDefaultLayoutParams,
  syncParamsForSelectedStyle,
} from "./layout-engine.ts";
import type {
  LayoutGalleryTab,
  LayoutStyleSpec,
  LayoutWizardDialogProps,
  LayoutWizardParams,
} from "./layout-types.ts";
import { syncSpecialShapeParamsFromMedia } from "./special-shape-geometry.ts";
import { useLayoutDialogFocus } from "./useLayoutDialogFocus.ts";

const GALLERY_TABS: readonly { readonly id: LayoutGalleryTab; readonly labelKey: string }[] = [
  { id: "all", labelKey: "uLayout.cat.all" },
  { id: "common", labelKey: "uLayout.cat.common" },
  { id: "cable", labelKey: "uLayout.cat.cable" },
  { id: "electrical", labelKey: "uLayout.cat.electrical" },
  { id: "special", labelKey: "uLayout.cat.special" },
];

export function LayoutWizardDialog({
  open,
  store,
  initialCategory = "all",
  styles: propStyles,
  barcodeTypes,
  adapter = "",
  marginContext = null,
  mediaContext = null,
  unit,
  activeDataset = null,
  returnFocusTo = null,
  onClose,
  onApplied,
  onNotify,
  onError,
}: LayoutWizardDialogProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const catalog = useMemo<readonly LayoutStyleSpec[]>(
    () => mergeLayoutStyleCatalog(propStyles),
    [propStyles],
  );
  const resolvedMedia = useMemo(
    () => refineLayoutMediaContext(mediaContext, marginContext),
    [marginContext, mediaContext],
  );
  const effectiveAdapter = adapter || resolvedMedia?.adapter || "";

  const [showAllVendors, setShowAllVendors] = useState(false);
  const [activeTab, setActiveTab] = useState<LayoutGalleryTab>("all");
  const [selectedId, setSelectedId] = useState<string>("general");
  const [params, setParams] = useState<LayoutWizardParams>(() => createDefaultLayoutParams());
  const [errorMessage, setErrorMessage] = useState("");
  const galleryRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const lastInitialCategoryRef = useRef(initialCategory);

  const hasHidden = useMemo(
    () =>
      hasHiddenVendorStylesForDevice(catalog, {
        adapter: effectiveAdapter,
        marginContext,
        mediaContext: resolvedMedia,
      }),
    [catalog, effectiveAdapter, marginContext, resolvedMedia],
  );

  const adapterVisible = useMemo(
    () =>
      filterStylesForDevice(catalog, {
        adapter: effectiveAdapter,
        marginContext,
        mediaContext: resolvedMedia,
        showAllVendors,
      }),
    [catalog, effectiveAdapter, marginContext, resolvedMedia, showAllVendors],
  );

  const visibleGalleryTabs = useMemo(
    () =>
      GALLERY_TABS.filter(
        (tab) => tab.id === "all" || filterStylesByGalleryTab(adapterVisible, tab.id).length > 0,
      ),
    [adapterVisible],
  );

  const visibleStyles = useMemo(
    () =>
      prioritizeStylesForLoadedMedia(
        filterStylesByGalleryTab(adapterVisible, activeTab),
        resolvedMedia,
      ),
    [adapterVisible, activeTab, resolvedMedia],
  );

  const compatMap = useMemo(() => {
    const map = new Map<string, ReturnType<typeof styleMediaCompatibility>>();
    for (const style of visibleStyles) {
      map.set(style.id, styleMediaCompatibility(style, resolvedMedia));
    }
    return map;
  }, [visibleStyles, resolvedMedia]);

  const groupedStyles = useMemo(() => groupStylesByCategory(visibleStyles), [visibleStyles]);

  useEffect(() => {
    if (!open) {
      wasOpenRef.current = false;
      return;
    }
    const opening = !wasOpenRef.current || lastInitialCategoryRef.current !== initialCategory;
    if (!opening) return;
    wasOpenRef.current = true;
    lastInitialCategoryRef.current = initialCategory;

    setErrorMessage("");
    const target = resolveInitialCategoryTarget(initialCategory);
    const devicePool = filterStylesForDevice(catalog, {
      adapter: effectiveAdapter,
      marginContext,
      mediaContext: resolvedMedia,
      showAllVendors,
    });
    const tabHasStyles =
      target.tab === "all" || filterStylesByGalleryTab(devicePool, target.tab).length > 0;
    const effectiveTab: LayoutGalleryTab = tabHasStyles ? target.tab : "all";
    setActiveTab(effectiveTab);

    const existingMixRows =
      canvas.type_id === "mix_length" && activeDataset?.data.rows.length
        ? activeDataset.data.rows
            .map((r) => String(r[0] ?? "").trim())
            .filter(Boolean)
            .join("\n")
        : undefined;
    const baseParams = createDefaultLayoutParams(existingMixRows);

    const candidatePool = prioritizeStylesForLoadedMedia(
      filterStylesByGalleryTab(devicePool, effectiveTab),
      resolvedMedia,
    );
    const specialtyIds = preferredSpecialtyStyleIds(resolvedMedia);
    const pickStyle = (() => {
      if (target.preferredStyleIds.length > 0) {
        const directCompatible =
          candidatePool.find(
            (s) =>
              target.preferredStyleIds.includes(s.id) &&
              specialtyIds.includes(s.id) &&
              styleMediaCompatibility(s, resolvedMedia).compatible,
          ) ??
          candidatePool.find(
            (s) =>
              target.preferredStyleIds.includes(s.id) &&
              styleMediaCompatibility(s, resolvedMedia).compatible,
          );
        if (directCompatible) return directCompatible;
        // Keep the requested layout selected (showing why it needs a media swap) instead of jumping to another layout.
        const directExact = candidatePool.find((s) => target.preferredStyleIds.includes(s.id));
        if (directExact) return directExact;
      }
      if (specialtyIds.length > 0) {
        if (canvas.type_id && specialtyIds.includes(canvas.type_id)) {
          const keepCurrent = candidatePool.find(
            (s) => s.id === canvas.type_id && styleMediaCompatibility(s, resolvedMedia).compatible,
          );
          if (keepCurrent) return keepCurrent;
        }
        const firstSpecialty = candidatePool.find(
          (s) =>
            specialtyIds.includes(s.id) && styleMediaCompatibility(s, resolvedMedia).compatible,
        );
        if (firstSpecialty) return firstSpecialty;
      }
      const preferred = canvas.type_id ? canvas.type_id : "general";
      return (
        candidatePool.find(
          (s) => s.id === preferred && styleMediaCompatibility(s, resolvedMedia).compatible,
        ) ??
        candidatePool.find((s) => styleMediaCompatibility(s, resolvedMedia).compatible) ??
        candidatePool[0] ??
        devicePool[0] ??
        catalog[0]
      );
    })();

    const nextId = pickStyle?.id ?? "general";
    setSelectedId(nextId);
    setParams(
      syncSpecialShapeParamsFromMedia(
        syncParamsForSelectedStyle(baseParams, nextId),
        nextId,
        resolvedMedia,
        marginContext,
      ),
    );
  }, [
    open,
    initialCategory,
    canvas.type_id,
    activeDataset,
    catalog,
    effectiveAdapter,
    marginContext,
    resolvedMedia,
    showAllVendors,
  ]);

  useEffect(() => {
    if (!open) return;
    if (visibleGalleryTabs.every((tab) => tab.id !== activeTab)) {
      setActiveTab("all");
      return;
    }
    if (visibleStyles.length === 0) return;
    const stillVisible = visibleStyles.some((s) => s.id === selectedId);
    if (!stillVisible) {
      const next =
        visibleStyles.find((s) => compatMap.get(s.id)?.compatible !== false) ?? visibleStyles[0];
      if (next) {
        setSelectedId(next.id);
        setParams((prev) =>
          syncSpecialShapeParamsFromMedia(
            syncParamsForSelectedStyle(prev, next.id),
            next.id,
            resolvedMedia,
            marginContext,
          ),
        );
      }
    }
  }, [
    open,
    visibleGalleryTabs,
    activeTab,
    visibleStyles,
    selectedId,
    compatMap,
    resolvedMedia,
    marginContext,
  ]);

  useLayoutDialogFocus({
    open,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  if (!open) return null;

  const selectedStyle =
    visibleStyles.find((s) => s.id === selectedId) ??
    catalog.find((s) => s.id === selectedId) ??
    null;
  const selectedCompat = selectedStyle
    ? styleMediaCompatibility(selectedStyle, resolvedMedia)
    : { compatible: true, reason: "" };

  const handleSelectStyle = (style: LayoutStyleSpec) => {
    const compat = compatMap.get(style.id);
    if (compat && !compat.compatible) return;
    setErrorMessage("");
    setSelectedId(style.id);
    setParams((prev) =>
      syncSpecialShapeParamsFromMedia(
        syncParamsForSelectedStyle(prev, style.id),
        style.id,
        resolvedMedia,
        marginContext,
      ),
    );
  };

  const handleCardKeyDown = (event: KeyboardEvent<HTMLButtonElement>, style: LayoutStyleSpec) => {
    if (
      event.key !== "ArrowLeft" &&
      event.key !== "ArrowRight" &&
      event.key !== "ArrowUp" &&
      event.key !== "ArrowDown" &&
      event.key !== "Home" &&
      event.key !== "End"
    ) {
      return;
    }
    const container = galleryRef.current;
    if (!container) return;
    const cards = Array.from(container.querySelectorAll<HTMLButtonElement>("[data-style-id]"));
    const idx = cards.indexOf(event.currentTarget);
    if (idx < 0 || cards.length === 0) return;
    event.preventDefault();
    let targetCard: HTMLButtonElement | undefined;
    if (event.key === "Home") targetCard = cards[0];
    else if (event.key === "End") targetCard = cards[cards.length - 1];
    else if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      targetCard = cards[(idx + 1) % cards.length];
    } else {
      targetCard = cards[(idx - 1 + cards.length) % cards.length];
    }
    targetCard?.focus();
    const targetId = targetCard?.dataset.styleId;
    if (targetId && targetId !== style.id) {
      const nextStyle = visibleStyles.find((s) => s.id === targetId);
      if (nextStyle && compatMap.get(nextStyle.id)?.compatible !== false) {
        handleSelectStyle(nextStyle);
      }
    }
  };

  const handleApply = () => {
    if (!selectedStyle) {
      const msg = t("uLayout.err.notLoaded");
      setErrorMessage(msg);
      onError?.(msg);
      return;
    }
    if (!selectedCompat.compatible) {
      setErrorMessage(selectedCompat.reason);
      onError?.(selectedCompat.reason);
      return;
    }
    try {
      const result = applyUnifiedLayoutToStore(store, selectedStyle, {
        ...params,
        barcodeTypes,
        context: marginContext,
      });
      setErrorMessage("");
      onNotify?.(result.toastMessage);
      onApplied?.(result);
      onClose();
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("uLayout.err.invalid");
      setErrorMessage(msg);
      onError?.(msg);
    }
  };

  return (
    <div className={styles.backdrop} data-testid="layout-wizard-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uLayout.close")}
        data-testid="layout-wizard-dismiss"
        onClick={onClose}
      />

      <div
        ref={dialogRef}
        tabIndex={-1}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid="layout-wizard-dialog"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {t("uLayout.title")}
            </h2>
            <span className={styles.headerHint}>{t("uLayout.note.guidePreserved")}</span>
          </div>
          <IconButton
            icon="close"
            label={t("uLayout.close")}
            size="compact"
            onClick={onClose}
            data-testid="layout-wizard-close"
          />
        </div>

        <div className={styles.toolbar}>
          <div
            className={styles.tabBar}
            role="tablist"
            aria-label={t("uLayout.categoryAria")}
            data-testid="layout-wizard-tabs"
          >
            {visibleGalleryTabs.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={activeTab === tab.id}
                className={styles.tabBtn}
                data-testid={`layout-tab-${tab.id}`}
                onClick={() => setActiveTab(tab.id)}
              >
                {t(tab.labelKey)}
              </button>
            ))}
          </div>

          {hasHidden && (
            <div className={styles.vendorToggle}>
              <ToggleSwitch
                label={t("uLayout.showAllVendors")}
                checked={showAllVendors}
                testId="layout-show-all-vendors"
                onChange={setShowAllVendors}
              />
            </div>
          )}
        </div>

        <div className={styles.content}>
          <section
            ref={galleryRef}
            className={styles.galleryPane}
            aria-label={t("uLayout.galleryAria")}
            data-testid="layout-style-gallery"
          >
            {groupedStyles.map(([groupName, groupList]) => (
              <section key={groupName} className={styles.styleGroup}>
                <h3 className={styles.styleGroupTitle}>{groupName}</h3>
                <div className={styles.styleGrid}>
                  {groupList.map((style) => {
                    const displayName = styleDisplayName(style, effectiveAdapter);
                    const badge = styleVendorBadge(style, effectiveAdapter);
                    const compat = compatMap.get(style.id) ?? { compatible: true, reason: "" };
                    const pressed = compat.compatible && style.id === selectedId;
                    const tipText = compat.compatible ? styleTooltip(style) : compat.reason;
                    return (
                      <button
                        key={style.id}
                        type="button"
                        className={
                          compat.compatible
                            ? styles.styleCard
                            : `${styles.styleCard} ${styles.styleCardIncompatible}`
                        }
                        data-style-id={style.id}
                        data-testid={`layout-card-${style.id}`}
                        aria-pressed={pressed}
                        aria-disabled={!compat.compatible || undefined}
                        title={tipText}
                        onClick={() => handleSelectStyle(style)}
                        onKeyDown={(e) => handleCardKeyDown(e, style)}
                      >
                        {badge && <span className={styles.vendorBadge}>{badge}</span>}
                        {!compat.compatible && (
                          <span className={styles.incompatBadge}>
                            {t("uLayout.badge.incompatible")}
                          </span>
                        )}
                        <LabelStyleArtPreview
                          styleId={style.id}
                          title={displayName}
                          className={styles.artWrap}
                        />
                        <span className={styles.styleName}>{displayName}</span>
                        {!compat.compatible && compat.reason && (
                          <span
                            className={styles.incompatReason}
                            data-testid={`layout-card-reason-${style.id}`}
                          >
                            {compat.reason}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              </section>
            ))}
          </section>

          <div className={styles.paramsPane}>
            <LayoutParamsForm
              style={selectedStyle}
              params={params}
              marginContext={marginContext}
              unit={unit}
              onChange={setParams}
            />
          </div>
        </div>

        {errorMessage && (
          <NoticeBanner tone="error" message={errorMessage} testId="layout-wizard-error" />
        )}

        <div className={styles.footer}>
          <button
            type="button"
            className={styles.btn}
            data-testid="layout-wizard-cancel"
            onClick={onClose}
          >
            {t("uLayout.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={!selectedStyle || !selectedCompat.compatible}
            data-testid="layout-wizard-apply"
            onClick={handleApply}
          >
            {t("uLayout.apply")}
          </button>
        </div>
      </div>
    </div>
  );
}
