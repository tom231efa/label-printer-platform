import styles from "./Icon.module.css";
import { ICON_PATHS, type IconName } from "./icon-paths.ts";

export interface IconProps {
  readonly name: IconName;
  readonly size?: number;
  readonly className?: string;
}

export function Icon({ name, size = 18, className }: IconProps) {
  const path = ICON_PATHS[name];
  const merged = className ? `${styles.icon} ${className}` : styles.icon;
  return (
    <svg
      className={merged}
      width={size}
      height={size}
      viewBox="0 0 20 20"
      aria-hidden="true"
      focusable="false"
    >
      <path d={path} />
    </svg>
  );
}
