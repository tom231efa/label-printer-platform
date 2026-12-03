import type { CSSProperties } from "react";
import { t } from "../../i18n/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import precutStyles from "./UnifiedEpsonPreCut.module.css";
import styles from "./UnifiedPrintDialog.module.css";
import { formatPrintDisplayLength } from "./unified-print-devices.ts";
import type { UnifiedPreviewPageView } from "./unified-print-types.ts";

export interface UnifiedEpsonPreCutMediaProps {
  readonly page: UnifiedPreviewPageView;
  readonly profile: PrintModeProfile | null;
  readonly leadingPadDots: number;
  readonly leadingPadMm: number;
  readonly estimated?: boolean;
  readonly isMono: boolean;
  readonly unit: LengthUnit;
  readonly filter?: string;
  readonly shapedUrl?: string | null;
  readonly shapeKind?: string;
  readonly shapeRendered?: "true" | "false";
}

export function UnifiedEpsonPreCutMedia({
  page,
  profile,
  leadingPadDots,
  leadingPadMm,
  estimated = false,
  isMono,
  unit,
  filter,
  shapedUrl = null,
  shapeKind,
  shapeRendered,
}: UnifiedEpsonPreCutMediaProps) {
  const feedDpi = profile?.feed_dpi || 360;
  const headDpi = profile?.head_dpi || 360;
  const totalRatio = (page.widthPx + leadingPadDots) / feedDpi / (page.heightPx / headDpi);
  const padLabel = `${formatPrintDisplayLength(leadingPadMm, unit)} ${unit === "in" ? "in" : "mm"}`;
  const imgStyle: CSSProperties = {
    ...(filter ? { filter } : {}),
    flex: `${page.widthPx} 0 0`,
    width: 0,
    height: "100%",
    maxWidth: "none",
    objectFit: shapedUrl ? "contain" : "fill",
  };
  return (
    <div
      className={precutStyles.previewPadFrame}
      style={{
        width: "100%",
        aspectRatio: String(totalRatio),
        maxWidth: `min(100%, ${360 * totalRatio}px)`,
      }}
    >
      <span
        className={precutStyles.previewLeadPad}
        style={{ flex: `${leadingPadDots} 0 0` }}
        data-testid="preview-leading-pad"
        data-pad-mm={String(Number(leadingPadMm.toFixed(2)))}
        title={t(estimated ? "uPrint.preview.preCutPadMaxTip" : "uPrint.preview.preCutPadTip", {
          pad: padLabel,
        })}
      />
      <img
        data-testid="unified-preview-image"
        data-shape-kind={shapeKind}
        data-shape-rendered={shapeRendered}
        className={`${styles.previewImage} ${
          shapedUrl ? styles.previewImageShaped : isMono ? styles.previewImageMono : ""
        }`}
        style={imgStyle}
        src={shapedUrl ?? `data:image/png;base64,${page.pngBase64}`}
        alt={t("uPrint.preview.alt")}
      />
    </div>
  );
}
