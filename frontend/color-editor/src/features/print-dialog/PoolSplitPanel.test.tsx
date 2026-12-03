// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PoolSplitPanel } from "./PoolSplitPanel.tsx";
import { useUnifiedPrintDialogController } from "./unified-print-dialog-hooks.ts";
import {
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  PRINTER_PT_PEER,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintPrinter } from "./unified-print-types.ts";

afterEach(cleanup);

describe("PoolSplitPanel behavior (UF-20)", () => {
  it("starts collapsed when only one pool-capable device exists, and expands on click", () => {
    render(
      <PoolSplitPanel
        primary={PRINTER_PT}
        printers={[PRINTER_PT]}
        capabilities={CAPS_PT}
        pool={{ strategy: "model_and_media", candidateIds: [], priority: 50, split: false }}
        preview={null}
        busy={false}
        onChange={vi.fn()}
      />,
    );

    const toggle = screen.getByTestId("pool-panel-toggle");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByTestId("pool-strategy-select")).toBeNull();
    expect(screen.queryByTestId("pool-candidate-list")).toBeNull();

    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByTestId("pool-strategy-select")).toBeTruthy();
    expect(screen.getByTestId("pool-candidate-list")).toBeTruthy();
  });

  it("starts expanded when peer candidates exist and labels agent_busy candidates as 代理繁忙", () => {
    const agentBusyPeer: UnifiedPrintPrinter = {
      ...PRINTER_PT_PEER,
      id: "pt-agent-busy",
      name: "PT-P950NW 代理繁忙",
      status: "agent_busy",
      pool_ready: true,
    };

    render(
      <PoolSplitPanel
        primary={PRINTER_PT}
        printers={[PRINTER_PT, agentBusyPeer]}
        capabilities={CAPS_PT}
        pool={{ strategy: "model_and_media", candidateIds: [], priority: 50, split: false }}
        preview={null}
        busy={false}
        onChange={vi.fn()}
      />,
    );

    expect(screen.getByTestId("pool-panel-toggle").getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByTestId("pool-candidate-pt-agent-busy")).toBeTruthy();
    expect(screen.getByTestId("pool-candidate-status-pt-agent-busy").textContent).toBe("代理繁忙");
  });

  it("P2: places ineligible reason inline right after the device name before the switch, truncates >15 chars, and keeps full hover title", () => {
    const mismatchedPeer: UnifiedPrintPrinter = {
      ...PRINTER_EPSON,
      id: "epson-mismatch",
      name: "LW-Z5000 模拟机",
    };
    const longRejection = "耗材宽度与主设备不一致导致无法加入当前打印池";
    const longRejectPeer: UnifiedPrintPrinter = {
      ...PRINTER_PT_PEER,
      id: "pt-long-reject",
      name: "PT-P950NW 备机",
    };

    render(
      <PoolSplitPanel
        primary={PRINTER_PT}
        printers={[PRINTER_PT, mismatchedPeer, longRejectPeer]}
        capabilities={CAPS_PT}
        pool={{ strategy: "model_and_media", candidateIds: [], priority: 50, split: false }}
        preview={{
          kind: "native",
          printerId: PRINTER_PT.id,
          adapter: "brother_raster",
          totalSourcePages: 1,
          totalOutputPages: 1,
          profile: null,
          pages: [],
          outputOrder: [],
          cutAfter: [],
          halfCutAfter: [],
          warnings: [],
          effectiveSettings: {},
          variants: [],
          groupRejections: { "pt-long-reject": longRejection },
          dispatchMode: "pool",
          autoDistribute: false,
          schedulingSummary: null,
          splitPlan: null,
          nativeRequest: null,
          batchRequest: null,
          plan: {
            usesCopiesColumn: false,
            copiesColumn: "",
            uniformCopies: 1,
            recordCount: 1,
            uniqueEntries: [],
            sourceSlots: [],
            totalSourcePages: 1,
            totalOutputPages: 1,
            serialStepsConsumed: 0,
            resetAfterPrint: false,
            resetPerRecord: false,
          },
          nextSequence: null,
        }}
        busy={false}
        onChange={vi.fn()}
      />,
    );

    const mismatchSwitch = screen.getByTestId("pool-candidate-epson-mismatch");
    const mismatchLabel = mismatchSwitch.closest("label");
    expect(mismatchLabel).toBeTruthy();
    const mismatchReason = screen.getByTestId("pool-candidate-reason-epson-mismatch");
    const mismatchName = document.getElementById(
      mismatchSwitch.getAttribute("aria-labelledby") ?? "",
    );
    expect(mismatchName?.textContent).toBe("LW-Z5000 模拟机");
    // Reason must be inside the same ToggleSwitch label row, after device name and before switch
    expect(mismatchLabel?.contains(mismatchReason)).toBe(true);
    expect(
      (mismatchName?.compareDocumentPosition(mismatchReason) ?? 0) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      mismatchReason.compareDocumentPosition(mismatchSwitch) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(mismatchReason.textContent).toBe("型号不同");
    expect(mismatchReason.getAttribute("title")).toBe("型号不同");

    // Long reason (>15 chars) is truncated to <=15 chars with full text in title
    const longReasonEl = screen.getByTestId("pool-candidate-reason-pt-long-reject");
    expect((longReasonEl.textContent ?? "").length).toBeLessThanOrEqual(15);
    expect(longReasonEl.textContent).toMatch(/…$/);
    expect(longReasonEl.getAttribute("title")).toBe(longRejection);
  });

  it("resets candidate selections and split toggle whenever primary printer changes or dialog reopens", () => {
    const doc = makeDoc("monochrome");
    const host = {
      getPrintCapabilities: vi.fn(async () => CAPS_PT),
      previewPrint: vi.fn(async () => {
        throw new Error("skip");
      }),
      submitNativeJob: vi.fn(),
    };

    const { result, rerender } = renderHook(
      ({ open, selectedId }: { open: boolean; selectedId: string | null }) =>
        useUnifiedPrintDialogController({
          open,
          document: doc,
          printers: [PRINTER_PT, PRINTER_PT_PEER, PRINTER_EPSON],
          selectedPrinterId: selectedId,
          onSelectPrinter: vi.fn(),
          host,
          onClose: vi.fn(),
        }),
      { initialProps: { open: true, selectedId: PRINTER_PT.id as string | null } },
    );

    act(() => {
      result.current.setPool((prev) => ({
        ...prev,
        candidateIds: [PRINTER_PT_PEER.id],
        split: true,
      }));
    });
    expect(result.current.pool.candidateIds).toEqual([PRINTER_PT_PEER.id]);
    expect(result.current.pool.split).toBe(true);

    // Switching primary printer from outside (e.g. TopBar / match device) must reset pool
    rerender({ open: true, selectedId: PRINTER_EPSON.id });
    expect(result.current.pool.candidateIds).toEqual([]);
    expect(result.current.pool.split).toBe(false);

    // Selecting candidates again, then closing and reopening dialog must reset pool
    act(() => {
      result.current.setPool((prev) => ({
        ...prev,
        candidateIds: [PRINTER_PT_PEER.id],
        split: true,
      }));
    });
    rerender({ open: false, selectedId: PRINTER_EPSON.id });
    rerender({ open: true, selectedId: PRINTER_EPSON.id });
    expect(result.current.pool.candidateIds).toEqual([]);
    expect(result.current.pool.split).toBe(false);
  });
});
