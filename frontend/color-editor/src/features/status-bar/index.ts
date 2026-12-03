export { IssueDrawer, type IssueDrawerProps } from "./IssueDrawer.tsx";
export {
  ColorModeDotIcon,
  type ColorModeDotIconProps,
  ErrorCircleIcon,
  type StatusIconProps,
  WarningTriangleIcon,
} from "./StatusBarIcons.tsx";
export {
  type AggregateStatusIssuesParams,
  aggregateStatusIssues,
  buildColorCompatibilityIssue,
  type CollectDocumentIssuesOptions,
  collectDocumentIssues,
  normalizeAndSortStatusIssues,
  normalizeExternalIssues,
  rotatedObjectBoundsMm,
  summarizeStatusIssues,
} from "./status-issues.ts";
export {
  formatPhysicalSize,
  formatSelectionSummary,
  type ResolveDraftPresentationParams,
  resolveDraftPresentation,
} from "./status-metrics.ts";
export type {
  ColorCompatibilityIssueInput,
  ExternalStatusIssueInput,
  StatusDisplayUnit,
  StatusDraftAction,
  StatusDraftPresentation,
  StatusDraftState,
  StatusDraftStatusKind,
  StatusIssueAction,
  StatusIssueConfirm,
  StatusIssueInput,
  StatusIssueItem,
  StatusIssueSeverity,
  StatusIssueSource,
  StatusIssuesSummary,
  StatusSelectionKind,
  StatusSelectionSummary,
} from "./types.ts";
export { UnifiedStatusBar, type UnifiedStatusBarProps } from "./UnifiedStatusBar.tsx";
