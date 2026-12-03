import type { CSSProperties } from "react";
import { ICON_PATHS, type IconName } from "../../ui/index.ts";

/**
 * Hand-drawn original 20x20 stroke SVG icons (1.5px stroke style) for the data merge workflow.
 * Zero external icon libraries; matches `ui/icons/icon-paths.ts`.
 */
const DATA_MERGE_EXTRA_PATHS = {
  database:
    "M10 7c3.6 0 6.5-1 6.5-2.25S13.6 2.5 10 2.5 3.5 3.5 3.5 4.75 6.4 7 10 7zM3.5 4.75v10.5c0 1.25 2.9 2.25 6.5 2.25s6.5-1 6.5-2.25V4.75M3.5 10c0 1.25 2.9 2.25 6.5 2.25s6.5-1 6.5-2.25",
  table: "M3 4h14v12H3zM3 8h14M3 12h14M8 4v12M13 4v12",
  dataDock: "M3 3.5h14v13H3zM3 11.5h14M8 11.5v5M12.5 11.5v5",
  importFile: "M10 3v9M6.5 8.5 10 12l3.5-3.5M4 14v3h12v-3",
  exportFile: "M10 12V3M6.5 6.5 10 3l3.5 3.5M4 14v3h12v-3",
  field:
    "M7 3.5c-2 0-2 1.5-2 3s0 3-2 3.5c2 .5 2 2 2 3.5s0 3 2 3M13 3.5c2 0 2 1.5 2 3s0 3 2 3.5c-2 .5-2 2-2 3.5s0 3-2 3",
  autoMatch: "M3.5 5.5h5v3h-5zM11.5 11.5h5v3h-5zM8.5 7h3l2 4.5M12 10.5l1.5 1 1-1.5",
  filter: "M3 4h14l-5.5 6.5V16l-3-1.5v-4z",
  sortAsc: "M6 15V5M3.5 7.5 6 5l2.5 2.5M11 6h5M11 10h4M11 14h2.5",
  sortDesc: "M6 5v10M3.5 12.5 6 15l2.5-2.5M11 6h5M11 10h4M11 14h2.5",
  rowAdd: "M3 4.5h14v4H3zM3 11.5h8M14 10v6M11 13h6",
  colAdd: "M4.5 3v14h4V3zM11.5 3v8M10 14h6M13 11v6",
  seqFill: "M4 5.5h4.5M4 10h4.5M4 14.5h4.5M14 4v11.5M11.5 13 14 15.5l2.5-2.5",
  clean: "M4 16h12M6 13.5l5.5-9.5 3.5 2-5.5 9.5zM10.5 6l3.5 2",
  joint: "M3.5 6.5h4v7h-4zM12.5 6.5h4v7h-4zM7.5 10h5M10 7.5v5",
  chevronLeft: "M12 5l-5 5 5 5",
  chevronRight: "M8 5l5 5-5 5",
  chevronUp: "M5 12l5-5 5 5",
  externalLink: "M11 4h5v5M16 4l-7 7M14 11.5v4.5H4V6h4.5",
  warn: "M10 3.5 17 16H3zM10 8v4M10 14h.01",
  plus: "M10 4.5v11M4.5 10h11",
} as const;

export type DataMergeIconName = IconName | keyof typeof DATA_MERGE_EXTRA_PATHS;

const MERGED_PATHS: Readonly<Record<DataMergeIconName, string>> = {
  ...ICON_PATHS,
  ...DATA_MERGE_EXTRA_PATHS,
};

export interface DataMergeIconProps {
  readonly name: DataMergeIconName;
  readonly size?: number;
  readonly className?: string;
  readonly style?: CSSProperties;
}

export function DataMergeIcon({ name, size = 15, className, style }: DataMergeIconProps) {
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
      style={{ flexShrink: 0, display: "inline-block", verticalAlign: "middle", ...style }}
    >
      <path d={MERGED_PATHS[name]} />
    </svg>
  );
}
