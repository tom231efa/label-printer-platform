import "react-easy-crop/react-easy-crop.css";
import { useCallback, useEffect, useId, useMemo, useState } from "react";
import Cropper, { type Area, type MediaSize, type Point } from "react-easy-crop";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  type CropRect,
  createDefaultCropRect,
  type TrimShape,
  type UnifiedImageObject,
  type UnifiedTableCellImage,
  type UnifiedTableCellRef,
} from "../../model/index.ts";
import {
  selectUnifiedDocument,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton, SliderField } from "../../ui/index.ts";
import styles from "./CropModal.module.css";
import {
  areaPercentToCropRect,
  type CropImageLoader,
  cropRectToAreaPercent,
  resolveCropImageUrl,
} from "./crop-utils.ts";

export type UnifiedCropTarget =
  | { readonly kind: "object"; readonly objectId: string }
  | { readonly kind: "cell"; readonly tableId: string; readonly cell: UnifiedTableCellRef };

export interface UnifiedCropModalProps {
  readonly target: UnifiedCropTarget | null;
  readonly store?: UnifiedEditorStoreApi;
  readonly loadImage: CropImageLoader;
  readonly onClose: () => void;
  readonly onError?: (message: string) => void;
}

type AspectPresetId = "current" | "original" | "square" | "4_3" | "16_9";

const ASPECT_PRESETS: readonly { readonly id: AspectPresetId; readonly labelKey: string }[] = [
  { id: "current", labelKey: "crop.aspect.current" },
  { id: "original", labelKey: "crop.aspect.original" },
  { id: "square", labelKey: "crop.aspect.square" },
  { id: "4_3", labelKey: "crop.aspect.4_3" },
  { id: "16_9", labelKey: "crop.aspect.16_9" },
];

interface ResolvedCropSubject {
  readonly key: string;
  readonly kind: "object" | "cell";
  readonly assetId: string | null;
  readonly inlineSource: string | null;
  readonly cropRect: CropRect;
  readonly trimShape: TrimShape;
  readonly boxRatio: number;
  readonly naturalRatio: number;
  readonly cellImage?: UnifiedTableCellImage;
}

function resolveAspect(
  preset: AspectPresetId,
  subject: ResolvedCropSubject,
  measuredNaturalRatio: number | null,
): number {
  switch (preset) {
    case "current":
      return Math.max(0.1, subject.boxRatio);
    case "original":
      return Math.max(0.1, measuredNaturalRatio ?? subject.naturalRatio);
    case "square":
      return 1;
    case "4_3":
      return 4 / 3;
    case "16_9":
      return 16 / 9;
  }
}

export function UnifiedCropModal({
  target,
  store = unifiedEditorStore,
  loadImage,
  onClose,
  onError,
}: UnifiedCropModalProps) {
  const titleId = useId();
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);

  const subject = useMemo<ResolvedCropSubject | null>(() => {
    if (!target) return null;
    if (target.kind === "object") {
      const found = doc.objects.find((o) => o.id === target.objectId);
      if (found?.type !== "image") return null;
      const imgObj: UnifiedImageObject = found;
      return {
        key: `object:${imgObj.id}:${imgObj.asset_id ?? ""}`,
        kind: "object",
        assetId: imgObj.asset_id,
        inlineSource: imgObj.inline_original ?? imgObj.inline_source ?? null,
        cropRect: imgObj.crop_rect,
        trimShape: imgObj.trim_shape,
        boxRatio: imgObj.width_mm / Math.max(0.1, imgObj.height_mm),
        naturalRatio: imgObj.natural_width / Math.max(1, imgObj.natural_height),
      };
    }
    const table = doc.table_groups.find((tg) => tg.id === target.tableId);
    const cell = table?.cells.find((c) => c.row === target.cell.row && c.col === target.cell.col);
    if (!table || !cell?.image) return null;
    const cellImg = cell.image;
    const cellBoxObj = doc.objects.find(
      (o) =>
        o.table_group === target.tableId &&
        o.table_cell?.row === target.cell.row &&
        o.table_cell?.col === target.cell.col,
    );
    const fallbackW = (table.width_mm / Math.max(1, table.columns)) * Math.max(1, cell.colspan);
    const fallbackH = (table.height_mm / Math.max(1, table.rows)) * Math.max(1, cell.rowspan);
    const boxW = cellBoxObj?.width_mm ?? fallbackW;
    const boxH = cellBoxObj?.height_mm ?? fallbackH;
    return {
      key: `cell:${target.tableId}:${String(target.cell.row)}:${String(target.cell.col)}:${cellImg.asset_id ?? ""}`,
      kind: "cell",
      assetId: cellImg.asset_id ?? null,
      inlineSource: cellImg.inline_original ?? cellImg.inline_source ?? null,
      cropRect: cellImg.crop_rect ?? createDefaultCropRect(),
      trimShape: "rectangle",
      boxRatio: boxW / Math.max(0.1, boxH),
      naturalRatio: 1,
      cellImage: cellImg,
    };
  }, [doc, target]);

  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [crop, setCrop] = useState<Point>({ x: 0, y: 0 });
  const [zoom, setZoom] = useState(1);
  const [aspectPreset, setAspectPreset] = useState<AspectPresetId>("current");
  const [pendingRect, setPendingRect] = useState<CropRect | null>(null);
  const [resetEpoch, setResetEpoch] = useState(0);
  const [measuredNaturalRatio, setMeasuredNaturalRatio] = useState<number | null>(null);

  useEffect(() => {
    if (!subject) {
      setImageUrl(null);
      setLoadFailed(false);
      setPendingRect(null);
      setResetEpoch(0);
      setMeasuredNaturalRatio(null);
      return;
    }
    setCrop({ x: 0, y: 0 });
    setZoom(1);
    setAspectPreset("current");
    setPendingRect({ ...subject.cropRect });
    setResetEpoch(0);
    setMeasuredNaturalRatio(null);
    setLoadFailed(false);

    if (subject.inlineSource && !subject.assetId) {
      setImageUrl(subject.inlineSource);
      return;
    }
    if (!subject.assetId) {
      setLoadFailed(true);
      return;
    }

    let cancelled = false;
    let revokeFn: (() => void) | null = null;
    const controller = new AbortController();

    loadImage(subject.assetId, controller.signal)
      .then((src) => resolveCropImageUrl(src))
      .then((resolved) => {
        if (cancelled) {
          resolved.revoke();
          return;
        }
        revokeFn = resolved.revoke;
        setImageUrl(resolved.url);
      })
      .catch(() => {
        if (!cancelled) setLoadFailed(true);
      });

    return () => {
      cancelled = true;
      controller.abort();
      revokeFn?.();
    };
  }, [subject, loadImage]);

  useEffect(() => {
    if (!target) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [target, onClose]);

  const handleCropComplete = useCallback((croppedArea: Area) => {
    setPendingRect(areaPercentToCropRect(croppedArea));
  }, []);

  const handleMediaLoaded = useCallback((mediaSize: MediaSize) => {
    if (mediaSize.naturalWidth > 0 && mediaSize.naturalHeight > 0) {
      setMeasuredNaturalRatio(mediaSize.naturalWidth / mediaSize.naturalHeight);
    }
  }, []);

  if (!target) return null;

  const initialArea =
    subject && resetEpoch === 0 ? cropRectToAreaPercent(subject.cropRect) : undefined;

  const handleReset = () => {
    setCrop({ x: 0, y: 0 });
    setZoom(1);
    setAspectPreset("original");
    setPendingRect(createDefaultCropRect());
    setResetEpoch((n) => n + 1);
  };

  const handleConfirm = () => {
    if (!subject || !pendingRect) {
      onClose();
      return;
    }
    if (target.kind === "object") {
      const res = store.getState().updateObject(target.objectId, { crop_rect: pendingRect });
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        return;
      }
    } else if (subject.cellImage) {
      const res = store.getState().updateTableCell(target.tableId, target.cell, {
        image: { ...subject.cellImage, crop_rect: pendingRect },
      });
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        return;
      }
    }
    onClose();
  };

  return (
    <div className={styles.backdrop} data-testid="unified-crop-modal-backdrop">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={styles.dialog}
        data-testid="unified-crop-modal"
      >
        <div className={styles.header}>
          <h2 id={titleId} className={styles.title}>
            {target.kind === "cell" ? t("uApp.crop.titleCell") : t("crop.title")}
          </h2>
          <IconButton
            icon="close"
            label={t("shell.dismiss")}
            size="compact"
            onClick={onClose}
            data-testid="unified-crop-close"
          />
        </div>

        <div className={styles.stage} data-testid="unified-crop-stage">
          {!subject ? (
            <div className={styles.stageMessage}>{t("uApp.crop.noImage")}</div>
          ) : loadFailed ? (
            <div className={styles.stageMessage}>{t("crop.loadFailed")}</div>
          ) : !imageUrl ? (
            <div className={styles.stageMessage}>{t("crop.loading")}</div>
          ) : (
            <Cropper
              key={`${subject.key}-${String(resetEpoch)}`}
              image={imageUrl}
              crop={crop}
              zoom={zoom}
              minZoom={1}
              maxZoom={4}
              aspect={resolveAspect(aspectPreset, subject, measuredNaturalRatio)}
              cropShape={subject.trimShape === "ellipse" ? "round" : "rect"}
              showGrid
              disableAutomaticStylesInjection
              initialCroppedAreaPercentages={initialArea}
              onCropChange={setCrop}
              onZoomChange={setZoom}
              onMediaLoaded={handleMediaLoaded}
              onCropComplete={handleCropComplete}
            />
          )}
        </div>

        {subject && (
          <div className={styles.controls}>
            <div className={styles.aspectRow}>
              <span className={styles.aspectLabel}>{t("crop.aspect")}</span>
              {ASPECT_PRESETS.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  className={styles.aspectBtn}
                  aria-pressed={aspectPreset === preset.id}
                  data-testid={`unified-crop-aspect-${preset.id}`}
                  onClick={() => setAspectPreset(preset.id)}
                >
                  {t(preset.labelKey)}
                </button>
              ))}
            </div>

            <SliderField
              label={t("crop.zoom")}
              value={zoom}
              min={1}
              max={4}
              step={0.05}
              formatValue={(v) => `${v.toFixed(2)}×`}
              testId="unified-crop-zoom"
              onChange={setZoom}
            />
          </div>
        )}

        <div className={styles.footer}>
          <button
            type="button"
            className={`${styles.btn} ${styles.resetBtn}`}
            disabled={!subject}
            data-testid="unified-crop-reset"
            onClick={handleReset}
          >
            {t("crop.reset")}
          </button>
          <button
            type="button"
            className={styles.btn}
            data-testid="unified-crop-cancel"
            onClick={onClose}
          >
            {t("crop.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primary}`}
            disabled={!subject || !imageUrl || loadFailed}
            data-testid="unified-crop-confirm"
            onClick={handleConfirm}
          >
            {t("crop.confirm")}
          </button>
        </div>
      </div>
    </div>
  );
}
