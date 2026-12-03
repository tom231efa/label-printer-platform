// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { NoticeBanner } from "./NoticeBanner.tsx";
import { resolveNoticeDetail } from "./notice-details.ts";

afterEach(cleanup);

describe("NoticeBanner (N2 & N3)", () => {
  it("expands and collapses operator-friendly detail on click, isolates action buttons, and hides detail when collapsed", () => {
    const onRetry = vi.fn();
    render(
      <NoticeBanner
        tone="error"
        message="舱盖未关"
        context={{ deviceName: "仓储标签机 A", occurredAt: 1730000000 }}
        actions={
          <button type="button" data-testid="retry-btn" onClick={onRetry}>
            重试
          </button>
        }
        testId="err-banner"
      />,
    );

    const toggle = screen.getByTestId("err-banner-toggle");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByTestId("err-banner-detail")).toBeNull();
    expect(toggle.querySelector("svg")).toBeTruthy();

    // Clicking action button triggers callback without expanding detail
    fireEvent.click(screen.getByTestId("retry-btn"));
    expect(onRetry).toHaveBeenCalledTimes(1);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");

    // Clicking toggle expands detail with 舱盖, device name, and timestamp
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const detail = screen.getByTestId("err-banner-detail");
    expect(detail.textContent).toContain("舱盖");
    expect(detail.textContent).toContain("仓储标签机 A");
    expect(detail.textContent).not.toMatch(/盖板|盖子|上盖|9100|IPP|SNMP|0x/i);

    // Clicking toggle again collapses detail
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByTestId("err-banner-detail")).toBeNull();

    // Focusable native <button type="button"> supports Enter/Space activation via browser keyboard semantics
    expect(toggle.tagName).toBe("BUTTON");
    expect((toggle as HTMLButtonElement).type).toBe("button");
    toggle.focus();
    expect(document.activeElement).toBe(toggle);
  });

  it("renders amber warning banners as expandable when detail exists", () => {
    render(
      <NoticeBanner
        tone="warning"
        message="剩余耗材不足"
        context={{ deviceName: "彩色机 VC" }}
        testId="warn-banner"
      />,
    );
    const toggle = screen.getByTestId("warn-banner-toggle");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByTestId("warn-banner-detail").textContent).toContain("余量偏低");
  });

  it("keeps simple errors without extra detail non-clickable with no chevron or aria-expanded", () => {
    render(<NoticeBanner tone="error" message="标签没有内容" testId="plain-err" />);
    const root = screen.getByTestId("plain-err");
    expect(root.textContent).toBe("标签没有内容");
    expect(root.getAttribute("data-expandable")).toBeNull();
    expect(screen.queryByTestId("plain-err-toggle")).toBeNull();
    expect(root.querySelector("button")).toBeNull();
    expect(root.querySelector("svg")).toBeNull();
  });

  it("auto-dismisses success/info after 6000ms (with hover pause) while never auto-dismissing error/warning", () => {
    vi.useFakeTimers();
    try {
      const onSuccessDismiss = vi.fn();
      const onErrorDismiss = vi.fn();
      render(
        <>
          <NoticeBanner
            tone="success"
            message="已匹配设置"
            onDismiss={onSuccessDismiss}
            testId="ok-banner"
          />
          <NoticeBanner
            tone="error"
            message="设备离线"
            dismissible
            onDismiss={onErrorDismiss}
            testId="bad-banner"
          />
        </>,
      );

      const okEl = screen.getByTestId("ok-banner");
      act(() => {
        vi.advanceTimersByTime(3000);
      });
      fireEvent.mouseEnter(okEl);
      act(() => {
        vi.advanceTimersByTime(20000);
      });
      expect(onSuccessDismiss).not.toHaveBeenCalled();

      fireEvent.mouseLeave(okEl);
      act(() => {
        vi.advanceTimersByTime(2999);
      });
      expect(onSuccessDismiss).not.toHaveBeenCalled();
      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(onSuccessDismiss).toHaveBeenCalledTimes(1);

      // Error banner stays indefinitely
      act(() => {
        vi.advanceTimersByTime(60000);
      });
      expect(onErrorDismiss).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("covers all device error states with clean operator-facing details and no tech jargon", () => {
    const cases = [
      "舱盖未关",
      "打印头舱盖未关",
      "复卷机舱盖未关",
      "未装标签带",
      "未装标签卷",
      "未装套管碳带",
      "未装耗材",
      "标签带已用完",
      "套管碳带已用完",
      "耗材不符",
      "需更换标签带",
      "标签卡纸",
      "出带异常",
      "切刀故障",
      "打印头过热",
      "冷却中",
      "电量不足",
      "电量偏低",
      "电源电压过高",
      "设备已关机",
      "设备离线",
      "设备响应超时",
      "设备被占用",
      "设备忙碌",
      "代理繁忙",
      "复卷机故障",
      "打印中断（无法连接设备），已完 1/3 张",
    ];
    for (const msg of cases) {
      const d = resolveNoticeDetail(msg, { deviceName: "测试设备" });
      expect(d, `expected detail for ${msg}`).toBeTruthy();
      const text = `${d?.what ?? ""} ${d?.how ?? ""}`;
      expect(text).not.toMatch(
        /盖板|盖子|上盖|合紧|合盖|降温|原厂适配器|卷带器|切刀卡住|设备正忙|9100|631|3289|0x|IPP|SNMP|TCP|UDP|HTTP|FBPL|stack/i,
      );
    }
    expect(resolveNoticeDetail("请填写名称")).toBeNull();
    expect(resolveNoticeDetail("标签没有内容")).toBeNull();
  });

  it("maps series-specific extended errors and winder states accurately and prefers backend action", () => {
    const highRes = resolveNoticeDetail("高分辨模式错误", { code: "extended_error:0x1D" });
    expect(highRes?.category).toBe("high_res_error");

    const adapterErr = resolveNoticeDetail("电源插拔异常", { code: "extended_error:0x1E" });
    expect(adapterErr?.category).toBe("power_supply_error");

    const winderSet = resolveNoticeDetail("已装复卷机", {
      code: "ER:94",
      deviceIssues: [
        {
          code: "ER:94",
          category: "winder_remove",
          label: "已装复卷机",
          action: "当前任务不能使用复卷机，请取下",
        },
      ],
    });
    expect(winderSet?.category).toBe("winder_remove");
    expect(winderSet?.how).toBe("当前任务不能使用复卷机，请取下");

    const winderNotSet = resolveNoticeDetail("未装复卷机", { code: "ER:95" });
    expect(winderNotSet?.category).toBe("winder_install");
    expect(winderNotSet?.how).toContain("装上");

    const unknown = resolveNoticeDetail("未知状态", { code: "extended_error:0xFF" });
    expect(unknown?.category).toBe("unknown_state");
    expect(`${unknown?.what ?? ""} ${unknown?.how ?? ""}`).not.toContain("FF");
  });
});
