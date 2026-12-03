import {
  type ChangeEvent,
  type KeyboardEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import type { TapePreviewState } from "../../shared-mono/editor-tape-preview.ts";
import styles from "./InlineTextOverlay.module.css";
import {
  computeInlineEditorGeometry,
  computeInlineEditorStyle,
  getInlineTargetBoxInfo,
  getInlineTargetInitialText,
  normalizeInlineTextValue,
  type UnifiedInlineTextTarget,
} from "./inline-text-logic.ts";

export interface InlineTextOverlayProps {
  readonly document: UnifiedDocument;
  readonly target: UnifiedInlineTextTarget;
  readonly panX: number;
  readonly panY: number;
  readonly zoom: number;
  readonly pxPerMm: number;
  readonly tapePreview: TapePreviewState | null;
  readonly onCommit: (target: UnifiedInlineTextTarget, nextText: string) => void;
  readonly onCancel: () => void;
  readonly onError?: (message: string) => void;
}

export function InlineTextOverlay({
  document: doc,
  target,
  panX,
  panY,
  zoom,
  pxPerMm,
  tapePreview,
  onCommit,
  onCancel,
  onError,
}: InlineTextOverlayProps) {
  const initialText = getInlineTargetInitialText(doc, target);
  const [value, setValue] = useState(initialText);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const closedRef = useRef(false);

  const boxInfo = getInlineTargetBoxInfo(doc, target);

  const autoGrow = useCallback(() => {
    const el = textareaRef.current;
    if (!el) return;
    if (el.scrollWidth > el.clientWidth) {
      el.style.width = `${String(el.scrollWidth + 8)}px`;
    }
    if (el.scrollHeight > el.clientHeight) {
      el.style.height = `${String(el.scrollHeight + 4)}px`;
    }
  }, []);

  useEffect(() => {
    closedRef.current = false;
    setValue(getInlineTargetInitialText(doc, target));
  }, [doc, target]);

  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.focus();
    el.select();
    autoGrow();
  }, [autoGrow]);

  const commitCurrent = useCallback(() => {
    if (closedRef.current) return;
    const normalized = normalizeInlineTextValue(value);
    if (!normalized.ok) {
      onError?.(t(normalized.errorKey));
      return;
    }
    closedRef.current = true;
    if (target.kind === "text" && normalized.value === initialText) {
      onCancel();
      return;
    }
    if (target.kind === "table-cell-empty" && normalized.value.length === 0) {
      onCancel();
      return;
    }
    onCommit(target, normalized.value);
  }, [initialText, onCancel, onCommit, onError, target, value]);

  const cancelCurrent = useCallback(() => {
    if (closedRef.current) return;
    closedRef.current = true;
    onCancel();
  }, [onCancel]);

  if (!boxInfo) return null;

  const geom = computeInlineEditorGeometry(boxInfo, doc, { panX, panY, zoom, pxPerMm });
  const computed = computeInlineEditorStyle(boxInfo, doc.color_mode, tapePreview);

  const handleChange = (e: ChangeEvent<HTMLTextAreaElement>) => {
    setValue(e.target.value);
    requestAnimationFrame(autoGrow);
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      cancelCurrent();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      commitCurrent();
    }
  };

  const handleBlur = () => {
    if (!closedRef.current) {
      commitCurrent();
    }
  };

  const textAlign =
    boxInfo.align === "right" ? "right" : boxInfo.align === "center" ? "center" : "left";

  return (
    <textarea
      ref={textareaRef}
      data-testid="unified-inline-text-editor"
      className={`${styles.textarea} ${computed.isDarkSurface ? styles.darkSurface : ""}`}
      aria-label={t("canvas.inlineText.aria")}
      spellCheck={false}
      value={value}
      onChange={handleChange}
      onKeyDown={handleKeyDown}
      onBlur={handleBlur}
      onMouseDown={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.stopPropagation()}
      style={{
        left: geom.left,
        top: geom.top,
        width: geom.width,
        height: geom.height,
        fontSize: geom.fontSizePx,
        lineHeight: boxInfo.line_height || 1.2,
        fontFamily: computed.fontFamily,
        fontWeight: boxInfo.bold ? 700 : 400,
        fontStyle: boxInfo.italic ? "italic" : "normal",
        textAlign,
        whiteSpace: boxInfo.wrap_text ? "pre-wrap" : "pre",
        backgroundColor: computed.backgroundColor,
        color: computed.color,
        caretColor: computed.caretColor,
        borderColor: computed.borderColor,
        boxShadow: computed.boxShadow,
        transform: geom.rotationDeg ? `rotate(${String(geom.rotationDeg)}deg)` : undefined,
      }}
    />
  );
}
