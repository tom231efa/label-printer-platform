import { t } from "../../../i18n/index.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_WHITE,
  getModeCapabilities,
  isAllowedBicolorColor,
  MONO_BLACK,
  MONO_WHITE,
  type TextDecoStyle,
  UNIFIED_MONO_TEXT_EFFECTS,
  UNIFIED_TEXT_BG_FILLS,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedMonoTextEffect,
  type UnifiedTextBgFill,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import { NumberField, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  displayLength,
  formatDisplayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { UnifiedColorPicker } from "./UnifiedColorPicker.tsx";

const FULL_COLOR_DECOS: readonly TextDecoStyle[] = ["none", "outline", "shadow", "shadow_outline"];
const BICOLOR_DECOS: readonly TextDecoStyle[] = ["none", "outline"];
const OUTLINE_MONO_EFFECTS = new Set<UnifiedMonoTextEffect>([
  "outline",
  "surround",
  "frame",
  "frame_highlight",
]);

export interface TextColorEffectsSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly object: UnifiedTextObject | UnifiedDateTimeObject;
  readonly colorMode: UnifiedColorMode;
  readonly locked: boolean;
  readonly unit?: CoreLengthUnit;
  readonly onError?: (message: string) => void;
}

/**
 * Mode-aware color & text effects section shared by Text and DateTime inspectors:
 * - monochrome: invert + B/W background + 9 1-bit mono effects (no color picker, no color_deco)
 * - bicolor_black_red: B/R/W color + background + none/outline deco only (no mono effects, no shadow)
 * - full_color: full color + background + outline/shadow deco (no mono effects)
 */
export function TextColorEffectsSection({
  store,
  object,
  colorMode,
  locked,
  unit = "mm",
  onError,
}: TextColorEffectsSectionProps) {
  const caps = getModeCapabilities(colorMode);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);

  const patch = (next: Record<string, unknown>) => {
    const res = store.getState().updateObject(object.id, next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleInvertToggle = (invert: boolean) => {
    if (invert) {
      patch({
        invert_text: true,
        color: MONO_WHITE,
        background_fill: "solid",
        background_color:
          object.background_fill === "solid" && object.background_color.toUpperCase() !== MONO_WHITE
            ? object.background_color
            : MONO_BLACK,
      });
    } else {
      const wasDefaultBlackBg =
        object.background_fill === "solid" && object.background_color.toUpperCase() === MONO_BLACK;
      patch({
        invert_text: false,
        color: MONO_BLACK,
        ...(wasDefaultBlackBg
          ? { background_fill: "transparent", background_color: MONO_WHITE }
          : {}),
      });
    }
  };

  const handleBgFillChange = (bgFill: UnifiedTextBgFill) => {
    if (bgFill === "solid") {
      const fallback = object.invert_text ? MONO_BLACK : MONO_WHITE;
      patch({ background_fill: "solid", background_color: object.background_color || fallback });
    } else {
      patch({ background_fill: "transparent" });
    }
  };

  const handleMonoEffectChange = (effect: UnifiedMonoTextEffect) => {
    const isShadow = effect === "shadow" || effect === "shadow_light";
    const wasPureShadow = object.mono_effect === "shadow" || object.mono_effect === "shadow_light";
    const nextMonoShadow = isShadow
      ? true
      : effect === "none"
        ? false
        : wasPureShadow
          ? false
          : Boolean(object.mono_shadow);
    patch({
      mono_effect: effect,
      mono_shadow: nextMonoShadow,
      ...(isShadow
        ? {
            mono_shadow_x_mm: object.mono_shadow_x_mm ?? (effect === "shadow_light" ? 0.35 : 0.3),
            mono_shadow_y_mm: object.mono_shadow_y_mm ?? (effect === "shadow_light" ? 0.35 : 0.3),
          }
        : {}),
    });
  };

  const handleMonoStackShadowToggle = (enabled: boolean) => {
    patch({
      mono_shadow: enabled,
      ...(enabled
        ? {
            mono_shadow_x_mm: object.mono_shadow_x_mm ?? 0.3,
            mono_shadow_y_mm: object.mono_shadow_y_mm ?? 0.3,
          }
        : {}),
    });
  };

  const handleDecoStyleChange = (style: TextDecoStyle) => {
    const nextDeco = { ...object.color_deco, style };
    if (
      colorMode === "bicolor_black_red" &&
      (style === "outline" || style === "shadow_outline") &&
      !isAllowedBicolorColor(nextDeco.stroke_color)
    ) {
      nextDeco.stroke_color =
        object.color.toUpperCase() === BICOLOR_WHITE ? BICOLOR_BLACK : BICOLOR_WHITE;
    }
    patch({ color_deco: nextDeco });
  };

  const decoOptions = caps.supportsColorTextShadow ? FULL_COLOR_DECOS : BICOLOR_DECOS;
  const showColorOutline =
    caps.supportsColorTextStroke &&
    (object.color_deco.style === "outline" || object.color_deco.style === "shadow_outline");
  const showColorShadow =
    caps.supportsColorTextShadow &&
    (object.color_deco.style === "shadow" || object.color_deco.style === "shadow_outline");
  const showMonoOutlineWidth = OUTLINE_MONO_EFFECTS.has(object.mono_effect);
  const isPureMonoShadow = object.mono_effect === "shadow" || object.mono_effect === "shadow_light";
  const showMonoStackShadow = !isPureMonoShadow;
  const showMonoShadowOffsets = isPureMonoShadow || Boolean(object.mono_shadow);

  return (
    <InspectorSection
      title={t("uInsp.text.colorEffectSection")}
      collapsible
      defaultOpen
      testId="unified-text-color-effects"
    >
      {colorMode !== "monochrome" && (
        <UnifiedColorPicker
          label={t("inspector.text.color")}
          value={object.color}
          colorMode={colorMode}
          disabled={locked}
          testId="unified-text-color"
          onChangeStart={() => {
            store.getState().beginTransaction("text-color");
          }}
          onChange={(color) => patch({ color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      )}

      <ToggleSwitch
        label={t("uInsp.text.invertText")}
        checked={object.invert_text}
        disabled={locked}
        testId="unified-text-invert"
        onChange={handleInvertToggle}
      />

      <div>
        <span className={styles.fieldLabel}>{t("uInsp.text.bgFill")}</span>
        <div className={styles.btnRow}>
          {UNIFIED_TEXT_BG_FILLS.map((fill) => (
            <button
              key={fill}
              type="button"
              className={styles.segBtn}
              aria-pressed={object.background_fill === fill}
              disabled={locked}
              data-testid={`unified-text-bg-fill-${fill}`}
              onClick={() => handleBgFillChange(fill)}
            >
              {t(`uInsp.text.bgFill.${fill}`)}
            </button>
          ))}
        </div>
      </div>

      {object.background_fill === "solid" && (
        <UnifiedColorPicker
          label={t("uInsp.text.bgColor")}
          value={object.background_color}
          colorMode={colorMode}
          disabled={locked}
          testId="unified-text-bg-color"
          onChangeStart={() => {
            store.getState().beginTransaction("text-bg-color");
          }}
          onChange={(background_color) => patch({ background_color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      )}

      {caps.supportsMonoTextEffects && (
        <>
          <div>
            <label className={styles.fieldLabel} htmlFor={`u-text-mono-eff-${object.id}`}>
              {t("uInsp.text.monoEffect")}
            </label>
            <select
              id={`u-text-mono-eff-${object.id}`}
              className={styles.select}
              data-testid="unified-text-mono-effect"
              value={object.mono_effect}
              disabled={locked}
              onChange={(e) => handleMonoEffectChange(e.target.value as UnifiedMonoTextEffect)}
            >
              {UNIFIED_MONO_TEXT_EFFECTS.map((effect) => (
                <option key={effect} value={effect}>
                  {t(`uInsp.text.monoEffect.${effect}`)}
                </option>
              ))}
            </select>
          </div>

          {showMonoOutlineWidth && (
            <NumberField
              label={t("uInsp.text.outlineWidth")}
              value={displayLength(object.outline_width_mm, unit)}
              min={displayLength(0.1, unit)}
              max={displayLength(2, unit)}
              step={fineStep}
              decimals={decimals}
              unit={unitText}
              disabled={locked}
              testId="unified-text-outline-width"
              onCommit={(v) =>
                patch({
                  outline_width_mm: Math.max(0.1, Math.min(2, parseDisplayLengthToMm(v, unit))),
                })
              }
            />
          )}

          {showMonoStackShadow && (
            <ToggleSwitch
              label={t("uInsp.text.monoStackShadow")}
              checked={Boolean(object.mono_shadow)}
              disabled={locked}
              testId="unified-text-mono-stack-shadow"
              onChange={handleMonoStackShadowToggle}
            />
          )}

          {showMonoShadowOffsets && (
            <div className={styles.grid2}>
              <NumberField
                label={t("uInsp.text.monoShadowX")}
                value={displayLength(object.mono_shadow_x_mm ?? 0.3, unit)}
                min={displayLength(-20, unit)}
                max={displayLength(20, unit)}
                step={fineStep}
                decimals={decimals}
                unit={unitText}
                disabled={locked}
                testId="unified-text-mono-shadow-x"
                onCommit={(v) =>
                  patch({
                    mono_shadow_x_mm: Math.max(-20, Math.min(20, parseDisplayLengthToMm(v, unit))),
                  })
                }
              />
              <NumberField
                label={t("uInsp.text.monoShadowY")}
                value={displayLength(object.mono_shadow_y_mm ?? 0.3, unit)}
                min={displayLength(-20, unit)}
                max={displayLength(20, unit)}
                step={fineStep}
                decimals={decimals}
                unit={unitText}
                disabled={locked}
                testId="unified-text-mono-shadow-y"
                onCommit={(v) =>
                  patch({
                    mono_shadow_y_mm: Math.max(-20, Math.min(20, parseDisplayLengthToMm(v, unit))),
                  })
                }
              />
            </div>
          )}
        </>
      )}

      {caps.supportsColorTextStroke && (
        <>
          <div data-testid="unified-text-color-deco">
            <span className={styles.fieldLabel}>{t("inspector.text.deco")}</span>
            <div className={styles.grid2}>
              {decoOptions.map((style) => (
                <button
                  key={style}
                  type="button"
                  className={styles.segBtn}
                  aria-pressed={object.color_deco.style === style}
                  disabled={locked}
                  data-testid={`unified-text-deco-${style}`}
                  onClick={() => handleDecoStyleChange(style)}
                >
                  {t(`inspector.text.deco.${style}`)}
                </button>
              ))}
            </div>
          </div>

          {showColorOutline && (
            <>
              <UnifiedColorPicker
                label={t("inspector.text.strokeColor")}
                value={object.color_deco.stroke_color}
                colorMode={colorMode}
                disabled={locked}
                testId="unified-text-deco-stroke-color"
                onChangeStart={() => {
                  store.getState().beginTransaction("text-deco");
                }}
                onChange={(stroke_color) =>
                  patch({ color_deco: { ...object.color_deco, stroke_color } })
                }
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <SliderField
                label={t("inspector.text.strokeWidth")}
                value={object.color_deco.stroke_width_mm}
                min={0.1}
                max={2}
                step={0.05}
                disabled={locked}
                formatValue={(v) => `${formatDisplayLength(v, unit)} ${unitText}`}
                testId="unified-text-deco-stroke-width"
                onChangeStart={() => {
                  store.getState().beginTransaction("text-deco");
                }}
                onChange={(stroke_width_mm) =>
                  patch({ color_deco: { ...object.color_deco, stroke_width_mm } })
                }
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
            </>
          )}

          {showColorShadow && (
            <>
              <UnifiedColorPicker
                label={t("inspector.text.shadowColor")}
                value={object.color_deco.shadow_color}
                colorMode={colorMode}
                disabled={locked}
                testId="unified-text-deco-shadow-color"
                onChangeStart={() => {
                  store.getState().beginTransaction("text-deco");
                }}
                onChange={(shadow_color) =>
                  patch({ color_deco: { ...object.color_deco, shadow_color } })
                }
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <SliderField
                label={t("uInsp.text.shadowOpacity")}
                value={Math.round(object.color_deco.shadow_opacity * 100)}
                min={0}
                max={100}
                step={5}
                disabled={locked}
                formatValue={(v) => `${String(v)}%`}
                testId="unified-text-deco-shadow-opacity"
                onChangeStart={() => {
                  store.getState().beginTransaction("text-deco");
                }}
                onChange={(pct) =>
                  patch({ color_deco: { ...object.color_deco, shadow_opacity: pct / 100 } })
                }
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <SliderField
                label={t("inspector.text.shadowBlur")}
                value={object.color_deco.shadow_blur_mm}
                min={0}
                max={4}
                step={0.1}
                disabled={locked}
                formatValue={(v) => `${formatDisplayLength(v, unit)} ${unitText}`}
                testId="unified-text-deco-shadow-blur"
                onChangeStart={() => {
                  store.getState().beginTransaction("text-deco");
                }}
                onChange={(shadow_blur_mm) =>
                  patch({ color_deco: { ...object.color_deco, shadow_blur_mm } })
                }
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <div className={styles.grid2}>
                <NumberField
                  label={t("inspector.text.shadowOffsetX")}
                  value={displayLength(object.color_deco.shadow_offset_x_mm, unit)}
                  min={displayLength(-10, unit)}
                  max={displayLength(10, unit)}
                  step={fineStep}
                  decimals={decimals}
                  unit={unitText}
                  disabled={locked}
                  testId="unified-text-deco-shadow-x"
                  onCommit={(v) =>
                    patch({
                      color_deco: {
                        ...object.color_deco,
                        shadow_offset_x_mm: Math.max(
                          -10,
                          Math.min(10, parseDisplayLengthToMm(v, unit)),
                        ),
                      },
                    })
                  }
                />
                <NumberField
                  label={t("inspector.text.shadowOffsetY")}
                  value={displayLength(object.color_deco.shadow_offset_y_mm, unit)}
                  min={displayLength(-10, unit)}
                  max={displayLength(10, unit)}
                  step={fineStep}
                  decimals={decimals}
                  unit={unitText}
                  disabled={locked}
                  testId="unified-text-deco-shadow-y"
                  onCommit={(v) =>
                    patch({
                      color_deco: {
                        ...object.color_deco,
                        shadow_offset_y_mm: Math.max(
                          -10,
                          Math.min(10, parseDisplayLengthToMm(v, unit)),
                        ),
                      },
                    })
                  }
                />
              </div>
            </>
          )}
        </>
      )}
    </InspectorSection>
  );
}
