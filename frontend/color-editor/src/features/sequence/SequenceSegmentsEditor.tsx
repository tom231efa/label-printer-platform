import { t } from "../../i18n/index.ts";
import {
  type SequenceSegmentSpec,
  UNIFIED_SEQUENCE_RADICES,
  UNIFIED_SEQUENCE_SEGMENT_KINDS,
  type UnifiedSequenceRadix,
  type UnifiedSequenceSegmentKind,
} from "../../model/index.ts";
import { ToggleSwitch } from "../../ui/index.ts";
import styles from "./SequenceDialog.module.css";
import { SequenceIcon } from "./SequenceIcons.tsx";
import { SequenceIntInput } from "./SequenceIntInput.tsx";
import { createSequenceSegment, MAX_SEQUENCE_SEGMENTS } from "./sequence-helpers.ts";

export interface SequenceSegmentsEditorProps {
  readonly segments: readonly SequenceSegmentSpec[];
  readonly onChange: (next: SequenceSegmentSpec[]) => void;
}

export function SequenceSegmentsEditor({ segments, onChange }: SequenceSegmentsEditorProps) {
  const canAdd = segments.length < MAX_SEQUENCE_SEGMENTS;
  const canDelete = segments.length > 1;

  const updateSegment = (index: number, nextSeg: SequenceSegmentSpec) => {
    const copy = segments.map((item, i) => (i === index ? nextSeg : item));
    onChange(copy);
  };

  const handleKindChange = (index: number, kind: UnifiedSequenceSegmentKind) => {
    updateSegment(index, createSequenceSegment(kind));
  };

  const handleAdd = () => {
    if (!canAdd) return;
    onChange([...segments, createSequenceSegment("numeric")]);
  };

  const handleDelete = (index: number) => {
    if (!canDelete) return;
    onChange(segments.filter((_, i) => i !== index));
  };

  const handleMove = (index: number, delta: -1 | 1) => {
    const target = index + delta;
    if (target < 0 || target >= segments.length) return;
    const copy = [...segments];
    const [moved] = copy.splice(index, 1);
    if (!moved) return;
    copy.splice(target, 0, moved);
    onChange(copy);
  };

  return (
    <div className={styles.section} data-testid="seq-segments-editor">
      <div className={styles.sectionHead}>
        <span className={styles.sectionTitle}>{t("uSeq.segListTitle")}</span>
        <div className={styles.btnGroup}>
          <span className={styles.mutedText} data-testid="seq-seg-count">
            {t("uSeq.segCount", { count: segments.length })}
          </span>
          <button
            type="button"
            className={`${styles.btn} ${styles.compactBtn}`}
            disabled={!canAdd}
            data-testid="seq-seg-add"
            onClick={handleAdd}
          >
            <SequenceIcon name="add" size={13} />
            <span>{t("uSeq.segAdd")}</span>
          </button>
        </div>
      </div>

      <div className={styles.segmentList}>
        {segments.map((seg, idx) => (
          <div
            key={`seg-${String(idx)}-${seg.kind}`}
            className={styles.segmentCard}
            data-testid={`seq-seg-${String(idx)}`}
          >
            <div className={styles.segmentHead}>
              <div className={styles.segmentMeta}>
                <span className={styles.segmentBadge}>{t("uSeq.segItem", { index: idx + 1 })}</span>
                <select
                  className={styles.segmentKindSelect}
                  aria-label={t("uSeq.segKind")}
                  data-testid={`seq-seg-${String(idx)}-kind`}
                  value={seg.kind}
                  onChange={(e) =>
                    handleKindChange(idx, e.target.value as UnifiedSequenceSegmentKind)
                  }
                >
                  {UNIFIED_SEQUENCE_SEGMENT_KINDS.map((kind) => (
                    <option key={kind} value={kind}>
                      {t(`uSeq.segKind.${kind}`)}
                    </option>
                  ))}
                </select>
              </div>

              <div className={styles.btnGroup}>
                <button
                  type="button"
                  className={styles.iconBtn}
                  title={t("uSeq.segMoveUp")}
                  aria-label={t("uSeq.segMoveUp")}
                  disabled={idx === 0}
                  data-testid={`seq-seg-${String(idx)}-up`}
                  onClick={() => handleMove(idx, -1)}
                >
                  <SequenceIcon name="moveUp" size={13} />
                </button>
                <button
                  type="button"
                  className={styles.iconBtn}
                  title={t("uSeq.segMoveDown")}
                  aria-label={t("uSeq.segMoveDown")}
                  disabled={idx === segments.length - 1}
                  data-testid={`seq-seg-${String(idx)}-down`}
                  onClick={() => handleMove(idx, 1)}
                >
                  <SequenceIcon name="moveDown" size={13} />
                </button>
                <button
                  type="button"
                  className={styles.iconBtn}
                  title={t("uSeq.segDelete")}
                  aria-label={t("uSeq.segDelete")}
                  disabled={!canDelete}
                  data-testid={`seq-seg-${String(idx)}-delete`}
                  onClick={() => handleDelete(idx)}
                >
                  <SequenceIcon name="trash" size={13} />
                </button>
              </div>
            </div>

            {seg.kind === "string" && (
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("uSeq.segText")}</span>
                <input
                  type="text"
                  className={styles.input}
                  maxLength={255}
                  data-testid={`seq-seg-${String(idx)}-text`}
                  value={seg.text}
                  onChange={(e) => updateSegment(idx, { ...seg, text: e.target.value })}
                />
              </label>
            )}

            {seg.kind === "newline" && (
              <span className={styles.newlineNote} data-testid={`seq-seg-${String(idx)}-newline`}>
                {t("uSeq.segNewlineNote")}
              </span>
            )}

            {seg.kind === "alphabetic" && (
              <div className={styles.grid4}>
                <label className={styles.field}>
                  <span className={styles.fieldLabel}>{t("uSeq.start")}</span>
                  <input
                    type="text"
                    className={`${styles.input} ${styles.monoInput}`}
                    maxLength={32}
                    spellCheck={false}
                    data-testid={`seq-seg-${String(idx)}-alpha-start`}
                    value={seg.alpha_start}
                    onChange={(e) => updateSegment(idx, { ...seg, alpha_start: e.target.value })}
                  />
                </label>
                <SequenceIntInput
                  label={t("uSeq.step")}
                  value={seg.step}
                  min={-999_999}
                  max={999_999}
                  testId={`seq-seg-${String(idx)}-step`}
                  onChange={(step) => updateSegment(idx, { ...seg, step })}
                />
                <SequenceIntInput
                  label={t("uSeq.repeat")}
                  value={seg.repeat}
                  min={1}
                  max={10_000}
                  tooltip={t("uSeq.repeatTip")}
                  testId={`seq-seg-${String(idx)}-repeat`}
                  onChange={(repeat) => updateSegment(idx, { ...seg, repeat })}
                />
                <label className={styles.field} title={t("uSeq.limitTip")}>
                  <span className={styles.fieldLabel}>{t("uSeq.limit")}</span>
                  <input
                    type="text"
                    className={`${styles.input} ${styles.monoInput}`}
                    maxLength={32}
                    placeholder={t("uSeq.limitPlaceholder")}
                    spellCheck={false}
                    data-testid={`seq-seg-${String(idx)}-limit`}
                    value={seg.limit}
                    onChange={(e) => updateSegment(idx, { ...seg, limit: e.target.value })}
                  />
                </label>
              </div>
            )}

            {seg.kind === "numeric" && (
              <>
                <div className={styles.grid4}>
                  <label className={styles.field}>
                    <span className={styles.fieldLabel}>{t("uSeq.segRadix")}</span>
                    <select
                      className={styles.select}
                      data-testid={`seq-seg-${String(idx)}-radix`}
                      value={String(seg.radix)}
                      onChange={(e) => {
                        const radix = Number(e.target.value) as UnifiedSequenceRadix;
                        updateSegment(idx, {
                          ...seg,
                          radix,
                          ...(radix !== 10 ? { format: "", thousand_sep: false } : {}),
                        });
                      }}
                    >
                      {UNIFIED_SEQUENCE_RADICES.map((r) => (
                        <option key={r} value={String(r)}>
                          {t(`uSeq.segRadix.${String(r)}`)}
                        </option>
                      ))}
                    </select>
                  </label>

                  {seg.radix === 10 ? (
                    <SequenceIntInput
                      label={t("uSeq.start")}
                      value={seg.start}
                      min={-999_999_999}
                      max={999_999_999}
                      testId={`seq-seg-${String(idx)}-start`}
                      onChange={(start) =>
                        updateSegment(idx, { ...seg, start, start_text: String(start) })
                      }
                    />
                  ) : (
                    <label className={styles.field}>
                      <span className={styles.fieldLabel}>{t("uSeq.start")}</span>
                      <input
                        type="text"
                        className={`${styles.input} ${styles.monoInput}`}
                        maxLength={18}
                        spellCheck={false}
                        data-testid={`seq-seg-${String(idx)}-start-text`}
                        value={seg.start_text}
                        onChange={(e) => updateSegment(idx, { ...seg, start_text: e.target.value })}
                      />
                    </label>
                  )}

                  <SequenceIntInput
                    label={t("uSeq.step")}
                    value={seg.step}
                    min={-999_999}
                    max={999_999}
                    testId={`seq-seg-${String(idx)}-step`}
                    onChange={(step) => updateSegment(idx, { ...seg, step })}
                  />

                  <SequenceIntInput
                    label={t("uSeq.digits")}
                    value={seg.digits}
                    min={0}
                    max={16}
                    tooltip={t("uSeq.digitsTip")}
                    testId={`seq-seg-${String(idx)}-digits`}
                    onChange={(digits) => updateSegment(idx, { ...seg, digits })}
                  />
                </div>

                <div className={seg.radix === 10 ? styles.grid3 : styles.grid2}>
                  <SequenceIntInput
                    label={t("uSeq.repeat")}
                    value={seg.repeat}
                    min={1}
                    max={10_000}
                    tooltip={t("uSeq.repeatTip")}
                    testId={`seq-seg-${String(idx)}-repeat`}
                    onChange={(repeat) => updateSegment(idx, { ...seg, repeat })}
                  />
                  <label className={styles.field} title={t("uSeq.limitTip")}>
                    <span className={styles.fieldLabel}>{t("uSeq.limit")}</span>
                    <input
                      type="text"
                      className={`${styles.input} ${styles.monoInput}`}
                      maxLength={32}
                      placeholder={t("uSeq.limitPlaceholder")}
                      spellCheck={false}
                      data-testid={`seq-seg-${String(idx)}-limit`}
                      value={seg.limit}
                      onChange={(e) => updateSegment(idx, { ...seg, limit: e.target.value })}
                    />
                  </label>
                  {seg.radix === 10 && (
                    <label className={styles.field} title={t("uSeq.formatTip")}>
                      <span className={styles.fieldLabel}>{t("uSeq.format")}</span>
                      <input
                        type="text"
                        className={`${styles.input} ${styles.monoInput}`}
                        maxLength={255}
                        placeholder={t("uSeq.formatPlaceholder")}
                        spellCheck={false}
                        data-testid={`seq-seg-${String(idx)}-format`}
                        value={seg.format}
                        onChange={(e) => updateSegment(idx, { ...seg, format: e.target.value })}
                      />
                    </label>
                  )}
                </div>

                <div className={styles.switchGrid}>
                  <ToggleSwitch
                    label={t("uSeq.zeroFill")}
                    checked={seg.zero_fill}
                    tooltip={t("uSeq.zeroFillTip")}
                    testId={`seq-seg-${String(idx)}-zero-fill`}
                    onChange={(zero_fill) => updateSegment(idx, { ...seg, zero_fill })}
                  />
                  {seg.radix === 10 && (
                    <ToggleSwitch
                      label={t("uSeq.thousandSep")}
                      checked={seg.thousand_sep}
                      tooltip={t("uSeq.thousandSepTip")}
                      testId={`seq-seg-${String(idx)}-thousand-sep`}
                      onChange={(thousand_sep) => updateSegment(idx, { ...seg, thousand_sep })}
                    />
                  )}
                </div>
              </>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
