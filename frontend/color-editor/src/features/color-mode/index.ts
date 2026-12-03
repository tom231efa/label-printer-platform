export {
  ColorModeDowngradeDialog,
  type ColorModeDowngradeDialogProps,
} from "./ColorModeDowngradeDialog.tsx";
export {
  ColorModeSwatchIcon,
  type ColorModeSwatchIconProps,
  TransitionArrowIcon,
  WarningGlyphIcon,
} from "./ColorModeIcons.tsx";
export {
  ColorModeSwitcher,
  type ColorModeSwitcherHandle,
  type ColorModeSwitcherProps,
} from "./ColorModeSwitcher.tsx";
export {
  applyColorModeTransition,
  buildDowngradeSummaryItems,
  DOWNGRADE_CATEGORY_LABEL_KEYS,
  DOWNGRADE_CATEGORY_ORDER,
  defaultStickerDefaultPalette,
  type EvaluatedDeviceSupplySwitch,
  type EvaluatedModeSwitch,
  evaluateColorCompatibility,
  evaluateColorModeSwitch,
  evaluateDeviceOrSupplySwitch,
  resolveColorModeForNewDocument,
  resolveDeviceColorMode,
  resolveDowngradeOptions,
} from "./device-capability.ts";
export type {
  ColorCompatibilityIssue,
  ColorCompatibilityResult,
  ColorModeApplyRequest,
  ColorModeApplyResult,
  ColorModeChangeAction,
  ColorModeDowngradeTarget,
  ColorModeNotificationKind,
  ColorModeSwitchTrigger,
  ColorModeTransitionOutcome,
  DeviceSupplyColorTarget,
  DeviceSwitchRequestOptions,
  DowngradeSummaryItem,
  PendingColorDowngrade,
} from "./types.ts";
export {
  type ColorModeController,
  type UseColorModeControllerParams,
  useColorModeController,
} from "./use-color-mode-controller.ts";

export const loadColorModeDowngradeDialog = () =>
  import("./ColorModeDowngradeDialog.tsx").then((m) => ({ default: m.ColorModeDowngradeDialog }));
