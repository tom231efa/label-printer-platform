import { useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  getUnifiedBuiltinFontOptions,
  getUnifiedFontDisplayLabel,
  normalizeUnifiedFontFamilyInput,
} from "../../../store/index.ts";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";
import type { CoreFontActions, CoreFontOption } from "./core-inspector-types.ts";

const CUSTOM_FONT_SENTINEL = "__custom_font__";
const UPLOAD_FONT_SENTINEL = "__upload_font__";
const MANAGE_FONTS_SENTINEL = "__manage_fonts__";
const LOAD_LOCAL_SENTINEL = "__load_local_fonts__";

export interface InspectorFontSelectProps {
  readonly id?: string;
  readonly testId: string;
  readonly ariaLabel?: string;
  readonly currentFamily: string;
  readonly mixed?: boolean;
  readonly emitMixedAttr?: boolean;
  readonly disabled: boolean;
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly allowCustomNameInput?: boolean;
  readonly onSelectFamily: (family: string) => void;
  readonly onError?: (message: string) => void;
}

export function InspectorFontSelect({
  id,
  testId,
  ariaLabel,
  currentFamily,
  mixed = false,
  emitMixedAttr = false,
  disabled,
  customFonts = [],
  fontActions,
  allowCustomNameInput = false,
  onSelectFamily,
  onError,
}: InspectorFontSelectProps) {
  const [customFontOpen, setCustomFontOpen] = useState(false);
  const [customFontDraft, setCustomFontDraft] = useState("");

  const builtinFonts = useMemo(() => getUnifiedBuiltinFontOptions(), []);
  const localFonts = fontActions?.localFonts ?? [];
  const localStatus = fontActions?.localFontsStatus;

  const { platformGroup, localGroup, presetGroup, allOptions } = useMemo(() => {
    const seen = new Set<string>();
    const platform: CoreFontOption[] = [];
    const local: CoreFontOption[] = [];
    const presets: CoreFontOption[] = [];

    for (const f of customFonts) {
      const key = f.family.trim().toLowerCase();
      if (!key || seen.has(key)) continue;
      seen.add(key);
      platform.push(f);
    }
    for (const f of localFonts) {
      const key = f.family.trim().toLowerCase();
      if (!key || seen.has(key)) continue;
      seen.add(key);
      local.push(f);
    }
    for (const f of builtinFonts) {
      const key = f.family.trim().toLowerCase();
      if (!key || seen.has(key)) continue;
      seen.add(key);
      presets.push(f);
    }
    return {
      platformGroup: platform,
      localGroup: local,
      presetGroup: presets,
      allOptions: [...platform, ...local, ...presets],
    };
  }, [builtinFonts, customFonts, localFonts]);

  const matchedOption = !mixed
    ? allOptions.find((f) => f.family.toLowerCase() === currentFamily.trim().toLowerCase())
    : undefined;
  const hasCurrentFont = mixed || Boolean(matchedOption);
  const selectValue = customFontOpen
    ? CUSTOM_FONT_SENTINEL
    : mixed
      ? ""
      : (matchedOption?.family ?? currentFamily);

  const platformSet = useMemo(
    () => new Set(platformGroup.map((f) => f.family.toLowerCase())),
    [platformGroup],
  );
  const localSet = useMemo(
    () => new Set(localGroup.map((f) => f.family.toLowerCase())),
    [localGroup],
  );
  const activeLocalOnlyFamily =
    !mixed &&
    currentFamily.trim().length > 0 &&
    localSet.has(currentFamily.trim().toLowerCase()) &&
    !platformSet.has(currentFamily.trim().toLowerCase())
      ? (matchedOption?.family ?? currentFamily.trim())
      : null;

  const applyCustomFontName = () => {
    const clean = normalizeUnifiedFontFamilyInput(customFontDraft);
    if (!clean) {
      onError?.(t("uFonts.customNameInvalid"));
      return;
    }
    fontActions?.onSelectFont?.(clean);
    onSelectFamily(clean);
    setCustomFontOpen(false);
    setCustomFontDraft("");
  };

  const canUpload = Boolean(fontActions?.onUploadFont || fontActions?.onOpenFontManager);
  const canManage = Boolean(fontActions?.onOpenFontManager);
  const showLoadLocalOption =
    localGroup.length === 0 &&
    (localStatus === "idle" || localStatus === "loading") &&
    Boolean(fontActions?.onRequestLocalFonts);
  const localNote =
    localStatus === "denied"
      ? t("uFonts.local.deniedNote")
      : localStatus === "unsupported"
        ? t("uFonts.local.unsupportedNote")
        : null;

  return (
    <>
      <select
        id={id}
        className={styles.select}
        aria-label={ariaLabel}
        data-testid={testId}
        data-mixed={emitMixedAttr ? (mixed ? "true" : "false") : undefined}
        value={selectValue}
        disabled={disabled}
        onChange={(e) => {
          const val = e.target.value;
          if (!val) return;
          if (val === UPLOAD_FONT_SENTINEL) {
            (fontActions?.onUploadFont ?? fontActions?.onOpenFontManager)?.();
            return;
          }
          if (val === MANAGE_FONTS_SENTINEL) {
            fontActions?.onOpenFontManager?.();
            return;
          }
          if (val === LOAD_LOCAL_SENTINEL) {
            fontActions?.onRequestLocalFonts?.();
            return;
          }
          if (val === CUSTOM_FONT_SENTINEL) {
            setCustomFontDraft(currentFamily);
            setCustomFontOpen(true);
            return;
          }
          setCustomFontOpen(false);
          fontActions?.onSelectFont?.(val);
          onSelectFamily(val);
        }}
      >
        {mixed && <option value="">{t("inspector.multi.mixed")}</option>}
        {!hasCurrentFont && (
          <option value={currentFamily}>
            {getUnifiedFontDisplayLabel(currentFamily) || currentFamily}
          </option>
        )}

        {platformGroup.length > 0 && (
          <optgroup label={t("uFonts.group.platform")}>
            {platformGroup.map((f) => (
              <option key={`p:${f.family}`} value={f.family}>
                {f.label}
              </option>
            ))}
          </optgroup>
        )}

        {localGroup.length > 0 && (
          <optgroup label={t("uFonts.group.local")}>
            {localGroup.map((f) => (
              <option key={`l:${f.family}`} value={f.family}>
                {f.label}
              </option>
            ))}
          </optgroup>
        )}

        {showLoadLocalOption && (
          <optgroup label={t("uFonts.group.local")}>
            <option value={LOAD_LOCAL_SENTINEL}>
              {localStatus === "loading"
                ? t("uFonts.queryingSystem")
                : t("uFonts.action.loadLocal")}
            </option>
          </optgroup>
        )}

        <optgroup label={t("uFonts.group.system")}>
          {presetGroup.map((f) => (
            <option key={`s:${f.family}`} value={f.family}>
              {f.label}
            </option>
          ))}
        </optgroup>

        {allowCustomNameInput && (
          <option value={CUSTOM_FONT_SENTINEL}>{t("uFonts.customNameOption")}</option>
        )}
        {canUpload && <option value={UPLOAD_FONT_SENTINEL}>{t("uFonts.action.upload")}</option>}
        {canManage && <option value={MANAGE_FONTS_SENTINEL}>{t("uFonts.action.manage")}</option>}
      </select>

      {allowCustomNameInput && customFontOpen && !disabled && (
        <div className={styles.rowTight} style={{ marginTop: 6 }}>
          <input
            type="text"
            className={`${styles.input} ${styles.grow}`}
            maxLength={120}
            value={customFontDraft}
            placeholder={t("uFonts.customNamePlaceholder")}
            aria-label={t("uFonts.customNameLabel")}
            data-testid="unified-text-font-custom"
            onChange={(e) => setCustomFontDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                applyCustomFontName();
              } else if (e.key === "Escape") {
                setCustomFontOpen(false);
              }
            }}
          />
          <button
            type="button"
            className={styles.unitBtn}
            data-testid="unified-text-font-custom-apply"
            onClick={applyCustomFontName}
          >
            {t("uFonts.customNameApply")}
          </button>
        </div>
      )}

      {(canUpload || canManage || activeLocalOnlyFamily) && (
        <div className={styles.fontActionRow} data-testid="inspector-font-actions">
          {canUpload && (
            <button
              type="button"
              className={styles.fontActionBtn}
              disabled={disabled}
              data-testid="inspector-font-upload-btn"
              onClick={() => (fontActions?.onUploadFont ?? fontActions?.onOpenFontManager)?.()}
            >
              <CoreIcon name="uploadFont" size={13} />
              <span>{t("uFonts.action.upload")}</span>
            </button>
          )}
          {canManage && (
            <button
              type="button"
              className={styles.fontActionBtn}
              disabled={disabled}
              data-testid="inspector-font-manage-btn"
              onClick={() => fontActions?.onOpenFontManager?.()}
            >
              <CoreIcon name="fonts" size={13} />
              <span>{t("uFonts.action.manage")}</span>
            </button>
          )}
          {activeLocalOnlyFamily && fontActions?.onUploadLocalFontToPlatform && (
            <button
              type="button"
              className={styles.fontActionBtn}
              disabled={disabled}
              data-testid="inspector-font-upload-local-btn"
              onClick={() => fontActions.onUploadLocalFontToPlatform?.(activeLocalOnlyFamily)}
            >
              <CoreIcon name="uploadFont" size={13} />
              <span>{t("uFonts.action.uploadToPlatform")}</span>
            </button>
          )}
        </div>
      )}

      {localNote && (
        <div className={styles.fontMutedNote} data-testid="inspector-font-local-note">
          {localNote}
        </div>
      )}
    </>
  );
}
