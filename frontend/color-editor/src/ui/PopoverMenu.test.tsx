// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PopoverMenu } from "./PopoverMenu.tsx";

afterEach(() => {
  cleanup();
});

describe("PopoverMenu", () => {
  it("consumes Escape in capture phase without leaking to window listeners and restores trigger focus (P-16)", () => {
    const windowEsc = vi.fn();
    window.addEventListener("keydown", windowEsc);

    try {
      render(
        <PopoverMenu
          trigger={({ toggle, open, ...aria }) => (
            <button type="button" data-testid="popover-trigger" onClick={toggle} {...aria}>
              {open ? "Open" : "Closed"}
            </button>
          )}
        >
          {(close) => (
            <button type="button" role="menuitem" data-testid="popover-item" onClick={close}>
              Item 1
            </button>
          )}
        </PopoverMenu>,
      );

      const trigger = screen.getByTestId("popover-trigger");
      trigger.focus();
      fireEvent.click(trigger);

      const item = screen.getByTestId("popover-item");
      item.focus();
      expect(document.activeElement).toBe(item);

      const escEvent = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      act(() => {
        item.dispatchEvent(escEvent);
      });

      expect(escEvent.defaultPrevented).toBe(true);
      expect(windowEsc).not.toHaveBeenCalled();
      expect(screen.queryByRole("menu")).toBeNull();
      expect(document.activeElement).toBe(trigger);

      // A second Escape after closing reaches the window listener normally
      const secondEsc = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      act(() => {
        window.dispatchEvent(secondEsc);
      });
      expect(windowEsc).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener("keydown", windowEsc);
    }
  });

  it("closes on window-dispatched Escape without leaking and closes on outside pointerdown", () => {
    const windowEsc = vi.fn();
    window.addEventListener("keydown", windowEsc);

    try {
      render(
        <div>
          <button type="button" data-testid="outside-btn">
            Outside
          </button>
          <PopoverMenu
            trigger={({ toggle, ...aria }) => (
              <button type="button" data-testid="popover-trigger" onClick={toggle} {...aria}>
                Menu
              </button>
            )}
          >
            {() => (
              <button type="button" role="menuitem" data-testid="popover-item">
                Choice
              </button>
            )}
          </PopoverMenu>
        </div>,
      );

      fireEvent.click(screen.getByTestId("popover-trigger"));
      expect(screen.getByRole("menu")).toBeTruthy();

      const escEvent = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      act(() => {
        window.dispatchEvent(escEvent);
      });
      expect(escEvent.defaultPrevented).toBe(true);
      expect(windowEsc).not.toHaveBeenCalled();
      expect(screen.queryByRole("menu")).toBeNull();

      // Outside pointerdown also dismisses the menu
      fireEvent.click(screen.getByTestId("popover-trigger"));
      expect(screen.getByRole("menu")).toBeTruthy();
      fireEvent.pointerDown(screen.getByTestId("outside-btn"));
      expect(screen.queryByRole("menu")).toBeNull();
    } finally {
      window.removeEventListener("keydown", windowEsc);
    }
  });
});
