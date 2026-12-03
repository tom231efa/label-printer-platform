import { t } from "../../../i18n/index.ts";
import type {
  UnifiedDateTimeObject,
  UnifiedLineObject,
  UnifiedShapeObject,
  UnifiedTextObject,
} from "../../../model/index.ts";
import { CoreIconButton } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";

export type DefaultableInspectorObject =
  | UnifiedTextObject
  | UnifiedDateTimeObject
  | UnifiedShapeObject
  | UnifiedLineObject;

export interface ObjectDefaultsActionsProps {
  readonly object: DefaultableInspectorObject;
  readonly onSaveObjectAsDefault?: (object: DefaultableInspectorObject) => void;
  readonly onResetObjectDefaults?: (objectType: DefaultableInspectorObject["type"]) => void;
}

/**
 * Compact header icon buttons for saving the selected object's style as user defaults
 * and resetting that category back to built-in defaults.
 */
export function ObjectDefaultsActions({
  object,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
}: ObjectDefaultsActionsProps) {
  if (!onSaveObjectAsDefault && !onResetObjectDefaults) return null;

  return (
    <div className={styles.btnRow}>
      {onSaveObjectAsDefault && (
        <CoreIconButton
          icon="saveDefault"
          label={t("uInsp.defaults.saveTip")}
          compact
          data-testid="inspector-defaults-save"
          onClick={() => onSaveObjectAsDefault(object)}
        />
      )}
      {onResetObjectDefaults && (
        <CoreIconButton
          icon="resetDefault"
          label={t("uInsp.defaults.resetTip")}
          compact
          data-testid="inspector-defaults-reset"
          onClick={() => onResetObjectDefaults(object.type)}
        />
      )}
    </div>
  );
}
