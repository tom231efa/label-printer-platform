import { useMemo } from "react";
import {
  isMonoFrameId,
  listUnifiedFrames,
  listUnifiedStickers,
  resolveUnifiedFrameDefaults,
  resolveUnifiedStickerPalette,
} from "../../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import type { UnifiedLineCap, UnifiedShapeObject } from "../../../model/index.ts";
import { PopoverMenu, popoverMenuStyles, VectorPreview } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonIcon, type RibbonIconName } from "./RibbonIcons.tsx";
import type { UnifiedRibbonTabContext } from "./types.ts";

interface ShapePresetItem {
  readonly id: string;
  readonly icon: RibbonIconName;
  readonly labelKey: string;
  readonly overrides: Partial<Omit<UnifiedShapeObject, "type">>;
}

const SHAPE_PRESETS: readonly ShapePresetItem[] = [
  {
    id: "rect",
    icon: "rect",
    labelKey: "uRibbon.insert.shapeRect",
    overrides: { shape_kind: "rect" },
  },
  {
    id: "roundRect",
    icon: "roundRect",
    labelKey: "uRibbon.insert.shapeRoundRect",
    overrides: { shape_kind: "rect", radius_mm: 2 },
  },
  {
    id: "ellipse",
    icon: "circle",
    labelKey: "uRibbon.insert.shapeEllipse",
    overrides: { shape_kind: "ellipse" },
  },
  {
    id: "polygon",
    icon: "polygon",
    labelKey: "uRibbon.insert.shapePolygon",
    overrides: { shape_kind: "polygon", sides: 6, star: false },
  },
  {
    id: "star",
    icon: "star",
    labelKey: "uRibbon.insert.shapeStar",
    overrides: { shape_kind: "polygon", sides: 5, star: true, star_ratio: 45 },
  },
  {
    id: "arc",
    icon: "arc",
    labelKey: "uRibbon.insert.shapeArc",
    overrides: { shape_kind: "arc", arc_kind: "pie", start_angle: 0, end_angle: 270 },
  },
];

const LINE_PRESETS: readonly {
  readonly id: string;
  readonly icon: RibbonIconName;
  readonly labelKey: string;
  readonly startCap: UnifiedLineCap;
  readonly endCap: UnifiedLineCap;
}[] = [
  {
    id: "plain",
    icon: "line",
    labelKey: "uRibbon.insert.linePlain",
    startCap: "none",
    endCap: "none",
  },
  {
    id: "arrow",
    icon: "arrowLine",
    labelKey: "uRibbon.insert.lineArrow",
    startCap: "none",
    endCap: "arrow_filled",
  },
  {
    id: "doubleArrow",
    icon: "arrowLine",
    labelKey: "uRibbon.insert.lineDoubleArrow",
    startCap: "arrow_filled",
    endCap: "arrow_filled",
  },
];

const TABLE_PRESETS: readonly { readonly rows: number; readonly cols: number }[] = [
  { rows: 2, cols: 2 },
  { rows: 3, cols: 3 },
  { rows: 2, cols: 4 },
  { rows: 4, cols: 3 },
];

export function InsertTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, colorMode, capabilities, actions, onRunAction, onError, onOpenImagePicker } = ctx;

  const objectFrames = useMemo(
    () => listUnifiedFrames({ colorMode, scope: "object" }),
    [colorMode],
  );
  const stickers = useMemo(
    () => (capabilities.supportsStickers ? listUnifiedStickers({ colorMode }) : []),
    [capabilities.supportsStickers, colorMode],
  );

  const insertText = () => {
    const res = store.getState().createAndAddObject("text", undefined, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertDateTime = () => {
    const res = store.getState().createAndAddObject("datetime", undefined, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertBarcode = (symbology: string) => {
    const res = store.getState().createAndAddObject("barcode", { symbology }, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertImage = () => {
    if (actions.onInsertImageClick) {
      onRunAction(actions.onInsertImageClick);
    } else {
      onOpenImagePicker();
    }
  };

  const insertTable = (rows: number, columns: number) => {
    const res = store.getState().addTable({ rows, columns });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertShape = (preset: ShapePresetItem) => {
    const res = store.getState().createAndAddObject("shape", preset.overrides, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertLine = (startCap: UnifiedLineCap, endCap: UnifiedLineCap) => {
    const isPlain = startCap === "none" && endCap === "none";
    const overrides = isPlain ? undefined : { start_cap: startCap, end_cap: endCap };
    const res = store.getState().createAndAddObject("line", overrides, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertSymbol = () => {
    if (actions.onOpenSymbols) {
      actions.onOpenSymbols();
      return;
    }
    const res = store
      .getState()
      .createAndAddObject("symbol", { symbol_id: "check", color: "#000000" }, { select: true });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertObjectFrame = (frameId: string, strokeMm?: number) => {
    if (!isMonoFrameId(frameId)) return;
    const res = store
      .getState()
      .createAndAddObject(
        "frame",
        { frame_id: frameId, stroke_mm: strokeMm ?? 0.4, color: "#000000" },
        { select: true },
      );
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const insertSticker = (stickerId: string) => {
    const entry = stickers.find((s) => s.id === stickerId);
    const paletteOverrides = entry ? resolveUnifiedStickerPalette(entry, colorMode) : {};
    const res = store
      .getState()
      .createAndAddObject(
        "sticker",
        { sticker_id: stickerId, palette_overrides: paletteOverrides },
        { select: true },
      );
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  return (
    <>
      <div className={styles.group}>
        <RibbonButton
          icon="text"
          label={t("uRibbon.insert.text")}
          showLabel
          accentIcon
          onClick={insertText}
          data-testid="ribbon-insert-text"
        />
        <RibbonButton
          icon="calendar"
          label={t("uRibbon.insert.datetime")}
          tooltip={t("uRibbon.insert.datetimeTip")}
          showLabel
          accentIcon
          onClick={insertDateTime}
          data-testid="ribbon-insert-datetime"
        />
        <RibbonButton
          icon="barcode"
          label={t("uRibbon.insert.barcode")}
          showLabel
          accentIcon
          onClick={() => insertBarcode("CODE_128")}
          data-testid="ribbon-insert-barcode"
        />
        <RibbonButton
          icon="qrcode"
          label={t("uRibbon.insert.qrcode")}
          showLabel
          accentIcon
          onClick={() => insertBarcode("QR_CODE")}
          data-testid="ribbon-insert-qrcode"
        />
        <RibbonButton
          icon="scan"
          label={t("uRibbon.insert.decodeBarcode")}
          tooltip={t("uRibbon.insert.decodeBarcodeTip")}
          showLabel
          accentIcon
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenBarcodeDecode?.()}
          data-testid="ribbon-insert-decode-barcode"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="image"
          label={t("uRibbon.insert.image")}
          showLabel
          accentIcon
          onClick={insertImage}
          data-testid="ribbon-insert-image"
        />
        <RibbonButton
          icon="screenshot"
          label={t("uRibbon.insert.screenCapture")}
          tooltip={t("uRibbon.insert.screenCaptureTip")}
          showLabel
          accentIcon
          returnFocusToCanvas={false}
          onClick={() => actions.onOpenScreenCapture?.()}
          data-testid="ribbon-insert-screen-capture"
        />

        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="table"
              label={t("uRibbon.insert.table")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-insert-table"
            />
          )}
        >
          {(close) => (
            <>
              {TABLE_PRESETS.map((preset) => (
                <button
                  key={`${preset.rows}x${preset.cols}`}
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid={`ribbon-insert-table-${preset.rows}x${preset.cols}`}
                  onClick={() => {
                    insertTable(preset.rows, preset.cols);
                    close();
                    returnRibbonFocusToCanvas();
                  }}
                >
                  <RibbonIcon name="table" size={14} />
                  <span>
                    {t("uRibbon.insert.tablePreset", {
                      rows: preset.rows,
                      cols: preset.cols,
                    })}
                  </span>
                </button>
              ))}
              {actions.onOpenTableWizard && (
                <>
                  <hr className={popoverMenuStyles.divider} />
                  <button
                    type="button"
                    role="menuitem"
                    className={popoverMenuStyles.menuItem}
                    data-testid="ribbon-insert-table-custom"
                    onClick={() => {
                      actions.onOpenTableWizard?.();
                      close();
                    }}
                  >
                    <RibbonIcon name="layoutWizard" size={14} />
                    <span>{t("uRibbon.insert.tableCustom")}</span>
                  </button>
                </>
              )}
            </>
          )}
        </PopoverMenu>
      </div>

      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="shapes"
              label={t("uRibbon.insert.shape")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-insert-shape"
            />
          )}
        >
          {(close) =>
            SHAPE_PRESETS.map((item) => (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-insert-shape-${item.id}`}
                onClick={() => {
                  insertShape(item);
                  close();
                  returnRibbonFocusToCanvas();
                }}
              >
                <RibbonIcon name={item.icon} size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>

        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="arrowLine"
              label={t("uRibbon.insert.line")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-insert-line"
            />
          )}
        >
          {(close) =>
            LINE_PRESETS.map((item) => (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-insert-line-${item.id}`}
                onClick={() => {
                  insertLine(item.startCap, item.endCap);
                  close();
                  returnRibbonFocusToCanvas();
                }}
              >
                <RibbonIcon name={item.icon} size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="symbol"
          label={t("uRibbon.insert.symbol")}
          showLabel
          accentIcon
          returnFocusToCanvas={!actions.onOpenSymbols}
          onClick={insertSymbol}
          data-testid="ribbon-insert-symbol"
        />

        <PopoverMenu
          align="right"
          panelClassName={styles.galleryPopover}
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="frame"
              label={t("uRibbon.insert.objectFrame")}
              tooltip={t("uRibbon.insert.objectFrameTip")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-insert-object-frame"
            />
          )}
        >
          {(close) => (
            <div className={styles.frameGrid} data-testid="ribbon-object-frame-grid">
              {objectFrames.map((frame) => {
                const colors = resolveUnifiedFrameDefaults(frame, colorMode);
                const paths = frame.render({ widthMm: 36, heightMm: 20, strokeScale: 1 });
                return (
                  <button
                    key={frame.id}
                    type="button"
                    className={styles.frameTile}
                    title={t(frame.labelKey)}
                    data-testid={`ribbon-insert-frame-${frame.id}`}
                    onClick={() => {
                      insertObjectFrame(frame.id, frame.defaultStrokeMm);
                      close();
                      returnRibbonFocusToCanvas();
                    }}
                  >
                    <VectorPreview
                      viewBoxWidth={36}
                      viewBoxHeight={20}
                      paths={paths}
                      palette={{ primary: colors.primary, secondary: colors.secondary }}
                      className={styles.framePreview}
                    />
                    <span className={styles.tileLabel}>{t(frame.labelKey)}</span>
                  </button>
                );
              })}
            </div>
          )}
        </PopoverMenu>

        {capabilities.supportsStickers && (
          <PopoverMenu
            align="right"
            panelClassName={styles.galleryPopover}
            trigger={({ toggle, open }) => (
              <RibbonButton
                icon="sticker"
                label={t("uRibbon.insert.sticker")}
                showLabel
                accentIcon
                active={open}
                trailingChevron
                onClick={toggle}
                data-testid="ribbon-insert-sticker"
              />
            )}
          >
            {(close) => (
              <div>
                <div className={styles.stickerGrid} data-testid="ribbon-sticker-grid">
                  {stickers.slice(0, 16).map((sticker) => (
                    <button
                      key={sticker.id}
                      type="button"
                      className={styles.stickerBtn}
                      title={t(sticker.labelKey)}
                      data-testid={`ribbon-insert-sticker-${sticker.id}`}
                      onClick={() => {
                        insertSticker(sticker.id);
                        close();
                        returnRibbonFocusToCanvas();
                      }}
                    >
                      <VectorPreview
                        viewBoxWidth={sticker.box.width}
                        viewBoxHeight={sticker.box.height}
                        paths={sticker.paths}
                        palette={
                          colorMode === "bicolor_black_red"
                            ? sticker.bicolorPalette
                            : sticker.palette
                        }
                        width={28}
                        height={28}
                      />
                      <span className={styles.tileLabel}>{t(sticker.labelKey)}</span>
                    </button>
                  ))}
                </div>
                {actions.onOpenStickers && (
                  <div className={styles.menuFooterBtn}>
                    <button
                      type="button"
                      role="menuitem"
                      className={popoverMenuStyles.menuItem}
                      data-testid="ribbon-insert-sticker-all"
                      onClick={() => {
                        actions.onOpenStickers?.();
                        close();
                      }}
                    >
                      <RibbonIcon name="sticker" size={14} />
                      <span>{t("uRibbon.insert.stickerAll")}</span>
                    </button>
                  </div>
                )}
              </div>
            )}
          </PopoverMenu>
        )}
      </div>
    </>
  );
}
