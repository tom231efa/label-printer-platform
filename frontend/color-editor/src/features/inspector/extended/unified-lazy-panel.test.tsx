// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  clearExtendedInspectorLazyCache,
  UnifiedLazyInspectorPanel,
} from "./unified-lazy-panel.tsx";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("UnifiedLazyInspectorPanel", () => {
  it("displays loading placeholder, failure state, and recovers on retry", async () => {
    let rejectFirst!: (reason?: unknown) => void;
    const first = new Promise<{ default: (p: { title: string }) => React.JSX.Element }>(
      (_res, rej) => {
        rejectFirst = rej;
      },
    );
    let calls = 0;
    const loader = vi.fn(() => {
      calls += 1;
      if (calls === 1) return first;
      return Promise.resolve({
        default: ({ title }: { title: string }) => <div data-testid="ext-panel-ok">{title}</div>,
      });
    });

    render(<UnifiedLazyInspectorPanel loader={loader} panelProps={{ title: "条码检查器" }} />);
    expect(screen.getByTestId("unified-lazy-loading").textContent).toContain("正在加载");

    rejectFirst(new Error("failed"));
    await screen.findByTestId("unified-lazy-error");
    fireEvent.click(screen.getByTestId("unified-lazy-retry"));

    expect((await screen.findByTestId("ext-panel-ok")).textContent).toBe("条码检查器");
    clearExtendedInspectorLazyCache(loader);
  });
});
