import { useEffect, useState } from "react";
import styles from "./SequenceDialog.module.css";

export interface SequenceIntInputProps {
  readonly label: string;
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly tooltip?: string;
  readonly disabled?: boolean;
  readonly testId: string;
  readonly onChange: (value: number) => void;
}

/**
 * Controlled integer input that preserves intermediate typing (e.g. `""` or `"-"`)
 * while emitting valid clamped integers immediately for real-time previews.
 */
export function SequenceIntInput({
  label,
  value,
  min,
  max,
  tooltip,
  disabled = false,
  testId,
  onChange,
}: SequenceIntInputProps) {
  const [text, setText] = useState(() => String(value));
  const [focused, setFocused] = useState(false);

  useEffect(() => {
    if (!focused) setText(String(value));
  }, [value, focused]);

  const parseAndEmit = (raw: string, normalizeOnDone: boolean) => {
    const trimmed = raw.trim();
    if (/^[+-]?\d+$/.test(trimmed)) {
      const parsed = Number(trimmed);
      if (Number.isSafeInteger(parsed)) {
        const clamped = Math.max(min, Math.min(max, parsed));
        onChange(clamped);
        if (normalizeOnDone) setText(String(clamped));
        return;
      }
    }
    if (normalizeOnDone) setText(String(value));
  };

  return (
    <label className={styles.field} title={tooltip}>
      <span className={styles.fieldLabel}>{label}</span>
      <input
        type="number"
        className={styles.input}
        data-testid={testId}
        min={min}
        max={max}
        step={1}
        disabled={disabled}
        value={text}
        onFocus={() => setFocused(true)}
        onChange={(e) => {
          setText(e.target.value);
          parseAndEmit(e.target.value, false);
        }}
        onBlur={(e) => {
          setFocused(false);
          parseAndEmit(e.target.value, true);
        }}
      />
    </label>
  );
}
