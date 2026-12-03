import type * as M from "../model/index.ts";

export const UNIFIED_DEFAULTABLE_OBJECT_TYPES = ["text", "datetime", "shape", "line"] as const;

export type UnifiedDefaultableObjectType = (typeof UNIFIED_DEFAULTABLE_OBJECT_TYPES)[number];

export interface UnifiedNewObjectDefaultsRequest {
  readonly type: UnifiedDefaultableObjectType;
  readonly colorMode: M.UnifiedColorMode;
  readonly shapeKind?: string;
}

export type UnifiedNewObjectDefaultsResolver = (
  request: UnifiedNewObjectDefaultsRequest,
) => Readonly<Record<string, unknown>> | null | undefined;

export interface CreateUnifiedDocumentSliceOptions {
  readonly newObjectDefaultsResolver?: UnifiedNewObjectDefaultsResolver | null;
}

const NON_STYLE_PROTECTED_KEYS = new Set<string>([
  "id",
  "type",
  "name",
  "parent_id",
  "x_mm",
  "y_mm",
  "width_mm",
  "height_mm",
  "rotation_deg",
  "flip_x",
  "flip_y",
  "visible",
  "locked",
  "edit_locked",
  "link_id",
  "table_group",
  "table_cell",
  "content",
  "dt_fixed_value",
  "dt_offset_field",
  "dt_offset_field_unit",
  "dt_offset_field_sign",
]);

export function isUnifiedDefaultableObjectType(
  type: M.UnifiedObjectType,
): type is UnifiedDefaultableObjectType {
  return type === "text" || type === "datetime" || type === "shape" || type === "line";
}

/**
 * Resolves injected user defaults for a newly created object and merges them below
 * explicit caller overrides (`caller explicit > user defaults > built-in factory defaults`).
 * Never throws when the external resolver fails and strips non-style keys defensively.
 */
export function resolveUnifiedNewObjectOverrides<T extends M.UnifiedObjectType>(
  type: T,
  doc: Pick<M.UnifiedDocument, "color_mode">,
  overrides: Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">> | undefined,
  options: { readonly applyUserDefaults?: boolean } | undefined,
  resolver: UnifiedNewObjectDefaultsResolver | null,
): Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">> | undefined {
  if (options?.applyUserDefaults === false || !resolver || !isUnifiedDefaultableObjectType(type)) {
    return overrides;
  }

  const rawOv = overrides as Record<string, unknown> | undefined;
  const shapeKind =
    type === "shape"
      ? typeof rawOv?.shape_kind === "string" && rawOv.shape_kind.length > 0
        ? rawOv.shape_kind
        : "rect"
      : undefined;

  let resolved: Readonly<Record<string, unknown>> | null | undefined;
  try {
    resolved = resolver({ type, colorMode: doc.color_mode, shapeKind });
  } catch {
    return overrides;
  }

  if (!resolved || typeof resolved !== "object") {
    return overrides;
  }

  const baseDefaults: Record<string, unknown> = {};
  let hasDefaults = false;
  for (const [key, value] of Object.entries(resolved)) {
    if (value === undefined || NON_STYLE_PROTECTED_KEYS.has(key)) continue;
    baseDefaults[key] = value;
    hasDefaults = true;
  }

  if (!hasDefaults) {
    return overrides;
  }

  if (!rawOv) {
    return baseDefaults as Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">>;
  }

  const merged: Record<string, unknown> = { ...baseDefaults };
  for (const [key, value] of Object.entries(rawOv)) {
    if (value !== undefined) {
      merged[key] = value;
    }
  }
  return merged as Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">>;
}
