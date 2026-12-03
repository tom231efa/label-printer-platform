import { MM_PER_INCH } from "./geometry.ts";

export type DisplayLengthUnit = "mm" | "in";

const DUAL_MM_RE = /(\d+(?:\.\d+)?)\s*([×x])\s*(\d+(?:\.\d+)?)\s*mm\b/gi;
const SINGLE_MM_RE = /(\d+(?:\.\d+)?)\s*mm\b/gi;

/**
 * Formats a millimeter length into `unit` with bounded decimals (`mm` <= 2, `in` <= 3),
 * stripping trailing zeros and `-0`.
 */
export function formatDisplayLength(mm: number, unit: DisplayLengthUnit = "mm"): string {
  if (!Number.isFinite(mm)) return "0";
  const converted = unit === "in" ? mm / MM_PER_INCH : mm;
  const decimals = unit === "in" ? 3 : 2;
  const rounded = Number(converted.toFixed(decimals));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

export function ceilToDecimals(value: number, decimals: number): number {
  const factor = 10 ** decimals;
  const scaled = value * factor;
  const nearest = Math.round(scaled);
  if (Math.abs(scaled - nearest) < 1e-9) return nearest / factor;
  return Math.ceil(scaled) / factor;
}

/**
 * Formats an upper-bound ("最多") millimeter length into `unit` by rounding UP at display
 * precision (`mm` <= 2, `in` <= 3), never understating the true upper bound.
 */
export function formatDisplayLengthCeil(mm: number, unit: DisplayLengthUnit = "mm"): string {
  if (!Number.isFinite(mm) || mm <= 0) return "0";
  const converted = unit === "in" ? mm / MM_PER_INCH : mm;
  const decimals = unit === "in" ? 3 : 2;
  const rounded = Number(ceilToDecimals(converted, decimals).toFixed(decimals));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

/**
 * Converts `W × H mm` and `N mm` length tokens inside display strings to `unit`
 * with bounded decimals (`mm` <= 2, `in` <= 3).
 */
export function formatUnitizedMmText(text: string, unit: DisplayLengthUnit = "mm"): string {
  const unitSuffix = unit === "in" ? "in" : "mm";
  const withPairs = text.replace(DUAL_MM_RE, (_m, a: string, sep: string, b: string) => {
    const fa = formatDisplayLength(Number(a), unit);
    const fb = formatDisplayLength(Number(b), unit);
    return `${fa} ${sep} ${fb} ${unitSuffix}`;
  });
  return withPairs.replace(SINGLE_MM_RE, (_m, n: string) => {
    return `${formatDisplayLength(Number(n), unit)} ${unitSuffix}`;
  });
}
