// Structured JSON and Markdown report builder for the unified-editor cutover gate suite.
// Always writes outside the repository (defaults to OS temp directory unless UNIFIED_GATE_REPORT_DIR is set).
import { mkdirSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export function createGateReportCollector() {
  const startedAt = Date.now();
  const gates = [];
  const switchAudits = [];
  const defects = [];
  const docDiscrepancies = [];
  const skippedItems = [];
  let printSlotState = 'unknown';

  return {
    setPrintSlotState(state) {
      printSlotState = state;
    },
    getPrintSlotState() {
      return printSlotState;
    },
    recordGate(entry) {
      gates.push({
        gateId: entry.gateId,
        title: entry.title,
        status: entry.status,
        durationMs: entry.durationMs ?? 0,
        skipReason: entry.skipReason ?? null,
        checks: entry.checks ?? [],
        evidence: entry.evidence ?? {},
        error: entry.error ?? null,
      });
      if (entry.status === 'skipped') {
        skippedItems.push({
          gateId: entry.gateId,
          title: entry.title,
          reason: entry.skipReason || 'skipped',
        });
      }
    },
    recordSkippedSubcase({ gateId, title, reason }) {
      skippedItems.push({ gateId, title, reason });
    },
    recordSwitchAudit(auditResult) {
      if (!auditResult) return;
      switchAudits.push({
        context: auditResult.context,
        checkedCount: auditResult.checkedCount,
        violationCount: auditResult.violationCount,
        violations: auditResult.violations,
      });
    },
    recordDefect(defect) {
      defects.push({
        severity: defect.severity || 'medium',
        gateId: defect.gateId || '',
        title: defect.title,
        steps: defect.steps || [],
        expected: defect.expected || '',
        actual: defect.actual || '',
        files: defect.files || [],
      });
    },
    recordDocDiscrepancy(item) {
      docDiscrepancies.push(item);
    },
    getSwitchSummary() {
      let totalChecked = 0;
      let totalViolations = 0;
      const allViolations = [];
      for (const item of switchAudits) {
        totalChecked += item.checkedCount;
        totalViolations += item.violationCount;
        for (const v of item.violations) allViolations.push(v);
      }
      return {
        contextsScanned: switchAudits.length,
        totalChecked,
        totalViolations,
        violations: allViolations,
      };
    },
    buildSummary(diagnostics) {
      const totalDurationMs = Date.now() - startedAt;
      const switchSummary = this.getSwitchSummary();
      const counts = {
        total: gates.length,
        passed: gates.filter((g) => g.status === 'passed').length,
        failed: gates.filter((g) => g.status === 'failed').length,
        skipped: gates.filter((g) => g.status === 'skipped').length,
      };
      return {
        schema_version: 1,
        generatedAt: new Date().toISOString(),
        totalDurationMs,
        printSlotState,
        counts,
        runtimeDiagnostics: {
          consoleErrorsCount: diagnostics.consoleErrors.length,
          expectedAuthProbesCount: (diagnostics.expectedAuthProbes || []).length,
          pageErrorsCount: diagnostics.pageErrors.length,
          server5xxCount: diagnostics.failedRequests.length,
          nativeDialogsCount: diagnostics.nativeDialogs.length,
          consoleErrors: diagnostics.consoleErrors,
          expectedAuthProbes: diagnostics.expectedAuthProbes || [],
          pageErrors: diagnostics.pageErrors,
          failedRequests: diagnostics.failedRequests,
        },
        switchAudit: {
          contextsScanned: switchSummary.contextsScanned,
          totalSwitchesChecked: switchSummary.totalChecked,
          violationCount: switchSummary.totalViolations,
          violations: switchSummary.violations,
        },
        gates,
        skippedCases: skippedItems,
        defects,
        docDiscrepancies,
      };
    },
    writeReport(diagnostics, outputDirOverride = null) {
      const summary = this.buildSummary(diagnostics);
      const stamp = new Date().toISOString().replace(/[:.]/g, '-');
      const outDir =
        outputDirOverride ||
        process.env.UNIFIED_GATE_REPORT_DIR ||
        path.join(os.tmpdir(), `unified-cutover-gate-${stamp}`);
      mkdirSync(outDir, { recursive: true });
      const jsonPath = path.join(outDir, 'cutover-gate-report.json');
      const mdPath = path.join(outDir, 'cutover-gate-report.md');
      writeFileSync(jsonPath, `${JSON.stringify(summary, null, 2)}\n`, 'utf8');
      writeFileSync(mdPath, renderMarkdownReport(summary), 'utf8');
      return { outDir, jsonPath, mdPath, summary };
    },
  };
}

function statusBadge(status) {
  if (status === 'passed') return 'PASS';
  if (status === 'failed') return 'FAIL';
  return 'SKIP';
}

function renderMarkdownReport(summary) {
  const lines = [
    '# Unified Editor Cutover Gate Report',
    '',
    `- Generated: ${summary.generatedAt}`,
    `- Total duration: ${(summary.totalDurationMs / 1000).toFixed(2)}s`,
    `- Print slot state: \`${summary.printSlotState}\``,
    `- Gates: ${summary.counts.passed} passed / ${summary.counts.failed} failed / ${summary.counts.skipped} skipped (total ${summary.counts.total})`,
    `- Console errors: ${summary.runtimeDiagnostics.consoleErrorsCount}`,
    `- Uncaught page errors: ${summary.runtimeDiagnostics.pageErrorsCount}`,
    `- Switch layout violations: ${summary.switchAudit.violationCount} (checked ${summary.switchAudit.totalSwitchesChecked} switches across ${summary.switchAudit.contextsScanned} views)`,
    '',
    '## Gate Summary',
    '',
    '| Gate | Title | Status | Duration (ms) | Notes |',
    '| --- | --- | :---: | ---: | --- |',
  ];

  for (const g of summary.gates) {
    const note = g.skipReason || g.error || `${g.checks.length} checks`;
    lines.push(`| ${g.gateId} | ${g.title} | ${statusBadge(g.status)} | ${g.durationMs} | ${String(note).replace(/\|/g, '/').slice(0, 120)} |`);
  }

  if (summary.skippedCases.length > 0) {
    lines.push('', '## Skipped Cases', '');
    for (const s of summary.skippedCases) {
      lines.push(`- **${s.gateId} · ${s.title}**: ${s.reason}`);
    }
  }

  if (summary.switchAudit.violations.length > 0) {
    lines.push('', '## Switch Layout Violations', '');
    for (const v of summary.switchAudit.violations) {
      lines.push(`- \`${v.context}\` · \`${v.control}\` ("${v.labelText}"): ${v.issues.join('; ')}`);
    }
  }

  if (summary.defects.length > 0) {
    lines.push('', '## Product Defects Found', '');
    for (const d of summary.defects) {
      const filesSuffix = d.files?.length ? ` | files=${d.files.join(', ')}` : '';
      lines.push(`- [${d.severity.toUpperCase()}] (${d.gateId}) ${d.title}: expected=${d.expected}; actual=${d.actual}${filesSuffix}`);
    }
  }

  if (summary.docDiscrepancies.length > 0) {
    lines.push('', '## Design vs Code Discrepancies', '');
    for (const item of summary.docDiscrepancies) {
      lines.push(`- ${item}`);
    }
  }

  return `${lines.join('\n')}\n`;
}
