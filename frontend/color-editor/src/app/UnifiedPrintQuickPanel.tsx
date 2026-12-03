/**
 * 14th inspector state (Print quick settings) backed by the exact same `UnifiedPrintDraftSettings`
 * draft as `UnifiedPrintDialog`, so changes in either place are immediately visible in the other.
 */
import { coreInspectorStyles as cs, InspectorSection } from "../features/inspector/index.ts";
import {
  formatPrintDisplayLength,
  formatPrintUnitizedMmText,
  resolveCommonPrintOptionVisibility,
  resolveQuickCutUi,
  type UnifiedPrintCapabilities,
  type UnifiedPrintDraftSettings,
  type UnifiedPrintPrinter,
} from "../features/print-dialog/index.ts";
import { mapBackendModeToPrintPref } from "../host/printer-sync.ts";
import { t } from "../i18n/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import type { LengthUnit } from "../shared-mono/editor-page.ts";
import { SliderField, ToggleSwitch } from "../ui/index.ts";

export interface UnifiedPrintQuickPanelProps {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly deviceName?: string;
  readonly supplySummary?: string;
  readonly editedMediaLabel?: string | null;
  readonly unit?: LengthUnit;
  readonly pageCount?: number;
  readonly draft: UnifiedPrintDraftSettings;
  readonly onPatchDraft: (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => void;
  readonly onExitPrintMode: () => void;
  readonly onOpenPrintDialog: () => void;
}

const VC500W_MODES = ["vivid", "color"] as const;

export function UnifiedPrintQuickPanel({
  doc,
  printer,
  capabilities,
  deviceName,
  supplySummary,
  editedMediaLabel = null,
  unit = "mm",
  pageCount,
  draft,
  onPatchDraft,
  onExitPrintMode,
  onOpenPrintDialog,
}: UnifiedPrintQuickPanelProps) {
  const fields = capabilities?.fields ?? {};
  const vis = resolveCommonPrintOptionVisibility({ doc, printer, capabilities });
  const quickCut = resolveQuickCutUi({ doc, printer, capabilities, settings: draft });
  const hasOutputControls = Boolean(
    quickCut ||
      vis.showMirror ||
      vis.showReverse ||
      vis.showCollate ||
      vis.showBicolorDither ||
      vis.showDensity,
  );

  const activeVcMode = mapBackendModeToPrintPref(draft.mode);
  const isColorDefault =
    activeVcMode === "vivid" &&
    draft.brightness === 0 &&
    draft.color_balance[0] === 0 &&
    draft.color_balance[1] === 0 &&
    draft.color_balance[2] === 0;

  return (
    <div className={cs.panel} data-testid="inspector-unified-print">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("uInsp.print.title")}</h3>
        <button
          type="button"
          className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
          data-testid="unified-print-back"
          onClick={onExitPrintMode}
        >
          {t("uInsp.print.back")}
        </button>
      </div>

      <InspectorSection title={t("uInsp.print.deviceSection")} first testId="unified-print-device">
        <div className={cs.infoCard}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 6,
            }}
          >
            <span className={cs.infoPrimary} data-testid="unified-print-device-name">
              {deviceName || t("uInsp.page.noDevice")}
            </span>
            <span className={cs.badge} data-testid="unified-print-color-mode">
              {t(`colorMode.${doc.color_mode}`)}
            </span>
          </div>
          {editedMediaLabel && (
            <span className={cs.infoSub} data-testid="unified-print-edited-media">
              {t("uPrint.media.docLabel", {
                media: formatPrintUnitizedMmText(editedMediaLabel, unit),
              })}
            </span>
          )}
          {supplySummary && (
            <span className={cs.infoSub} data-testid="unified-print-supply-summary">
              {editedMediaLabel
                ? t("uPrint.media.loadedLabel", {
                    media: formatPrintUnitizedMmText(supplySummary, unit),
                  })
                : formatPrintUnitizedMmText(supplySummary, unit)}
            </span>
          )}
          <span className={cs.infoSub} data-testid="unified-print-canvas-meta">
            {t(unit === "in" ? "uInsp.print.canvasMetaIn" : "uInsp.print.canvasMeta", {
              width: formatPrintDisplayLength(doc.canvas.width_mm, unit),
              height: formatPrintDisplayLength(doc.canvas.height_mm, unit),
            })}
          </span>
          {pageCount !== undefined && (
            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <span className={cs.badge}>{t("uInsp.print.pagesCount", { count: pageCount })}</span>
            </div>
          )}
        </div>
      </InspectorSection>

      {hasOutputControls && (
        <InspectorSection title={t("uInsp.print.outputSection")} testId="unified-print-output">
          {quickCut && (
            <div className={cs.field}>
              <span className={cs.fieldLabel}>{t("uPrint.cut.label")}</span>
              <fieldset
                className={cs.segGroup}
                aria-label={t("uPrint.cut.label")}
                data-testid="unified-print-cut-mode"
              >
                {quickCut.options.map((opt) => (
                  <button
                    key={opt.value}
                    type="button"
                    className={cs.segBtn}
                    aria-pressed={quickCut.activeValue === opt.value}
                    data-testid={`unified-print-cut-${opt.value}`}
                    onClick={() => {
                      const next = quickCut.buildPatch(opt.value);
                      onPatchDraft(next.patch, next.changedField);
                    }}
                  >
                    {t(opt.labelKey)}
                  </button>
                ))}
              </fieldset>
            </div>
          )}

          {vis.showMirror && (
            <ToggleSwitch
              label={t("uInsp.print.mirror")}
              checked={draft.mirror}
              testId="unified-print-mirror"
              onChange={(mirror) => onPatchDraft({ mirror }, "mirror")}
            />
          )}

          {vis.showReverse && (
            <ToggleSwitch
              label={t("uPrint.vendor.reverseOrder")}
              checked={draft.reverse_order}
              testId="unified-print-reverse"
              onChange={(reverse_order) => onPatchDraft({ reverse_order }, "reverse_order")}
            />
          )}

          {vis.showCollate && (
            <ToggleSwitch
              label={t("uPrint.vendor.collate")}
              checked={draft.collate}
              testId="unified-print-collate"
              onChange={(collate) => onPatchDraft({ collate }, "collate")}
            />
          )}

          {vis.showBicolorDither && (
            <ToggleSwitch
              label={t("uPrint.ql.bicolorDither")}
              checked={draft.bicolor_dither}
              testId="unified-print-bicolor-dither"
              onChange={(bicolor_dither) => onPatchDraft({ bicolor_dither }, "bicolor_dither")}
            />
          )}

          {vis.showDensity && (
            <SliderField
              label={t("uPrint.vendor.density")}
              value={draft.density ?? 0}
              min={fields.density?.min ?? -5}
              max={fields.density?.max ?? 5}
              step={fields.density?.step ?? 1}
              testId="unified-print-density"
              onChange={(density) => onPatchDraft({ density }, "density")}
            />
          )}
        </InspectorSection>
      )}

      {vis.showVc500wControls && (
        <InspectorSection
          title={t("uInsp.print.colorSection")}
          testId="unified-print-color-tune"
          rightSlot={
            !isColorDefault ? (
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                data-testid="unified-print-color-reset"
                onClick={() =>
                  onPatchDraft({
                    mode: "vivid",
                    brightness: 0,
                    color_balance: [0, 0, 0],
                  })
                }
              >
                {t("print.resetColor")}
              </button>
            ) : undefined
          }
        >
          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("print.modeLabel")}</span>
            <fieldset className={cs.segGroup} aria-label={t("print.modeLabel")}>
              {VC500W_MODES.map((mode) => (
                <button
                  key={mode}
                  type="button"
                  className={cs.segBtn}
                  aria-pressed={activeVcMode === mode}
                  data-testid={`unified-print-mode-${mode}`}
                  onClick={() =>
                    onPatchDraft({ mode: mode === "color" ? "standard" : "vivid" }, "mode")
                  }
                >
                  {t(`print.mode.${mode}`)}
                </button>
              ))}
            </fieldset>
          </div>

          <SliderField
            label={t("uPrint.vc.brightness")}
            value={draft.brightness}
            min={-3}
            max={3}
            step={1}
            testId="unified-print-brightness"
            onChange={(brightness) => onPatchDraft({ brightness }, "brightness")}
          />
          <SliderField
            label={t("uPrint.vc.red")}
            value={draft.color_balance[0]}
            min={-3}
            max={3}
            step={1}
            testId="unified-print-balance-r"
            onChange={(r) =>
              onPatchDraft(
                { color_balance: [r, draft.color_balance[1], draft.color_balance[2]] },
                "color_balance",
              )
            }
          />
          <SliderField
            label={t("uPrint.vc.green")}
            value={draft.color_balance[1]}
            min={-3}
            max={3}
            step={1}
            testId="unified-print-balance-g"
            onChange={(g) =>
              onPatchDraft(
                { color_balance: [draft.color_balance[0], g, draft.color_balance[2]] },
                "color_balance",
              )
            }
          />
          <SliderField
            label={t("uPrint.vc.blue")}
            value={draft.color_balance[2]}
            min={-3}
            max={3}
            step={1}
            testId="unified-print-balance-b"
            onChange={(b) =>
              onPatchDraft(
                { color_balance: [draft.color_balance[0], draft.color_balance[1], b] },
                "color_balance",
              )
            }
          />
        </InspectorSection>
      )}

      <div style={{ padding: "12px 14px", marginTop: "auto" }}>
        <button
          type="button"
          className={`${cs.actionBtn} ${cs.primaryBtn}`}
          style={{ width: "100%" }}
          data-testid="unified-print-open-dialog"
          onClick={onOpenPrintDialog}
        >
          {t("uInsp.print.openPreview")}
        </button>
      </div>
    </div>
  );
}
