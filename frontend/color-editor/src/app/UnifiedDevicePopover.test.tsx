// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PrinterSummary } from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { UnifiedDevicePopover } from "./UnifiedDevicePopover.tsx";
import { buildDeviceStatusIssues } from "./unified-device-context.ts";

afterEach(() => {
  cleanup();
});

function makePrinter(overrides: Partial<PrinterSummary>): PrinterSummary {
  return {
    id: "p-1",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    color_capability: "monochrome_1bit",
    media_width_mm: 24,
    ...overrides,
  };
}

function FocusHarness({
  printers,
  selectedPrinter,
}: {
  readonly printers: readonly PrinterSummary[];
  readonly selectedPrinter: PrinterSummary | null;
}) {
  const [open, setOpen] = useState(false);
  return (
    <UnifiedDevicePopover
      open={open}
      onOpenChange={setOpen}
      printers={printers}
      selectedPrinter={selectedPrinter}
      capabilities={null}
      printerMedia={null}
      summary={selectedPrinter ? `${selectedPrinter.name} · 24 mm` : null}
      status="ready"
      syncing={false}
      printQuickActive={false}
      onTogglePrintQuick={vi.fn()}
      onSelectPrinter={vi.fn()}
      onSyncPrinters={vi.fn()}
      onManagePrinters={vi.fn()}
      onMatchPaperFromDevice={vi.fn()}
      onConfirmRollMediaKind={vi.fn()}
    />
  );
}

describe("UnifiedDevicePopover (UF-02 & UF-09)", () => {
  it("sorts ready devices first, hides raw_tcp, and renders unified status wording matching status bar", () => {
    const offline = makePrinter({ id: "p-off", name: "离线设备", status: "offline" });
    const stopped = makePrinter({
      id: "p-stop",
      name: "开盖停机",
      status: "stopped",
      capabilities: {
        device_state: {
          category: "stopped",
          label: "舱盖未关",
          severity: "error",
          blocking: true,
          issues: [{ code: "cover_open", label: "舱盖未关", severity: "error", action: "" }],
        },
      },
    });
    const agentBusy = makePrinter({ id: "p-ab", name: "代理忙设备", status: "agent_busy" });
    const ready = makePrinter({ id: "p-ready", name: "就绪设备", status: "ready" });
    const rawTcp = makePrinter({
      id: "p-raw",
      name: "Raw TCP",
      adapter: "raw_tcp",
      status: "ready",
    });

    render(
      <UnifiedDevicePopover
        open={true}
        onOpenChange={vi.fn()}
        printers={[offline, stopped, rawTcp, agentBusy, ready]}
        selectedPrinter={stopped}
        capabilities={null}
        printerMedia={null}
        summary="开盖停机 · 24 mm"
        status="offline"
        syncing={false}
        printQuickActive={false}
        onTogglePrintQuick={vi.fn()}
        onSelectPrinter={vi.fn()}
        onSyncPrinters={vi.fn()}
        onManagePrinters={vi.fn()}
        onMatchPaperFromDevice={vi.fn()}
        onConfirmRollMediaKind={vi.fn()}
      />,
    );

    const options = screen.getAllByRole("option");
    expect(options.map((el) => el.getAttribute("data-testid"))).toEqual([
      "device-popover-item-p-ready",
      "device-popover-item-p-ab",
      "device-popover-item-p-stop",
      "device-popover-item-p-off",
    ]);

    expect(screen.getByTestId("device-popover-status-p-stop").textContent).toBe("停机");
    expect(screen.getByTestId("device-popover-status-p-ab").textContent).toBe("代理繁忙");
    expect(screen.getByTestId("device-popover-status-p-off").textContent).toBe("离线");
    expect(screen.queryByTestId("device-popover-status-p-ready")).toBeNull();

    // Popover status issue matches status-bar `!` issue drawer wording identically (UF-02).
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
    });
    const drawerIssues = buildDeviceStatusIssues(stopped, null, null, doc);
    const stoppedDrawerIssue = drawerIssues.find(
      (item) => typeof item !== "string" && item.id === "device-stopped",
    );
    expect(stoppedDrawerIssue && typeof stoppedDrawerIssue !== "string").toBe(true);
    expect(screen.getByTestId("device-popover-status-issue").textContent).toBe(
      typeof stoppedDrawerIssue !== "string" ? stoppedDrawerIssue?.message : "",
    );
    expect(screen.getByTestId("device-popover-status-issue").textContent).toBe("停机：舱盖未关");
  });

  it("converges redundant sync button when printers exist while keeping empty-state sync (V-26)", () => {
    const onSync = vi.fn();
    const ready = makePrinter({ id: "p-ready", name: "就绪设备", status: "ready" });

    const { rerender } = render(
      <UnifiedDevicePopover
        open={true}
        onOpenChange={vi.fn()}
        printers={[ready]}
        selectedPrinter={ready}
        capabilities={null}
        printerMedia={null}
        summary="就绪设备 · 24 mm"
        status="ready"
        syncing={false}
        printQuickActive={false}
        onTogglePrintQuick={vi.fn()}
        onSelectPrinter={vi.fn()}
        onSyncPrinters={onSync}
        onManagePrinters={vi.fn()}
        onMatchPaperFromDevice={vi.fn()}
        onConfirmRollMediaKind={vi.fn()}
      />,
    );

    expect(screen.queryByTestId("device-popover-sync")).toBeNull();
    expect(screen.getByTestId("device-popover-manage")).toBeTruthy();

    rerender(
      <UnifiedDevicePopover
        open={true}
        onOpenChange={vi.fn()}
        printers={[]}
        selectedPrinter={null}
        capabilities={null}
        printerMedia={null}
        summary={null}
        status="none"
        syncing={false}
        printQuickActive={false}
        onTogglePrintQuick={vi.fn()}
        onSelectPrinter={vi.fn()}
        onSyncPrinters={onSync}
        onManagePrinters={vi.fn()}
        onMatchPaperFromDevice={vi.fn()}
        onConfirmRollMediaKind={vi.fn()}
      />,
    );

    const emptySync = screen.getByTestId("device-popover-sync");
    expect(emptySync).toBeTruthy();
    fireEvent.click(emptySync);
    expect(onSync).toHaveBeenCalledTimes(1);
  });

  it("moves focus inside on open, traps Tab, stops Esc propagation, and restores focus to trigger (V-11)", () => {
    const p1 = makePrinter({ id: "p-1", name: "设备 A", status: "ready" });
    const p2 = makePrinter({ id: "p-2", name: "设备 B", status: "ready" });

    render(<FocusHarness printers={[p1, p2]} selectedPrinter={p2} />);
    const trigger = screen.getByTestId("topbar-device-picker");
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    // Open popover -> focus moves inside onto the selected printer row.
    fireEvent.click(trigger);
    const popover = screen.getByTestId("unified-device-popover");
    expect(popover.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).toBe(screen.getByTestId("device-popover-item-p-2"));

    // Tab at last focusable wraps to first focusable inside popover.
    const matchBtn = screen.getByTestId("device-popover-match-paper");
    matchBtn.focus();
    fireEvent.keyDown(window, { key: "Tab" });
    expect(document.activeElement).toBe(screen.getByTestId("device-popover-manage"));

    // Shift+Tab at first focusable wraps back to last focusable.
    fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(matchBtn);

    // Esc closes popover without leaking to bubble listeners and restores focus to trigger.
    const leakedEsc = vi.fn();
    window.addEventListener("keydown", leakedEsc);
    try {
      fireEvent.keyDown(window, { key: "Escape" });
      expect(screen.queryByTestId("unified-device-popover")).toBeNull();
      expect(leakedEsc).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(trigger);
    } finally {
      window.removeEventListener("keydown", leakedEsc);
    }
  });

  it("renders deduplicated VC-500W supply summary and reported remaining supply in popover (UF-23, P-10, UF-28)", () => {
    const vc = makePrinter({
      id: "vc-1",
      name: "VC-500W",
      adapter: "brother_vc500w",
      status: "ready",
      color_capability: "full_color_rgb24",
      media_width_mm: 50,
      capabilities: {
        loaded_roll: { nominal_width_mm: 50, remain_inches: 11.81, low_media_warning: false },
      },
      supply: { kind: "tape", kind_name: "彩色连续卷", width_mm: 50, remain_inches: 11.81 },
    });
    const ql2 = makePrinter({
      id: "ql2-1",
      name: "QL-2150NWB",
      adapter: "brother_ql2",
      status: "ready",
      color_capability: "bicolor_black_red",
      media_width_mm: 62,
      capabilities: { remaining_percent: 65 },
    });

    render(
      <UnifiedDevicePopover
        open={true}
        onOpenChange={vi.fn()}
        printers={[vc, ql2]}
        selectedPrinter={vc}
        capabilities={null}
        printerMedia={{
          source: "brother_vc500w_xml",
          recognized: true,
          width_mm: 50,
          media_name: "50 mm 彩色连续卷",
        }}
        summary="VC-500W · 50 mm"
        status="ready"
        syncing={false}
        printQuickActive={false}
        onTogglePrintQuick={vi.fn()}
        onSelectPrinter={vi.fn()}
        onSyncPrinters={vi.fn()}
        onManagePrinters={vi.fn()}
        onMatchPaperFromDevice={vi.fn()}
        onConfirmRollMediaKind={vi.fn()}
      />,
    );

    expect(screen.getByTestId("device-popover-supply-summary").textContent).toBe(
      "50 mm · 彩色连续卷",
    );
    expect(screen.getByTestId("device-popover-supply-remain").textContent).toBe("余 30 cm");
    expect(screen.getByTestId("device-popover-remain-vc-1").textContent).toBe("余 30 cm");
    expect(screen.getByTestId("device-popover-remain-ql2-1").textContent).toBe("余 65%");
    // Unified color tags (UF-28): 彩色 / 黑红
    expect(screen.getByTestId("device-popover-item-vc-1").textContent).toContain("彩色");
    expect(screen.getByTestId("device-popover-item-ql2-1").textContent).toContain("黑红");
  });
});
