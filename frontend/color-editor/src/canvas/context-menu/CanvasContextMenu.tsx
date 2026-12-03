import { t } from "../../i18n/index.ts";
import {
  type CanvasContextMenuActionEvent,
  FloatingContextMenu,
  type FloatingContextMenuProps,
} from "../../ui/context-menu/index.ts";

export type { CanvasContextMenuActionEvent };
export type CanvasContextMenuProps = Omit<FloatingContextMenuProps, "testId" | "ariaLabel">;

export function CanvasContextMenu(props: CanvasContextMenuProps) {
  return (
    <FloatingContextMenu
      {...props}
      testId="unified-canvas-context-menu"
      ariaLabel={t("canvas.menu.aria")}
    />
  );
}
