/**
 * Epson LabelWorks die-cut label alignment offset spec resolution, normalization on
 * capability change, serialization, and draft validation.
 *
 * Capability fields `die_cut_width_offset` and `die_cut_length_offset` are emitted by the backend
 * only when the active Epson device and loaded die-cut supply support alignment adjustment.
 */
import type { UnifiedPrintSettingsPayload } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintFieldSpec,
} from "./unified-print-types.ts";

export const DIE_CUT_OFFSET_KEYS = ["die_cut_width_offset", "die_cut_length_offset"] as const;

export type DieCutOffsetKey = (typeof DIE_CUT_OFFSET_KEYS)[number];

export interface DieCutOffsetFieldSpec {
  readonly min: number;
  readonly max: number;
  readonly step: number;
  readonly defaultVal: number;
  readonly label: string | null;
  readonly group: string | null;
}

function normalizeZero(n: number): number {
  return Object.is(n, -0) ? 0 : n;
}

export function resolveDieCutOffsetSpec(
  field: UnifiedPrintFieldSpec | undefined,
): DieCutOffsetFieldSpec | null {
  if (field?.supported !== true) return null;
  const min =
    typeof field.min === "number" && Number.isFinite(field.min) ? Math.trunc(field.min) : -5;
  const max =
    typeof field.max === "number" && Number.isFinite(field.max) ? Math.trunc(field.max) : 5;
  if (min > max) return null;
  const step =
    typeof field.step === "number" && Number.isFinite(field.step) && field.step >= 1
      ? Math.trunc(field.step)
      : 1;
  const rawDefault =
    typeof field.default === "number" && Number.isFinite(field.default)
      ? Math.trunc(field.default)
      : 0;
  const defaultVal = normalizeZero(
    rawDefault >= min && rawDefault <= max ? rawDefault : Math.max(min, Math.min(max, 0)),
  );
  const label = typeof field.label === "string" && field.label.trim() ? field.label.trim() : null;
  const group = typeof field.group === "string" && field.group.trim() ? field.group.trim() : null;
  return { min, max, step, defaultVal, label, group };
}

export function isValidDieCutOffset(value: unknown, spec: DieCutOffsetFieldSpec): value is number {
  if (typeof value !== "number" || !Number.isInteger(value)) return false;
  if (value < spec.min || value > spec.max) return false;
  if (spec.step <= 1) return true;
  return (value - spec.min) % spec.step === 0 || value === spec.defaultVal;
}

export function normalizeDieCutOffsetsForCapabilities(
  draft: Pick<UnifiedPrintDraftSettings, DieCutOffsetKey>,
  capabilities: UnifiedPrintCapabilities | null | undefined,
): Pick<UnifiedPrintDraftSettings, DieCutOffsetKey> {
  if (!capabilities?.native || capabilities.adapter !== "epson_labelworks") {
    return { die_cut_width_offset: null, die_cut_length_offset: null };
  }
  const fields = capabilities.fields ?? {};
  const widthSpec = resolveDieCutOffsetSpec(fields.die_cut_width_offset);
  const lengthSpec = resolveDieCutOffsetSpec(fields.die_cut_length_offset);
  return {
    die_cut_width_offset: widthSpec
      ? isValidDieCutOffset(draft.die_cut_width_offset, widthSpec)
        ? normalizeZero(draft.die_cut_width_offset)
        : widthSpec.defaultVal
      : null,
    die_cut_length_offset: lengthSpec
      ? isValidDieCutOffset(draft.die_cut_length_offset, lengthSpec)
        ? normalizeZero(draft.die_cut_length_offset)
        : lengthSpec.defaultVal
      : null,
  };
}

export function serializeDieCutOffsetsForEpson(
  draft: Pick<UnifiedPrintDraftSettings, DieCutOffsetKey>,
  capabilities: UnifiedPrintCapabilities,
): Partial<Pick<UnifiedPrintSettingsPayload, DieCutOffsetKey>> {
  const out: { die_cut_width_offset?: number; die_cut_length_offset?: number } = {};
  if (capabilities.adapter !== "epson_labelworks") return out;
  const fields = capabilities.fields ?? {};
  for (const key of DIE_CUT_OFFSET_KEYS) {
    const spec = resolveDieCutOffsetSpec(fields[key]);
    if (!spec) continue;
    const raw = draft[key];
    if (typeof raw === "number" && Number.isInteger(raw)) {
      out[key] = normalizeZero(raw);
    }
  }
  return out;
}

export function validateDieCutOffsets(
  draft: Pick<UnifiedPrintDraftSettings, DieCutOffsetKey>,
  capabilities: UnifiedPrintCapabilities | null | undefined,
): readonly string[] {
  if (!capabilities?.native) return [];
  const errors: string[] = [];
  const pushUnique = (msg: string) => {
    if (!errors.includes(msg)) errors.push(msg);
  };
  const isEpson = capabilities.adapter === "epson_labelworks";
  const fields = capabilities.fields ?? {};
  for (const key of DIE_CUT_OFFSET_KEYS) {
    const raw = draft[key];
    if (raw === null || raw === undefined) continue;
    const spec = isEpson ? resolveDieCutOffsetSpec(fields[key]) : null;
    if (!spec) {
      if (raw !== 0) pushUnique(t("uPrint.epson.dieCutAlignUnsupported"));
      continue;
    }
    if (!isValidDieCutOffset(raw, spec)) {
      pushUnique(t("uPrint.epson.dieCutAlignOutOfRange"));
    }
  }
  return errors;
}
