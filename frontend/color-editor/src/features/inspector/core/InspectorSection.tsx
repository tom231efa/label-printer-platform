import { type ReactNode, useState } from "react";
import { CoreIcon } from "./CoreIcons.tsx";
import styles from "./CoreInspector.module.css";

export interface InspectorSectionProps {
  readonly title: string;
  readonly first?: boolean;
  readonly collapsible?: boolean;
  readonly defaultOpen?: boolean;
  readonly rightSlot?: ReactNode;
  readonly testId?: string;
  readonly children: ReactNode;
}

export function InspectorSection({
  title,
  first = false,
  collapsible = false,
  defaultOpen = true,
  rightSlot,
  testId,
  children,
}: InspectorSectionProps) {
  const [open, setOpen] = useState(defaultOpen);
  const rootClass = first ? `${styles.section} ${styles.sectionFirst}` : styles.section;

  return (
    <section className={rootClass} data-testid={testId}>
      <div className={styles.sectionHead}>
        {collapsible ? (
          <button
            type="button"
            className={styles.sectionToggle}
            aria-expanded={open}
            onClick={() => setOpen((prev) => !prev)}
          >
            <CoreIcon name={open ? "chevronDown" : "chevronRight"} size={12} />
            <span>{title}</span>
          </button>
        ) : (
          <h4 className={styles.sectionTitle}>{title}</h4>
        )}
        {rightSlot}
      </div>
      {(!collapsible || open) && <div className={styles.sectionBody}>{children}</div>}
    </section>
  );
}
