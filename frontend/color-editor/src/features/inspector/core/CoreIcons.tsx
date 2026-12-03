import type { ButtonHTMLAttributes } from "react";
import styles from "./CoreInspector.module.css";

/**
 * Original 20x20 1.5px stroke SVG icons shared across all unified inspector panels
 * (supplements ui/icons/icon-paths.ts without modifying shared ui/).
 */
export const CORE_ICON_PATHS = {
  chevronRight: "M8 5l5 5-5 5",
  chevronDown: "M5 8l5 5 5-5",
  doubleUnderline: "M6 3.5v5a4 4 0 0 0 8 0v-5M4.5 14.5h11M4.5 17h11",
  strike: "M6 6.5c0-1.7 1.7-2.8 4-2.8s4 1 4 2.5M4 10h12M6 13.5c0 1.7 1.7 2.8 4 2.8s4-1 4-2.5",
  doubleStrike:
    "M6 5.5c0-1.4 1.7-2.3 4-2.3s4 .9 4 2.1M4 8.8h12M4 11.4h12M6 14.5c0 1.4 1.7 2.3 4 2.3s4-.9 4-2.1",
  alignJustify: "M3 5h14M3 9h14M3 13h14M3 17h14",
  valignTop: "M3 3.5h14M10 6.5v10M7 9.5l3-3 3 3",
  valignMiddle: "M3 10h14M10 3v5M7.5 5.5L10 8l2.5-2.5M10 17v-5M7.5 14.5L10 12l2.5 2.5",
  valignBottom: "M3 16.5h14M10 3.5v10M7 10.5l3 3 3-3",
  link: "M8.5 11.5l3-3M6.5 13.5l-1.5 1.5a2.8 2.8 0 0 1-4-4L3 9M13.5 6.5l1.5-1.5a2.8 2.8 0 0 1 4 4L17 11",
  unlink:
    "M8.5 11.5l3-3M7 14l-1.5 1.5a2.8 2.8 0 0 1-4-4L3 10M13 6l1.5-1.5a2.8 2.8 0 0 1 4 4L17 10M5 5l2 2M13 13l2 2",
  fieldInsert:
    "M6 4.5C4.8 4.5 4.5 5.2 4.5 6.2v2.1c0 .8-.5 1.7-1.5 1.7 1 0 1.5.9 1.5 1.7v2.1c0 1 .3 1.7 1.5 1.7M14 4.5c1.2 0 1.5.7 1.5 1.7v2.1c0 .8.5 1.7 1.5 1.7-1 0-1.5.9-1.5 1.7v2.1c0 1-.3 1.7-1.5 1.7M10 7.5v5M7.5 10h5",
  clock: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM10 6.5v4l2.8 1.6",
  group: "M3 5h6v6H3zM11 9h6v6h-6zM2 3h16v14H2z",
  ungroup: "M3 4h6v6H3zM11 10h6v6h-6zM13 4h4v4M3 12v4h4",
  enterGroup: "M3 4h14v12H3zM8 10h6M11.5 7.5 14 10l-2.5 2.5",
  equalWidth: "M4 5v10M16 5v10M6.5 10h7M8.5 8 6.5 10l2 2M11.5 8l2 2-2 2",
  equalHeight: "M5 4h10M5 16h10M10 6.5v7M8 8.5 10 6.5l2 2M8 11.5l2 2 2-2",
  fitArea: "M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4M7 7h6v6H7z",
  tableMerge: "M3 4h14v12H3zM3 10h14M10 10v6M7.5 7h5",
  tableSplit: "M3 4h14v12H3zM3 10h14M10 4v12",
  barcodeSeq: "M3 5v10M6 5v10M9 5v6M12 5v6M16 11v6M13.5 14h5",
  symbol: "M10 3l2.2 4.5 5 .7-3.6 3.5.9 5-4.5-2.4-4.5 2.4.9-5L2.8 8.2l5-.7z",
  plus: "M10 4v12M4 10h12",
  minus: "M4 10h12",
  info: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM10 9v4.5M10 6.5h.01",
  saveDefault:
    "M5 3.5h10a1 1 0 0 1 1 1v12l-6-3.4L4 16.5v-12a1 1 0 0 1 1-1zM7.6 8.8l1.6 1.6 3.2-3.2",
  resetDefault: "M4.5 10a5.5 5.5 0 1 0 1.6-3.9L4.5 7.7M4.5 4.2v3.5H8",
  uploadFont: "M10 13V4M6.5 7.5 10 4l3.5 3.5M4 14v2.5h12V14",
  fonts: "M3 15.5 6.5 4.5 10 15.5M4.2 12h4.6M14.5 8v7M11 11.5h7",
} as const;

export type CoreIconName = keyof typeof CORE_ICON_PATHS;

export interface CoreIconProps {
  readonly name: CoreIconName;
  readonly size?: number;
  readonly className?: string;
}

export function CoreIcon({ name, size = 14, className }: CoreIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <path d={CORE_ICON_PATHS[name]} />
    </svg>
  );
}

export interface CoreIconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  readonly icon: CoreIconName;
  readonly label: string;
  readonly active?: boolean;
  readonly compact?: boolean;
}

export function CoreIconButton({
  icon,
  label,
  active = false,
  compact = false,
  className,
  title,
  ...rest
}: CoreIconButtonProps) {
  const classes = [styles.iconToggle, compact ? styles.iconToggleCompact : "", className ?? ""]
    .filter(Boolean)
    .join(" ");

  return (
    <button
      type="button"
      className={classes}
      aria-label={label}
      aria-pressed={active || undefined}
      title={title ?? label}
      {...rest}
    >
      <CoreIcon name={icon} size={compact ? 13 : 15} />
    </button>
  );
}
