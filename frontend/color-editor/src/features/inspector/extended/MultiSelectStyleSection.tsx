import { useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  getModeCapabilities,
  MONO_BLACK,
  MONO_WHITE,
  UNIFIED_TEXT_ALIGNS,
  UNIFIED_TEXT_VALIGNS,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedLineObject,
  type UnifiedObject,
  type UnifiedShapeObject,
  type UnifiedSymbolObject,
  type UnifiedTextAlign,
  type UnifiedTextValign,
} from "../../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import { Icon, IconButton, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import {
  type CoreFontActions,
  type CoreFontOption,
  CoreIcon,
  type CoreLengthUnit,
  coreInspectorStyles as cs,
  displayLength,
  formatDisplayLength,
  InspectorFontSelect,
  InspectorSection,
  lengthStep,
  mmToPt,
  parseDisplayLengthToMm,
  ptToMm,
  UnifiedColorPicker,
} from "../core/index.ts";
import { translateUnifiedStoreError } from "./extended-types.ts";
import {
  MixedNumericInput,
  MultiSelectFrameControls,
  MultiSelectLineControls,
  MultiSelectShapeControls,
  MultiSelectSymbolControls,
} from "./MultiSelectVectorStyleControls.tsx";
import {
  detectMultiStyleCategory,
  resolveSharedColor,
  resolveSharedNumber,
  resolveSharedValue,
  type TypographyObject,
} from "./multi-select-helpers.ts";

export interface MultiSelectStyleSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly objects: readonly UnifiedObject[];
  readonly unlockedObjects: readonly UnifiedObject[];
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly onError?: (message: string) => void;
}

/**
 * Batch shared-property editing section for multi-selection (UF-27).
 * Applies edits to all unlocked selected objects in a single store `updateObjects` call (1 undo step).
 */
export function MultiSelectStyleSection({
  store,
  objects,
  unlockedObjects,
  colorMode,
  unit,
  customFonts = [],
  fontActions,
  onError,
}: MultiSelectStyleSectionProps) {
  const [usePt, setUsePt] = useState(false);
  const caps = getModeCapabilities(colorMode);
  const category = detectMultiStyleCategory(objects);
  const disabled = unlockedObjects.length === 0;
  const hasPartialLock = unlockedObjects.length > 0 && unlockedObjects.length < objects.length;

  const showSymbolBody = category === "symbol" && colorMode !== "monochrome";
  const showCategoryBody =
    category === "typography" ||
    category === "shape" ||
    category === "line" ||
    category === "frame" ||
    showSymbolBody;

  if (!showCategoryBody && !caps.supportsOpacity) return null;

  const commitBatch = (
    buildPatch: (obj: UnifiedObject) => Record<string, unknown> | null,
  ): void => {
    if (unlockedObjects.length === 0) return;
    const updates: Array<{ readonly id: string; readonly patch: Record<string, unknown> }> = [];
    for (const obj of unlockedObjects) {
      const patch = buildPatch(obj);
      if (patch) updates.push({ id: obj.id, patch });
    }
    if (updates.length === 0) return;
    const res = store.getState().updateObjects(updates);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const commitUniform = (patch: Record<string, unknown>) => commitBatch(() => patch);

  const sharedOpacity = resolveSharedNumber(objects.map((o) => Math.round(o.opacity * 100)));
  const unitText = t(`uInsp.unit.${unit}`);
  const fineStep = lengthStep(unit, true);

  return (
    <InspectorSection
      title={t("inspector.multi.batchStyle")}
      collapsible
      defaultOpen
      testId="ext-multi-batch-style"
    >
      {hasPartialLock && <p className={cs.mutedNote}>{t("inspector.multi.unlockedHint")}</p>}

      {category === "typography" && (
        <MultiSelectTypographyControls
          items={objects as readonly TypographyObject[]}
          colorMode={colorMode}
          unit={unit}
          usePt={usePt}
          onTogglePt={() => setUsePt((prev) => !prev)}
          customFonts={customFonts}
          fontActions={fontActions}
          disabled={disabled}
          store={store}
          commitUniform={commitUniform}
          commitBatch={commitBatch}
        />
      )}

      {category === "shape" && (
        <MultiSelectShapeControls
          items={objects as readonly UnifiedShapeObject[]}
          colorMode={colorMode}
          unit={unit}
          unitText={unitText}
          fineStep={fineStep}
          disabled={disabled}
          store={store}
          commitUniform={commitUniform}
        />
      )}

      {category === "line" && (
        <MultiSelectLineControls
          items={objects as readonly UnifiedLineObject[]}
          colorMode={colorMode}
          unit={unit}
          unitText={unitText}
          fineStep={fineStep}
          disabled={disabled}
          store={store}
          commitUniform={commitUniform}
        />
      )}

      {showSymbolBody && (
        <MultiSelectSymbolControls
          items={objects as readonly UnifiedSymbolObject[]}
          colorMode={colorMode}
          disabled={disabled}
          store={store}
          commitUniform={commitUniform}
        />
      )}

      {category === "frame" && (
        <MultiSelectFrameControls
          items={objects as readonly UnifiedFrameObject[]}
          colorMode={colorMode}
          unit={unit}
          unitText={unitText}
          fineStep={fineStep}
          disabled={disabled}
          store={store}
          commitUniform={commitUniform}
        />
      )}

      {caps.supportsOpacity && (
        <SliderField
          label={t("inspector.common.opacity")}
          value={sharedOpacity.mixed ? 100 : sharedOpacity.value}
          min={0}
          max={100}
          step={5}
          disabled={disabled}
          formatValue={(v) => (sharedOpacity.mixed ? t("inspector.multi.mixed") : `${String(v)}%`)}
          testId="ext-multi-opacity"
          onChangeStart={() => {
            store.getState().beginTransaction("multi-opacity");
          }}
          onChange={(pct) => commitUniform({ opacity: pct / 100 })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      )}
    </InspectorSection>
  );
}

function MultiSelectTypographyControls({
  items,
  colorMode,
  unit,
  usePt,
  onTogglePt,
  customFonts,
  fontActions,
  disabled,
  store,
  commitUniform,
  commitBatch,
}: {
  readonly items: readonly TypographyObject[];
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly usePt: boolean;
  readonly onTogglePt: () => void;
  readonly customFonts: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly disabled: boolean;
  readonly store: UnifiedEditorStoreApi;
  readonly commitUniform: (patch: Record<string, unknown>) => void;
  readonly commitBatch: (fn: (obj: UnifiedObject) => Record<string, unknown> | null) => void;
}) {
  const sharedFont = resolveSharedValue(
    items.map((o) => o.font_family),
    (a, b) => a.trim().toLowerCase() === b.trim().toLowerCase(),
  );
  const sharedSizeMm = resolveSharedNumber(items.map((o) => o.font_size_mm));
  const sharedBold = resolveSharedValue(items.map((o) => o.bold));
  const sharedItalic = resolveSharedValue(items.map((o) => o.italic));
  const sharedUnderline = resolveSharedValue(items.map((o) => o.underline));
  const sharedDoubleUnderline = resolveSharedValue(items.map((o) => o.double_underline));
  const sharedStrike = resolveSharedValue(items.map((o) => o.strike));
  const sharedDoubleStrike = resolveSharedValue(items.map((o) => o.double_strike));
  const sharedAlign = resolveSharedValue(items.map((o) => o.align));
  const sharedValign = resolveSharedValue(items.map((o) => o.valign));
  const sharedColor = resolveSharedColor(items.map((o) => o.color));
  const sharedInvert = resolveSharedValue(items.map((o) => o.invert_text));

  const activeFontUnit = usePt ? "pt" : unit;

  const sizeMin = usePt ? Number(mmToPt(0.5).toFixed(1)) : displayLength(0.5, unit);
  const sizeMax = usePt ? Number(mmToPt(200).toFixed(1)) : displayLength(200, unit);
  const sizeStep = usePt ? 1 : unit === "in" ? 0.02 : 0.5;

  const handleInvertToggle = (invert: boolean) => {
    commitBatch((obj) => {
      if (obj.type !== "text" && obj.type !== "datetime") return null;
      if (invert) {
        return {
          invert_text: true,
          color: MONO_WHITE,
          background_fill: "solid",
          background_color:
            obj.background_fill === "solid" && obj.background_color.toUpperCase() !== MONO_WHITE
              ? obj.background_color
              : MONO_BLACK,
        };
      }
      const wasDefaultBlack =
        obj.background_fill === "solid" && obj.background_color.toUpperCase() === MONO_BLACK;
      return {
        invert_text: false,
        color: MONO_BLACK,
        ...(wasDefaultBlack
          ? { background_fill: "transparent", background_color: MONO_WHITE }
          : {}),
      };
    });
  };

  return (
    <>
      <div className={cs.field}>
        <span className={cs.fieldLabel}>{t("inspector.text.font")}</span>
        <InspectorFontSelect
          testId="ext-multi-font"
          ariaLabel={t("inspector.text.font")}
          currentFamily={sharedFont.mixed ? "" : sharedFont.value}
          mixed={sharedFont.mixed}
          emitMixedAttr
          disabled={disabled}
          customFonts={customFonts}
          fontActions={fontActions}
          onSelectFamily={(family) => commitUniform({ font_family: family })}
        />
      </div>

      <div className={cs.rowTight}>
        <div className={cs.grow}>
          <MixedNumericInput
            label={t("inspector.text.size")}
            value={sharedSizeMm}
            min={sizeMin}
            max={sizeMax}
            step={sizeStep}
            disabled={disabled}
            testId="ext-multi-font-size"
            formatValue={(mm) =>
              usePt ? String(Number(mmToPt(mm).toFixed(1))) : formatDisplayLength(mm, unit)
            }
            onCommit={(val) => {
              const rawMm = usePt ? ptToMm(val) : parseDisplayLengthToMm(val, unit);
              commitUniform({
                font_size_mm: Number(Math.max(0.5, Math.min(200, rawMm)).toFixed(3)),
              });
            }}
          />
        </div>
        <button
          type="button"
          className={cs.unitBtn}
          style={{ marginTop: 18 }}
          title={t("uInsp.text.sizeUnitToggle")}
          disabled={disabled}
          data-testid="ext-multi-font-size-unit"
          onClick={onTogglePt}
        >
          {t(`uInsp.unit.${activeFontUnit}`)}
        </button>
      </div>

      <div className={cs.row}>
        <span className={cs.inlineLabel}>{t("inspector.text.style")}</span>
        <div className={cs.btnRow}>
          <IconButton
            icon="bold"
            label={t("inspector.text.bold")}
            variant="outlined"
            className={cs.outlinedIconBtn}
            active={!sharedBold.mixed && sharedBold.value}
            disabled={disabled}
            data-testid="ext-multi-bold"
            onClick={() => commitUniform({ bold: sharedBold.mixed ? true : !sharedBold.value })}
          />
          <IconButton
            icon="italic"
            label={t("inspector.text.italic")}
            variant="outlined"
            className={cs.outlinedIconBtn}
            active={!sharedItalic.mixed && sharedItalic.value}
            disabled={disabled}
            data-testid="ext-multi-italic"
            onClick={() =>
              commitUniform({ italic: sharedItalic.mixed ? true : !sharedItalic.value })
            }
          />
          <IconButton
            icon="underline"
            label={t("inspector.text.underline")}
            variant="outlined"
            className={cs.outlinedIconBtn}
            active={!sharedUnderline.mixed && sharedUnderline.value}
            disabled={disabled}
            data-testid="ext-multi-underline"
            onClick={() => {
              const next = sharedUnderline.mixed ? true : !sharedUnderline.value;
              commitUniform({ underline: next, ...(next ? { double_underline: false } : {}) });
            }}
          />
          <button
            type="button"
            className={cs.iconToggle}
            aria-label={t("uInsp.text.doubleUnderline")}
            title={t("uInsp.text.doubleUnderline")}
            aria-pressed={!sharedDoubleUnderline.mixed && sharedDoubleUnderline.value}
            disabled={disabled}
            data-testid="ext-multi-double-underline"
            onClick={() => {
              const next = sharedDoubleUnderline.mixed ? true : !sharedDoubleUnderline.value;
              commitUniform({ double_underline: next, ...(next ? { underline: false } : {}) });
            }}
          >
            <CoreIcon name="doubleUnderline" size={14} />
          </button>
          <button
            type="button"
            className={cs.iconToggle}
            aria-label={t("uInsp.text.strike")}
            title={t("uInsp.text.strike")}
            aria-pressed={!sharedStrike.mixed && sharedStrike.value}
            disabled={disabled}
            data-testid="ext-multi-strike"
            onClick={() => {
              const next = sharedStrike.mixed ? true : !sharedStrike.value;
              commitUniform({ strike: next, ...(next ? { double_strike: false } : {}) });
            }}
          >
            <CoreIcon name="strike" size={14} />
          </button>
          <button
            type="button"
            className={cs.iconToggle}
            aria-label={t("uInsp.text.doubleStrike")}
            title={t("uInsp.text.doubleStrike")}
            aria-pressed={!sharedDoubleStrike.mixed && sharedDoubleStrike.value}
            disabled={disabled}
            data-testid="ext-multi-double-strike"
            onClick={() => {
              const next = sharedDoubleStrike.mixed ? true : !sharedDoubleStrike.value;
              commitUniform({ double_strike: next, ...(next ? { strike: false } : {}) });
            }}
          >
            <CoreIcon name="doubleStrike" size={14} />
          </button>
        </div>
      </div>

      <div className={cs.row}>
        <span className={cs.inlineLabel}>{t("inspector.text.align")}</span>
        <div className={cs.btnRow}>
          {UNIFIED_TEXT_ALIGNS.map((align: UnifiedTextAlign) => {
            const label =
              align === "justify"
                ? t("uInsp.text.alignJustify")
                : t(`ribbon.align.${align === "center" ? "centerX" : align}`);
            return (
              <button
                key={align}
                type="button"
                className={cs.iconToggle}
                aria-label={label}
                title={label}
                aria-pressed={!sharedAlign.mixed && sharedAlign.value === align}
                disabled={disabled}
                data-testid={`ext-multi-text-align-${align}`}
                onClick={() => commitUniform({ align })}
              >
                {align === "justify" ? (
                  <CoreIcon name="alignJustify" size={14} />
                ) : (
                  <Icon
                    name={
                      align === "left"
                        ? "alignLeft"
                        : align === "center"
                          ? "alignCenter"
                          : "alignRight"
                    }
                    size={14}
                  />
                )}
              </button>
            );
          })}
        </div>
      </div>

      <div className={cs.row}>
        <span className={cs.inlineLabel}>{t("uInsp.text.valign")}</span>
        <div className={cs.btnRow}>
          {UNIFIED_TEXT_VALIGNS.map((valign: UnifiedTextValign) => {
            const label = t(`uInsp.text.valign.${valign}`);
            const iconName =
              valign === "top"
                ? "valignTop"
                : valign === "middle"
                  ? "valignMiddle"
                  : "valignBottom";
            return (
              <button
                key={valign}
                type="button"
                className={cs.iconToggle}
                aria-label={label}
                title={label}
                aria-pressed={!sharedValign.mixed && sharedValign.value === valign}
                disabled={disabled}
                data-testid={`ext-multi-text-valign-${valign}`}
                onClick={() => commitUniform({ valign })}
              >
                <CoreIcon name={iconName} size={14} />
              </button>
            );
          })}
        </div>
      </div>

      {colorMode !== "monochrome" && (
        <UnifiedColorPicker
          label={t("inspector.text.color")}
          value={sharedColor.mixed ? MONO_BLACK : sharedColor.value}
          mixed={sharedColor.mixed}
          colorMode={colorMode}
          disabled={disabled}
          testId="ext-multi-text-color"
          onChangeStart={() => {
            store.getState().beginTransaction("multi-text-color");
          }}
          onChange={(color) => commitUniform({ color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      )}

      <ToggleSwitch
        label={t("uInsp.text.invertText")}
        checked={!sharedInvert.mixed && sharedInvert.value}
        disabled={disabled}
        testId="ext-multi-invert-text"
        onChange={handleInvertToggle}
      />
    </>
  );
}
