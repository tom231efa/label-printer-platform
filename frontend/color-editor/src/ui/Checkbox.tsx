import { type InputHTMLAttributes, type Ref, useCallback, useEffect, useRef } from "react";
import styles from "./Checkbox.module.css";

export interface CheckboxProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "ref"> {
  readonly indeterminate?: boolean;
  readonly inputRef?: Ref<HTMLInputElement>;
}

/**
 * Shared square checkbox for multi-select rows, mark-all headers, and dialogs.
 * Synchronizes the DOM `indeterminate` property and exposes `data-state`.
 */
export function Checkbox({
  indeterminate = false,
  checked = false,
  className,
  inputRef,
  ...rest
}: CheckboxProps) {
  const localRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (localRef.current) {
      localRef.current.indeterminate = indeterminate;
    }
  }, [indeterminate]);

  const setRefs = useCallback(
    (el: HTMLInputElement | null) => {
      localRef.current = el;
      if (el) {
        el.indeterminate = indeterminate;
      }
      if (typeof inputRef === "function") {
        inputRef(el);
      } else if (inputRef) {
        (inputRef as { current: HTMLInputElement | null }).current = el;
      }
    },
    [indeterminate, inputRef],
  );

  const state = indeterminate ? "indeterminate" : checked ? "checked" : "unchecked";
  const mergedClass = [styles.checkbox, className ?? ""].filter(Boolean).join(" ");

  return (
    <input
      ref={setRefs}
      type="checkbox"
      checked={checked}
      className={mergedClass}
      data-state={state}
      {...rest}
    />
  );
}
