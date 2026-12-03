import { type KeyboardEvent, type ReactNode, useId } from "react";
import styles from "./ToggleSwitch.module.css";

export interface ToggleSwitchProps {
  readonly label: string;
  readonly labelSuffix?: ReactNode;
  readonly checked: boolean;
  readonly onChange: (checked: boolean) => void;
  readonly disabled?: boolean;
  readonly tooltip?: string;
  readonly id?: string;
  readonly testId?: string;
  readonly className?: string;
}

export function ToggleSwitch({
  label,
  labelSuffix,
  checked,
  onChange,
  disabled = false,
  tooltip,
  id,
  testId,
  className,
}: ToggleSwitchProps) {
  const autoId = useId();
  const switchId = id ?? autoId;
  const labelId = `${switchId}-label`;

  const handleToggle = () => {
    if (disabled) return;
    onChange(!checked);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) {
        onChange(!checked);
      }
    }
  };

  const rowClass = [styles.row, disabled ? styles.disabled : "", className ?? ""]
    .filter(Boolean)
    .join(" ");

  return (
    <label className={rowClass} htmlFor={switchId} title={tooltip}>
      {labelSuffix ? (
        <span className={styles.labelGroup}>
          <span id={labelId} className={styles.labelInline}>
            {label}
          </span>
          {labelSuffix}
        </span>
      ) : (
        <span id={labelId} className={styles.label}>
          {label}
        </span>
      )}
      <button
        id={switchId}
        type="button"
        role="switch"
        aria-checked={checked}
        aria-labelledby={labelId}
        disabled={disabled}
        data-testid={testId}
        className={styles.track}
        onClick={handleToggle}
        onKeyDown={handleKeyDown}
      >
        <span className={styles.thumb} aria-hidden="true" />
      </button>
    </label>
  );
}
