// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NOTICE_AUTO_DISMISS_MS, useAutoDismiss } from "./use-auto-dismiss.ts";

afterEach(cleanup);

function TestNotice({
  active,
  resetKey,
  onDismiss,
}: {
  readonly active: boolean;
  readonly resetKey: string;
  readonly onDismiss: () => void;
}) {
  const handlers = useAutoDismiss({ active, resetKey, onDismiss });
  return (
    <div data-testid="notice-box" {...handlers}>
      <span>{resetKey}</span>
      <button type="button" data-testid="btn-a">
        A
      </button>
      <button type="button" data-testid="btn-b">
        B
      </button>
    </div>
  );
}

describe("useAutoDismiss (N2)", () => {
  it("dismisses after 6000ms and resets timer when resetKey changes", () => {
    vi.useFakeTimers();
    try {
      const onDismiss = vi.fn();
      const { rerender } = render(<TestNotice active resetKey="first" onDismiss={onDismiss} />);

      expect(NOTICE_AUTO_DISMISS_MS).toBe(6000);
      act(() => {
        vi.advanceTimersByTime(4000);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      // Replace notice -> resets to a fresh 6000ms
      rerender(<TestNotice active resetKey="second" onDismiss={onDismiss} />);
      act(() => {
        vi.advanceTimersByTime(5999);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(onDismiss).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("pauses on mouse hover or internal keyboard focus and resumes remaining duration", () => {
    vi.useFakeTimers();
    try {
      const onDismiss = vi.fn();
      render(<TestNotice active resetKey="hover-focus" onDismiss={onDismiss} />);
      const box = screen.getByTestId("notice-box");
      const btnA = screen.getByTestId("btn-a");
      const btnB = screen.getByTestId("btn-b");

      // Elapsed 2000ms -> 4000ms remaining
      act(() => {
        vi.advanceTimersByTime(2000);
      });
      fireEvent.mouseEnter(box);
      act(() => {
        vi.advanceTimersByTime(20000);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      // Focus inside before mouse leaves -> stays paused even after mouseLeave
      fireEvent.focus(btnA);
      fireEvent.mouseLeave(box);
      act(() => {
        vi.advanceTimersByTime(20000);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      // Moving focus between internal buttons keeps it paused
      fireEvent.blur(btnA, { relatedTarget: btnB });
      act(() => {
        vi.advanceTimersByTime(20000);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      // Blur outside notice resumes remaining 4000ms
      fireEvent.blur(btnB, { relatedTarget: null });
      act(() => {
        vi.advanceTimersByTime(3999);
      });
      expect(onDismiss).not.toHaveBeenCalled();
      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(onDismiss).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("never fires when inactive and clears timer on unmount", () => {
    vi.useFakeTimers();
    try {
      const onDismiss = vi.fn();
      const { rerender, unmount } = render(
        <TestNotice active={false} resetKey="error-tone" onDismiss={onDismiss} />,
      );
      act(() => {
        vi.advanceTimersByTime(60000);
      });
      expect(onDismiss).not.toHaveBeenCalled();

      rerender(<TestNotice active resetKey="transient" onDismiss={onDismiss} />);
      act(() => {
        vi.advanceTimersByTime(3000);
      });
      unmount();
      act(() => {
        vi.advanceTimersByTime(60000);
      });
      expect(onDismiss).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});
