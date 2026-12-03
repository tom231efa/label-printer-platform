import { t } from "../../../i18n/index.ts";
import { NumberField } from "../../../ui/index.ts";
import {
  type CoreLengthUnit,
  displayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
} from "./core-inspector-types.ts";

export interface UnifiedLengthFieldProps {
  readonly label: string;
  readonly valueMm: number;
  readonly unit?: CoreLengthUnit;
  readonly minMm?: number;
  readonly maxMm?: number;
  readonly fine?: boolean;
  readonly disabled?: boolean;
  readonly onCommitMm: (mm: number) => void;
  readonly testId?: string;
}

/**
 * Shared unit-aware length numeric field (mm / in) wrapping `ui/NumberField`.
 * Used across both core and extended unified inspector panels.
 */
export function UnifiedLengthField({
  label,
  valueMm,
  unit = "mm",
  minMm,
  maxMm,
  fine = false,
  disabled = false,
  onCommitMm,
  testId,
}: UnifiedLengthFieldProps) {
  const decimals = lengthDecimals(unit);
  const step = lengthStep(unit, fine);
  const displayVal = displayLength(valueMm, unit);
  const minUnit = minMm !== undefined ? displayLength(minMm, unit) : undefined;
  const maxUnit = maxMm !== undefined ? displayLength(maxMm, unit) : undefined;

  return (
    <NumberField
      label={label}
      value={displayVal}
      min={minUnit}
      max={maxUnit}
      step={step}
      decimals={decimals}
      unit={t(`uInsp.unit.${unit}`)}
      disabled={disabled}
      testId={testId}
      onCommit={(nextInUnit) => {
        let mm = parseDisplayLengthToMm(nextInUnit, unit);
        if (minMm !== undefined && mm < minMm) mm = minMm;
        if (maxMm !== undefined && mm > maxMm) mm = maxMm;
        onCommitMm(Number(mm.toFixed(3)));
      }}
    />
  );
}
