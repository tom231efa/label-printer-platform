import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { t } from "../../i18n/index.ts";
import { CONTEXT_MENU_ICON_PATHS, type ContextMenuIconName } from "./context-menu-icons.ts";
import type {
  CanvasContextMenuActionEvent,
  CanvasContextMenuActionId,
  CanvasContextMenuEntry,
  CanvasContextMenuItem,
} from "./context-menu-types.ts";
import styles from "./FloatingContextMenu.module.css";

export type ContextMenuCloseReason = "escape" | "select" | "outside";

export interface FloatingContextMenuProps<ActionId extends string = CanvasContextMenuActionId> {
  readonly x: number;
  readonly y: number;
  readonly entries: readonly CanvasContextMenuEntry<ActionId>[];
  readonly pointMm?: { readonly x: number; readonly y: number } | null;
  readonly insidePaper?: boolean;
  readonly testId?: string;
  readonly ariaLabel?: string;
  readonly autoFocusFirstItem?: boolean;
  readonly onSelect: (event: CanvasContextMenuActionEvent<ActionId>) => void;
  readonly onClose: (reason?: ContextMenuCloseReason) => void;
}

function MenuIcon({
  name,
  className,
}: {
  readonly name: ContextMenuIconName;
  readonly className?: string;
}) {
  return (
    <svg className={className} viewBox="0 0 20 20" aria-hidden="true" focusable="false">
      <path d={CONTEXT_MENU_ICON_PATHS[name]} />
    </svg>
  );
}

const VIEWPORT_PADDING_PX = 8;

function getDirectMenuButtons(container: HTMLElement | null): HTMLButtonElement[] {
  if (!container) return [];
  return Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      ':scope > div > button[role="menuitem"]:not(:disabled)',
    ),
  );
}

export function FloatingContextMenu<ActionId extends string = CanvasContextMenuActionId>({
  x,
  y,
  entries,
  pointMm = null,
  insidePaper = true,
  testId = "unified-canvas-context-menu",
  ariaLabel,
  autoFocusFirstItem = false,
  onSelect,
  onClose,
}: FloatingContextMenuProps<ActionId>) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const submenuRef = useRef<HTMLDivElement | null>(null);
  const focusSubmenuFirstRef = useRef(false);
  const [position, setPosition] = useState({ left: x, top: y });
  const [openSubmenuId, setOpenSubmenuId] = useState<string | null>(null);
  const [submenuFlipLeft, setSubmenuFlipLeft] = useState(false);
  const [submenuTopPx, setSubmenuTopPx] = useState(-5);

  // Keep menu clamped inside viewport bounds and detect whether submenus should open leftward.
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el || typeof window === "undefined") {
      setPosition({ left: x, top: y });
      return;
    }
    const rect = el.getBoundingClientRect();
    const maxLeft = Math.max(
      VIEWPORT_PADDING_PX,
      window.innerWidth - rect.width - VIEWPORT_PADDING_PX,
    );
    const maxTop = Math.max(
      VIEWPORT_PADDING_PX,
      window.innerHeight - rect.height - VIEWPORT_PADDING_PX,
    );
    const clampedLeft = Math.min(Math.max(VIEWPORT_PADDING_PX, x), maxLeft);
    const clampedTop = Math.min(Math.max(VIEWPORT_PADDING_PX, y), maxTop);
    setPosition({ left: clampedLeft, top: clampedTop });
    setSubmenuFlipLeft(clampedLeft + rect.width + 180 > window.innerWidth);
    setOpenSubmenuId(null);

    if (autoFocusFirstItem) {
      const firstBtn = getDirectMenuButtons(el)[0];
      if (firstBtn) {
        firstBtn.focus();
        return;
      }
    }
    el.focus();
  }, [x, y, autoFocusFirstItem]);

  // Clamp open submenu vertically inside the viewport and focus its first item when opened by keyboard.
  useLayoutEffect(() => {
    if (!openSubmenuId || typeof window === "undefined") {
      setSubmenuTopPx(-5);
      focusSubmenuFirstRef.current = false;
      return;
    }
    const subEl = submenuRef.current;
    const parentRow = subEl?.parentElement;
    if (!subEl || !parentRow) {
      setSubmenuTopPx(-5);
      return;
    }
    const rowRect = parentRow.getBoundingClientRect();
    const subHeight = subEl.offsetHeight;
    const defaultTop = -5;
    const bottomOverflow =
      rowRect.top + defaultTop + subHeight - (window.innerHeight - VIEWPORT_PADDING_PX);
    if (bottomOverflow > 0) {
      const minTop = VIEWPORT_PADDING_PX - rowRect.top;
      setSubmenuTopPx(Math.max(minTop, defaultTop - bottomOverflow));
    } else {
      setSubmenuTopPx(defaultTop);
    }
    if (focusSubmenuFirstRef.current) {
      focusSubmenuFirstRef.current = false;
      getDirectMenuButtons(subEl)[0]?.focus();
    }
  }, [openSubmenuId]);

  useEffect(() => {
    const onPointerDown = (e: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose("outside");
      }
    };
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose("escape");
      }
    };
    const onWindowBlur = () => onClose("outside");

    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onWindowBlur);
    window.addEventListener("resize", onWindowBlur);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onWindowBlur);
      window.removeEventListener("resize", onWindowBlur);
    };
  }, [onClose]);

  const handleActionClick = (item: CanvasContextMenuItem<ActionId>, fromKeyboard = false) => {
    if (item.disabled) return;
    if (item.children && item.children.length > 0) {
      if (fromKeyboard) {
        focusSubmenuFirstRef.current = true;
        setOpenSubmenuId(item.id);
      } else {
        setOpenSubmenuId((prev) => (prev === item.id ? null : item.id));
      }
      return;
    }
    onSelect({
      actionId: item.id as ActionId,
      meta: item.meta,
      pointMm,
      insidePaper,
    });
    onClose("select");
  };

  const handleMenuKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const container = menuRef.current;
    if (!container) return;

    const active = document.activeElement as HTMLButtonElement | null;
    const inSubmenu = Boolean(submenuRef.current && active && submenuRef.current.contains(active));
    const buttons = getDirectMenuButtons(inSubmenu ? submenuRef.current : container);
    if (buttons.length === 0) return;

    const currentIdx = active ? buttons.indexOf(active) : -1;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      const next = buttons[currentIdx < 0 ? 0 : (currentIdx + 1) % buttons.length];
      next?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      const prev = buttons[currentIdx <= 0 ? buttons.length - 1 : currentIdx - 1];
      prev?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      e.stopPropagation();
      buttons[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      buttons[buttons.length - 1]?.focus();
    } else if (e.key === "ArrowLeft" && openSubmenuId) {
      e.preventDefault();
      e.stopPropagation();
      const triggerId = openSubmenuId;
      setOpenSubmenuId(null);
      const trigger = container.querySelector<HTMLButtonElement>(
        `:scope > div > button[data-testid="ctx-item-${triggerId}"]`,
      );
      trigger?.focus();
    }
  };

  const renderEntry = (entry: CanvasContextMenuEntry<ActionId>, isSubmenu: boolean) => {
    if (entry.kind === "separator") {
      return <hr key={entry.id} className={styles.separator} />;
    }

    const hasChildren = Boolean(entry.children && entry.children.length > 0);
    const isSubmenuOpen = hasChildren && openSubmenuId === entry.id;
    const itemClasses = [
      styles.item,
      entry.danger ? styles.danger : "",
      isSubmenuOpen ? styles.itemActive : "",
    ]
      .filter(Boolean)
      .join(" ");

    return (
      <div key={entry.id} className={styles.itemRow}>
        <button
          type="button"
          role="menuitem"
          data-testid={`ctx-item-${entry.id}`}
          aria-haspopup={hasChildren ? "menu" : undefined}
          aria-expanded={hasChildren ? isSubmenuOpen : undefined}
          className={itemClasses}
          disabled={entry.disabled}
          title={entry.tipKey ? t(entry.tipKey) : undefined}
          onMouseEnter={() => {
            if (!isSubmenu) {
              focusSubmenuFirstRef.current = false;
              setOpenSubmenuId(hasChildren && !entry.disabled ? entry.id : null);
            }
          }}
          onClick={(e) => handleActionClick(entry, e.detail === 0)}
          onKeyDown={(e) => {
            if (hasChildren && !entry.disabled && e.key === "ArrowRight") {
              e.preventDefault();
              e.stopPropagation();
              if (isSubmenuOpen) {
                getDirectMenuButtons(submenuRef.current)[0]?.focus();
              } else {
                focusSubmenuFirstRef.current = true;
                setOpenSubmenuId(entry.id);
              }
            }
          }}
        >
          {entry.icon ? (
            <MenuIcon name={entry.icon} className={styles.icon} />
          ) : (
            <span className={styles.iconSpacer} aria-hidden="true" />
          )}
          <span className={styles.label}>{t(entry.labelKey, entry.labelParams)}</span>
          {entry.shortcut && <span className={styles.shortcut}>{entry.shortcut}</span>}
          {hasChildren && <MenuIcon name="chevronRight" className={styles.chevron} />}
        </button>

        {hasChildren && isSubmenuOpen && entry.children && (
          <div
            ref={submenuRef}
            role="menu"
            aria-label={t(entry.labelKey)}
            data-testid={`ctx-submenu-${entry.id}`}
            className={`${styles.submenu} ${submenuFlipLeft ? styles.submenuLeft : ""}`}
            style={{ top: submenuTopPx }}
          >
            {entry.children.map((child) => renderEntry(child, true))}
          </div>
        )}
      </div>
    );
  };

  const menuEl = (
    <div
      ref={menuRef}
      role="menu"
      tabIndex={-1}
      data-testid={testId}
      aria-label={ariaLabel ?? t("canvas.menu.aria")}
      className={`ce-root ${styles.menu}`}
      style={{ left: position.left, top: position.top }}
      onKeyDown={handleMenuKeyDown}
      onContextMenu={(e) => e.preventDefault()}
    >
      {entries.map((entry) => renderEntry(entry, false))}
    </div>
  );

  if (typeof document !== "undefined" && document.body) {
    return createPortal(menuEl, document.body);
  }
  return menuEl;
}
