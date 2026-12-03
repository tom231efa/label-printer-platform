//! The list of embedded files of the native web client.

/// Every file the page may request. Nothing outside this list is served.
pub(super) const FILES: &[(&str, &[u8])] = &[
    ("index.html", include_bytes!("../web/index.html")),
    ("favicon.svg", include_bytes!("../web/favicon.svg")),
    ("style.css", include_bytes!("../web/style.css")),
    ("editor.css", include_bytes!("../web/editor.css")),
    ("app.js", include_bytes!("../web/app.js")),
    (
        "agent-helpers.js",
        include_bytes!("../web/agent-helpers.js"),
    ),
    (
        "agent-wifi-direct.js",
        include_bytes!("../web/agent-wifi-direct.js"),
    ),
    (
        "agent-wifi-direct-ui.js",
        include_bytes!("../web/agent-wifi-direct-ui.js"),
    ),
    ("channel-link.js", include_bytes!("../web/channel-link.js")),
    ("app-agents.js", include_bytes!("../web/app-agents.js")),
    ("app-common.js", include_bytes!("../web/app-common.js")),
    ("app-printers.js", include_bytes!("../web/app-printers.js")),
    (
        "device-settings.js",
        include_bytes!("../web/device-settings.js"),
    ),
    ("discovery.js", include_bytes!("../web/discovery.js")),
    ("supply-art.js", include_bytes!("../web/supply-art.js")),
    (
        "supply-select.js",
        include_bytes!("../web/supply-select.js"),
    ),
    ("art-select.js", include_bytes!("../web/art-select.js")),
    ("audit-format.js", include_bytes!("../web/audit-format.js")),
    (
        "catalog-filter.js",
        include_bytes!("../web/catalog-filter.js"),
    ),
    (
        "unified-editor-host.js",
        include_bytes!("../web/unified-editor-host.js"),
    ),
    (
        "label-style-art-parts.js",
        include_bytes!("../web/label-style-art-parts.js"),
    ),
    ("cut-mode-art.js", include_bytes!("../web/cut-mode-art.js")),
    ("data-view.js", include_bytes!("../web/data-view.js")),
    ("app-jobs.js", include_bytes!("../web/app-jobs.js")),
    ("job-recovery.js", include_bytes!("../web/job-recovery.js")),
    (
        "job-recovery-helpers.js",
        include_bytes!("../web/job-recovery-helpers.js"),
    ),
    ("ui.js", include_bytes!("../web/ui.js")),
    (
        "notice-details.js",
        include_bytes!("../web/notice-details.js"),
    ),
    ("notice-timer.js", include_bytes!("../web/notice-timer.js")),
    ("notice-toast.js", include_bytes!("../web/notice-toast.js")),
    ("issues.js", include_bytes!("../web/issues.js")),
    ("icons.js", include_bytes!("../web/icons.js")),
    (
        "editor-routing.js",
        include_bytes!("../web/editor-routing.js"),
    ),
    ("editor-model.js", include_bytes!("../web/editor-model.js")),
    ("editor-page.js", include_bytes!("../web/editor-page.js")),
    (
        "editor-page-units.js",
        include_bytes!("../web/editor-page-units.js"),
    ),
    (
        "editor-margins.js",
        include_bytes!("../web/editor-margins.js"),
    ),
    (
        "editor-barcode.js",
        include_bytes!("../web/editor-barcode.js"),
    ),
    (
        "editor-barcode-sequence.js",
        include_bytes!("../web/editor-barcode-sequence.js"),
    ),
    (
        "editor-overlay-palette.js",
        include_bytes!("../web/editor-overlay-palette.js"),
    ),
    (
        "editor-canvas-guides.js",
        include_bytes!("../web/editor-canvas-guides.js"),
    ),
    ("editor-data.js", include_bytes!("../web/editor-data.js")),
    (
        "editor-data-dock.js",
        include_bytes!("../web/editor-data-dock.js"),
    ),
    (
        "editor-data-model.js",
        include_bytes!("../web/editor-data-model.js"),
    ),
    (
        "editor-data-ops.js",
        include_bytes!("../web/editor-data-ops.js"),
    ),
    (
        "editor-data-ui.js",
        include_bytes!("../web/editor-data-ui.js"),
    ),
    (
        "editor-datetime.js",
        include_bytes!("../web/editor-datetime.js"),
    ),
    (
        "editor-shapes.js",
        include_bytes!("../web/editor-shapes.js"),
    ),
    (
        "editor-symbols.js",
        include_bytes!("../web/editor-symbols.js"),
    ),
    (
        "editor-frames.js",
        include_bytes!("../web/editor-frames.js"),
    ),
    (
        "templates-asset.json",
        include_bytes!("../web/templates-asset.json"),
    ),
    (
        "templates-cable.json",
        include_bytes!("../web/templates-cable.json"),
    ),
    (
        "templates-storage.json",
        include_bytes!("../web/templates-storage.json"),
    ),
    (
        "templates-archive.json",
        include_bytes!("../web/templates-archive.json"),
    ),
    (
        "templates-office.json",
        include_bytes!("../web/templates-office.json"),
    ),
    (
        "templates-safety.json",
        include_bytes!("../web/templates-safety.json"),
    ),
    (
        "templates-expiry.json",
        include_bytes!("../web/templates-expiry.json"),
    ),
    (
        "templates-home.json",
        include_bytes!("../web/templates-home.json"),
    ),
    (
        "symbols-electric.json",
        include_bytes!("../web/symbols-electric.json"),
    ),
    (
        "symbols-warning.json",
        include_bytes!("../web/symbols-warning.json"),
    ),
    (
        "symbols-chemical.json",
        include_bytes!("../web/symbols-chemical.json"),
    ),
    (
        "symbols-logistics.json",
        include_bytes!("../web/symbols-logistics.json"),
    ),
    (
        "symbols-cable.json",
        include_bytes!("../web/symbols-cable.json"),
    ),
    (
        "symbols-office.json",
        include_bytes!("../web/symbols-office.json"),
    ),
    (
        "symbols-device.json",
        include_bytes!("../web/symbols-device.json"),
    ),
    (
        "symbols-arrows.json",
        include_bytes!("../web/symbols-arrows.json"),
    ),
    (
        "symbols-marks.json",
        include_bytes!("../web/symbols-marks.json"),
    ),
    (
        "symbols-life.json",
        include_bytes!("../web/symbols-life.json"),
    ),
    (
        "editor-table-borders.js",
        include_bytes!("../web/editor-table-borders.js"),
    ),
    (
        "editor-table-cell-content.js",
        include_bytes!("../web/editor-table-cell-content.js"),
    ),
    (
        "editor-table-grid.js",
        include_bytes!("../web/editor-table-grid.js"),
    ),
    (
        "editor-text-layout.js",
        include_bytes!("../web/editor-text-layout.js"),
    ),
    (
        "editor-sequence.js",
        include_bytes!("../web/editor-sequence.js"),
    ),
    (
        "epson-precut-ui.js",
        include_bytes!("../web/epson-precut-ui.js"),
    ),
    (
        "print-settings.js",
        include_bytes!("../web/print-settings.js"),
    ),
    (
        "print-settings-brother.js",
        include_bytes!("../web/print-settings-brother.js"),
    ),
    (
        "print-settings-ql2.js",
        include_bytes!("../web/print-settings-ql2.js"),
    ),
    (
        "print-settings-rules.js",
        include_bytes!("../web/print-settings-rules.js"),
    ),
    (
        "print-configuration.js",
        include_bytes!("../web/print-configuration.js"),
    ),
    (
        "print-coordination.js",
        include_bytes!("../web/print-coordination.js"),
    ),
    (
        "printer-linkage.js",
        include_bytes!("../web/printer-linkage.js"),
    ),
    (
        "editor-native-print.js",
        include_bytes!("../web/editor-native-print.js"),
    ),
    ("quick-print.js", include_bytes!("../web/quick-print.js")),
    ("print-pool.js", include_bytes!("../web/print-pool.js")),
    (
        "print-pool-variants.js",
        include_bytes!("../web/print-pool-variants.js"),
    ),
];
