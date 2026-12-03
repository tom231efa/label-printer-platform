import { useEffect, useId, useState } from "react";
import { t } from "../../../i18n/index.ts";
import { coreInspectorStyles as cs } from "../core/index.ts";

export interface OptionalIntFieldProps {
  readonly label: string;
  readonly value: number | undefined;
  readonly min?: number;
  readonly max?: number;
  readonly placeholder?: string;
  readonly tooltip?: string;
  readonly disabled?: boolean;
  readonly onCommit: (value: number | undefined) => void;
  readonly testId?: string;
}

/** Optional integer field where empty input represents `undefined` (auto). */
export function OptionalIntField({
  label,
  value,
  min,
  max,
  placeholder,
  tooltip,
  disabled = false,
  onCommit,
  testId,
}: OptionalIntFieldProps) {
  const inputId = useId();
  const [draft, setDraft] = useState(() => (value === undefined ? "" : String(value)));
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    if (!editing) {
      setDraft(value === undefined ? "" : String(value));
    }
  }, [value, editing]);

  const commit = (raw: string) => {
    const trimmed = raw.trim();
    if (trimmed === "") {
      setDraft("");
      if (value !== undefined) onCommit(undefined);
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) {
      setDraft(value === undefined ? "" : String(value));
      return;
    }
    let next = Math.trunc(parsed);
    if (min !== undefined && next < min) next = min;
    if (max !== undefined && next > max) next = max;
    setDraft(String(next));
    if (next !== value) onCommit(next);
  };

  return (
    <div className={cs.field} title={tooltip}>
      <label className={cs.fieldLabel} htmlFor={inputId}>
        {label}
      </label>
      <input
        id={inputId}
        type="number"
        className={cs.input}
        data-testid={testId}
        value={draft}
        min={min}
        max={max}
        step={1}
        placeholder={placeholder ?? t("inspector.ext.auto")}
        disabled={disabled}
        onFocus={() => setEditing(true)}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={(e) => {
          setEditing(false);
          commit(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") {
            setEditing(false);
            setDraft(value === undefined ? "" : String(value));
            e.currentTarget.blur();
          }
        }}
      />
    </div>
  );
}
