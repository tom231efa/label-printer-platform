import type { CSSProperties } from "react";
import { ICON_PATHS, type IconName } from "../../../ui/index.ts";

/**
 * Original 20x20 stroke SVG icon paths supplementing `ui/icons/icon-paths.ts`
 * for the unified 7-tab Word-style ribbon. All paths are hand-authored geometric
 * line art in the same 1.5px stroke style (zero external icon libraries).
 */
const EXTRA_RIBBON_ICON_PATHS = {
  cut: "M6.5 14.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM6.5 5.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM6 6.8L16.5 15M16.5 5L6 13.2",
  copy: "M7 7h9v10H7zM4 13V3h9",
  paste: "M7 3.5h6v3H7zM7 5H4.5v12.5h11V5H13M7.5 10.5h5M7.5 13.5h3.5",
  draft: "M9 17.5H5V2.5h7l4 4v2M12 2.5v4h4M14 18a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM14 12.5V14l1 1",
  importFile: "M10 3v9M6.5 8.5 10 12l3.5-3.5M4 14v3h12v-3",
  exportFile: "M10 12V3M6.5 6.5 10 3l3.5 3.5M4 14v3h12v-3",
  docProps: "M5 2.5h7l4 4v11H5zM12 2.5v4h4M8 10h4M8 13.5h5",
  fontFamily: "M4 15.5 7.5 4.5 11 15.5M5.2 12h4.6M13.5 11.5h4M15.5 9.5v4",
  fontSize: "M3.5 15.5 7 5l3.5 10.5M4.7 12.2h4.6M13 15.5l2-6 2 6M13.7 13.5h2.6",
  textColor: "M6 13.5 10 4l4 9.5M7.5 10.5h5M4 16.5h12",
  strikethrough:
    "M14 6.5c0-1.6-1.7-2.5-4-2.5S6 4.9 6 6.5c0 1.2 1 2 2.8 2.4M6 13.5c0 1.6 1.7 2.5 4 2.5s4-.9 4-2.5c0-1.1-.8-1.9-2.4-2.3M3.5 10h13",
  alignJustify: "M3 5h14M3 9h14M3 13h14M3 17h14",
  group: "M3 3h6v6H3zM11 11h6v6h-6zM9 6h5v5M11 14H6V9",
  ungroup: "M3 3h6v6H3zM11 11h6v6h-6z",
  link: "M8.5 11.5a3 3 0 0 0 4.2 0l3-3a3 3 0 0 0-4.2-4.2l-1 1M11.5 8.5a3 3 0 0 0-4.2 0l-3 3a3 3 0 0 0 4.2 4.2l1-1",
  unlink:
    "M11.5 5.3l.3-.3a3 3 0 0 1 4.2 4.2l-1.8 1.8M8.5 14.7l-.3.3A3 3 0 0 1 4 10.8L5.8 9M3 3l2 2M17 17l-2-2",
  snippet: "M3.5 7.5h9v9h-9zM7.5 3.5h9v9h-4M6 12h4",
  calendar: "M3 6h14v11H3zM3 9.5h14M7 3v3M13 3v3",
  barcode: "M3 4v12M6 4v12M8.5 4v12M11 4v9M13.5 4v12M17 4v12M11 15.5v.5",
  scan: "M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4M3 10h14",
  screenshot:
    "M2.5 5.5V3h3M14.5 3h3v2.5M17.5 11.5V14h-3M5.5 14h-3v-2.5M7 17h6M10 14v3M6 7h8v4.5H6z",
  qrcode:
    "M3.5 3.5h5v5h-5zM11.5 3.5h5v5h-5zM3.5 11.5h5v5h-5zM12 12h1.5v1.5H12zM15 12h1.5v4.5H12V15h3z",
  table: "M3 4h14v12H3zM3 8h14M3 12h14M8 4v12M13 4v12",
  polygon: "M10 3l6.5 4.8-2.5 7.7H6L3.5 7.8z",
  arc: "M10 10h7a7 7 0 1 1-7-7z",
  arrowLine: "M3.5 15 16.5 5M11.5 5h5v5",
  symbol: "M5 17h3.5v-2A5.5 5.5 0 1 1 11.5 15v2H15",
  pageSize: "M3 4.5h14v11H3zM6 10h8M8 8l-2 2 2 2M12 8l2 2-2 2",
  matchDevice: "M3 7.5h14v5H3zM10 2.5v3M8.5 4 10 5.5 11.5 4M10 17.5v-3M8.5 16l1.5-1.5 1.5 1.5",
  lengthFixed: "M2.5 4v12M17.5 4v12M5 7h10v6H5z",
  lengthAuto: "M2.5 4v12M5 7h7v6H5zM14 10h3.5M15.5 8l2 2-2 2",
  margin: "M3 3h14v14H3zM6 6h8v8H6zM3 6h1.5M15.5 6H17M3 14h1.5M15.5 14H17",
  bleed: "M2.5 2.5h15v15h-15zM5.5 5.5h9v9h-9zM2.5 10h1.5M16 10h1.5M10 2.5V4M10 16v1.5",
  layoutWizard: "M2.5 6h15v8h-15zM7.5 6v8M12.5 6v8",
  mirror: "M10 2.5v15M7 6 3 10l4 4zM13 6l4 4-4 4z",
  tiling: "M3 3h6v6H3zM11 3h6v6h-6zM3 11h6v6H3zM11 11h6v6h-6z",
  solidBg: "M3.5 3.5h13v13h-13zM6 6h8v8H6z",
  tapePreview: "M2.5 5.5h15v9h-15zM10 5.5v9M13 8l2.5 2.5M12.5 11.5l3 3M5 10h2.5",
  database:
    "M10 7c3.6 0 6.5-1 6.5-2.25S13.6 2.5 10 2.5 3.5 3.5 3.5 4.75 6.4 7 10 7zM3.5 4.75v10.5c0 1.25 2.9 2.25 6.5 2.25s6.5-1 6.5-2.25V4.75M3.5 10c0 1.25 2.9 2.25 6.5 2.25s6.5-1 6.5-2.25",
  field:
    "M7 3.5c-2 0-2 1.5-2 3s0 3-2 3.5c2 .5 2 2 2 3.5s0 3 2 3M13 3.5c2 0 2 1.5 2 3s0 3 2 3.5c-2 .5-2 2-2 3.5s0 3-2 3",
  sequence: "M3.5 5h4.5M3.5 10h4.5M3.5 15h4.5M14 4v11.5M11.5 13 14 15.5l2.5-2.5",
  filter: "M3 4h14l-5.5 6.5V16l-3-1.5v-4z",
  dataDock: "M3 3.5h14v13H3zM3 11.5h14M8 11.5v5M12.5 11.5v5",
  guides: "M3 3h14M3 3v14M9 3v14M3 11h14",
  gridSpacing:
    "M4 4h.01M10 4h.01M16 4h.01M4 16h.01M10 16h.01M16 16h.01M4 10h12M6.5 7.5 4 10l2.5 2.5M13.5 7.5 16 10l-2.5 2.5",
  guideLock: "M3 8h10M8 3v10M11.5 12h5.5v5h-5.5zM12.7 12v-1.2a1.55 1.55 0 0 1 3.1 0V12",
  guideRegions: "M3 4h14v12H3zM7.5 4v12M12.5 4v12M5 8h.01M10 10h.01M15 12h.01",
  resetLayout: "M3 4h14v12H3zM7 4v12M13 4v12M9 10h2",
  fonts: "M3 15.5 6.5 4.5 10 15.5M4.2 12h4.6M14.5 8v7M11 11.5h7",
  uploadFont: "M10 13V4M6.5 7.5 10 4l3.5 3.5M4 14v2.5h12V14",
  settings:
    "M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M4.7 15.3l1.4-1.4M13.9 6.1l1.4-1.4",
  keyboard:
    "M2.5 5h15v10h-15zM5.5 8h.01M8.5 8h.01M11.5 8h.01M14.5 8h.01M5.5 10.5h.01M8.5 10.5h.01M11.5 10.5h.01M14.5 10.5h.01M7 12.8h6",
  equalWidth: "M4 5.5h12v3H4zM4 11.5h12v3H4zM2.5 4v12M17.5 4v12",
  equalHeight: "M5.5 4v12h3V4zM11.5 4v12h3V4zM4 2.5h12M4 17.5h12",
} as const;

export type ExtraRibbonIconName = keyof typeof EXTRA_RIBBON_ICON_PATHS;
export type RibbonIconName = IconName | ExtraRibbonIconName;

const ALL_PATHS: Readonly<Record<RibbonIconName, string>> = {
  ...ICON_PATHS,
  ...EXTRA_RIBBON_ICON_PATHS,
};

export interface RibbonIconProps {
  readonly name: RibbonIconName;
  readonly size?: number;
  readonly className?: string;
  readonly style?: CSSProperties;
}

export function RibbonIcon({ name, size = 16, className, style }: RibbonIconProps) {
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
      <path d={ALL_PATHS[name]} />
    </svg>
  );
}
