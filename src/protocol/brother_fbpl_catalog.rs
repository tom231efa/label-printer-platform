//! Static catalog of all 25 Brother Series 0x43 FBPL models (TD-4T, TJ-4, TJ-6, RJ-x035B/x055WB).
//!
//! Sources:
//! - Brother FBPL Command Reference (Version 14): SPEED (p. 13), DENSITY (p. 14),
//!   SET GAP/SET BLINE (p. 202), BT MODE (pp. 257-258), Appendix A (pp. 291-301).
//! - Brother RJ-2035B/2055WB/3035B/3055WB Specification Sheet (Version 02, pp. 2, 4).
//! - Brother List of MPS Related Information (Version 1, 2022-09-30).

use super::{
    BLE_GROUP_B_FROM_PRINTER_UUID, BLE_GROUP_B_SERVICE_UUID, BLE_GROUP_B_TO_PRINTER_UUID,
    BLE_SWITCH_RJ_BT_ONLY, BLE_SWITCH_WIFI_BT, BROTHER_USB_VID, CLASSIC_SPP_UUID, FBPL_SERIES_CODE,
    FbplAppendixGroup, FbplBleIdentifier, FbplCommandSupport, FbplConnectionExtras,
    FbplHardwareOptions, FbplIdentifiers, FbplModelSpec, FbplSpeed, FbplUsbIdentifier,
    SNMP_FBPL_MILEAGE_OID, SNMP_FBPL_STATUS_OID,
};
use crate::models::{BluetoothClassicIdentifier, Connections};

const SPEEDS_RJ: &[FbplSpeed] = &[
    FbplSpeed::Ips1,
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
];
const SPEEDS_15_TO_5: &[FbplSpeed] = &[
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
];
const SPEEDS_15_TO_6: &[FbplSpeed] = &[
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
];
const SPEEDS_15_TO_8: &[FbplSpeed] = &[
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
    FbplSpeed::Ips7,
    FbplSpeed::Ips8,
];
const SPEEDS_1_TO_6: &[FbplSpeed] = &[
    FbplSpeed::Ips1,
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
];
const SPEEDS_1_TO_7: &[FbplSpeed] = &[
    FbplSpeed::Ips1,
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
    FbplSpeed::Ips7,
];
const SPEEDS_1_TO_10: &[FbplSpeed] = &[
    FbplSpeed::Ips1,
    FbplSpeed::Ips1_5,
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
    FbplSpeed::Ips7,
    FbplSpeed::Ips8,
    FbplSpeed::Ips9,
    FbplSpeed::Ips10,
];
const SPEEDS_2_TO_12: &[FbplSpeed] = &[
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
    FbplSpeed::Ips7,
    FbplSpeed::Ips8,
    FbplSpeed::Ips9,
    FbplSpeed::Ips10,
    FbplSpeed::Ips11,
    FbplSpeed::Ips12,
];
const SPEEDS_2_TO_14: &[FbplSpeed] = &[
    FbplSpeed::Ips2,
    FbplSpeed::Ips3,
    FbplSpeed::Ips4,
    FbplSpeed::Ips5,
    FbplSpeed::Ips6,
    FbplSpeed::Ips7,
    FbplSpeed::Ips8,
    FbplSpeed::Ips9,
    FbplSpeed::Ips10,
    FbplSpeed::Ips11,
    FbplSpeed::Ips12,
    FbplSpeed::Ips13,
    FbplSpeed::Ips14,
];

const fn hw_rj() -> FbplHardwareOptions {
    FbplHardwareOptions {
        direct_thermal: true,
        thermal_transfer: false,
        optional_cutter: false,
        optional_partial_cutter: false,
        optional_peeler: false,
        optional_rewind: false,
        tear_off: true,
        backfeed_control: false,
        rfid: false,
        standard_gap_sensor: false,
        black_mark_sensor: true,
        gap_sensor_range: (0, 7),
        black_mark_sensor_range: (0, 7),
    }
}

const fn hw_td4t(rfid: bool) -> FbplHardwareOptions {
    FbplHardwareOptions {
        direct_thermal: true,
        thermal_transfer: true,
        optional_cutter: true,
        optional_partial_cutter: true,
        optional_peeler: true,
        optional_rewind: true,
        tear_off: true,
        backfeed_control: true,
        rfid,
        standard_gap_sensor: true,
        black_mark_sensor: true,
        gap_sensor_range: (0, 15),
        black_mark_sensor_range: (0, 3),
    }
}

const fn hw_tj_mid(thermal_transfer: bool, rfid: bool) -> FbplHardwareOptions {
    FbplHardwareOptions {
        direct_thermal: true,
        thermal_transfer,
        optional_cutter: true,
        optional_partial_cutter: false,
        optional_peeler: true,
        optional_rewind: true,
        tear_off: true,
        backfeed_control: true,
        rfid,
        standard_gap_sensor: true,
        black_mark_sensor: true,
        gap_sensor_range: (0, 15),
        black_mark_sensor_range: (0, 3),
    }
}

const fn hw_tj_high() -> FbplHardwareOptions {
    FbplHardwareOptions {
        direct_thermal: true,
        thermal_transfer: true,
        optional_cutter: true,
        optional_partial_cutter: false,
        optional_peeler: true,
        optional_rewind: true,
        tear_off: true,
        backfeed_control: true,
        rfid: false,
        standard_gap_sensor: true,
        black_mark_sensor: true,
        gap_sensor_range: (0, 15),
        black_mark_sensor_range: (0, 15),
    }
}

const fn cmds_for(
    group: FbplAppendixGroup,
    rfid: bool,
    display: bool,
    touchpress: bool,
) -> FbplCommandSupport {
    let is_rj = matches!(
        group,
        FbplAppendixGroup::RjX035B | FbplAppendixGroup::RjX055WB
    );
    let is_td = matches!(
        group,
        FbplAppendixGroup::Td4420Td4520 | FbplAppendixGroup::Td4650Td4750
    );
    let is_tj = matches!(
        group,
        FbplAppendixGroup::Tj4005Dn
            | FbplAppendixGroup::Tj4010To4121
            | FbplAppendixGroup::Tj4420To4620
    );
    let is_tj_high = matches!(group, FbplAppendixGroup::Tj4420To4620);
    let has_ribbon = !is_rj && !matches!(group, FbplAppendixGroup::Tj4005Dn);
    let has_bt = matches!(
        group,
        FbplAppendixGroup::Td4650Td4750
            | FbplAppendixGroup::RjX035B
            | FbplAppendixGroup::RjX055WB
            | FbplAppendixGroup::Tj4420To4620
    );
    let has_wlan = !matches!(
        group,
        FbplAppendixGroup::Td4420Td4520 | FbplAppendixGroup::RjX035B
    );
    FbplCommandSupport {
        appendix_group: group,
        size: true,
        gap: true,
        bline: true,
        autodetect: true,
        offset: true,
        speed: true,
        density: true,
        direction: true,
        reference: true,
        shift: true,
        country: !is_rj,
        codepage: true,
        cls: true,
        feed: true,
        backfeed: true,
        formfeed: true,
        home: true,
        print: true,
        cut: !is_rj,
        cut_except_rfid: rfid,
        eoj: true,
        delay: true,
        display,
        initialprinter: true,
        menu: !is_rj && !matches!(group, FbplAppendixGroup::Td4420Td4520),
        bitmap: true,
        putbmp_1bit_only: is_rj,
        putpcx: true,
        status_immediate_1b: true,
        status_extended_8b: true,
        query_model_tilde_t: true,
        query_mileage: true,
        cancel_all_jobs: true,
        restart_immediate: true,
        pause_resume_immediate: true,
        set_cutter: !is_rj,
        set_cutter_except_rfid: rfid,
        set_partial_cutter: is_td,
        set_back: !is_rj,
        set_back_before_print: !is_rj,
        set_peel: !is_rj,
        set_peel_except_rfid: rfid,
        set_rewind: !is_rj,
        set_tear: true,
        set_gap_bline_sensitivity: true,
        set_bline_printside_backside: is_tj_high,
        set_head: true,
        set_ribbon: has_ribbon,
        set_encoder: has_ribbon,
        set_ribbonend: is_tj_high,
        set_response: !is_rj,
        set_usbhost: !is_rj,
        touchpress,
        bt_name: has_bt,
        bt_pincode: matches!(group, FbplAppendixGroup::RjX035B),
        bt_mode: has_bt,
        set_btlinkback: matches!(group, FbplAppendixGroup::RjX035B),
        wlan_config: has_wlan,
        wlan_through: is_tj_high,
        net_config: !is_rj,
        net_through: is_tj_high,
        set_printquality: is_rj,
        set_standbytime: is_rj,
        set_sleeptime: is_rj,
        rfid_commands: rfid,
        gpio_commands: is_tj,
    }
}

const BLE_WIFI_BT: FbplBleIdentifier = FbplBleIdentifier {
    service_uuid: BLE_GROUP_B_SERVICE_UUID,
    from_printer_uuid: BLE_GROUP_B_FROM_PRINTER_UUID,
    to_printer_uuid: BLE_GROUP_B_TO_PRINTER_UUID,
    switch_to_ble_commands: BLE_SWITCH_WIFI_BT,
    restart_wait_secs: 30,
};

const BLE_RJ_BT_ONLY: FbplBleIdentifier = FbplBleIdentifier {
    service_uuid: BLE_GROUP_B_SERVICE_UUID,
    from_printer_uuid: BLE_GROUP_B_FROM_PRINTER_UUID,
    to_printer_uuid: BLE_GROUP_B_TO_PRINTER_UUID,
    switch_to_ble_commands: BLE_SWITCH_RJ_BT_ONLY,
    restart_wait_secs: 15,
};

const CONN_RJ_BT: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: true,
    ble: true,
};
const CONN_RJ_WB: Connections = Connections {
    lan: false,
    wifi: true,
    usb: true,
    bluetooth_classic: true,
    ble: true,
};
const CONN_LAN_USB: Connections = Connections {
    lan: true,
    wifi: false,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
const CONN_ALL: Connections = Connections {
    lan: true,
    wifi: true,
    usb: true,
    bluetooth_classic: true,
    ble: true,
};

const EXTRA_RJ_BT: FbplConnectionExtras = FbplConnectionExtras {
    optional_wifi: false,
    optional_bluetooth: false,
    rs232c: false,
    mfi_iap: true,
    lan_wifi_bt_mutually_exclusive: false,
    snmp_status_confirmed: false,
};
const EXTRA_RJ_WB: FbplConnectionExtras = FbplConnectionExtras {
    optional_wifi: false,
    optional_bluetooth: false,
    rs232c: false,
    mfi_iap: false,
    lan_wifi_bt_mutually_exclusive: false,
    snmp_status_confirmed: false,
};
const EXTRA_TD4T: FbplConnectionExtras = FbplConnectionExtras {
    optional_wifi: false,
    optional_bluetooth: false,
    rs232c: true,
    mfi_iap: false,
    lan_wifi_bt_mutually_exclusive: false,
    snmp_status_confirmed: true,
};
const EXTRA_TJ_MID: FbplConnectionExtras = FbplConnectionExtras {
    optional_wifi: true,
    optional_bluetooth: false,
    rs232c: true,
    mfi_iap: false,
    lan_wifi_bt_mutually_exclusive: false,
    snmp_status_confirmed: true,
};
const EXTRA_TJ_HIGH: FbplConnectionExtras = FbplConnectionExtras {
    optional_wifi: true,
    optional_bluetooth: true,
    rs232c: true,
    mfi_iap: false,
    lan_wifi_bt_mutually_exclusive: true,
    snmp_status_confirmed: true,
};

const fn bt_id(filters: &'static [&'static str]) -> BluetoothClassicIdentifier {
    BluetoothClassicIdentifier {
        spp_uuid: CLASSIC_SPP_UUID,
        name_filters: filters,
        status_command: "\x1b!S",
    }
}

const fn ids(
    model_code: u8,
    usb_pid: u16,
    token: &'static str,
    bt: Option<BluetoothClassicIdentifier>,
    ble: Option<FbplBleIdentifier>,
    snmp_confirmed: bool,
) -> FbplIdentifiers {
    FbplIdentifiers {
        series_code: FBPL_SERIES_CODE,
        model_code,
        usb: FbplUsbIdentifier {
            vid: BROTHER_USB_VID,
            pid: Some(usb_pid),
            model_token: token,
        },
        bluetooth_classic: bt,
        ble,
        identify_command: "~!T",
        snmp_status_oid: if snmp_confirmed {
            Some(SNMP_FBPL_STATUS_OID)
        } else {
            None
        },
        snmp_mileage_oid: if snmp_confirmed {
            Some(SNMP_FBPL_MILEAGE_OID)
        } else {
            None
        },
    }
}

macro_rules! entry {
    (
        name: $name:expr,
        catalog: $cat:expr,
        code: $code:expr,
        pid: $pid:expr,
        dpi: $dpi:expr,
        dpmm: $dpmm:expr,
        max_w: $max_w:expr,
        ceil_w: $ceil_w:expr,
        len: ($min_l:expr, $max_l:expr),
        speeds: $speeds:expr,
        hw: $hw:expr,
        conn: $conn:expr,
        extra: $extra:expr,
        bt: $bt:expr,
        ble: $ble:expr,
        cmds: $cmds:expr $(,)?
    ) => {
        FbplModelSpec {
            name: $name,
            catalog_name: $cat,
            resolution_dpi: $dpi,
            dots_per_mm: $dpmm,
            max_print_width_001mm: $max_w,
            confirmed_width_ceiling_001mm: $ceil_w,
            min_length_001mm: $min_l,
            max_length_001mm: $max_l,
            supported_speeds: $speeds,
            default_speed: FbplSpeed::Ips4,
            density_range: (0, 15),
            default_density: 8,
            hardware: $hw,
            connections: $conn,
            connection_extras: $extra,
            identifiers: ids($code, $pid, $name, $bt, $ble, $extra.snmp_status_confirmed),
            commands: $cmds,
        }
    };
}

/// All 25 Brother Series 0x43 FBPL models.
pub const MODELS: &[FbplModelSpec] = &[
    // RJ-x035B / x055WB (4 models, 203 dpi, direct thermal)
    entry!(
        name: "RJ-2035B", catalog: "RJ-2035B (203 dpi)", code: 0x37, pid: 0x20CC,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 4800, len: (2540, 279400),
        speeds: SPEEDS_RJ, hw: hw_rj(), conn: CONN_RJ_BT, extra: EXTRA_RJ_BT,
        bt: Some(bt_id(&["RJ-2035B"])), ble: Some(BLE_RJ_BT_ONLY),
        cmds: cmds_for(FbplAppendixGroup::RjX035B, false, false, false),
    ),
    entry!(
        name: "RJ-2055WB", catalog: "RJ-2055WB (203 dpi)", code: 0x38, pid: 0x20CD,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 4800, len: (2540, 279400),
        speeds: SPEEDS_RJ, hw: hw_rj(), conn: CONN_RJ_WB, extra: EXTRA_RJ_WB,
        bt: Some(bt_id(&["RJ-2055WB"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::RjX055WB, false, false, false),
    ),
    entry!(
        name: "RJ-3035B", catalog: "RJ-3035B (203 dpi)", code: 0x39, pid: 0x20CE,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 5080, len: (2540, 279400),
        speeds: SPEEDS_RJ, hw: hw_rj(), conn: CONN_RJ_BT, extra: EXTRA_RJ_BT,
        bt: Some(bt_id(&["RJ-3035B"])), ble: Some(BLE_RJ_BT_ONLY),
        cmds: cmds_for(FbplAppendixGroup::RjX035B, false, false, false),
    ),
    entry!(
        name: "RJ-3055WB", catalog: "RJ-3055WB (203 dpi)", code: 0x41, pid: 0x20CF,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 5080, len: (2540, 279400),
        speeds: SPEEDS_RJ, hw: hw_rj(), conn: CONN_RJ_WB, extra: EXTRA_RJ_WB,
        bt: Some(bt_id(&["RJ-3055WB"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::RjX055WB, false, false, false),
    ),
    // TD-4T series (6 models, thermal transfer + direct thermal)
    entry!(
        name: "TD-4420TN", catalog: "TD-4420TN (203 dpi)", code: 0x31, pid: 0x20C1,
        dpi: 203, dpmm: 8, max_w: Some(10800), ceil_w: 10800, len: (500, 300000),
        speeds: SPEEDS_15_TO_6, hw: hw_td4t(false), conn: CONN_LAN_USB, extra: EXTRA_TD4T,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Td4420Td4520, false, false, false),
    ),
    entry!(
        name: "TD-4520TN", catalog: "TD-4520TN (300 dpi)", code: 0x32, pid: 0x20C2,
        dpi: 300, dpmm: 12, max_w: Some(10570), ceil_w: 10570, len: (500, 276000),
        speeds: SPEEDS_15_TO_5, hw: hw_td4t(false), conn: CONN_LAN_USB, extra: EXTRA_TD4T,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Td4420Td4520, false, false, false),
    ),
    entry!(
        name: "TD-4650TNWB", catalog: "TD-4650TNWB (203 dpi)", code: 0x33, pid: 0x20C8,
        dpi: 203, dpmm: 8, max_w: Some(10800), ceil_w: 10800, len: (500, 300000),
        speeds: SPEEDS_15_TO_8, hw: hw_td4t(false), conn: CONN_ALL, extra: EXTRA_TD4T,
        bt: Some(bt_id(&["TD-4650TNWB"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Td4650Td4750, false, true, false),
    ),
    entry!(
        name: "TD-4650TNWBR", catalog: "TD-4650TNWBR (203 dpi)", code: 0x35, pid: 0x20CA,
        dpi: 203, dpmm: 8, max_w: Some(10800), ceil_w: 10800, len: (500, 300000),
        speeds: SPEEDS_15_TO_8, hw: hw_td4t(true), conn: CONN_ALL, extra: EXTRA_TD4T,
        bt: Some(bt_id(&["TD-4650TNWBR"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Td4650Td4750, true, true, false),
    ),
    entry!(
        name: "TD-4750TNWB", catalog: "TD-4750TNWB (300 dpi)", code: 0x34, pid: 0x20C9,
        dpi: 300, dpmm: 12, max_w: Some(10570), ceil_w: 10570, len: (500, 276000),
        speeds: SPEEDS_15_TO_6, hw: hw_td4t(false), conn: CONN_ALL, extra: EXTRA_TD4T,
        bt: Some(bt_id(&["TD-4750TNWB"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Td4650Td4750, false, true, false),
    ),
    entry!(
        name: "TD-4750TNWBR", catalog: "TD-4750TNWBR (300 dpi)", code: 0x36, pid: 0x20CB,
        dpi: 300, dpmm: 12, max_w: Some(10570), ceil_w: 10570, len: (500, 276000),
        speeds: SPEEDS_15_TO_6, hw: hw_td4t(true), conn: CONN_ALL, extra: EXTRA_TD4T,
        bt: Some(bt_id(&["TD-4750TNWBR"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Td4650Td4750, true, true, false),
    ),
    // TJ-40xx / TJ-41xx series (8 models)
    entry!(
        name: "TJ-4005DN", catalog: "TJ-4005DN (203 dpi)", code: 0x4D, pid: 0x20F4,
        dpi: 203, dpmm: 8, max_w: Some(10700), ceil_w: 10700, len: (500, 300000),
        speeds: SPEEDS_1_TO_6, hw: hw_tj_mid(false, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4005Dn, false, false, false),
    ),
    entry!(
        name: "TJ-4010TN", catalog: "TJ-4010TN (203 dpi)", code: 0x4E, pid: 0x20F5,
        dpi: 203, dpmm: 8, max_w: Some(10700), ceil_w: 10700, len: (500, 300000),
        speeds: SPEEDS_1_TO_6, hw: hw_tj_mid(true, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, false, false, false),
    ),
    entry!(
        name: "TJ-4020TN", catalog: "TJ-4020TN (203 dpi)", code: 0x42, pid: 0x20D0,
        dpi: 203, dpmm: 8, max_w: Some(10700), ceil_w: 10700, len: (500, 300000),
        speeds: SPEEDS_1_TO_10, hw: hw_tj_mid(true, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, false, false, false),
    ),
    entry!(
        name: "TJ-4021TN", catalog: "TJ-4021TN (203 dpi)", code: 0x44, pid: 0x20D2,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 10160, len: (500, 300000),
        speeds: SPEEDS_1_TO_10, hw: hw_tj_mid(true, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, false, true, true),
    ),
    entry!(
        name: "TJ-4021TNR", catalog: "TJ-4021TNR (203 dpi)", code: 0x46, pid: 0x20D4,
        dpi: 203, dpmm: 8, max_w: None, ceil_w: 10160, len: (500, 300000),
        speeds: SPEEDS_1_TO_10, hw: hw_tj_mid(true, true), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, true, true, true),
    ),
    entry!(
        name: "TJ-4120TN", catalog: "TJ-4120TN (300 dpi)", code: 0x43, pid: 0x20D1,
        dpi: 300, dpmm: 12, max_w: Some(10570), ceil_w: 10570, len: (500, 276000),
        speeds: SPEEDS_1_TO_7, hw: hw_tj_mid(true, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, false, false, false),
    ),
    entry!(
        name: "TJ-4121TN", catalog: "TJ-4121TN (300 dpi)", code: 0x45, pid: 0x20D3,
        dpi: 300, dpmm: 12, max_w: Some(10570), ceil_w: 10570, len: (500, 276000),
        speeds: SPEEDS_1_TO_7, hw: hw_tj_mid(true, false), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, false, true, true),
    ),
    entry!(
        name: "TJ-4121TNR", catalog: "TJ-4121TNR (300 dpi)", code: 0x47, pid: 0x20D5,
        dpi: 300, dpmm: 12, max_w: None, ceil_w: 10160, len: (500, 276000),
        speeds: SPEEDS_1_TO_7, hw: hw_tj_mid(true, true), conn: CONN_LAN_USB, extra: EXTRA_TJ_MID,
        bt: None, ble: None,
        cmds: cmds_for(FbplAppendixGroup::Tj4010To4121, true, true, true),
    ),
    // TJ-44xx / TJ-45xx / TJ-46xx high-speed industrial series (5 models)
    entry!(
        name: "TJ-4420TN", catalog: "TJ-4420TN (203 dpi)", code: 0x48, pid: 0x20D6,
        dpi: 203, dpmm: 8, max_w: Some(10400), ceil_w: 10400, len: (300, 300000),
        speeds: SPEEDS_2_TO_14, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-4420TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, false),
    ),
    entry!(
        name: "TJ-4422TN", catalog: "TJ-4422TN (203 dpi)", code: 0x4B, pid: 0x20D9,
        dpi: 203, dpmm: 8, max_w: Some(10400), ceil_w: 10400, len: (300, 300000),
        speeds: SPEEDS_2_TO_14, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-4422TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, true),
    ),
    entry!(
        name: "TJ-4520TN", catalog: "TJ-4520TN (300 dpi)", code: 0x49, pid: 0x20D7,
        dpi: 300, dpmm: 12, max_w: None, ceil_w: 10160, len: (300, 276000),
        speeds: SPEEDS_2_TO_12, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-4520TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, false),
    ),
    entry!(
        name: "TJ-4522TN", catalog: "TJ-4522TN (300 dpi)", code: 0x4C, pid: 0x20DA,
        dpi: 300, dpmm: 12, max_w: None, ceil_w: 10160, len: (300, 276000),
        speeds: SPEEDS_2_TO_12, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-4522TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, true),
    ),
    entry!(
        name: "TJ-4620TN", catalog: "TJ-4620TN (600 dpi)", code: 0x4A, pid: 0x20D8,
        dpi: 600, dpmm: 24, max_w: None, ceil_w: 10160, len: (300, 138000),
        speeds: SPEEDS_15_TO_6, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-4620TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, false),
    ),
    // TJ-64xx / TJ-65xx 6-inch wide industrial series (2 models)
    entry!(
        name: "TJ-6421TN", catalog: "TJ-6421TN (203 dpi)", code: 0x4F, pid: 0x2224,
        dpi: 203, dpmm: 8, max_w: Some(16800), ceil_w: 16800, len: (1000, 1473200),
        speeds: SPEEDS_2_TO_12, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-6421TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, true),
    ),
    entry!(
        name: "TJ-6521TN", catalog: "TJ-6521TN (300 dpi)", code: 0x50, pid: 0x2225,
        dpi: 300, dpmm: 12, max_w: Some(16800), ceil_w: 16800, len: (1000, 660400),
        speeds: SPEEDS_1_TO_10, hw: hw_tj_high(), conn: CONN_LAN_USB, extra: EXTRA_TJ_HIGH,
        bt: Some(bt_id(&["TJ-6521TN"])), ble: Some(BLE_WIFI_BT),
        cmds: cmds_for(FbplAppendixGroup::Tj4420To4620, false, true, true),
    ),
];
