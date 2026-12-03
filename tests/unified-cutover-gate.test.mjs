// Automated Cutover Gate E2E & Full Regression Suite for the Unified Label Editor (#editor?unified=1).
//
// Excluded from default `scripts/check.sh` runs unless `UNIFIED_GATE=1` is set so standard CI stays fast.
// Usage:
//   UNIFIED_GATE=1 node --test tests/unified-cutover-gate.test.mjs
// Optional env vars:
//   UNIFIED_GATE_REPORT_DIR=<dir>  Directory to write cutover-gate-report.{json,md} (default: OS tmpdir)
//   UNIFIED_GATE_BIN=<path>        Prebuilt label-printer-platform binary path
//   UNIFIED_GATE_REBUILD=1         Force rebuilding the Rust server binary
import { after, before, describe, it } from 'node:test';
import { createGateBrowserSession, loginToWorkspace } from './e2e/unified-editor/browser-harness.mjs';
import { runAutosaveStatusAndColorRedirectGate } from './e2e/unified-editor/gate-autosave.mjs';
import { runEntryParamsGate } from './e2e/unified-editor/gate-entry-params.mjs';
import { runLayersTreeGate, runDataIntegrationGate } from './e2e/unified-editor/gate-layers-and-data.mjs';
import {
  runColorModeDowngradeGate,
  runLegacyMigrationGate,
} from './e2e/unified-editor/gate-migration-and-color.mjs';
import {
  runFeatureParityAndInspectorsGate,
  runUnifiedPrintDialogGate,
} from './e2e/unified-editor/gate-parity-and-inspectors.mjs';
import { runDevicePaperSyncGate } from './e2e/unified-editor/gate-paper-sync.mjs';
import { runPageFramesBoundsGate } from './e2e/unified-editor/gate-page-frames.mjs';
import { runPixelParityGate } from './e2e/unified-editor/gate-pixel-parity.mjs';
import { runShellResponsiveAndLayoutGate } from './e2e/unified-editor/gate-shell-responsive.mjs';
import { runSitewideSwitchesAndLegacyRoutesGate } from './e2e/unified-editor/gate-sitewide-and-legacy.mjs';
import { createGateReportCollector } from './e2e/unified-editor/report-writer.mjs';
import { startIsolatedServer } from './e2e/unified-editor/server-harness.mjs';

const GATE_ENABLED = process.env.UNIFIED_GATE === '1';

describe(
  'unified editor cutover gate E2E suite (set UNIFIED_GATE=1 to execute)',
  { skip: !GATE_ENABLED, timeout: 420_000 },
  () => {
    let server = null;
    let session = null;
    const report = createGateReportCollector();

    before(async () => {
      server = await startIsolatedServer();
      session = await createGateBrowserSession({ headless: true });
      session.setSection('login');
      await loginToWorkspace(session.page, server.origin, server.adminToken);
    });

    it('G1: feature parity matrix, 7 ribbon tabs, 14 inspector states, drawer, and modals', async () => {
      await runFeatureParityAndInspectorsGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G1-shell-responsive: topbar non-overlap across 3 widths x 2 zooms, usable canvas width, narrow overlays, layers alignment, and drawer Escape focus', async () => {
      await runShellResponsiveAndLayoutGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G1-print: unified print dialog (skipped automatically while data-print-slot="disabled")', async (t) => {
      const outcome = await runUnifiedPrintDialogGate({
        page: session.page,
        server,
        session,
        report,
      });
      if (outcome.skipped) {
        t.skip(outcome.reason);
      }
    });

    it('G1-paper-sync: device printable-height sync, preview/submit completion across all simulated families, and legacy parity', async () => {
      await runDevicePaperSyncGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G1-frames: dotted page frame outer edge strictly inside printable area with automatic margin reflow', async () => {
      await runPageFramesBoundsGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G2: 18 monochrome golden fixtures 0-pixel RGBA diff and live /api/images/monochrome SHA-256 parity', async () => {
      await runPixelParityGate({ server, report });
    });

    it('G3: 47 built-in templates and legacy v1/v2 template & draft non-destructive migration', async () => {
      await runLegacyMigrationGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G4: tri-state color mode upgrades, manual/device/supply downgrade dialogs, and 1-step undo', async () => {
      await runColorModeDowngradeGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G5: layer group tree expand/collapse, rename, group lock/hide, drag-drop in/out, and table guard', async () => {
      await runLayersTreeGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G7: #data standalone view and bidirectional dataset sync with unified editor', async () => {
      await runDataIntegrationGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G11: entry params precedence, recovery resume_page, fallbacks, URL downgrade confirm, and leave teardown', async () => {
      await runEntryParamsGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G12: debounced autosave, unsaved guards, truthful status bar, print source_ref, and #color-editor redirect (UF-01/UF-03/UF-16)', async () => {
      await runAutosaveStatusAndColorRedirectGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G6 + G8 + G9: site-wide left-label/right-slider switches, wording/DAG/line guards, legacy routes, and zero runtime errors', async () => {
      await runSitewideSwitchesAndLegacyRoutesGate({
        page: session.page,
        server,
        session,
        report,
      });
    });

    it('G10: physical printer hardware verification (manual sign-off gate)', (t) => {
      const reason = '需实机物理硬件复测（PT-P950NW / LW-Z5000 及双色/全彩实机出纸核对），自动化套件跳过';
      report.recordGate({
        gateId: 'G10',
        title: '关键机型实机出纸复测确认',
        status: 'skipped',
        durationMs: 0,
        skipReason: reason,
        checks: [],
      });
      t.skip(reason);
    });

    after(async () => {
      const diagnostics = session
        ? session.getDiagnostics()
        : { consoleErrors: [], pageErrors: [], failedRequests: [], nativeDialogs: [] };
      const { jsonPath, mdPath, summary } = report.writeReport(diagnostics);
      console.log(
        `\n[unified-cutover-gate] report written:\n  JSON: ${jsonPath}\n  MD:   ${mdPath}\n` +
          `  Summary: ${summary.counts.passed} passed, ${summary.counts.failed} failed, ${summary.counts.skipped} skipped | ` +
          `consoleErrors=${summary.runtimeDiagnostics.consoleErrorsCount} | ` +
          `pageErrors=${summary.runtimeDiagnostics.pageErrorsCount} | ` +
          `switchViolations=${summary.switchAudit.violationCount} (${summary.switchAudit.totalSwitchesChecked} checked) | ` +
          `printSlot=${summary.printSlotState} | ` +
          `duration=${(summary.totalDurationMs / 1000).toFixed(2)}s\n`,
      );
      if (session) await session.close();
      if (server) await server.close();
    });
  },
);
