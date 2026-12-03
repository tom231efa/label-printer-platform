/**
 * Epson LabelWorks die-cut label alignment offset sliders ("模切标签对齐").
 *
 * Rendered only when backend capabilities expose `die_cut_width_offset` and/or
 * `die_cut_length_offset` with `supported: true`.
 */
import { t } from "../../i18n/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import modalStyles from "./UnifiedPrintModals.module.css";
import { resolveDieCutOffsetSpec } from "./unified-epson-die-cut.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintDraftSettings } from "./unified-print-types.ts";

export interface UnifiedEpsonDieCutAlignmentFieldsProps {
  readonly capabilities: UnifiedPrintCapabilities;
  readonly settings: UnifiedPrintDraftSettings;
  readonly busy: boolean;
  readonly onChange: (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => void;
}

function formatOffsetValue(value: number): string {
  const normalized = Object.is(value, -0) ? 0 : value;
  return normalized > 0 ? `+${normalized}` : String(normalized);
}

export function UnifiedEpsonDieCutAlignmentFields({
  capabilities,
  settings,
  busy,
  onChange,
}: UnifiedEpsonDieCutAlignmentFieldsProps) {
  if (capabilities.adapter !== "epson_labelworks") return null;

  const fields = capabilities.fields ?? {};
  const widthSpec = resolveDieCutOffsetSpec(fields.die_cut_width_offset);
  const lengthSpec = resolveDieCutOffsetSpec(fields.die_cut_length_offset);
  if (!widthSpec && !lengthSpec) return null;

  const widthVal = widthSpec ? (settings.die_cut_width_offset ?? widthSpec.defaultVal) : null;
  const lengthVal = lengthSpec ? (settings.die_cut_length_offset ?? lengthSpec.defaultVal) : null;
  const groupTitle = widthSpec?.group ?? lengthSpec?.group ?? t("uPrint.epson.dieCutAlignment");
  const canReset =
    (widthSpec !== null && widthVal !== widthSpec.defaultVal) ||
    (lengthSpec !== null && lengthVal !== lengthSpec.defaultVal);

  const handleReset = () => {
    const patch: Partial<UnifiedPrintDraftSettings> = {
      ...(widthSpec ? { die_cut_width_offset: widthSpec.defaultVal } : {}),
      ...(lengthSpec ? { die_cut_length_offset: lengthSpec.defaultVal } : {}),
    };
    onChange(patch, "die_cut_width_offset");
  };

  return (
    <div className={modalStyles.dieCutGroup} data-testid="epson-die-cut-alignment-group">
      <div className={styles.fieldLabelRow}>
        <span className={modalStyles.dieCutGroupTitle}>{groupTitle}</span>
        {canReset && (
          <button
            type="button"
            className={styles.linkBtn}
            disabled={busy}
            data-testid="epson-die-cut-reset-btn"
            onClick={handleReset}
          >
            {t("uPrint.reset")}
          </button>
        )}
      </div>

      {widthSpec && widthVal !== null && (
        <div className={styles.fieldRow}>
          <div className={styles.fieldLabelRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-epson-die-cut-width">
              {widthSpec.label ?? t("uPrint.epson.dieCutWidthOffset")}
            </label>
            <span className={styles.sliderVal} data-testid="epson-die-cut-width-value">
              {formatOffsetValue(widthVal)}
            </span>
          </div>
          <input
            id="uprint-epson-die-cut-width"
            type="range"
            min={widthSpec.min}
            max={widthSpec.max}
            step={widthSpec.step}
            className={styles.rangeInput}
            value={widthVal}
            disabled={busy}
            data-testid="epson-die-cut-width-slider"
            onChange={(e) =>
              onChange({ die_cut_width_offset: Number(e.target.value) }, "die_cut_width_offset")
            }
          />
        </div>
      )}

      {lengthSpec && lengthVal !== null && (
        <div className={styles.fieldRow}>
          <div className={styles.fieldLabelRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-epson-die-cut-length">
              {lengthSpec.label ?? t("uPrint.epson.dieCutLengthOffset")}
            </label>
            <span className={styles.sliderVal} data-testid="epson-die-cut-length-value">
              {formatOffsetValue(lengthVal)}
            </span>
          </div>
          <input
            id="uprint-epson-die-cut-length"
            type="range"
            min={lengthSpec.min}
            max={lengthSpec.max}
            step={lengthSpec.step}
            className={styles.rangeInput}
            value={lengthVal}
            disabled={busy}
            data-testid="epson-die-cut-length-slider"
            onChange={(e) =>
              onChange({ die_cut_length_offset: Number(e.target.value) }, "die_cut_length_offset")
            }
          />
        </div>
      )}
    </div>
  );
}
