import type { ButtonHTMLAttributes } from "react";
import styles from "./IconButton.module.css";
import { Icon } from "./icons/Icon.tsx";
import type { IconName } from "./icons/icon-paths.ts";

export interface IconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "title"> {
  readonly icon: IconName;
  /** Concise tooltip text; also serves as accessible aria-label when no visible text is shown. */
  readonly label: string;
  /** Optional short visible text alongside the icon (e.g. primary Print button). */
  readonly showLabel?: boolean;
  readonly active?: boolean;
  readonly variant?: "ghost" | "primary" | "outlined" | "danger";
  readonly size?: "default" | "compact";
  readonly iconSize?: number;
  readonly accentIcon?: boolean;
  readonly trailingIcon?: IconName;
}

export function IconButton({
  icon,
  label,
  showLabel = false,
  active,
  variant = "ghost",
  size = "default",
  iconSize,
  accentIcon = false,
  trailingIcon,
  className,
  type = "button",
  ...rest
}: IconButtonProps) {
  const classes = [
    styles.button,
    !showLabel && !trailingIcon ? styles.iconOnly : "",
    size === "compact" ? styles.compact : "",
    active ? styles.active : "",
    variant === "primary" ? styles.primary : "",
    variant === "outlined" ? styles.outlined : "",
    variant === "danger" ? styles.danger : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  const resolvedIconSize = iconSize ?? (size === "compact" ? 15 : 18);

  return (
    <button
      type={type}
      className={classes}
      title={label}
      aria-label={label}
      aria-pressed={active !== undefined ? active : undefined}
      {...rest}
    >
      <Icon
        name={icon}
        size={resolvedIconSize}
        className={accentIcon ? styles.accentIcon : undefined}
      />
      {showLabel && <span>{label}</span>}
      {trailingIcon && <Icon name={trailingIcon} size={13} />}
    </button>
  );
}
