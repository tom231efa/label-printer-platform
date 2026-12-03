import type { UnifiedObject, UnifiedTableCellKind } from "../../model/index.ts";
import { Icon, type IconName } from "../../ui/index.ts";

/**
 * Original 20x20 geometric stroke SVG paths for unified layer tree icons that do not exist
 * in `ui/icons/icon-paths.ts`. Matches the 1.5px stroke style used across the editor.
 */
const LAYER_ICON_PATHS = {
  chevronRight: "M8 5l5 5-5 5",
  chevronDown: "M5 8l5 5 5-5",
  folderOpen: "M3 6h5l2 2h7v2.5M3 6v10h12.5l1.5-5.5H5.5L3 16",
  folderClosed: "M3 5h5l2 2h7v9H3z",
  groupCreate:
    "M3 3h3M3 3v3M17 3h-3M17 3v3M3 17h3M3 17v-3M17 17h-3M17 17v-3M6.5 6.5h4.5v4.5H6.5zM9 9h4.5v4.5H9z",
  groupUngroup: "M3.5 3.5h5v5h-5zM11.5 11.5h5v5h-5zM12 5h4.5v3M8 15H3.5v-3",
  groupExit: "M12 5 7 10l5 5M7 10h9",
  datetime: "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM10 6.5V10l2.5 1.5",
  barcode: "M3.5 5v10M6 5v10M8.5 5v8M11 5v10M14 5v8M16.5 5v10",
  symbol: "M10 3l1.9 5.1L17 10l-5.1 1.9L10 17l-1.9-5.1L3 10l5.1-1.9z",
  table: "M3 4h14v12H3zM3 8.5h14M3 12.5h14M8 4v12M12.5 4v12",
  tableCell: "M3.5 4.5h13v11h-13zM3.5 10h13M10 4.5v11",
  polygon: "M10 3l6 4.5-2.3 7.5H6.3L4 7.5z",
  arc: "M4.5 14.5A7 7 0 0 1 15.5 6M15.5 6L10 14.5",
  ellipse: "M10 5a7 5 0 1 0 0 10 7 5 0 0 0 0-10z",
  collapseLeft: "M12.5 5.5 8 10l4.5 4.5M5 4v12",
  expandRight: "M7.5 5.5 12 10l-4.5 4.5M15 4v12",
} as const;

export type CustomLayerIconName = keyof typeof LAYER_ICON_PATHS;

export interface CustomLayerIconProps {
  readonly name: CustomLayerIconName;
  readonly size?: number;
  readonly className?: string;
}

export function CustomLayerIcon({ name, size = 15, className }: CustomLayerIconProps) {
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
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d={LAYER_ICON_PATHS[name]} />
    </svg>
  );
}

const SHARED_OBJECT_ICON_MAP: Partial<Readonly<Record<UnifiedObject["type"], IconName>>> = {
  text: "text",
  image: "image",
  line: "line",
  sticker: "sticker",
  frame: "frame",
};

export function LayerObjectIcon({
  object,
  size = 14,
  className,
}: {
  readonly object: UnifiedObject;
  readonly size?: number;
  readonly className?: string;
}) {
  if (object.type === "shape") {
    switch (object.shape_kind) {
      case "rect":
        return (
          <Icon
            name={object.radius_mm > 0 ? "roundRect" : "rect"}
            size={size}
            className={className}
          />
        );
      case "ellipse":
        return <CustomLayerIcon name="ellipse" size={size} className={className} />;
      case "polygon":
        return object.star ? (
          <Icon name="star" size={size} className={className} />
        ) : (
          <CustomLayerIcon name="polygon" size={size} className={className} />
        );
      case "arc":
        return <CustomLayerIcon name="arc" size={size} className={className} />;
    }
  }
  if (object.type === "datetime") {
    return <CustomLayerIcon name="datetime" size={size} className={className} />;
  }
  if (object.type === "barcode") {
    return <CustomLayerIcon name="barcode" size={size} className={className} />;
  }
  if (object.type === "symbol") {
    return <CustomLayerIcon name="symbol" size={size} className={className} />;
  }
  const shared = SHARED_OBJECT_ICON_MAP[object.type] ?? "shapes";
  return <Icon name={shared} size={size} className={className} />;
}

export function TableCellKindIcon({
  kind,
  size = 13,
  className,
}: {
  readonly kind?: UnifiedTableCellKind;
  readonly size?: number;
  readonly className?: string;
}) {
  if (kind === "barcode") {
    return <CustomLayerIcon name="barcode" size={size} className={className} />;
  }
  if (kind === "image") {
    return <Icon name="image" size={size} className={className} />;
  }
  if (kind === "datetime") {
    return <CustomLayerIcon name="datetime" size={size} className={className} />;
  }
  return <CustomLayerIcon name="tableCell" size={size} className={className} />;
}
