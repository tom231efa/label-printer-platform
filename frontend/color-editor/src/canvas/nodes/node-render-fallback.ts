import { t } from "../../i18n/zh-CN.ts";

export interface CanvasRenderIssue {
  readonly code: string;
  readonly severity: "error" | "warning";
  readonly message: string;
  readonly targetObjectId: string;
}

export type CanvasNodeRenderIssueHandler = (
  objectId: string,
  issue: CanvasRenderIssue | null,
) => void;

export interface SafeCanvasSceneDrawOptions {
  readonly fallbackLabel?: string;
  readonly onError?: (error: unknown) => void;
}

/**
 * Normalizes barcode payload, load, or placement errors into concise localized copy
 * for the status bar `!` issue drawer.
 */
export function normalizeBarcodeRenderError(error: unknown): {
  readonly code: string;
  readonly message: string;
} {
  const raw = error instanceof Error ? error.message : String(error ?? "");
  if (raw.includes("90°") || raw.includes("旋转")) {
    return {
      code: "barcode_rotation_invalid",
      message: t("unified.canvas.barcodeRotation"),
    };
  }
  if (raw.includes("超出标签")) {
    return {
      code: "barcode_exceeds_label",
      message: t("unified.canvas.barcodeExceedsLabel"),
    };
  }
  if (raw.includes("尺寸不足")) {
    return {
      code: "barcode_too_small",
      message: t("unified.canvas.barcodeTooSmall"),
    };
  }
  if (
    raw.includes("容量") ||
    raw.includes("过长") ||
    raw.includes("最多") ||
    raw.includes("超过") ||
    raw.includes("过大") ||
    raw.includes("上限")
  ) {
    return {
      code: "barcode_capacity_overflow",
      message: t("unified.canvas.barcodeOverflow"),
    };
  }
  if (
    raw.includes("仅支持") ||
    raw.includes("不支持") ||
    raw.includes("不符合") ||
    raw.includes("校验") ||
    raw.includes("位数") ||
    raw.includes("数字") ||
    raw.includes("字符") ||
    raw.includes("格式")
  ) {
    return {
      code: "barcode_format_invalid",
      message: t("unified.canvas.barcodeFormat"),
    };
  }
  return {
    code: "barcode_render_invalid",
    message: t("unified.canvas.barcodeInvalid"),
  };
}

/**
 * Draws a neutral bordered fallback box inside a node's local coordinate space,
 * matching the mono editor's draft placeholder without ever throwing.
 */
export function drawNodeRenderFallback(
  ctx: CanvasRenderingContext2D,
  widthPx: number,
  heightPx: number,
  label?: string,
): void {
  const w = Number.isFinite(widthPx) ? Math.max(6, widthPx) : 6;
  const h = Number.isFinite(heightPx) ? Math.max(6, heightPx) : 6;
  ctx.save();
  try {
    ctx.beginPath();
    ctx.rect(0, 0, w, h);
    ctx.clip();
    ctx.fillStyle = "#F8F9FA";
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = "#868E96";
    ctx.lineWidth = 1;
    ctx.setLineDash?.([4, 3]);
    ctx.strokeRect(0.5, 0.5, Math.max(1, w - 1), Math.max(1, h - 1));
    ctx.setLineDash?.([]);
    if (label && w >= 12 && h >= 10) {
      const fontSize = Math.max(9, Math.min(13, Math.floor(h * 0.35)));
      ctx.font = `${fontSize}px sans-serif`;
      ctx.fillStyle = "#495057";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(label, w / 2, h / 2, Math.max(8, w - 4));
    }
  } finally {
    ctx.restore();
  }
}

/**
 * Executes a Konva Shape `sceneFunc` drawing body safely so no degenerate geometry,
 * missing asset, or placement error can ever throw inside `Konva.Shape.drawScene`.
 */
export function safeCanvasSceneDraw(
  ctx: CanvasRenderingContext2D,
  widthPx: number,
  heightPx: number,
  drawFn: () => void,
  options?: SafeCanvasSceneDrawOptions,
): boolean {
  if (!Number.isFinite(widthPx) || !Number.isFinite(heightPx) || widthPx <= 0 || heightPx <= 0) {
    return false;
  }
  ctx.save();
  try {
    drawFn();
    return true;
  } catch (error) {
    // Restore dirty state before painting fallback so clips/transforms never leak.
    ctx.restore();
    ctx.save();
    try {
      if (options?.fallbackLabel) {
        drawNodeRenderFallback(ctx, widthPx, heightPx, options.fallbackLabel);
      }
    } catch {
      // Fallback painting must never propagate errors into Konva drawScene.
    }
    options?.onError?.(error);
    return false;
  } finally {
    ctx.restore();
  }
}
