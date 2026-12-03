// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PopoverMenu } from "../../ui/index.ts";
import { PoolSplitPanel } from "./PoolSplitPanel.tsx";
import { UnifiedPrintRangeSection } from "./UnifiedPrintRangeSection.tsx";
import {
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  PRINTER_PT_PEER,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintPrinter, UnifiedPrintRangeState } from "./unified-print-types.ts";
import { usePrintDialogFocus } from "./usePrintDialogFocus.ts";

afterEach(cleanup);

const DEFAULT_RANGE: UnifiedPrintRangeState = {
  copies: 1,
  range_mode: "all",
  row_start: 1,
  row_end: null,
  range_every: 1,
  include_hidden: false,
  copies_column: "",
  serial_count: 1,
  reset_after_print: true,
  reset_per_record: false,
  auto_row_length: false,
  job_title: "t",
};

const PRINTERS_ALL_STATES: readonly UnifiedPrintPrinter[] = [
  { ...PRINTER_EPSON, id: "p-ready", name: "Alpha LW-Z5000", status: "ready" },
  { ...PRINTER_PT, id: "p-busy", name: "Beta PT-P950NW", status: "busy" },
  { ...PRINTER_PT_PEER, id: "p-agent", name: "Charlie 代理机", status: "agent_busy" },
  {
    ...PRINTER_PT,
    id: "p-cover",
    name: "Delta 开盖机",
    status: "stopped",
    capabilities: {
      device_state: {
        category: "stopped",
        label: "舱盖未关",
        severity: "error",
        blocking: true,
      },
    },
  },
  { ...PRINTER_PT, id: "p-offline", name: "Echo 离线机", status: "offline" },
  { ...PRINTER_PT, id: "p-unknown", name: "Foxtrot 未知机", status: "unknown" },
];

describe("P4: Custom PrintDeviceSelect & status tags without parentheses", () => {
  it("renders collapsed trigger and listbox options as name + colored status tag with zero parentheses", () => {
    const onSelectPrinter = vi.fn();
    render(
      <UnifiedPrintRangeSection
        doc={makeDoc("monochrome")}
        printers={PRINTERS_ALL_STATES}
        selectedPrinterId="p-ready"
        syncing={false}
        busy={false}
        maxCopies={100}
        downgradeTargetMode={null}
        hasPendingSubmission={false}
        range={DEFAULT_RANGE}
        activeResume={null}
        onSelectPrinter={onSelectPrinter}
        onRangeChange={vi.fn()}
        onClearResume={vi.fn()}
      />,
    );

    const trigger = screen.getByTestId("uprint-device-select");
    expect(trigger.tagName).toBe("BUTTON");
    expect(trigger.getAttribute("role")).toBe("combobox");
    expect(trigger.getAttribute("aria-haspopup")).toBe("listbox");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(trigger.textContent).not.toMatch(/[()（）]/);

    const triggerStatus = screen.getByTestId("uprint-device-select-status");
    expect(triggerStatus.textContent).toBe("就绪");
    expect(triggerStatus.getAttribute("data-status-tone")).toBe("good");

    // Open dropdown and verify all 6 statuses have semantic tones and zero parentheses
    fireEvent.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    const listbox = screen.getByTestId("uprint-device-listbox");
    expect(listbox.getAttribute("role")).toBe("listbox");
    expect(listbox.textContent).not.toMatch(/[()（）]/);

    expect(
      screen.getByTestId("uprint-device-option-status-p-ready").getAttribute("data-status-tone"),
    ).toBe("good");
    expect(
      screen.getByTestId("uprint-device-option-status-p-busy").getAttribute("data-status-tone"),
    ).toBe("busy");
    expect(
      screen.getByTestId("uprint-device-option-status-p-agent").getAttribute("data-status-tone"),
    ).toBe("busy");
    expect(
      screen.getByTestId("uprint-device-option-status-p-cover").getAttribute("data-status-tone"),
    ).toBe("warn");
    expect(screen.getByTestId("uprint-device-option-status-p-cover").textContent).toBe("舱盖未关");
    expect(
      screen.getByTestId("uprint-device-option-status-p-offline").getAttribute("data-status-tone"),
    ).toBe("bad");
    expect(
      screen.getByTestId("uprint-device-option-status-p-unknown").getAttribute("data-status-tone"),
    ).toBe("neutral");

    fireEvent.click(screen.getByTestId("uprint-device-option-p-busy"));
    expect(onSelectPrinter).toHaveBeenCalledWith("p-busy");
    expect(screen.queryByTestId("uprint-device-listbox")).toBeNull();
  });

  it("supports keyboard navigation: ArrowDown/ArrowUp, Home/End, Enter, Escape (stopImmediatePropagation), and first-letter jump", () => {
    const onSelectPrinter = vi.fn();
    const outerEscSpy = vi.fn();
    const outerListener = (e: KeyboardEvent) => {
      if (e.key === "Escape") outerEscSpy(e);
    };
    window.addEventListener("keydown", outerListener);
    try {
      render(
        <UnifiedPrintRangeSection
          doc={makeDoc("monochrome")}
          printers={PRINTERS_ALL_STATES}
          selectedPrinterId="p-ready"
          syncing={false}
          busy={false}
          maxCopies={100}
          downgradeTargetMode={null}
          hasPendingSubmission={false}
          range={DEFAULT_RANGE}
          activeResume={null}
          onSelectPrinter={onSelectPrinter}
          onRangeChange={vi.fn()}
          onClearResume={vi.fn()}
        />,
      );

      const trigger = screen.getByTestId("uprint-device-select");
      trigger.focus();

      // ArrowDown opens listbox; End/Home/ArrowUp move active option
      fireEvent.keyDown(trigger, { key: "ArrowDown" });
      expect(screen.getByTestId("uprint-device-listbox")).toBeTruthy();
      fireEvent.keyDown(trigger, { key: "End" });
      expect(
        document
          .getElementById(trigger.getAttribute("aria-activedescendant") ?? "")
          ?.getAttribute("data-printer-id"),
      ).toBe("p-offline");
      fireEvent.keyDown(trigger, { key: "Home" });
      expect(
        document
          .getElementById(trigger.getAttribute("aria-activedescendant") ?? "")
          ?.getAttribute("data-printer-id"),
      ).toBe("p-ready");

      // Escape closes listbox without leaking to parent dialog handler and restores focus to trigger
      fireEvent.keyDown(trigger, { key: "Escape" });
      expect(screen.queryByTestId("uprint-device-listbox")).toBeNull();
      expect(outerEscSpy).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(trigger);

      // A second Escape after listbox closes reaches parent window listener normally
      fireEvent.keyDown(window, { key: "Escape" });
      expect(outerEscSpy).toHaveBeenCalledTimes(1);

      // Re-open, type 'd' (Delta 开盖机) -> active option moves to p-cover, Enter selects it
      fireEvent.keyDown(trigger, { key: "Enter" });
      expect(screen.getByTestId("uprint-device-listbox")).toBeTruthy();
      fireEvent.keyDown(trigger, { key: "d" });
      const activeId = trigger.getAttribute("aria-activedescendant");
      expect(activeId).toBeTruthy();
      expect(document.getElementById(activeId ?? "")?.getAttribute("data-printer-id")).toBe(
        "p-cover",
      );

      fireEvent.keyDown(trigger, { key: "Enter" });
      expect(onSelectPrinter).toHaveBeenCalledWith("p-cover");
      expect(screen.queryByTestId("uprint-device-listbox")).toBeNull();
      expect(document.activeElement).toBe(trigger);
    } finally {
      window.removeEventListener("keydown", outerListener);
    }
  });

  it("renders shared colored status tags for primary and every candidate in PoolSplitPanel", () => {
    const offlinePeer: UnifiedPrintPrinter = {
      ...PRINTER_PT_PEER,
      id: "pt-off",
      name: "PT 离线",
      status: "offline",
      pool_ready: false,
    };
    const busyPeer: UnifiedPrintPrinter = {
      ...PRINTER_PT_PEER,
      id: "pt-ab",
      name: "PT 代理忙",
      status: "agent_busy",
      pool_ready: true,
    };
    render(
      <PoolSplitPanel
        primary={PRINTER_PT}
        printers={[PRINTER_PT, busyPeer, offlinePeer]}
        capabilities={CAPS_PT}
        pool={{ strategy: "model_and_media", candidateIds: [], priority: 50, split: false }}
        preview={null}
        busy={false}
        onChange={vi.fn()}
      />,
    );

    const primaryTag = screen.getByTestId(`pool-primary-status-${PRINTER_PT.id}`);
    expect(primaryTag.textContent).toBe("就绪");
    expect(primaryTag.getAttribute("data-status-tone")).toBe("good");

    const busyTag = screen.getByTestId("pool-candidate-status-pt-ab");
    expect(busyTag.textContent).toBe("代理繁忙");
    expect(busyTag.getAttribute("data-status-tone")).toBe("busy");

    const offTag = screen.getByTestId("pool-candidate-status-pt-off");
    expect(offTag.textContent).toBe("离线");
    expect(offTag.getAttribute("data-status-tone")).toBe("bad");
    // Must not duplicate "离线" as a separate reason next to the "离线" status tag
    expect(screen.queryByTestId("pool-candidate-reason-pt-off")).toBeNull();
  });

  it("yields Escape from usePrintDialogFocus to open listbox/menu before dismissing the dialog", () => {
    const onCloseDialog = vi.fn();
    render(<EscapeLayerDialogHarness onCloseDialog={onCloseDialog} />);

    // 1. Open listbox -> first Escape closes only listbox, NOT dialog
    const trigger = screen.getByTestId("uprint-device-select");
    fireEvent.click(trigger);
    expect(screen.getByTestId("uprint-device-listbox")).toBeTruthy();
    fireEvent.keyDown(trigger, { key: "Escape" });
    expect(screen.queryByTestId("uprint-device-listbox")).toBeNull();
    expect(onCloseDialog).not.toHaveBeenCalled();

    // 2. Open PopoverMenu -> Escape closes only menu, NOT dialog
    fireEvent.click(screen.getByTestId("harness-menu-trigger"));
    expect(screen.getByTestId("harness-menu")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("harness-menu")).toBeNull();
    expect(onCloseDialog).not.toHaveBeenCalled();

    // 3. With no inner overlay open, Escape dismisses the dialog
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseDialog).toHaveBeenCalledTimes(1);
  });
});

function EscapeLayerDialogHarness({ onCloseDialog }: { onCloseDialog: () => void }) {
  const dialogRef = useRef<HTMLDivElement | null>(null);
  usePrintDialogFocus({ open: true, containerRef: dialogRef, onClose: onCloseDialog });
  return (
    <div ref={dialogRef} role="dialog" tabIndex={-1}>
      <UnifiedPrintRangeSection
        doc={makeDoc("monochrome")}
        printers={PRINTERS_ALL_STATES}
        selectedPrinterId="p-ready"
        syncing={false}
        busy={false}
        maxCopies={100}
        downgradeTargetMode={null}
        hasPendingSubmission={false}
        range={DEFAULT_RANGE}
        activeResume={null}
        onSelectPrinter={vi.fn()}
        onRangeChange={vi.fn()}
        onClearResume={vi.fn()}
      />
      <PopoverMenu
        panelTestId="harness-menu"
        trigger={({ toggle, ...aria }) => (
          <button type="button" data-testid="harness-menu-trigger" onClick={toggle} {...aria}>
            Menu
          </button>
        )}
      >
        {() => (
          <button type="button" role="menuitem">
            Action
          </button>
        )}
      </PopoverMenu>
    </div>
  );
}
