//! Parity, pure status decoding, capability, print-automation, config-rejection, and discovery
//! integration tests across all 18 supported Brother P-touch models and all 14 closed PT models.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    config::Config,
    discovery::{self, Ports},
    model::{Printer, PrinterInput},
    models::{self, BrotherFamily, Proof},
    print_automation, print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::{
        brother::{self, options::PrintOptions},
        ipp::IppClient,
    },
};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    net::{Ipv4Addr, SocketAddr},
};
use tokio::net::UdpSocket;

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn status_frame(model_code: u8, country: u8, battery: u8, width: u8, media: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
    f[4] = model_code;
    f[5] = country;
    f[6] = battery;
    f[10] = width;
    f[11] = media;
    f[24] = 1; // White tape
    f[25] = 8; // Black text
    f
}

fn brother_printer(model: &str, width: u8, frame: [u8; 32]) -> Printer {
    let status = brother::parse_status(&frame).unwrap();
    serde_json::from_value(json!({
        "id": format!("test-{model}"),
        "name": model,
        "manufacturer": "Brother",
        "model": model,
        "location": "",
        "adapter": "brother_raster",
        "endpoint": "tcp://192.0.2.20:9100",
        "web_url": null,
        "media_width_mm": width,
        "enabled": true,
        "capabilities": serde_json::to_value(status).unwrap(),
        "status": "ready",
        "last_seen": 1,
        "last_error": null,
        "created_at": 1
    }))
    .unwrap()
}

/// Planner and encoder byte counts and cut plans must match identically across all 5 active PT
/// families, including multi-page, copies, and leading short-group splits.
#[test]
fn plan_job_and_encode_job_match_across_every_brother_pt_family() {
    type ParityCase = (&'static str, u8, u32, u32, u8, Option<u8>, bool);
    let cases: &[ParityCase] = &[
        ("PT-P950NW", 12, 57, 150, 2, Some(1), true),
        ("PT-P900", 24, 60, 320, 3, None, true),
        ("PT-E800T", 36, 57, 454, 1, None, false),
        ("PT-E800TK", 12, 57, 150, 2, Some(1), false),
        ("PT-P750W", 12, 31, 70, 2, Some(1), true),
        ("PT-P910BT", 12, 57, 150, 3, Some(1), true),
        ("PT-E920BT", 12, 57, 150, 2, None, true),
        ("PT-P710BT", 12, 31, 70, 1, None, false),
        ("PT-P715eBT", 12, 31, 70, 1, None, false),
        ("PT-E720BT", 12, 31, 70, 1, None, false),
        ("PT-E310BT", 12, 34, 70, 0, None, false),
        ("PT-E510", 24, 34, 128, 3, Some(1), true),
        ("PT-E560BT", 12, 34, 70, 2, None, true),
        ("PT-P750Wc", 24, 35, 128, 2, Some(1), true),
        ("PT-D410", 12, 31, 70, 0, None, false),
        ("PT-D460BT", 18, 31, 112, 0, None, false),
        ("PT-D610BT", 24, 31, 128, 3, Some(1), false),
        ("PT-D450", 12, 31, 70, 0, None, false),
        ("PT-D600", 24, 31, 128, 2, Some(1), false),
        ("PT-H500", 12, 31, 70, 1, None, false),
        ("PT-E500", 24, 31, 128, 1, None, false),
        ("PT-P700", 12, 31, 70, 1, None, false),
        ("PT-9800PCN", 24, 57, 320, 2, Some(1), true),
        ("PT-P300BT", 12, 31, 64, 0, None, false),
        ("PT-P320BT", 12, 31, 64, 0, None, false),
        ("PT-N25BT", 12, 31, 64, 0, None, false),
    ];
    for &(model, width, len_px, height, cut_every, cut_first, half_cut) in cases {
        let series = models::brother_series(model).unwrap();
        let a = png(len_px, height);
        let b = png(len_px + 7, height);
        let opts = PrintOptions {
            auto_cut: series.auto_cut,
            half_cut,
            cut_every,
            cut_first_group: cut_first,
            copies: 2,
            series,
            ..PrintOptions::default()
        };
        let encoded = brother::encode_job(&[&a, &b], width, &opts).unwrap();
        let planned = brother::plan_job(
            &[(len_px, height, a.len()), (len_px + 7, height, b.len())],
            &[0, 1],
            width,
            &opts,
        )
        .unwrap();
        if matches!(
            series.family,
            BrotherFamily::PtG9800
                | BrotherFamily::PtGE550
                | BrotherFamily::PtGD410
                | BrotherFamily::PtGD450
        ) || model == "PT-P300BT"
        {
            assert!(
                encoded.encoded_bytes <= planned.encoded_bytes,
                "{model}: compressed {} exceeded plan {}",
                encoded.encoded_bytes,
                planned.encoded_bytes
            );
        } else {
            assert_eq!(planned.encoded_bytes, encoded.encoded_bytes, "{model}");
        }
        assert_eq!(
            encoded.encoded_bytes,
            encoded.pages.iter().map(Vec::len).sum::<usize>(),
            "{model}"
        );
        assert_eq!(planned.cut_after, encoded.cut_after, "{model}");
        assert_eq!(planned.half_cut_after, encoded.half_cut_after, "{model}");
    }
}

/// Pure status decoding (`parse_status`, `parse_status_slice`, `status::evaluate`, `media::describe`)
/// handles every new PT family's country codes, battery encodings, error masks, extended errors,
/// notifications, and HS 3:1 BCD width codes.
#[test]
fn pure_status_decoding_covers_all_new_pt_families() {
    // Length validation on slice entrypoint.
    assert!(brother::parse_status_slice(&[0u8; 31]).is_err());

    // PT-E310BT / E510 / E560BT: accept all 4 documented country codes (30h/32h/33h/39h).
    for (model_code, country) in [(0x7D, 0x30), (0x7E, 0x32), (0x7F, 0x33), (0x7D, 0x39)] {
        let frame = status_frame(model_code, country, 0x31, 12, 1);
        let status = brother::parse_status_slice(&frame).unwrap();
        assert_eq!(status.country_code, country);
        assert_eq!(brother::status::evaluate(&status).category, "ready");
        let desc = brother::media::describe(&serde_json::to_value(&status).unwrap(), Some(12));
        assert_eq!(desc["battery_status"], "高电量，已连接适配器");
        assert_eq!(desc["native_print_allowed"], true);
    }

    // PT-E310BT: error_1 bit 4 (Printer in use -> busy), extended 0x27 (USB power -> stopped),
    // notifications 0x0B / 0x0C (manual cut wait -> busy), cover open bit 4 unsupported -> unknown.
    let mut e310_busy = status_frame(0x7D, 0x30, 0x20, 12, 1);
    e310_busy[8] = 0x10;
    let st = brother::status::evaluate(&brother::parse_status(&e310_busy).unwrap());
    assert_eq!(
        (st.category.as_str(), st.label.as_str(), st.recoverable_busy),
        ("busy", "设备使用中", true)
    );

    let mut e310_usb = status_frame(0x7D, 0x30, 0x20, 12, 1);
    e310_usb[7] = 0x27;
    let st = brother::status::evaluate(&brother::parse_status(&e310_usb).unwrap());
    assert_eq!(
        (st.category.as_str(), st.label.as_str()),
        ("stopped", "USB 供电不支持")
    );

    for (notif, expected_label) in [(0x0B, "等待手动裁切"), (0x0C, "手动裁切完成")] {
        let mut f = status_frame(0x7D, 0x30, 0x20, 12, 1);
        f[18] = 0x05;
        f[22] = notif;
        let st = brother::status::evaluate(&brother::parse_status(&f).unwrap());
        assert_eq!(
            (st.category.as_str(), st.label.as_str(), st.recoverable_busy),
            ("busy", expected_label, true)
        );
        // PT-E510 does not support manual cut wait notifications -> unknown error.
        f[4] = 0x7E;
        let st_e510 = brother::status::evaluate(&brother::parse_status(&f).unwrap());
        assert_eq!(st_e510.category, "stopped");
        assert!(st_e510.label.contains("未知状态"));
    }

    let mut e310_cover = status_frame(0x7D, 0x30, 0x20, 12, 1);
    e310_cover[9] = 0x10; // Cover open bit 4 not supported on PT-E310BT
    assert!(
        brother::status::evaluate(&brother::parse_status(&e310_cover).unwrap())
            .label
            .contains("未知状态")
    );
    e310_cover[4] = 0x7E; // Supported on PT-E510 / PT-E560BT
    assert_eq!(
        brother::status::evaluate(&brother::parse_status(&e310_cover).unwrap()).label,
        "舱盖未关"
    );

    // PT-E560BT HS 3:1 BCD width codes 0x11 (11.2 mm) and 0x21 (21.0 mm) decode cleanly.
    for (code, mm) in [(0x11, 11.2), (0x21, 21.0)] {
        let f = status_frame(0x7F, 0x30, 0x30, code, 0x17);
        let s = brother::parse_status(&f).unwrap();
        let desc = brother::media::describe(&serde_json::to_value(&s).unwrap(), Some(code));
        assert_eq!(desc["width_mm"], mm);
        assert_eq!(desc["shrink_ratio"], 3);
    }

    // PT-P910BT (0x78) low-battery non-blocking warn & 0x21 incompatible media.
    let p910_low = status_frame(0x78, 0x30, 0x23, 12, 1);
    let st = brother::status::evaluate(&brother::parse_status(&p910_low).unwrap());
    assert_eq!((st.category.as_str(), st.blocking), ("ready", false));
    assert_eq!(st.issues[0].label, "电量偏低");

    // PT-P710BT (0x76) and PT-H500/E500/P700 (0x64/0x65/0x67): byte 6 reserved -> no battery status.
    for code in [0x76, 0x64, 0x65, 0x67] {
        let f = status_frame(code, 0x30, 0x00, 12, 1);
        let s = brother::parse_status(&f).unwrap();
        assert_eq!(brother::status::evaluate(&s).category, "ready");
        let desc = brother::media::describe(&serde_json::to_value(&s).unwrap(), Some(12));
        assert!(desc["battery_status"].is_null());
        assert_eq!(desc["native_print_allowed"], true);
    }
}

/// Capabilities, validation, and print automation accurately hide, reject, and repair unsupported
/// modes and cutter options for every new PT family.
#[test]
fn capabilities_validation_and_automation_enforce_per_model_pt_limits() {
    // 1. PT-P910BT: standard only, half-cut & cut_every allowed, no tubes/FLe.
    let p910 = brother_printer("PT-P910BT", 12, status_frame(0x78, 0x30, 0x20, 12, 1));
    let cap = print_profiles::capabilities(&p910).unwrap();
    assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
    assert_eq!(cap["fields"]["half_cut"]["supported"], true);
    assert_eq!(cap["fields"]["cut_every_n"]["supported"], true);
    assert_eq!(cap["copies"]["max"], 200);
    assert!(
        print_profiles::brother_options(
            &PrintSettings {
                mode: PrintMode::HighResolution,
                ..Default::default()
            },
            &p910
        )
        .is_err()
    );
    let repaired = print_automation::configure(
        &p910,
        "current",
        Some(PrintSettings {
            mode: PrintMode::HighResolution,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(repaired["proposed_settings"]["mode"], "standard");
    assert_eq!(repaired["apply_allowed"], true);

    // 2. PT-P710BT: standard + high_res, NO half_cut, NO every_n; battery_level=0 must NOT block high_res.
    let p710 = brother_printer("PT-P710BT", 12, status_frame(0x76, 0x30, 0x00, 12, 1));
    let cap = print_profiles::capabilities(&p710).unwrap();
    assert_eq!(
        cap["fields"]["mode"]["values"],
        json!(["standard", "high_resolution"])
    );
    assert_eq!(
        cap["fields"]["cut_mode"]["values"],
        json!(["each_label", "after_job", "none"])
    );
    assert_eq!(cap["fields"]["cut_every_n"]["supported"], false);
    assert_eq!(cap["fields"]["half_cut"]["supported"], false);
    let p710_hi = PrintSettings {
        mode: PrintMode::HighResolution,
        ..Default::default()
    };
    let (resolved, _) = print_profiles::resolve(&p710, p710_hi.clone()).unwrap();
    print_profiles::validate_media(&p710, &resolved).unwrap();
    let auto_hi = print_automation::configure(&p710, "current", Some(p710_hi), None).unwrap();
    assert_eq!(auto_hi["proposed_settings"]["mode"], "high_resolution");
    assert_eq!(auto_hi["apply_allowed"], true);
    // Automation repairs carried half_cut & every_n cleanly.
    let repaired = print_automation::configure(
        &p710,
        "current",
        Some(PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            half_cut: true,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(repaired["proposed_settings"]["cut_mode"], "each_label");
    assert_eq!(repaired["proposed_settings"]["half_cut"], false);
    assert_eq!(repaired["apply_allowed"], true);

    // 3. PT-E310BT: standard only, cut_mode=["none"] only, no half_cut, no cut_every_n; defaults valid.
    let e310 = brother_printer("PT-E310BT", 12, status_frame(0x7D, 0x30, 0x20, 12, 1));
    let e310_def = print_profiles::defaults(&e310).unwrap();
    assert_eq!(e310_def.cut_mode, CutMode::None);
    assert!(!e310_def.half_cut);
    let cap = print_profiles::capabilities(&e310).unwrap();
    assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
    assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["none"]));
    assert_eq!(cap["fields"]["cut_every_n"]["supported"], false);
    assert_eq!(cap["fields"]["half_cut"]["supported"], false);
    assert_eq!(cap["fields"]["chain_print"]["supported"], true);
    assert!(
        print_profiles::brother_options(
            &PrintSettings {
                cut_mode: CutMode::EachLabel,
                ..Default::default()
            },
            &e310
        )
        .is_err()
    );
    let repaired = print_automation::configure(
        &e310,
        "current",
        Some(PrintSettings {
            cut_mode: CutMode::EachLabel,
            half_cut: true,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(repaired["proposed_settings"]["cut_mode"], "none");
    assert_eq!(repaired["proposed_settings"]["half_cut"], false);
    assert_eq!(repaired["apply_allowed"], true);

    // 4. PT-E560BT: standard + high_res (no AC code 4 requirement), full auto-cut + half-cut + tubes.
    let e560 = brother_printer("PT-E560BT", 24, status_frame(0x7F, 0x30, 0x20, 24, 1));
    let cap = print_profiles::capabilities(&e560).unwrap();
    assert_eq!(
        cap["fields"]["mode"]["values"],
        json!(["standard", "high_resolution"])
    );
    assert_eq!(cap["fields"]["half_cut"]["supported"], true);
    assert_eq!(cap["fields"]["cut_every_n"]["max"], 99);
    let auto_hi = print_automation::configure(
        &e560,
        "current",
        Some(PrintSettings {
            mode: PrintMode::HighResolution,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(auto_hi["proposed_settings"]["mode"], "high_resolution");
    assert_eq!(auto_hi["apply_allowed"], true);

    // 5. PT-H500: standard only, no half_cut, no every_n.
    let h500 = brother_printer("PT-H500", 12, status_frame(0x64, 0x30, 0x00, 12, 1));
    let cap = print_profiles::capabilities(&h500).unwrap();
    assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
    assert_eq!(
        cap["fields"]["cut_mode"]["values"],
        json!(["each_label", "after_job", "none"])
    );
    assert_eq!(cap["fields"]["half_cut"]["supported"], false);
    assert_eq!(cap["fields"]["cut_every_n"]["supported"], false);

    // 6. PT-9800PCN: standard + high_res + fast; HG tape (0x09) allows HighResolution + half_cut
    //    even with color bytes fixed to 0; TZ laminated (0x01) downgrades HighResolution to Standard.
    let mut hg_frame = status_frame(0x61, 0x30, 0x00, 24, 0x09);
    hg_frame[24] = 0;
    hg_frame[25] = 0;
    let p9800_hg = brother_printer("PT-9800PCN", 24, hg_frame);
    let cap_hg = print_profiles::capabilities(&p9800_hg).unwrap();
    assert_eq!(
        cap_hg["fields"]["mode"]["values"],
        json!(["standard", "high_resolution", "fast"])
    );
    assert_eq!(cap_hg["fields"]["half_cut"]["supported"], true);
    let auto_hg = print_automation::configure(
        &p9800_hg,
        "current",
        Some(PrintSettings {
            mode: PrintMode::HighResolution,
            half_cut: true,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(auto_hg["proposed_settings"]["mode"], "high_resolution");
    assert_eq!(auto_hg["proposed_settings"]["half_cut"], true);
    assert_eq!(auto_hg["apply_allowed"], true);

    let mut tz_frame = status_frame(0x61, 0x30, 0x00, 24, 0x01);
    tz_frame[24] = 0;
    tz_frame[25] = 0;
    let p9800_tz = brother_printer("PT-9800PCN", 24, tz_frame);
    let auto_tz = print_automation::configure(
        &p9800_tz,
        "current",
        Some(PrintSettings {
            mode: PrintMode::HighResolution,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(auto_tz["proposed_settings"]["mode"], "standard");
    assert_eq!(auto_tz["apply_allowed"], true);
}

/// Model table structure, local-agent flags, network-add rejection (`Config::printer`), and
/// network discovery `local_agent` classification for non-network Brother PT models.
#[tokio::test]
async fn brother_model_table_local_agent_rejection_and_discovery_match_conventions() {
    let all_brother: Vec<_> = models::all()
        .iter()
        .filter(|m| m.adapter == "brother_raster")
        .collect();
    assert_eq!(all_brother.len(), 32);
    assert_eq!(
        all_brother.iter().filter(|m| m.has_network()).count(),
        9,
        "7 networked pt-G-core/e550 models plus PT-P750Wc and PT-9800PCN have network interfaces"
    );
    assert_eq!(
        all_brother.iter().filter(|m| !m.has_network()).count(),
        23,
        "all 23 USB/BT/BLE PT models require the local agent"
    );

    // Verify GET /api/models JSON fields for Brother entries.
    let table = models::table();
    let rows = table.as_array().unwrap();
    let row = |name: &str| -> &Value {
        rows.iter()
            .find(|r| r["model"] == name)
            .unwrap_or_else(|| panic!("missing model {name}"))
    };

    assert_eq!(row("PT-P950NW")["proof"], json!(Proof::Device));
    assert_eq!(row("PT-P950NW")["connections"]["lan"], true);
    assert_eq!(row("PT-P950NW")["connections"]["wifi"], true);
    assert_eq!(row("PT-P950NW")["connections"]["usb"], true);
    assert_eq!(row("PT-P950NW")["connections"]["bluetooth_classic"], false);
    assert_eq!(row("PT-P950NW")["connections"]["ble"], false);
    assert_eq!(
        row("PT-P950NW")["agent_identifiers"]["usb"]["device_id_model"],
        "PT-P950"
    );
    assert_eq!(
        row("PT-P950NW")["agent_identifiers"]["usb"]["pids"],
        json!([0x2086])
    );

    assert_eq!(row("PT-P900")["requires_local_agent"], true);
    assert!(row("PT-P900")["port"].is_null());
    assert_eq!(
        row("PT-P900")["agent_identifiers"]["usb"]["pids"],
        json!([0x2083, 0x208E])
    );
    assert!(
        row("PT-P900")["agent_identifiers"]["usb"]["pid_conflict_note"]
            .as_str()
            .is_some_and(|s| s.contains("PT-E850TKW"))
    );
    assert_eq!(row("PT-P910BT")["connections"]["bluetooth_classic"], true);
    assert_eq!(row("PT-P910BT")["connections"]["ble"], false);
    assert_eq!(
        row("PT-P910BT")["agent_identifiers"]["bluetooth_classic"]["spp_uuid"],
        "00001101-0000-1000-8000-00805F9B34FB"
    );
    assert_eq!(
        row("PT-P910BT")["agent_identifiers"]["bluetooth_classic"]["insecure_rfcomm"],
        false
    );
    assert_eq!(
        row("PT-P710BT")["agent_identifiers"]["bluetooth_classic"]["insecure_rfcomm"],
        true
    );
    assert_eq!(
        row("PT-P910BT")["agent_identifiers"]["status"],
        json!({"series_code": 0x30, "model_code": 0x78})
    );
    for (model, expected_pid) in [
        ("PT-D800W", 0x2084u16),
        ("PT-E800W", 0x2099),
        ("PT-E850TKW", 0x2083),
        ("PT-E310BT", 0x2201),
        ("PT-E510", 0x2202),
        ("PT-E560BT", 0x2203),
        ("PT-E920BT", 0x224B),
        ("PT-P715eBT", 0x20C5),
        ("PT-E720BT", 0x224A),
        ("PT-P750Wc", 0x2251),
        ("PT-D410", 0x20DF),
        ("PT-D460BT", 0x20E0),
        ("PT-D610BT", 0x20E1),
        ("PT-D450", 0x2073),
        ("PT-D600", 0x2074),
        ("PT-9800PCN", 0x202E),
    ] {
        assert_eq!(
            row(model)["agent_identifiers"]["usb"]["pids"],
            json!([expected_pid]),
            "{model}"
        );
    }
    assert!(
        row("PT-E720BT")["agent_identifiers"]["usb"]["pid_conflict_note"]
            .as_str()
            .is_some_and(|s| s.contains("RJ-2131"))
    );
    assert_eq!(
        row("PT-P715eBT")["agent_identifiers"]["bluetooth_classic"]["insecure_rfcomm"],
        true
    );
    for secure_bt in ["PT-E920BT", "PT-E720BT", "PT-D460BT", "PT-D610BT"] {
        assert_eq!(
            row(secure_bt)["agent_identifiers"]["bluetooth_classic"]["insecure_rfcomm"],
            false,
            "{secure_bt}"
        );
    }
    // PT-P300BT: Classic BT SPP only (insecure RFCOMM), no USB.
    assert!(row("PT-P300BT")["agent_identifiers"]["usb"].is_null());
    assert_eq!(row("PT-P300BT")["connections"]["bluetooth_classic"], true);
    assert_eq!(row("PT-P300BT")["connections"]["ble"], false);
    assert_eq!(
        row("PT-P300BT")["agent_identifiers"]["bluetooth_classic"]["insecure_rfcomm"],
        true
    );
    assert_eq!(
        row("PT-P300BT")["agent_identifiers"]["status"],
        json!({"series_code": 0x30, "model_code": 0x72})
    );
    // PT-P320BT & PT-N25BT: BLE GATT only with all 4 UUIDs, CCCD, MTU 512, and local name pattern.
    for (model, series_code, model_code) in
        [("PT-P320BT", 0x30u8, 0x83u8), ("PT-N25BT", 0x41, 0x30)]
    {
        assert!(row(model)["agent_identifiers"]["usb"].is_null(), "{model}");
        assert!(
            row(model)["agent_identifiers"]["bluetooth_classic"].is_null(),
            "{model}"
        );
        assert_eq!(row(model)["connections"]["ble"], true, "{model}");
        assert_eq!(
            row(model)["connections"]["bluetooth_classic"],
            false,
            "{model}"
        );
        assert_eq!(
            row(model)["agent_identifiers"]["status"],
            json!({"series_code": series_code, "model_code": model_code}),
            "{model}"
        );
        let ble = &row(model)["agent_identifiers"]["ble"];
        assert_eq!(ble["service_uuid"], "A76EB9E0-F3AC-4990-84CF-3A94D2426B2B");
        assert_eq!(ble["tx_uuid"], "A76EB9E2-F3AC-4990-84CF-3A94D2426B2B");
        assert_eq!(ble["rx_uuid"], "A76EB9E1-F3AC-4990-84CF-3A94D2426B2B");
        assert_eq!(
            ble["write_notify_uuid"],
            "A76EB9E3-F3AC-4990-84CF-3A94D2426B2B"
        );
        assert_eq!(ble["notify_uuid"], "A76EB9E4-F3AC-4990-84CF-3A94D2426B2B");
        assert_eq!(ble["cccd_uuid"], "00002902-0000-1000-8000-00805F9B34FB");
        assert_eq!(ble["mtu_request"], 512);
        assert_eq!(ble["local_name_pattern"], "(.*[^_])_?[0-9]{4}$");
    }
    assert!(
        row("PT-E850TKW")["agent_identifiers"]["usb"]["pid_conflict_note"]
            .as_str()
            .is_some_and(|s| s.contains("PT-P900"))
    );
    // PT-E800T and PT-E800TK now carry their official USB PIDs from official Brother driver metadata.
    for (model, pid) in [("PT-E800T", 0x2081_u16), ("PT-E800TK", 0x2082_u16)] {
        assert_eq!(
            row(model)["agent_identifiers"]["usb"]["pids"],
            json!([pid]),
            "{model}"
        );
    }

    // Config::printer rejects every non-network Brother model with "该机型需通过代理接入".
    let cfg = Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "x".repeat(40),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    };
    for model in all_brother.iter().filter(|m| !m.has_network()) {
        let input = PrinterInput {
            name: model.name.into(),
            manufacturer: "Brother".into(),
            model: model.name.into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(model.default_width),
            enabled: true,
        };
        let err = cfg.printer(&input).unwrap_err().to_string();
        assert!(
            err.contains("该机型需通过代理接入"),
            "{}: got {err}",
            model.name
        );
    }

    // Reserved non-PT BrotherFamily enum variants serialize with exact spec IDs.
    assert_eq!(BrotherFamily::QlG.id(), "ql-g");
    assert_eq!(BrotherFamily::TdG2000.id(), "td-g-2000");
    assert_eq!(BrotherFamily::TdGModern.id(), "td-g-modern");
    assert_eq!(BrotherFamily::RjG.id(), "rj-g");
    assert_eq!(BrotherFamily::FbplSeries43.id(), "fbpl-series43");

    // Discovery marks a non-network Brother model reported over SNMP as `local_agent`.
    let snmp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let snmp_port = snmp.local_addr().unwrap().port();
    let raw_port = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let ipp_port = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let snmp_server = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        for _ in 0..2 {
            let (len, peer) = snmp.recv_from(&mut buf).await.unwrap();
            let req = &buf[..len];
            let reply = if req.contains(&0xa1) {
                // GetNextRequest for hrPrinterStatus -> append index `.2`, return INTEGER 3 (idle).
                snmp_reply(req, Some(2), &[0x02, 0x01, 0x03])
            } else {
                // GetRequest for hrDeviceDescr.2 -> return OCTET STRING "Brother PT-P910BT".
                let mut val = vec![0x04, b"Brother PT-P910BT".len() as u8];
                val.extend_from_slice(b"Brother PT-P910BT");
                snmp_reply(req, None, &val)
            };
            snmp.send_to(&reply, peer).await.unwrap();
        }
    });
    let ports = Ports {
        snmp: snmp_port,
        raw: raw_port,
        ipp: ipp_port,
    };
    let found = discovery::scan(vec![Ipv4Addr::LOCALHOST], ports, &IppClient::new().unwrap()).await;
    // Under heavy load the scan can give up before the second query; never wait on the mock forever.
    snmp_server.abort();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].model, "PT-P910BT");
    assert_eq!(found[0].support, "local_agent");
    assert_eq!(found[0].note, "需通过代理接入");
    assert!(found[0].adapter.is_none());
    let _ = SocketAddr::from((Ipv4Addr::LOCALHOST, raw_port));
}

/// Builds a minimal SNMPv1 GetResponse for the incoming GetRequest (`0xa0`) or GetNextRequest
/// (`0xa1`), optionally appending one sub-identifier arc to the returned OID.
fn snmp_reply(request: &[u8], append_arc: Option<u8>, value_tlv: &[u8]) -> Vec<u8> {
    fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag, body.len() as u8];
        out.extend_from_slice(body);
        out
    }
    let pdu_pos = request
        .iter()
        .position(|&b| b == 0xa0 || b == 0xa1)
        .unwrap();
    let i = pdu_pos + 2;
    assert_eq!(request[i], 0x02);
    let id_len = request[i + 1] as usize;
    let req_id = &request[i..i + 2 + id_len];
    // Walk the PDU structurally: a 0x06 byte inside the random request id must not be
    // mistaken for the OID tag.
    let mut oid_pos = i + 2 + id_len;
    for _ in 0..2 {
        assert_eq!(request[oid_pos], 0x02);
        oid_pos += 2 + request[oid_pos + 1] as usize;
    }
    for _ in 0..2 {
        assert_eq!(request[oid_pos], 0x30);
        assert!(request[oid_pos + 1] < 0x80);
        oid_pos += 2;
    }
    assert_eq!(request[oid_pos], 0x06);
    let oid_len = request[oid_pos + 1] as usize;
    let mut oid_body = request[oid_pos + 2..oid_pos + 2 + oid_len].to_vec();
    if let Some(arc) = append_arc {
        oid_body.push(arc);
    }
    let mut varbind = Vec::new();
    varbind.extend_from_slice(&tlv(0x06, &oid_body));
    varbind.extend_from_slice(value_tlv);
    let varbinds = tlv(0x30, &tlv(0x30, &varbind));
    let mut pdu = Vec::new();
    pdu.extend_from_slice(req_id);
    pdu.extend_from_slice(&[0x02, 0x01, 0x00, 0x02, 0x01, 0x00]);
    pdu.extend_from_slice(&varbinds);
    let mut msg = Vec::new();
    msg.extend_from_slice(&[0x02, 0x01, 0x00]);
    msg.extend_from_slice(&tlv(0x04, b"public"));
    msg.extend_from_slice(&tlv(0xa2, &pdu));
    tlv(0x30, &msg)
}
