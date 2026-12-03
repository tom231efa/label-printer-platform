import { useId, useRef } from "react";
import styles from "./SliderField.module.css";

export interface SliderFieldProps {
  readonly label: string;
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly step?: number;
  readonly disabled?: boolean;
  readonly formatValue?: (value: number) => string;
  readonly onChangeStart?: () => void;
  readonly onChange: (value: number) => void;
  readonly onChangeEnd?: () => void;
  readonly testId?: string;
}

export function SliderField({
  label,
  value,
  min,
  max,
  step = 1,
  disabled = false,
  formatValue,
  onChangeStart,
  onChange,
  onChangeEnd,
  testId,
}: SliderFieldProps) {
  const inputId = useId();
  const draggingRef = useRef(false);

  const startDrag = () => {
    if (disabled || draggingRef.current) return;
    draggingRef.current = true;
    onChangeStart?.();
  };

  const endDrag = () => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    onChangeEnd?.();
  };

  return (
    <div className={styles.field}>
      <div className={styles.header}>
        <label htmlFor={inputId}>{label}</label>
        <span className={styles.value}>{formatValue ? formatValue(value) : String(value)}</span>
      </div>
      <input
        id={inputId}
        data-testid={testId}
        type="range"
        className={styles.range}
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        onPointerDown={startDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onBlur={endDrag}
        onKeyUp={endDrag}
        onChange={(e) => {
          const next = Number(e.target.value);
          if (Number.isFinite(next)) onChange(next);
        }}
      />
    </div>
  );
}
