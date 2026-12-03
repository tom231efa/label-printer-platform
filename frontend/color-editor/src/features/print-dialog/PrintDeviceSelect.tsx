import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { DeviceStatusTag, Icon } from "../../ui/index.ts";
import styles from "./PrintDeviceSelect.module.css";
import { resolvePrinterStatusTag } from "./unified-print-devices.ts";
import type { UnifiedPrintPrinter } from "./unified-print-types.ts";

export interface PrintDeviceSelectProps {
  readonly id?: string;
  readonly labelId?: string;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly selectedPrinterId: string | null;
  readonly disabled?: boolean;
  readonly testId?: string;
  readonly onSelectPrinter: (printerId: string | null) => void;
}

function findTypeaheadIndex(
  printers: readonly UnifiedPrintPrinter[],
  query: string,
  startAfterIdx: number,
): number {
  const needle = query.toLocaleLowerCase();
  if (!needle || printers.length === 0) return -1;
  const count = printers.length;
  for (let offset = 1; offset <= count; offset += 1) {
    const idx = (startAfterIdx + offset) % count;
    const candidate = printers[idx];
    if (candidate?.name.toLocaleLowerCase().startsWith(needle)) {
      return idx;
    }
  }
  return -1;
}

/**
 * Custom accessible listbox dropdown for selecting target printer with colored
 * `DeviceStatusTag` pills in both trigger and options (no parentheses).
 */
export function PrintDeviceSelect({
  id = "uprint-device-select",
  labelId,
  printers,
  selectedPrinterId,
  disabled = false,
  testId = "uprint-device-select",
  onSelectPrinter,
}: PrintDeviceSelectProps) {
  const [open, setOpen] = useState(false);
  const [activeIdx, setActiveIdx] = useState<number>(-1);
  const autoId = useId();
  const listId = `${id || autoId}-listbox`;
  const optionId = (idx: number) => `${listId}-opt-${idx}`;

  const rootRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const typeaheadRef = useRef<{ buffer: string; timer: ReturnType<typeof setTimeout> | null }>({
    buffer: "",
    timer: null,
  });

  const selectedIndex = printers.findIndex((p) => p.id === selectedPrinterId);
  const selectedPrinter = selectedIndex >= 0 ? (printers[selectedIndex] ?? null) : null;
  const selectedTag = selectedPrinter ? resolvePrinterStatusTag(selectedPrinter) : null;

  useEffect(() => {
    return () => {
      if (typeaheadRef.current.timer !== null) {
        clearTimeout(typeaheadRef.current.timer);
      }
    };
  }, []);

  useEffect(() => {
    if (disabled && open) setOpen(false);
  }, [disabled, open]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onWindowKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.defaultPrevented || e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      setOpen(false);
      triggerRef.current?.focus({ preventScroll: true });
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onWindowKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onWindowKeyDown, true);
    };
  }, [open]);

  useEffect(() => {
    if (!open || activeIdx < 0) return;
    optionRefs.current[activeIdx]?.scrollIntoView?.({ block: "nearest" });
  }, [open, activeIdx]);

  const openList = (initialIdx?: number) => {
    if (disabled || printers.length === 0) return;
    const fallback = Math.max(selectedIndex, 0);
    setActiveIdx(initialIdx !== undefined ? initialIdx : fallback);
    setOpen(true);
  };

  const commitIndex = (idx: number) => {
    const target = printers[idx];
    if (!target) return;
    setOpen(false);
    if (target.id !== selectedPrinterId) {
      onSelectPrinter(target.id);
    }
    triggerRef.current?.focus({ preventScroll: true });
  };

  const handleTypeahead = (key: string) => {
    const state = typeaheadRef.current;
    if (state.timer !== null) clearTimeout(state.timer);
    const sameRepeated =
      state.buffer.length === 1 && state.buffer.toLowerCase() === key.toLowerCase();
    const nextBuffer = sameRepeated ? key : `${state.buffer}${key}`;
    state.buffer = nextBuffer;
    state.timer = setTimeout(() => {
      state.buffer = "";
      state.timer = null;
    }, 600);

    const anchor = open ? activeIdx : selectedIndex;
    const matchIdx =
      findTypeaheadIndex(printers, nextBuffer, sameRepeated ? anchor : anchor - 1) >= 0
        ? findTypeaheadIndex(printers, nextBuffer, sameRepeated ? anchor : anchor - 1)
        : findTypeaheadIndex(printers, key, anchor);

    if (matchIdx < 0) return;
    if (open) {
      setActiveIdx(matchIdx);
    } else {
      const target = printers[matchIdx];
      if (target && target.id !== selectedPrinterId) {
        onSelectPrinter(target.id);
      }
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled || printers.length === 0) return;
    if (!open) {
      if (e.key === "ArrowDown" || e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        openList(Math.max(selectedIndex, 0));
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        openList(selectedIndex >= 0 ? selectedIndex : printers.length - 1);
        return;
      }
      if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && e.key.trim()) {
        e.preventDefault();
        handleTypeahead(e.key);
      }
      return;
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActiveIdx((prev) => Math.min(printers.length - 1, prev < 0 ? 0 : prev + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActiveIdx((prev) => Math.max(0, prev < 0 ? 0 : prev - 1));
    } else if (e.key === "Home") {
      e.preventDefault();
      setActiveIdx(0);
    } else if (e.key === "End") {
      e.preventDefault();
      setActiveIdx(printers.length - 1);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (activeIdx >= 0) commitIndex(activeIdx);
    } else if (e.key === "Tab") {
      setOpen(false);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && e.key.trim()) {
      e.preventDefault();
      handleTypeahead(e.key);
    }
  };

  return (
    <div ref={rootRef} className={styles.wrapper}>
      <button
        ref={triggerRef}
        id={id}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={open && activeIdx >= 0 ? optionId(activeIdx) : undefined}
        aria-labelledby={labelId}
        disabled={disabled}
        data-testid={testId}
        data-selected-printer-id={selectedPrinter?.id ?? ""}
        className={styles.trigger}
        onClick={() => {
          if (open) setOpen(false);
          else openList();
        }}
        onKeyDown={handleKeyDown}
      >
        <span className={styles.triggerMain}>
          {selectedPrinter && selectedTag ? (
            <>
              <span className={styles.deviceName} title={selectedPrinter.name}>
                {selectedPrinter.name}
              </span>
              <DeviceStatusTag
                label={selectedTag.label}
                tone={selectedTag.tone}
                testId="uprint-device-select-status"
              />
            </>
          ) : (
            <span className={styles.placeholder}>{t("uPrint.deviceSelect")}</span>
          )}
        </span>
        <span className={styles.caret} aria-hidden="true">
          <Icon name="chevronDown" size={12} />
        </span>
      </button>

      {open && (
        <div
          ref={listRef}
          id={listId}
          role="listbox"
          aria-labelledby={labelId}
          data-testid="uprint-device-listbox"
          className={styles.listbox}
        >
          {printers.map((printer, idx) => {
            const isSelected = printer.id === selectedPrinterId;
            const isActive = idx === activeIdx;
            const tag = resolvePrinterStatusTag(printer);
            const cls = [
              styles.option,
              isSelected ? styles.optionSelected : "",
              isActive ? styles.optionActive : "",
            ]
              .filter(Boolean)
              .join(" ");
            return (
              <button
                key={printer.id}
                ref={(el) => {
                  optionRefs.current[idx] = el;
                }}
                id={optionId(idx)}
                type="button"
                role="option"
                aria-selected={isSelected}
                data-printer-id={printer.id}
                data-testid={`uprint-device-option-${printer.id}`}
                tabIndex={-1}
                className={cls}
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => setActiveIdx(idx)}
                onClick={() => commitIndex(idx)}
              >
                <span className={styles.optionName} title={printer.name}>
                  {printer.name}
                </span>
                <DeviceStatusTag
                  label={tag.label}
                  tone={tag.tone}
                  testId={`uprint-device-option-status-${printer.id}`}
                />
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
