import type {
  UnifiedDateTimeObject,
  UnifiedFrameObject,
  UnifiedLineObject,
  UnifiedObject,
  UnifiedShapeObject,
  UnifiedSymbolObject,
  UnifiedTextObject,
} from "../../../model/index.ts";

export type MixedValue<T> = { readonly mixed: true } | { readonly mixed: false; readonly value: T };

export type MultiStyleCategory = "typography" | "shape" | "line" | "symbol" | "frame" | "mixed";

export type TypographyObject = UnifiedTextObject | UnifiedDateTimeObject;

export function resolveSharedValue<T>(
  values: readonly T[],
  eq: (a: T, b: T) => boolean = (a, b) => a === b,
): MixedValue<T> {
  if (values.length === 0) return { mixed: true };
  const first = values[0] as T;
  for (let i = 1; i < values.length; i++) {
    if (!eq(first, values[i] as T)) return { mixed: true };
  }
  return { mixed: false, value: first };
}

export function resolveSharedNumber(values: readonly number[], eps = 1e-3): MixedValue<number> {
  return resolveSharedValue(values, (a, b) => Math.abs(a - b) <= eps);
}

export function resolveSharedColor(values: readonly string[]): MixedValue<string> {
  return resolveSharedValue(values, (a, b) => a.toUpperCase() === b.toUpperCase());
}

export function isTypographyObject(obj: UnifiedObject): obj is TypographyObject {
  return obj.type === "text" || obj.type === "datetime";
}

export function detectMultiStyleCategory(objects: readonly UnifiedObject[]): MultiStyleCategory {
  if (objects.length < 2) return "mixed";
  if (objects.every(isTypographyObject)) return "typography";
  if (objects.every((o): o is UnifiedShapeObject => o.type === "shape")) return "shape";
  if (objects.every((o): o is UnifiedLineObject => o.type === "line")) return "line";
  if (objects.every((o): o is UnifiedSymbolObject => o.type === "symbol")) return "symbol";
  if (objects.every((o): o is UnifiedFrameObject => o.type === "frame")) return "frame";
  return "mixed";
}
