import { useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import { FILTER_OPERATOR_LIST } from "./mono-data-bridge.ts";
import type { DataFilterCompareMode, DataFilterCondition, DataFilterOperatorId } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface DataFilterSortPanelProps {
  readonly controller: DataMergeController;
}

const COMPARE_OPTIONS: readonly DataFilterCompareMode[] = ["auto", "text", "number"];
const SORT_LEVELS = [0, 1, 2] as const;

/**
 * Search (case-sensitive / exact-field ToggleSwitch), 3-level sorting,
 * and 12-operator multi-condition filtering powered by `shared-mono/editor-data-model`.
 */
export function DataFilterSortPanel({ controller }: DataFilterSortPanelProps) {
  const { allFields, viewFilter } = controller;
  const [ruleError, setRuleError] = useState<string | null>(null);
  const [draftValues, setDraftValues] = useState<Readonly<Record<number, string>>>({});
  const ruleKeySeqRef = useRef(0);
  const ruleKeysRef = useRef<string[]>([]);

  while (ruleKeysRef.current.length < viewFilter.filters.length) {
    ruleKeySeqRef.current += 1;
    ruleKeysRef.current.push(`rule-${ruleKeySeqRef.current}`);
  }
  if (ruleKeysRef.current.length > viewFilter.filters.length) {
    ruleKeysRef.current.length = viewFilter.filters.length;
  }

  const visibleSortLevels =
    allFields.length === 0
      ? 0
      : viewFilter.sorts.length >= 2
        ? 3
        : viewFilter.sorts.length === 1
          ? 2
          : 1;

  const applyConditionChange = (idx: number, next: DataFilterCondition) => {
    const err = controller.updateFilter(idx, next);
    setRuleError(err);
    if (!err) {
      setDraftValues((prev) => {
        if (!(idx in prev)) return prev;
        const copy = { ...prev };
        delete copy[idx];
        return copy;
      });
    }
  };

  if (allFields.length === 0) {
    return (
      <div className={styles.emptyPanel} data-testid="data-filter-empty">
        <button
          type="button"
          className={styles.primaryBtn}
          onClick={() => controller.setDialogTab("dataset")}
        >
          <DataMergeIcon name="database" size={14} />
          <span>{t("dataMerge.tab.dataset")}</span>
        </button>
      </div>
    );
  }

  return (
    <div className={styles.panelStack} data-testid="data-filter-sort-panel">
      {/* Search section */}
      <section className={styles.sectionBox}>
        <div className={styles.sectionHead}>
          <span className={styles.sectionTitle}>{t("dataMerge.filter.search")}</span>
        </div>
        <div className={styles.searchRow}>
          <input
            type="search"
            className={`${styles.input} ${styles.grow}`}
            placeholder={t("dataMerge.filter.searchPlaceholder")}
            aria-label={t("dataMerge.filter.search")}
            value={viewFilter.query}
            data-testid="data-filter-search-input"
            onChange={(e) => controller.setQuery(e.target.value)}
          />
        </div>
        <div className={styles.switchGrid}>
          <ToggleSwitch
            label={t("dataMerge.filter.matchCase")}
            checked={viewFilter.search_match_case}
            onChange={controller.setSearchMatchCase}
            testId="data-filter-search-case"
          />
          <ToggleSwitch
            label={t("dataMerge.filter.exactField")}
            checked={viewFilter.search_exact_field}
            onChange={controller.setSearchExactField}
            testId="data-filter-search-exact"
          />
        </div>
      </section>

      {/* 3-level sort section */}
      <section className={styles.sectionBox} data-testid="data-sort-section">
        <div className={styles.sectionHead}>
          <span className={styles.sectionTitle}>{t("dataMerge.filter.sortTitle")}</span>
        </div>
        <div className={styles.sortList}>
          {SORT_LEVELS.slice(0, visibleSortLevels).map((level) => {
            const current = viewFilter.sorts[level] ?? { column: "", descending: false };
            const levelLabel =
              level === 0
                ? t("dataMerge.filter.sortNone")
                : t("dataMerge.filter.sortLevel", { level: level + 1 });
            return (
              <div
                key={`sort-level-${level}`}
                className={styles.sortItem}
                data-testid={`data-sort-level-${level}`}
              >
                <select
                  className={styles.select}
                  aria-label={levelLabel}
                  value={current.column}
                  data-testid={`data-sort-col-${level}`}
                  onChange={(e) => controller.setSortColumn(level, e.target.value)}
                >
                  <option value="">{levelLabel}</option>
                  {allFields.map((name) => (
                    <option key={name} value={name}>
                      {name}
                    </option>
                  ))}
                </select>
                {current.column && (
                  <button
                    type="button"
                    className={styles.btn}
                    title={
                      current.descending
                        ? t("dataMerge.filter.sortDesc")
                        : t("dataMerge.filter.sortAsc")
                    }
                    aria-label={
                      current.descending
                        ? t("dataMerge.filter.sortDesc")
                        : t("dataMerge.filter.sortAsc")
                    }
                    data-testid={`data-sort-dir-${level}`}
                    onClick={() => controller.toggleSortDirection(level)}
                  >
                    <DataMergeIcon name={current.descending ? "sortDesc" : "sortAsc"} size={14} />
                    <span>
                      {current.descending
                        ? t("dataMerge.filter.sortDesc")
                        : t("dataMerge.filter.sortAsc")}
                    </span>
                  </button>
                )}
              </div>
            );
          })}
        </div>
      </section>

      {/* Multi-condition filter rules */}
      <section className={styles.sectionBox} data-testid="data-filter-rules-section">
        <div className={styles.sectionHead}>
          <span className={styles.sectionTitle}>{t("dataMerge.filter.rulesTitle")}</span>
          <div className={styles.inlineActions}>
            <button
              type="button"
              className={styles.btn}
              data-testid="data-filter-add-rule"
              onClick={() => {
                setRuleError(null);
                controller.addFilter();
              }}
            >
              <DataMergeIcon name="plus" size={14} />
              <span>{t("dataMerge.filter.addRule")}</span>
            </button>
            <button
              type="button"
              className={styles.btn}
              disabled={viewFilter.filters.length === 0}
              data-testid="data-filter-clear-rules"
              onClick={() => {
                setRuleError(null);
                setDraftValues({});
                controller.clearFilters();
              }}
            >
              <DataMergeIcon name="trash" size={14} />
              <span>{t("dataMerge.filter.clearRules")}</span>
            </button>
          </div>
        </div>

        {viewFilter.filters.length > 0 && (
          <div className={styles.ruleList}>
            {viewFilter.filters.map((rule, idx) => {
              const opMeta =
                FILTER_OPERATOR_LIST.find((op) => op.id === rule.operator) ??
                FILTER_OPERATOR_LIST[0];
              const shownValue = idx in draftValues ? (draftValues[idx] ?? "") : rule.value;
              const ruleKey = ruleKeysRef.current[idx] ?? rule.field;
              return (
                <div
                  key={ruleKey}
                  className={styles.filterRuleCard}
                  data-testid={`data-filter-rule-${idx}`}
                >
                  <div className={styles.filterRuleTop}>
                    <select
                      className={styles.select}
                      aria-label={t("dataMerge.filter.fieldAria")}
                      value={rule.field}
                      data-testid={`data-filter-field-${idx}`}
                      onChange={(e) =>
                        applyConditionChange(idx, { ...rule, field: e.target.value })
                      }
                    >
                      {allFields.map((name) => (
                        <option key={name} value={name}>
                          {name}
                        </option>
                      ))}
                    </select>

                    <select
                      className={styles.select}
                      aria-label={t("dataMerge.filter.opAria")}
                      value={rule.operator}
                      data-testid={`data-filter-op-${idx}`}
                      onChange={(e) => {
                        const nextOp = e.target.value as DataFilterOperatorId;
                        const nextMeta = FILTER_OPERATOR_LIST.find((item) => item.id === nextOp);
                        applyConditionChange(idx, {
                          ...rule,
                          operator: nextOp,
                          compare: nextMeta?.supportsCompare ? rule.compare : "auto",
                        });
                      }}
                    >
                      {FILTER_OPERATOR_LIST.map((op) => (
                        <option key={op.id} value={op.id}>
                          {t(`dataMerge.filter.op.${op.id}`)}
                        </option>
                      ))}
                    </select>

                    {opMeta?.supportsCompare && (
                      <select
                        className={styles.select}
                        aria-label={t("dataMerge.filter.compareAria")}
                        value={rule.compare}
                        data-testid={`data-filter-compare-${idx}`}
                        onChange={(e) => {
                          const nextCmp = e.target.value as DataFilterCompareMode;
                          const err = controller.updateFilter(idx, {
                            ...rule,
                            compare: nextCmp,
                            value: shownValue,
                          });
                          setRuleError(err);
                        }}
                      >
                        {COMPARE_OPTIONS.map((cmp) => (
                          <option key={cmp} value={cmp}>
                            {t(`dataMerge.filter.compare.${cmp}`)}
                          </option>
                        ))}
                      </select>
                    )}

                    <input
                      type="text"
                      className={`${styles.input} ${styles.grow}`}
                      placeholder={t("dataMerge.filter.valuePlaceholder")}
                      aria-label={t("dataMerge.filter.valuePlaceholder")}
                      value={shownValue}
                      data-testid={`data-filter-value-${idx}`}
                      onChange={(e) => {
                        const raw = e.target.value;
                        setDraftValues((prev) => ({ ...prev, [idx]: raw }));
                        const err = controller.updateFilter(idx, { ...rule, value: raw });
                        setRuleError(err);
                      }}
                    />

                    <button
                      type="button"
                      className={styles.iconBtn}
                      title={t("dataMerge.filter.deleteRule")}
                      aria-label={t("dataMerge.filter.deleteRule")}
                      data-testid={`data-filter-remove-${idx}`}
                      onClick={() => {
                        setRuleError(null);
                        setDraftValues({});
                        ruleKeysRef.current.splice(idx, 1);
                        controller.removeFilter(idx);
                      }}
                    >
                      <DataMergeIcon name="trash" size={14} />
                    </button>
                  </div>

                  <div className={styles.filterRuleSwitch}>
                    <ToggleSwitch
                      label={t("dataMerge.filter.matchCase")}
                      checked={rule.case_sensitive}
                      onChange={(checked) =>
                        applyConditionChange(idx, { ...rule, case_sensitive: checked })
                      }
                      testId={`data-filter-case-${idx}`}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {ruleError && (
          <NoticeBanner compact tone="error" message={ruleError} testId="data-filter-error" />
        )}
      </section>
    </div>
  );
}
