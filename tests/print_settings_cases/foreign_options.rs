use super::{brother_printer, epson_printer};
use label_printer_platform::{
    model::Printer, models, print_automation, print_profiles, print_settings::PrintSettings,
};
use serde_json::json;

#[test]
fn die_cut_alignment_offsets_are_cleared_for_all_non_epson_families_and_enforced_on_epson() {
    // 1. All 6 non-Epson families clear Epson die-cut alignment offsets in drop_foreign_options.
    for adapter in [
        models::ADAPTER_BROTHER_RASTER,
        models::ADAPTER_BROTHER_QL,
        models::ADAPTER_BROTHER_QL2,
        models::ADAPTER_BROTHER_TDRJ,
        models::ADAPTER_BROTHER_FBPL,
        models::ADAPTER_BROTHER_VC500W,
    ] {
        let mut settings = PrintSettings {
            die_cut_width_offset: Some(2),
            die_cut_length_offset: Some(-3),
            ..Default::default()
        };
        print_profiles::drop_foreign_options(adapter, &mut settings);
        assert_eq!(
            settings.die_cut_width_offset, None,
            "{adapter} must clear die_cut_width_offset"
        );
        assert_eq!(
            settings.die_cut_length_offset, None,
            "{adapter} must clear die_cut_length_offset"
        );
    }

    // Epson keeps its own die-cut alignment offsets in drop_foreign_options.
    let mut epson_kept = PrintSettings {
        die_cut_width_offset: Some(2),
        die_cut_length_offset: Some(-3),
        ..Default::default()
    };
    print_profiles::drop_foreign_options(models::ADAPTER_EPSON_LABELWORKS, &mut epson_kept);
    assert_eq!(epson_kept.die_cut_width_offset, Some(2));
    assert_eq!(epson_kept.die_cut_length_offset, Some(-3));

    // 2. Non-Epson option validators reject direct die-cut alignment offsets, while resolve /
    //    auto-configuration clear them cleanly.
    let mk_printer = |adapter: &str, model: &str, width: Option<u8>, cap: serde_json::Value| {
        serde_json::from_value::<Printer>(json!({
            "id": format!("p-{adapter}"),
            "name": model,
            "manufacturer": "Brother",
            "model": model,
            "location": "",
            "adapter": adapter,
            "endpoint": "tcp://192.0.2.20:9100",
            "web_url": null,
            "media_width_mm": width,
            "enabled": true,
            "capabilities": cap,
            "status": "ready",
            "last_seen": 1,
            "last_error": null,
            "created_at": 1
        }))
        .unwrap()
    };

    let p_brother = brother_printer(1, 12);
    let p_ql = mk_printer(models::ADAPTER_BROTHER_QL, "QL-820NWB", Some(62), json!({}));
    let p_ql2 = mk_printer(
        models::ADAPTER_BROTHER_QL2,
        "QL-2150NWB",
        Some(62),
        json!({}),
    );
    let p_tdrj = mk_printer(models::ADAPTER_BROTHER_TDRJ, "TD-2130N", None, json!({}));
    let p_fbpl = mk_printer(models::ADAPTER_BROTHER_FBPL, "TD-4420TN", None, json!({}));
    let p_vc500w = mk_printer(
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        Some(25),
        json!({}),
    );

    let with_offsets = |mut base: PrintSettings| {
        base.die_cut_width_offset = Some(1);
        base.die_cut_length_offset = Some(-2);
        base
    };
    assert!(
        print_profiles::brother_options(
            &with_offsets(print_profiles::defaults(&p_brother).unwrap()),
            &p_brother
        )
        .is_err()
    );
    assert!(
        print_profiles::ql_options(
            &with_offsets(print_profiles::defaults(&p_ql).unwrap()),
            &p_ql
        )
        .is_err()
    );
    assert!(
        print_profiles::ql2_options(
            &with_offsets(print_profiles::defaults(&p_ql2).unwrap()),
            &p_ql2
        )
        .is_err()
    );
    assert!(
        print_profiles::tdrj_options(
            &with_offsets(print_profiles::defaults(&p_tdrj).unwrap()),
            &p_tdrj
        )
        .is_err()
    );
    assert!(
        print_profiles::fbpl_options(
            &with_offsets(print_profiles::defaults(&p_fbpl).unwrap()),
            &p_fbpl
        )
        .is_err()
    );
    assert!(
        print_profiles::vc500w_options(&with_offsets(print_profiles::defaults(&p_vc500w).unwrap()))
            .is_err()
    );

    // Direct `resolve` rejects non-zero die-cut alignment offsets on all 6 non-Epson families,
    // while explicit `Some(0)` (effectively unset) is accepted and normalized to `None`.
    for printer in [&p_brother, &p_ql, &p_ql2, &p_tdrj, &p_fbpl, &p_vc500w] {
        let carried = with_offsets(print_profiles::defaults(printer).unwrap());
        assert!(
            print_profiles::resolve(printer, carried).is_err(),
            "{} resolve must reject non-zero die-cut offsets",
            printer.config.adapter
        );
        if printer.config.adapter != models::ADAPTER_BROTHER_TDRJ {
            let mut zero = print_profiles::defaults(printer).unwrap();
            zero.die_cut_width_offset = Some(0);
            zero.die_cut_length_offset = Some(0);
            let (resolved, _) = print_profiles::resolve(printer, zero).unwrap();
            assert_eq!(
                resolved.die_cut_width_offset, None,
                "{}",
                printer.config.adapter
            );
            assert_eq!(
                resolved.die_cut_length_offset, None,
                "{}",
                printer.config.adapter
            );
        }
    }

    for printer in [&p_brother, &p_ql, &p_ql2, &p_tdrj, &p_fbpl, &p_vc500w] {
        let carried = with_offsets(print_profiles::defaults(printer).unwrap());
        let auto = print_automation::configure(printer, "current", Some(carried), None).unwrap();
        assert!(
            auto["proposed_settings"]
                .get("die_cut_width_offset")
                .is_none(),
            "{}",
            printer.config.adapter
        );
        assert!(
            auto["proposed_settings"]
                .get("die_cut_length_offset")
                .is_none(),
            "{}",
            printer.config.adapter
        );
    }

    // 3. Epson rejects nonzero offsets when supports_die_cut_alignment is false (matching drop_stop).
    let p_epson_cont = epson_printer(0, 0);
    let mut s_epson_nonzero = print_profiles::defaults(&p_epson_cont).unwrap();
    s_epson_nonzero.die_cut_width_offset = Some(1);
    assert!(print_profiles::resolve(&p_epson_cont, s_epson_nonzero.clone()).is_err());
    assert!(print_profiles::validate_media(&p_epson_cont, &s_epson_nonzero).is_err());
    let mut s_epson_zero = print_profiles::defaults(&p_epson_cont).unwrap();
    s_epson_zero.die_cut_width_offset = Some(0);
    s_epson_zero.die_cut_length_offset = Some(0);
    assert!(print_profiles::resolve(&p_epson_cont, s_epson_zero).is_ok());
}
