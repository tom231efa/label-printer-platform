import { describe, expect, it } from "vitest";
import { inferNoticeCategory, resolveNoticeDetail } from "./notice-details.ts";

describe("notice-details non-blocking advisories and normalized job interruption", () => {
  it("classifies all non-blocking maintenance/advisory warnings as device_advisory without stopped wording", () => {
    const cases = [
      { message: "打印头存在坏点", code: "fbpl_warn:0x60", action: "请清洁或检修打印头" },
      { message: "设备告警", code: "fbpl_warn:0x44", action: "请检查设备状态" },
      { message: "未知耗材", action: "请确认装载的纸张类型" },
      { message: "保养逾期" },
      { message: "出纸盒将满" },
    ];
    for (const item of cases) {
      expect(inferNoticeCategory(item.message, { code: item.code })).toBe("device_advisory");
      const detail = resolveNoticeDetail(item.message, {
        code: item.code,
        action: item.action,
      });
      expect(detail?.category).toBe("device_advisory");
      expect(detail?.what).toContain("仍可继续打印");
      expect(detail?.what).not.toMatch(/已停止打印|已暂停|已停机|无法打印/);
    }

    // Unsupported Epson big roll blocks printing -> media_mismatch, NEVER "仍可继续打印"
    expect(inferNoticeCategory("不支持大卷耗材", { code: "BR:1" })).toBe("media_mismatch");
    const bigRoll = resolveNoticeDetail("不支持大卷耗材", {
      code: "BR:1",
      action: "当前耗材不支持，请更换标签带",
    });
    expect(bigRoll?.category).toBe("media_mismatch");
    expect(bigRoll?.what).not.toContain("仍可继续打印");
  });

  it("keeps blocking hardware faults distinct from non-blocking advisories and resolves normalized interruption", () => {
    const fault = resolveNoticeDetail("打印头故障", { code: "fbpl_e1:0x44" });
    expect(fault?.category).toBe("hardware_fault");
    expect(fault?.what).toContain("已停止打印");

    const interrupted = resolveNoticeDetail("打印中断（未知状态），已完 0/1 张");
    expect(interrupted?.category).toBe("print_interrupted");
    expect(interrupted?.what).not.toMatch(/0x|状态类型/);
  });
});
