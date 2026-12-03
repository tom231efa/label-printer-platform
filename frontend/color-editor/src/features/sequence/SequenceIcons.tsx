/**
 * Hand-drawn original 20x20 stroke SVG icons for the sequence & date-offset workflow.
 * Matches the platform 1.5px rounded-stroke visual style with zero external icon libraries.
 */
const SEQUENCE_ICON_PATHS = {
  sequence: "M3.5 5h4.5M3.5 10h4.5M3.5 15h4.5M14 4v11.5M11.5 13 14 15.5l2.5-2.5",
  barcodeSlice: "M3 5v10M5.5 5v10M8.5 5v6M11.5 5v6M14.5 5v10M17 5v10M8 14h4M10 12v4",
  calendarOffset: "M3.5 5.5h13v11h-13zM6.5 3.5v3M13.5 3.5v3M3.5 9h13M10 11.5v3M8.5 13h3",
  add: "M10 4.5v11M4.5 10h11",
  trash: "M4 6h12M8 6V3.5h4V6M6 6l.7 11h6.6L14 6M8.5 9v5M11.5 9v5",
  moveUp: "M10 15V5M6.5 8.5 10 5l3.5 3.5",
  moveDown: "M10 5v10M6.5 11.5 10 15l3.5-3.5",
  reset: "M4.5 9a5.5 5.5 0 1 1 1.2 4.5M4.5 4.5V9H9",
  insertField: "M5 5.5 3 10l2 4.5M15 5.5 17 10l-2 4.5M10 7v6M7 10h6",
  clock: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM10 6.5V10l2.5 1.5",
  tableFill: "M3 4h14v12H3zM3 8h14M8.5 4v12M12 10.5v3M10.5 12h3",
} as const;

export type SequenceIconName = keyof typeof SEQUENCE_ICON_PATHS;

export interface SequenceIconProps {
  readonly name: SequenceIconName;
  readonly size?: number;
  readonly className?: string;
}

export function SequenceIcon({ name, size = 15, className }: SequenceIconProps) {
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
      className={className}
    >
      <path d={SEQUENCE_ICON_PATHS[name]} />
    </svg>
  );
}
