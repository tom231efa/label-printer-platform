import type { ReactNode } from "react";
import { t } from "../../../i18n/index.ts";
import {
  selectUnifiedColorMode,
  selectUnifiedInspectorTarget,
  selectUnifiedSingleSelectedObject,
  type UnifiedInspectorTargetKind,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import styles from "./CoreInspector.module.css";
import type { CorePanelBaseProps } from "./core-inspector-types.ts";
import { UnifiedDateTimeInspector } from "./UnifiedDateTimeInspector.tsx";
import { UnifiedImageInspector } from "./UnifiedImageInspector.tsx";
import { UnifiedLineInspector } from "./UnifiedLineInspector.tsx";
import { UnifiedPageInspector } from "./UnifiedPageInspector.tsx";
import { UnifiedShapeInspector } from "./UnifiedShapeInspector.tsx";
import { UnifiedTextInspector } from "./UnifiedTextInspector.tsx";

export type CoreInspectorTargetKind = "page" | "text" | "datetime" | "image" | "shape" | "line";

export function isCoreInspectorTarget(
  target: UnifiedInspectorTargetKind,
): target is CoreInspectorTargetKind {
  return (
    target === "page" ||
    target === "text" ||
    target === "datetime" ||
    target === "image" ||
    target === "shape" ||
    target === "line"
  );
}

export interface CoreInspectorPanelProps extends CorePanelBaseProps {
  /** Optional fallback renderer for extended targets handled by P3-4 / assembled in P4-4. */
  readonly renderExtended?: (target: UnifiedInspectorTargetKind) => ReactNode;
}

/**
 * Core inspector router driven by `selectUnifiedInspectorTarget`.
 * Renders Page, Text, DateTime, Image, Shape, and Line panels directly and delegates
 * extended targets (`barcode`, `symbol`, `sticker`, `frame`, `table`, `group`, `multi`)
 * to `renderExtended` when supplied.
 */
export function CoreInspectorPanel({ renderExtended, ...baseProps }: CoreInspectorPanelProps) {
  const { store } = baseProps;
  const target = useUnifiedEditorStore(selectUnifiedInspectorTarget, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const singleObject = useUnifiedEditorStore(selectUnifiedSingleSelectedObject, store);

  let content: ReactNode = null;
  if (target === "page") {
    content = <UnifiedPageInspector {...baseProps} />;
  } else if (target === "text" && singleObject?.type === "text") {
    content = <UnifiedTextInspector {...baseProps} object={singleObject} colorMode={colorMode} />;
  } else if (target === "datetime" && singleObject?.type === "datetime") {
    content = (
      <UnifiedDateTimeInspector {...baseProps} object={singleObject} colorMode={colorMode} />
    );
  } else if (target === "image" && singleObject?.type === "image") {
    content = <UnifiedImageInspector {...baseProps} object={singleObject} colorMode={colorMode} />;
  } else if (target === "shape" && singleObject?.type === "shape") {
    content = <UnifiedShapeInspector {...baseProps} object={singleObject} colorMode={colorMode} />;
  } else if (target === "line" && singleObject?.type === "line") {
    content = <UnifiedLineInspector {...baseProps} object={singleObject} colorMode={colorMode} />;
  } else if (renderExtended) {
    content = renderExtended(target);
  }

  return (
    <aside
      className={styles.asideRoot}
      aria-label={t("uInsp.ariaLabel")}
      data-testid="unified-core-inspector"
      data-inspector-target={target}
      data-color-mode={colorMode}
    >
      {content}
    </aside>
  );
}
