//! Static catalog of all supported Brother P-touch models and recognised-but-unsupported models.
//!
//! To wire a new Brother protocol family (e.g. `ql-g`, `td-g-2000`, `td-g-modern`, `rj-g`,
//! `fbpl-series43`), add its hardware series definitions, register its entries alongside `MODELS`
//! (or a dedicated family catalog aggregated by `src/models/brother.rs`), and add the matching
//! encoder branch in `src/protocol/brother.rs`.
use super::hardware::*;
use super::hardware_pt::*;
use super::{
    Brother, BrotherAgentIdentifiers, Listed, WifiDirectIdentifier, WifiDirectPasswordPolicy,
    WifiDirectProtocol,
};
use crate::models::{Model, Profile, Proof};

const BROTHER_DIRECT_PREFIXES: &[&str] = &["DIRECT-"];
const BROTHER_LEGACY_DEFAULT_PASSPHRASE: &str = "00000000";

const fn with_pt_wifi_direct(
    mut id: BrotherAgentIdentifiers,
    ssid_model_tokens: &'static [&'static str],
) -> BrotherAgentIdentifiers {
    id.wifi_direct = Some(WifiDirectIdentifier {
        protocol: WifiDirectProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: BROTHER_DIRECT_PREFIXES,
        ssid_model_tokens,
        default_password_policy: WifiDirectPasswordPolicy::FixedOnce,
        default_password_hint: Some(BROTHER_LEGACY_DEFAULT_PASSPHRASE),
        fallback_ip: None,
        tcp_port: 9100,
    });
    id
}

macro_rules! brother_pt_series {
    (
        $name:expr, $group:expr, $series_code:expr, $code:expr, $series:expr,
        $widths:expr, $defw:expr, $proof:expr, $src:expr,
        $conn:expr, $ids:expr
    ) => {
        Model {
            adapter: "brother_raster",
            manufacturer: "Brother",
            name: $name,
            port: if $conn.has_network() { 9100 } else { 0 },
            widths: $widths,
            default_width: $defw,
            proof: $proof,
            source: $src,
            profile: Profile::Brother(Brother {
                series_code: $series_code,
                model_code: $code,
                hardware_group: $group,
                series: $series,
                connections: $conn,
                agent_identifiers: $ids,
            }),
        }
    };
}

macro_rules! brother_pt {
    (
        $name:expr, $group:expr, $code:expr, $series:expr,
        $widths:expr, $defw:expr, $proof:expr, $src:expr,
        $conn:expr, $ids:expr
    ) => {
        brother_pt_series!(
            $name, $group, SERIES_PT, $code, $series, $widths, $defw, $proof, $src, $conn, $ids
        )
    };
}

/// All 32 supported Brother P-touch models across 10 PT protocol families.
pub const MODELS: &[Model] = &[
    // pt-G-core (10 models: 7 networked + 3 USB-only; untouched baseline encoder)
    brother_pt!(
        "PT-P950NW",
        "PT-P900",
        0x70,
        &P900,
        P900_WIDTHS,
        24,
        Proof::Device,
        SRC_P900,
        CONN_LAN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(0x70, &[0x2086], Some("PT-P950"), None),
            &["PT-P950NW", "P950NW"]
        )
    ),
    brother_pt!(
        "PT-P900W",
        "PT-P900",
        0x6F,
        &P900,
        P900_WIDTHS,
        24,
        Proof::Official,
        SRC_P900,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(0x6F, &[0x2085], None, None),
            &["PT-P900W", "P900W"]
        )
    ),
    brother_pt!(
        "PT-P900",
        "PT-P900",
        0x71,
        &P900,
        P900_WIDTHS,
        24,
        Proof::Official,
        SRC_P900,
        CONN_USB_ONLY,
        id_usb_only(
            0x71,
            &[0x2083, 0x208E],
            Some("0x2083 在官方资料中同时对应 PT-E850TKW，须结合 1284 MDL 或状态型号码区分")
        )
    ),
    brother_pt!(
        "PT-D800W",
        "PT-D800",
        0x6E,
        &D800,
        P900_WIDTHS,
        24,
        Proof::Official,
        SRC_D800,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(0x6E, &[0x2084], None, None),
            &["PT-D800W", "D800W"]
        )
    ),
    brother_pt!(
        "PT-E800W",
        "PT-D800",
        0x74,
        &D800,
        P900_WIDTHS,
        24,
        Proof::Official,
        SRC_D800,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(0x74, &[0x2099], None, None),
            &["PT-E800W", "E800W"]
        )
    ),
    brother_pt!(
        "PT-E850TKW",
        "PT-D800",
        0x6D,
        &E800T,
        E800T_WIDTHS,
        24,
        Proof::Official,
        SRC_D800,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(
                0x6D,
                &[0x2083],
                None,
                Some("0x2083 在官方资料中同时对应 PT-P900，须结合 1284 MDL 或状态型号码区分")
            ),
            &["PT-E850TKW", "E850TKW"]
        )
    ),
    brother_pt!(
        "PT-E800T",
        "PT-D800",
        0x6B,
        &E800T,
        E800T_WIDTHS,
        24,
        Proof::Official,
        SRC_D800,
        CONN_USB_ONLY,
        id_usb_only(0x6B, &[0x2081], None)
    ),
    brother_pt!(
        "PT-E800TK",
        "PT-D800",
        0x6C,
        &E800T,
        E800T_WIDTHS,
        24,
        Proof::Official,
        SRC_D800,
        CONN_USB_ONLY,
        id_usb_only(0x6C, &[0x2082], None)
    ),
    brother_pt!(
        "PT-P750W",
        "PT-E550",
        0x68,
        &E550,
        E550_WIDTHS,
        24,
        Proof::Official,
        SRC_E550,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            with_editor_lite_pids(id_net_usb(0x68, &[0x2062], None, None), &[0x2065]),
            &["PT-P750W", "P750W"]
        )
    ),
    brother_pt!(
        "PT-E550W",
        "PT-E550",
        0x66,
        &E550,
        E550_WIDTHS,
        24,
        Proof::Official,
        SRC_E550,
        CONN_WIFI_USB,
        with_pt_wifi_direct(
            id_net_usb(0x66, &[0x2060], None, None),
            &["PT-E550W", "E550W"]
        )
    ),
    // pt-G-p910bt (2 models: PT-P910BT, PT-E920BT)
    brother_pt!(
        "PT-P910BT",
        "PT-P910BT",
        0x78,
        &P910BT,
        TZE_36,
        24,
        Proof::Official,
        SRC_P910BT,
        CONN_USB_BT,
        id_usb_bt(0x78, &[0x20C7], false, None)
    ),
    brother_pt!(
        "PT-E920BT",
        "PT-P910BT",
        0x82,
        &E920BT,
        E920BT_WIDTHS,
        24,
        Proof::Official,
        SRC_E920BT,
        CONN_USB_BT,
        id_usb_bt(0x82, &[0x224B], false, None)
    ),
    // pt-G-p710bt (3 models: PT-P710BT, PT-P715eBT, PT-E720BT)
    brother_pt!(
        "PT-P710BT",
        "PT-P710BT",
        0x76,
        &P710BT,
        TZE_24,
        24,
        Proof::Official,
        SRC_P710BT,
        CONN_USB_BT,
        id_usb_bt(0x76, &[0x20AF], true, None)
    ),
    brother_pt!(
        "PT-P715eBT",
        "PT-P710BT",
        0x77,
        &P710BT,
        TZE_24,
        24,
        Proof::Official,
        SRC_P715EBT,
        CONN_USB_BT,
        id_usb_bt(0x77, &[0x20C5], true, None)
    ),
    brother_pt!(
        "PT-E720BT",
        "PT-P710BT",
        0x81,
        &E720BT,
        TZE_24,
        24,
        Proof::Official,
        SRC_E720BT,
        CONN_USB_BT,
        id_usb_bt(
            0x81,
            &[0x224A],
            false,
            Some("0x224A 在官方资料中同时对应 RJ-2131，须结合 1284 MDL 或状态系列/型号码区分")
        )
    ),
    // pt-G-e3e5 (4 models: PT-E310BT, PT-E510, PT-E560BT, PT-P750Wc)
    brother_pt!(
        "PT-E310BT",
        "PT-E310BT",
        0x7D,
        &E310BT,
        E310_WIDTHS,
        12,
        Proof::Official,
        SRC_E3E5,
        CONN_USB_BT,
        id_usb_bt(0x7D, &[0x2201], false, None)
    ),
    brother_pt!(
        "PT-E510",
        "PT-E510",
        0x7E,
        &E510,
        E510_WIDTHS,
        24,
        Proof::Official,
        SRC_E3E5,
        CONN_USB_ONLY,
        id_usb_only(0x7E, &[0x2202], None)
    ),
    brother_pt!(
        "PT-E560BT",
        "PT-E510",
        0x7F,
        &E510,
        E510_WIDTHS,
        24,
        Proof::Official,
        SRC_E3E5,
        CONN_USB_BT,
        id_usb_bt(0x7F, &[0x2203], false, None)
    ),
    brother_pt!(
        "PT-P750Wc",
        "PT-E510",
        0x84,
        &P750WC,
        E510_WIDTHS,
        24,
        Proof::Official,
        SRC_P750WC,
        CONN_WIFI_USB,
        id_net_usb(0x84, &[0x2251], None, None)
    ),
    // pt-G-d410 (3 models: PT-D410, PT-D460BT, PT-D610BT)
    brother_pt!(
        "PT-D410",
        "PT-D410",
        0x7A,
        &D410,
        TZE_18,
        12,
        Proof::Official,
        SRC_D410,
        CONN_USB_ONLY,
        id_usb_only(0x7A, &[0x20DF], None)
    ),
    brother_pt!(
        "PT-D460BT",
        "PT-D410",
        0x7B,
        &D410,
        TZE_18,
        12,
        Proof::Official,
        SRC_D410,
        CONN_USB_BT,
        id_usb_bt(0x7B, &[0x20E0], false, None)
    ),
    brother_pt!(
        "PT-D610BT",
        "PT-D610BT",
        0x7C,
        &D610BT,
        TZE_24,
        24,
        Proof::Official,
        SRC_D410,
        CONN_USB_BT,
        id_usb_bt(0x7C, &[0x20E1], false, None)
    ),
    // pt-G-d450 (2 models: PT-D450, PT-D600)
    brother_pt!(
        "PT-D450",
        "PT-D450",
        0x69,
        &D450,
        TZE_18,
        12,
        Proof::Official,
        SRC_D450,
        CONN_USB_ONLY,
        id_usb_only(0x69, &[0x2073], None)
    ),
    brother_pt!(
        "PT-D600",
        "PT-D600",
        0x6A,
        &D600,
        TZE_24,
        24,
        Proof::Official,
        SRC_D450,
        CONN_USB_ONLY,
        id_usb_only(0x6A, &[0x2074], None)
    ),
    // pt-g-h500 (3 models; lowercase `g` raster line command)
    brother_pt!(
        "PT-H500",
        "PT-H500",
        0x64,
        &H500,
        TZE_24,
        24,
        Proof::Official,
        SRC_H500,
        CONN_USB_ONLY,
        id_usb_only(0x64, &[0x205E], None)
    ),
    brother_pt!(
        "PT-E500",
        "PT-H500",
        0x65,
        &E500,
        E550_WIDTHS,
        24,
        Proof::Official,
        SRC_H500,
        CONN_USB_ONLY,
        id_usb_only(0x65, &[0x205F], None)
    ),
    brother_pt!(
        "PT-P700",
        "PT-H500",
        0x67,
        &E500,
        E550_WIDTHS,
        24,
        Proof::Official,
        SRC_H500,
        CONN_USB_ONLY,
        with_editor_lite_pids(id_usb_only(0x67, &[0x2061], None), &[0x2064])
    ),
    // pt-G-9800 (1 model: PT-9800PCN; 384-pin legacy LAN + USB raster series)
    brother_pt!(
        "PT-9800PCN",
        "PT-9800PCN",
        0x61,
        &PT9800,
        TZE_36,
        24,
        Proof::Official,
        SRC_PT9800,
        CONN_LAN_USB,
        id_net_usb(0x61, &[0x202E], None, None)
    ),
    // pt-bt-cube (4 models: PT-P300BT, PT-P300BTz, PT-P320BT, PT-N25BT)
    brother_pt!(
        "PT-P300BT",
        "PT-P300BT",
        0x72,
        &P300BT,
        TZE_12,
        12,
        Proof::Official,
        SRC_P300BT,
        CONN_BT_ONLY,
        id_bt_only(SERIES_PT, 0x72, true)
    ),
    brother_pt!(
        "PT-P300BTz",
        "PT-P300BT",
        0x80,
        &P300BT,
        TZE_12,
        12,
        Proof::Official,
        SRC_P300BT,
        CONN_BT_ONLY,
        id_bt_only(SERIES_PT, 0x80, false)
    ),
    brother_pt!(
        "PT-P320BT",
        "PT-P320BT",
        0x83,
        &P320BT,
        TZE_12,
        12,
        Proof::Official,
        SRC_P320BT,
        CONN_BLE_ONLY,
        id_ble_only(SERIES_PT, 0x83)
    ),
    brother_pt_series!(
        "PT-N25BT",
        "PT-N25BT",
        SERIES_PT_N,
        0x30,
        &N25BT,
        BTAG_12,
        12,
        Proof::Official,
        SRC_N25BT,
        CONN_BLE_ONLY,
        id_ble_only(SERIES_PT_N, 0x30)
    ),
];

/// Confirmed Brother P-touch regional aliases mapped to their canonical model name.
pub const ALIASES: &[(&str, &str)] = &[
    ("PT-P900c", "PT-P900"),
    ("PT-P900Wc", "PT-P900W"),
    ("PT-P950NWc", "PT-P950NW"),
];

/// Models the platform recognises as unsupported (empty once all in-scope models are native).
pub static LISTED: &[Listed] = &[];
