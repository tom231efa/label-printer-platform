import {
  formatLength,
  getUnitPreference,
  type LengthUnit,
  mmToUnit,
  unitDecimals,
  unitInputStep,
  unitSuffix,
  unitToMm,
} from "../../shared-mono/editor-page.ts";

export type LayoutLengthUnit = LengthUnit;

export function resolveLayoutUnit(unit?: LengthUnit): LengthUnit {
  return unit ?? getUnitPreference();
}

export function toDisplayLength(mm: number, unit: LengthUnit): number {
  return mmToUnit(mm, unit);
}

export function toDisplayBound(
  mm: number,
  unit: LengthUnit,
  decimals = unitDecimals(unit),
): number {
  return Number(mmToUnit(mm, unit).toFixed(decimals));
}

export function fromDisplayLength(
  displayValue: number,
  unit: LengthUnit,
  minMm: number,
  maxMm: number,
): number {
  const rawMm = unitToMm(displayValue, unit);
  const clamped = Math.max(minMm, Math.min(maxMm, rawMm));
  return Number(clamped.toFixed(3));
}

export function lengthFieldDecimals(unit: LengthUnit, mmDecimals: 0 | 1 | 2 = 1): number {
  return unit === "in" ? 3 : mmDecimals;
}

export function lengthFieldStep(unit: LengthUnit, mmStep: number, fine = false): number {
  return unit === "in" ? unitInputStep("in", fine) : mmStep;
}

export function formatLayoutLength(
  mm: number,
  unit: LengthUnit,
  mmDecimals: 0 | 1 | 2 = 1,
): string {
  return formatLength(mm, unit, unit === "in" ? 3 : mmDecimals);
}

export function layoutUnitLabel(unit: LengthUnit): string {
  return unitSuffix(unit);
}
