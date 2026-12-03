import { useEffect, useId, useState } from "react";
import styles from "./NumberField.module.css";

export interface NumberFieldProps {
  readonly label: string;
  readonly value: number;
  readonly min?: number;
  readonly max?: number;
  readonly step?: number;
  readonly decimals?: number;
  readonly unit?: string;
  readonly disabled?: boolean;
  readonly onCommit: (value: number) => void;
  readonly testId?: string;
}

function formatNum(value: number, decimals: number): string {
  if (!Number.isFinite(value)) return "0";
  const rounded = Number(value.toFixed(decimals));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

export function NumberField({
  label,
  value,
  min,
  max,
  step = 1,
  decimals = 1,
  unit,
  disabled = false,
  onCommit,
  testId,
}: NumberFieldProps) {
  const inputId = useId();
  const [draft, setDraft] = useState(() => formatNum(value, decimals));
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    if (!editing) {
      setDraft(formatNum(value, decimals));
    }
  }, [value, decimals, editing]);

  const commit = (raw: string) => {
    const parsed = Number(raw);
    if (!Number.isFinite(parsed)) {
      setDraft(formatNum(value, decimals));
      return;
    }
    let next = parsed;
    if (min !== undefined && next < min) next = min;
    if (max !== undefined && next > max) next = max;
    const rounded = Number(next.toFixed(decimals));
    setDraft(formatNum(rounded, decimals));
    if (rounded !== Number(value.toFixed(decimals))) {
      onCommit(rounded);
    }
  };

  return (
    <div className={styles.field}>
      <label className={styles.label} htmlFor={inputId}>
        {label}
      </label>
      <div className={styles.inputWrap}>
        <input
          id={inputId}
          data-testid={testId}
          type="number"
          className={unit ? `${styles.input} ${styles.withUnit}` : styles.input}
          value={draft}
          min={min}
          max={max}
          step={step}
          disabled={disabled}
          onFocus={() => setEditing(true)}
          onChange={(e) => {
            setDraft(e.target.value);
          }}
          onBlur={(e) => {
            setEditing(false);
            commit(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.currentTarget.blur();
            } else if (e.key === "Escape") {
              setEditing(false);
              setDraft(formatNum(value, decimals));
              e.currentTarget.blur();
            }
          }}
        />
        {unit && <span className={styles.unit}>{unit}</span>}
      </div>
    </div>
  );
}
