// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearLazyComponentCache, UnifiedLazyChunk } from "./UnifiedLazyBoundary.tsx";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("UnifiedLazyChunk on-demand loading", () => {
  it("shows loading placeholder, renders error with retry on failure, and recovers on retry", async () => {
    const first = createDeferred<{ default: (p: { label: string }) => React.JSX.Element }>();
    const second = createDeferred<{ default: (p: { label: string }) => React.JSX.Element }>();
    let calls = 0;
    const loader = vi.fn(() => {
      calls += 1;
      return calls === 1 ? first.promise : second.promise;
    });
    const onDismiss = vi.fn();

    render(
      <UnifiedLazyChunk
        loader={loader}
        variant="modal"
        onDismiss={onDismiss}
        componentProps={{ label: "已就绪弹窗" }}
      />,
    );

    // 1. Pending state shows concise placeholder
    expect(screen.getByTestId("unified-lazy-loading").textContent).toContain("正在加载");
    expect(loader).toHaveBeenCalledTimes(1);

    // 2. Rejection shows error message and retry button
    first.reject(new Error("chunk network error"));
    const errorBox = await screen.findByTestId("unified-lazy-error");
    expect(errorBox.textContent).toContain("模块加载失败");
    const retryBtn = screen.getByTestId("unified-lazy-retry");
    expect(retryBtn.textContent).toBe("重试");

    // 3. Clicking retry invokes loader again and renders target component once resolved
    fireEvent.click(retryBtn);
    expect(screen.getByTestId("unified-lazy-loading")).toBeTruthy();
    expect(loader).toHaveBeenCalledTimes(2);

    second.resolve({
      default: ({ label }: { label: string }) => <div data-testid="loaded-modal">{label}</div>,
    });
    expect((await screen.findByTestId("loaded-modal")).textContent).toBe("已就绪弹窗");

    // 4. Subsequent mounts reuse cached module synchronously
    cleanup();
    render(
      <UnifiedLazyChunk
        loader={loader}
        variant="modal"
        onDismiss={onDismiss}
        componentProps={{ label: "二次打开" }}
      />,
    );
    expect(screen.getByTestId("loaded-modal").textContent).toBe("二次打开");
    expect(loader).toHaveBeenCalledTimes(2);

    clearLazyComponentCache(loader);
  });

  it("supports panel and bar placeholder variants and Escape dismissal for modal loading", () => {
    const never = new Promise<{ default: () => React.JSX.Element }>(() => {});
    const loader = () => never;
    const onDismiss = vi.fn();

    const { rerender } = render(
      <UnifiedLazyChunk
        loader={loader}
        variant="modal"
        onDismiss={onDismiss}
        componentProps={{}}
      />,
    );
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onDismiss).toHaveBeenCalledTimes(1);

    rerender(<UnifiedLazyChunk loader={loader} variant="panel" componentProps={{}} />);
    expect(screen.getByTestId("unified-lazy-loading").getAttribute("role")).toBe("status");

    rerender(<UnifiedLazyChunk loader={loader} variant="bar" componentProps={{}} />);
    expect(screen.getByTestId("unified-lazy-loading").getAttribute("role")).toBe("status");
  });

  it("never passes new props to a previous loader component when switching loaders in place", async () => {
    const loaderA = vi.fn(() =>
      Promise.resolve({
        default: (p: { aOnly: string }) => <div data-testid="comp-a">{p.aOnly.toUpperCase()}</div>,
      }),
    );
    const loaderB = vi.fn(() =>
      Promise.resolve({
        default: (p: { bOnly: number }) => <div data-testid="comp-b">{String(p.bOnly + 1)}</div>,
      }),
    );

    const { rerender } = render(
      <UnifiedLazyChunk loader={loaderA} variant="panel" componentProps={{ aOnly: "ok" }} />,
    );
    expect((await screen.findByTestId("comp-a")).textContent).toBe("OK");

    // Switching loader in place must NOT render comp-a with comp-b's props
    rerender(<UnifiedLazyChunk loader={loaderB} variant="panel" componentProps={{ bOnly: 41 }} />);
    expect((await screen.findByTestId("comp-b")).textContent).toBe("42");

    clearLazyComponentCache(loaderA);
    clearLazyComponentCache(loaderB);
  });
});
