import { t } from "../../../i18n/index.ts";
import {
  type LabelShape,
  type LabelShapeProfileLike,
  resolveProfileLabelShape,
  type UnifiedCanvasSpec,
  type UnifiedColorMode,
} from "../../../model/index.ts";
import type { PrintModeProfile } from "../../../shared-mono/index.ts";
import type { UnifiedCanvasUpdatePatch, UnifiedEditorStoreApi } from "../../../store/index.ts";
import { NumberField } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  displayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";

const USER_DIE_CUT_SHAPES = ["rectangular", "rounded_rectangle", "round", "oval"] as const;
type UserDieCutShapeKind = (typeof USER_DIE_CUT_SHAPES)[number];

export interface PageLabelShapeSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly canvas: UnifiedCanvasSpec;
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly effectiveAdapter?: string | null;
  readonly profile?: PrintModeProfile | null;
  readonly fixedLength?: boolean;
  readonly onError?: (message: string) => void;
}

export function isUserLabelShapeSelectable(params: {
  readonly colorMode: UnifiedColorMode;
  readonly profile?: PrintModeProfile | null;
  readonly adapter?: string | null;
  readonly fixedLength: boolean;
  readonly lengthMode: UnifiedCanvasSpec["length_mode"];
}): boolean {
  const { colorMode, profile, adapter, fixedLength, lengthMode } = params;
  if (colorMode === "full_color") return false;
  if (profile) {
    const deviceShape = resolveProfileLabelShape(
      profile as unknown as LabelShapeProfileLike,
      adapter,
    );
    if (deviceShape !== null) return false;
    const rawMedia =
      typeof profile.media_shape === "string" ? profile.media_shape.trim().toLowerCase() : "";
    if (rawMedia === "continuous") return false;
    return rawMedia === "rectangular" || rawMedia === "rectangle" || fixedLength;
  }
  return colorMode === "monochrome" && lengthMode === "fixed";
}

function LabelShapeGlyph({ kind }: { readonly kind: UserDieCutShapeKind }) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      aria-hidden="true"
    >
      {kind === "rectangular" && <rect x="2.5" y="3.5" width="11" height="9" />}
      {kind === "rounded_rectangle" && <rect x="2.5" y="3.5" width="11" height="9" rx="2.8" />}
      {kind === "round" && <circle cx="8" cy="8" r="5" />}
      {kind === "oval" && <ellipse cx="8" cy="8" rx="5.6" ry="4" />}
    </svg>
  );
}

export function PageLabelShapeSection({
  store,
  canvas,
  colorMode,
  unit,
  effectiveAdapter,
  profile = null,
  fixedLength = false,
  onError,
}: PageLabelShapeSectionProps) {
  const visible = isUserLabelShapeSelectable({
    colorMode,
    profile,
    adapter: effectiveAdapter,
    fixedLength,
    lengthMode: canvas.length_mode,
  });
  if (!visible) return null;

  const currentShape = canvas.label_shape;
  const activeKind: UserDieCutShapeKind =
    currentShape && (USER_DIE_CUT_SHAPES as readonly string[]).includes(currentShape.kind)
      ? (currentShape.kind as UserDieCutShapeKind)
      : "rectangular";

  const maxCornerMm = Math.max(
    0,
    Number((Math.min(canvas.width_mm, canvas.height_mm) / 2).toFixed(2)),
  );
  const defaultCornerMm = Math.min(
    2,
    Math.max(0.5, Number((Math.min(canvas.width_mm, canvas.height_mm) * 0.15).toFixed(2))),
  );
  const currentCornerMm =
    activeKind === "rounded_rectangle"
      ? Math.min(maxCornerMm, Math.max(0, currentShape?.corner_radius_mm ?? defaultCornerMm))
      : defaultCornerMm;

  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);

  const commitShape = (nextShape: LabelShape) => {
    const patch: UnifiedCanvasUpdatePatch = { label_shape: nextShape };
    const res = store.getState().updateCanvas(patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleSelectKind = (kind: UserDieCutShapeKind) => {
    if (kind === "rounded_rectangle") {
      commitShape({
        kind: "rounded_rectangle",
        corner_radius_mm: Math.min(maxCornerMm, currentCornerMm),
      });
      return;
    }
    commitShape({ kind });
  };

  const handleCornerRadius = (radiusMm: number) => {
    const clamped = Number(Math.max(0, Math.min(maxCornerMm, radiusMm)).toFixed(2));
    commitShape({ kind: "rounded_rectangle", corner_radius_mm: clamped });
  };

  return (
    <InspectorSection
      title={t("uInsp.page.labelShape")}
      collapsible
      defaultOpen={Boolean(profile) || activeKind !== "rectangular"}
      testId="unified-page-label-shape"
    >
      <div className={styles.grid2}>
        {USER_DIE_CUT_SHAPES.map((kind) => {
          const label = t(`uInsp.page.labelShape.${kind}`);
          return (
            <button
              key={kind}
              type="button"
              className={styles.segBtn}
              aria-pressed={activeKind === kind}
              title={label}
              data-testid={`unified-page-shape-${kind}`}
              onClick={() => handleSelectKind(kind)}
            >
              <LabelShapeGlyph kind={kind} />
              <span>{label}</span>
            </button>
          );
        })}
      </div>

      {activeKind === "rounded_rectangle" && (
        <NumberField
          label={t("uInsp.page.labelShapeCornerRadius")}
          value={displayLength(currentCornerMm, unit)}
          min={0}
          max={displayLength(maxCornerMm, unit)}
          step={fineStep}
          decimals={decimals}
          unit={unitText}
          testId="unified-page-shape-corner-radius"
          onCommit={(v) => handleCornerRadius(parseDisplayLengthToMm(v, unit))}
        />
      )}
    </InspectorSection>
  );
}
