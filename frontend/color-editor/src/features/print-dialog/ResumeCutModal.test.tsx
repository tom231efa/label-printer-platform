// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ResumeCutModal } from "./ResumeCutModal.tsx";
import { SAMPLE_RECOVERY_OPTIONS } from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintHostServices, UnifiedRecoveryOptions } from "./unified-print-types.ts";

afterEach(cleanup);

function makeHost(): UnifiedPrintHostServices {
  return {
    getPrintCapabilities: vi.fn(),
    previewPrint: vi.fn(),
    submitNativeJob: vi.fn(),
    recoverJob: vi.fn(async () => ({ created: true }) as never),
    resolveJob: vi.fn(async () => ({}) as never),
    onToast: vi.fn(),
  };
}

describe("ResumeCutModal alignment with native job recovery (UF-24)", () => {
  it("uses 断切续打 title, deduplicates original/candidate reasons, isolates apply-to-editor out of footer, and puts single primary rightmost", () => {
    const opts: UnifiedRecoveryOptions = {
      ...SAMPLE_RECOVERY_OPTIONS,
      original_printer: {
        ...SAMPLE_RECOVERY_OPTIONS.original_printer,
        can_retry: false,
        reasons: ["设备未就绪：标签带已用完", "耗材不满足：标签带已用完"],
      },
      candidates: [
        ...SAMPLE_RECOVERY_OPTIONS.candidates,
        {
          printer_id: "pt-bad",
          name: "PT-P950NW 缺纸",
          model: "PT-P950NW",
          adapter: "brother_raster",
          status: "stopped",
          eligible: false,
          reasons: ["设备未就绪：舱盖未关", "舱盖未关"],
          queue_pages: 0,
          queued_jobs: 0,
          reuse_mode: "ineligible",
          needs_rerender: false,
          target_fingerprint: "b".repeat(64),
        },
      ],
    };

    render(
      <ResumeCutModal
        open
        initialOptions={opts}
        host={makeHost()}
        onApplyEditorResume={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    // 1. Title matches native job-recovery modal ("断切续打")
    expect(screen.getByRole("heading", { level: 3 }).textContent).toBe("断切续打");

    // 2. Original printer status note is concise and deduplicated (no duplicate 标签带已用完)
    const origStatus = screen.getByTestId("resume-original-status").textContent ?? "";
    expect(origStatus).toContain("不可重试（标签带已用完）");
    expect(origStatus.match(/标签带已用完/g)?.length).toBe(1);

    // 3. Candidate ineligible reason strips redundant prefix ("舱盖未关", not "设备未就绪：舱盖未关")
    const candListText = screen.getByTestId("recovery-candidates").textContent ?? "";
    expect(candListText).toContain("舱盖未关");
    expect(candListText).not.toContain("设备未就绪：舱盖未关");

    // 4. "应用剩余续打" is isolated in the body (NOT inside the immediate-DB footer)
    const footer = screen.getByTestId("resume-footer");
    const applyBtn = screen.getByTestId("resume-apply-editor-btn");
    expect(footer.contains(applyBtn)).toBe(false);

    // 5. Footer has exactly one primary button placed rightmost (switch_printer since orig cannot retry)
    const footerButtons = Array.from(footer.querySelectorAll("button"));
    const primaryButtons = footerButtons.filter((b) => b.className.includes("primaryBtn"));
    expect(primaryButtons).toHaveLength(1);
    expect(footerButtons[footerButtons.length - 1]).toBe(screen.getByTestId("resume-switch-btn"));
    expect(primaryButtons[0]).toBe(screen.getByTestId("resume-switch-btn"));
  });

  it("places 原机重试 rightmost as the single primary button when original printer can retry", () => {
    const opts: UnifiedRecoveryOptions = {
      ...SAMPLE_RECOVERY_OPTIONS,
      original_printer: {
        ...SAMPLE_RECOVERY_OPTIONS.original_printer,
        can_retry: true,
        reasons: [],
      },
    };

    render(
      <ResumeCutModal
        open
        initialOptions={opts}
        host={makeHost()}
        onApplyEditorResume={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("resume-original-status").textContent).toContain("可重试");
    const footer = screen.getByTestId("resume-footer");
    const footerButtons = Array.from(footer.querySelectorAll("button"));
    expect(footerButtons[footerButtons.length - 1]).toBe(screen.getByTestId("resume-retry-btn"));
    expect(footerButtons[footerButtons.length - 1]?.className).toContain("primaryBtn");
  });

  it("blocks retry until operator confirms cut changes and sends confirm_cut_changes=true", async () => {
    const host = makeHost();
    const opts: UnifiedRecoveryOptions = {
      ...SAMPLE_RECOVERY_OPTIONS,
      original_printer: {
        ...SAMPLE_RECOVERY_OPTIONS.original_printer,
        can_retry: true,
        reasons: [],
        requires_cut_confirmation: true,
        cut_comparison: {
          identical: false,
          extra_cuts: [2],
          missing_cuts: [],
        },
      },
    };

    render(<ResumeCutModal open initialOptions={opts} host={host} onClose={vi.fn()} />);

    expect(screen.getByTestId("resume-cut-change-warning").textContent).toContain("多切第 2 张后");
    const retryBtn = screen.getByTestId("resume-retry-btn") as HTMLButtonElement;
    expect(retryBtn.disabled).toBe(true);

    fireEvent.click(screen.getByTestId("resume-confirm-cut-changes"));
    expect(retryBtn.disabled).toBe(false);

    await act(async () => {
      fireEvent.click(retryBtn);
    });
    expect(host.recoverJob).toHaveBeenCalledWith(
      opts.job.id,
      expect.objectContaining({
        action: "retry",
        confirm_cut_changes: true,
      }),
    );
  });

  it("ignores late start-page refresh response after switching 2 -> 251 -> 2 (Should-Fix 3)", async () => {
    vi.useFakeTimers();
    try {
      let resolve251: ((val: UnifiedRecoveryOptions) => void) | null = null;
      const getJobRecoveryOptions = vi.fn(
        (_jobId: string, resumeFrom?: number) =>
          new Promise<UnifiedRecoveryOptions>((resolve) => {
            if (resumeFrom === 251) {
              resolve251 = resolve;
            } else {
              resolve(optsPage2);
            }
          }),
      );
      const firstCand = SAMPLE_RECOVERY_OPTIONS.candidates[0];
      if (!firstCand) throw new Error("missing sample recovery candidate");
      const optsPage2: UnifiedRecoveryOptions = {
        ...SAMPLE_RECOVERY_OPTIONS,
        total_pages: 500,
        confirmed_pages: 1,
        default_resume_page: 2,
        candidates: [
          {
            ...firstCand,
            eligible: false,
            reasons: ["打印数据超过 10 MB"],
          },
        ],
      };
      const optsPage251: UnifiedRecoveryOptions = {
        ...optsPage2,
        candidates: [
          {
            ...firstCand,
            eligible: true,
            reasons: [],
          },
        ],
      };
      const host: UnifiedPrintHostServices = {
        ...makeHost(),
        getJobRecoveryOptions,
      };

      render(<ResumeCutModal open initialOptions={optsPage2} host={host} onClose={vi.fn()} />);
      const input = screen.getByTestId("resume-start-page-input");

      // Step 1: change 2 -> 251 and let debounce fire so request for 251 is in-flight
      fireEvent.change(input, { target: { value: "251" } });
      await act(async () => {
        vi.advanceTimersByTime(150);
      });
      expect(getJobRecoveryOptions).toHaveBeenCalledWith(optsPage2.job.id, 251);

      // Step 2: change 251 -> 2 BEFORE 251 resolves
      fireEvent.change(input, { target: { value: "2" } });
      await act(async () => {
        vi.advanceTimersByTime(150);
      });

      // Step 3: late 251 response resolves — must be ignored!
      await act(async () => {
        resolve251?.(optsPage251);
        await Promise.resolve();
      });

      expect((screen.getByTestId("resume-switch-btn") as HTMLButtonElement).disabled).toBe(true);
      expect(screen.getByTestId("recovery-candidates").textContent).toContain("打印数据超过 10 MB");
    } finally {
      vi.useRealTimers();
    }
  });
});
