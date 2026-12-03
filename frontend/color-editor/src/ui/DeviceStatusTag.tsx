import styles from "./DeviceStatusTag.module.css";

export type DeviceStatusTagTone = "good" | "busy" | "warn" | "bad" | "neutral";

export interface DeviceStatusTagProps {
  readonly label: string;
  readonly tone: DeviceStatusTagTone;
  readonly title?: string;
  readonly testId?: string;
  readonly className?: string;
}

const TONE_CLASS: Readonly<Record<DeviceStatusTagTone, string>> = {
  good: styles.good ?? "",
  busy: styles.busy ?? "",
  warn: styles.warn ?? "",
  bad: styles.bad ?? "",
  neutral: styles.neutral ?? "",
};

/** Compact colored pill badge for printer operational status (zero parentheses). */
export function DeviceStatusTag({ label, tone, title, testId, className }: DeviceStatusTagProps) {
  const cls = [styles.tag, TONE_CLASS[tone], className ?? ""].filter(Boolean).join(" ");
  return (
    <span className={cls} data-status-tone={tone} data-testid={testId} title={title}>
      {label}
    </span>
  );
}
