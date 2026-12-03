//! Shared Epson LabelWorks hardware profiles, width/dot tables, connection presets and
//! local-agent identifier builders reused across regional aliases.
use super::{
    BleIdentifier, BluetoothClassicIdentifier, Connections, EpsonAgentIdentifiers, EpsonFamily,
    EpsonHardware, EpsonSpeedSupport, EpsonStatusLayout, EpsonUsbIdentifier,
    LW_Z5000_SERIES_HALF_CUT_DEPTH, WifiDirectIdentifier, WifiDirectPasswordPolicy,
    WifiDirectProtocol,
};

pub(super) const EPSON_VID: u16 = 0x04B8;
pub(super) const EPSON_PID: u16 = 0x0705;
pub(super) const EPSON_PIDS: &[u16] = &[0x0705, 0x0704];
pub(super) const KSUN_VID: u16 = 0x144D;
pub(super) const SPP_UUID: &str = "00001101-0000-1000-8000-00805F9B34FB";
pub(super) const DSPS_SERVICE_UUID: &str = "0783b03e-8535-b5a0-7140-a304d2495cb7";
pub(super) const DSPS_TX_UUID: &str = "0783b03e-8535-b5a0-7140-a304d2495cba";
pub(super) const DSPS_RX_UUID: &str = "0783b03e-8535-b5a0-7140-a304d2495cb8";
pub(super) const DSPS_FLOW_UUID: &str = "0783b03e-8535-b5a0-7140-a304d2495cb9";
pub(super) const BLE_CCCD_UUID: &str = "00002902-0000-1000-8000-00805f9b34fb";
pub(super) const MDNS_PDL: &str = "_pdl-datastream._tcp.local.";

pub(super) const CONN_LAN_WIFI_USB: Connections = Connections {
    lan: true,
    wifi: true,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_USB_ONLY: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: false,
    ble: false,
};
pub(super) const CONN_USB_BT: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: true,
    ble: false,
};
pub(super) const CONN_BT_ONLY: Connections = Connections {
    lan: false,
    wifi: false,
    usb: false,
    bluetooth_classic: true,
    ble: false,
};
pub(super) const CONN_USB_BLE: Connections = Connections {
    lan: false,
    wifi: false,
    usb: true,
    bluetooth_classic: false,
    ble: true,
};

pub(super) const WIDTHS_50: &[u8] = &[4, 6, 9, 12, 18, 24, 36, 50];
pub(super) const WIDTHS_36: &[u8] = &[4, 6, 9, 12, 18, 24, 36];
pub(super) const WIDTHS_36_FROM_6: &[u8] = &[6, 9, 12, 18, 24, 36];
pub(super) const WIDTHS_24: &[u8] = &[4, 6, 9, 12, 18, 24];
pub(super) const WIDTHS_24_FROM_6: &[u8] = &[6, 9, 12, 18, 24];
pub(super) const WIDTHS_18: &[u8] = &[4, 6, 9, 12, 18];
pub(super) const WIDTHS_PRO100: &[u8] = &[24, 50, 100];

pub(super) const DOTS_300_Z5000: &[(u8, u16)] = &[
    (4, 36),
    (6, 60),
    (9, 90),
    (12, 120),
    (18, 180),
    (24, 240),
    (36, 361),
    (50, 566),
];
pub(super) const DOTS_360_36: &[(u8, u16)] = &[
    (4, 44),
    (6, 72),
    (9, 108),
    (12, 144),
    (18, 216),
    (24, 288),
    (36, 384),
];
pub(super) const DOTS_360_36_FROM_6: &[(u8, u16)] = DOTS_360_36.split_at(1).1;
pub(super) const DOTS_360_24_HEAD256: &[(u8, u16)] =
    &[(4, 44), (6, 72), (9, 108), (12, 144), (18, 216), (24, 256)];
pub(super) const DOTS_180_24: &[(u8, u16)] =
    &[(4, 22), (6, 36), (9, 54), (12, 72), (18, 108), (24, 128)];
pub(super) const DOTS_180_24_FROM_6: &[(u8, u16)] = DOTS_180_24.split_at(1).1;
pub(super) const DOTS_180_18_HEAD96: &[(u8, u16)] =
    &[(4, 22), (6, 36), (9, 54), (12, 72), (18, 96)];
pub(super) const DOTS_270_24: &[(u8, u16)] =
    &[(4, 33), (6, 54), (9, 81), (12, 108), (18, 162), (24, 192)];
pub(super) const DOTS_300_PRO100: &[(u8, u16)] = &[(24, 188), (50, 496), (100, 1088)];

pub(super) const SRC_Z5000: &str = "Epson LW-Z5000 系列规格";
pub(super) const SRC_L3: &str = "Epson LabelWorks 360 dpi 规格";
pub(super) const SRC_L1_180: &str = "Epson LabelWorks 180 dpi 规格";
pub(super) const SRC_L1_270: &str = "K-Sun PEARLabel 270 规格";
pub(super) const SRC_L1_360: &str = "Epson LabelWorks 360 dpi 桌面规格";
pub(super) const SRC_USB20: &str = "Epson LabelWorks 180 dpi 半切规格";
pub(super) const SRC_L5: &str = "Epson LabelWorks 蓝牙系列规格";
pub(super) const SRC_PRO100: &str = "Epson LabelWorks Pro 300 dpi 规格";

pub(super) const HW_Z5000: EpsonHardware = EpsonHardware {
    family: EpsonFamily::L4_78b,
    resolution_dpi: 300,
    status_length: 78,
    status_layout: EpsonStatusLayout::Binary78,
    command_level: 4,
    speed_support: EpsonSpeedSupport::HighLowMedium,
    half_cut: true,
    continuous_half_cut: true,
    half_cut_error_detection: true,
    drop_stop: true,
    extended_status: true,
    device_setting_half_cut_depth: true,
    device_setting_power_off: true,
    half_cut_depth_guide: LW_Z5000_SERIES_HALF_CUT_DEPTH,
    raster_vh: [0, 0],
    head_to_cutter_mm: 5.0,
    series_label: "LabelWorks 300 dpi",
};

pub(super) const HW_1000P: EpsonHardware = EpsonHardware {
    family: EpsonFamily::L3_20b,
    resolution_dpi: 360,
    status_length: 20,
    status_layout: EpsonStatusLayout::Binary20,
    command_level: 3,
    speed_support: EpsonSpeedSupport::HighLow,
    half_cut: true,
    continuous_half_cut: false,
    half_cut_error_detection: false,
    drop_stop: false,
    extended_status: false,
    device_setting_half_cut_depth: false,
    device_setting_power_off: false,
    half_cut_depth_guide: None,
    raster_vh: [0, 0],
    head_to_cutter_mm: 10.0,
    series_label: "LabelWorks 360 dpi",
};

pub(super) const HW_Z900: EpsonHardware = EpsonHardware {
    family: EpsonFamily::Usb20bZ900,
    command_level: 0,
    speed_support: EpsonSpeedSupport::Fixed,
    raster_vh: [0x0a, 0x0a],
    head_to_cutter_mm: 5.0,
    ..HW_1000P
};

pub(super) const HW_L1_180_SDK: EpsonHardware = EpsonHardware {
    family: EpsonFamily::L1_8b,
    resolution_dpi: 180,
    status_length: 8,
    status_layout: EpsonStatusLayout::Binary8,
    command_level: 1,
    speed_support: EpsonSpeedSupport::Fixed,
    half_cut: false,
    continuous_half_cut: false,
    half_cut_error_detection: false,
    drop_stop: false,
    extended_status: false,
    device_setting_half_cut_depth: false,
    device_setting_power_off: false,
    half_cut_depth_guide: None,
    raster_vh: [0, 0],
    head_to_cutter_mm: 10.0,
    series_label: "LabelWorks 180 dpi",
};

pub(super) const HW_L1_180_BT: EpsonHardware = EpsonHardware {
    status_length: 64,
    status_layout: EpsonStatusLayout::AsciiBdcSt,
    ..HW_L1_180_SDK
};

pub(super) const HW_L1_180_USB: EpsonHardware = EpsonHardware {
    raster_vh: [0x14, 0x14],
    ..HW_L1_180_SDK
};

pub(super) const HW_L1_360_HALFCUT: EpsonHardware = EpsonHardware {
    resolution_dpi: 360,
    half_cut: true,
    raster_vh: [0x0a, 0x0a],
    series_label: "LabelWorks 360 dpi",
    ..HW_L1_180_SDK
};

pub(super) const HW_L1_270: EpsonHardware = EpsonHardware {
    resolution_dpi: 270,
    raster_vh: [0x0d, 0x0d],
    series_label: "LabelWorks 270 dpi",
    ..HW_L1_180_SDK
};

pub(super) const HW_USB20_NOSPEED: EpsonHardware = EpsonHardware {
    family: EpsonFamily::Usb20bNoSpeed,
    resolution_dpi: 180,
    status_length: 20,
    status_layout: EpsonStatusLayout::Binary20,
    command_level: 0,
    speed_support: EpsonSpeedSupport::Fixed,
    half_cut: true,
    continuous_half_cut: false,
    half_cut_error_detection: false,
    drop_stop: false,
    extended_status: false,
    device_setting_half_cut_depth: false,
    device_setting_power_off: false,
    half_cut_depth_guide: None,
    raster_vh: [0x14, 0x14],
    head_to_cutter_mm: 10.0,
    series_label: "LabelWorks 180 dpi",
};

pub(super) const HW_L5_C610: EpsonHardware = EpsonHardware {
    family: EpsonFamily::L5Bt2Ble,
    resolution_dpi: 360,
    status_length: 78,
    status_layout: EpsonStatusLayout::Binary78,
    command_level: 5,
    speed_support: EpsonSpeedSupport::Fixed,
    half_cut: false,
    continuous_half_cut: false,
    half_cut_error_detection: false,
    drop_stop: false,
    extended_status: false,
    device_setting_half_cut_depth: false,
    device_setting_power_off: false,
    half_cut_depth_guide: None,
    raster_vh: [0, 0],
    head_to_cutter_mm: 10.0,
    series_label: "LabelWorks 360 dpi",
};

pub(super) const HW_L5_BLE_180: EpsonHardware = EpsonHardware {
    resolution_dpi: 180,
    status_length: 22,
    status_layout: EpsonStatusLayout::Binary22,
    series_label: "LabelWorks 180 dpi",
    ..HW_L5_C610
};

pub(super) const HW_L5_BLE_360: EpsonHardware = EpsonHardware {
    status_length: 22,
    status_layout: EpsonStatusLayout::Binary22,
    ..HW_L5_C610
};

pub(super) const HW_PRO100: EpsonHardware = EpsonHardware {
    family: EpsonFamily::L2Pro100_12b,
    resolution_dpi: 300,
    status_length: 12,
    status_layout: EpsonStatusLayout::Binary12,
    command_level: 2,
    speed_support: EpsonSpeedSupport::Fixed,
    half_cut: false,
    continuous_half_cut: false,
    half_cut_error_detection: false,
    drop_stop: false,
    extended_status: false,
    device_setting_half_cut_depth: false,
    device_setting_power_off: false,
    half_cut_depth_guide: None,
    raster_vh: [0, 0],
    head_to_cutter_mm: 10.0,
    series_label: "LabelWorks 宽幅 300 dpi",
};

pub(super) const EPSON_SIMPLE_AP_PREFIXES: &[&str] = &["DIRECT-"];
pub(super) const EPSON_SIMPLE_AP_DEFAULT_PASSPHRASE: &str = "12345678";

pub(super) const fn id_lan_usb(
    mdl: &'static str,
    hwid: Option<&'static str>,
    ssid_model_tokens: &'static [&'static str],
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: Some(EpsonUsbIdentifier {
            vid: EPSON_VID,
            pid: EPSON_PID,
            pids: EPSON_PIDS,
            device_id_model: mdl,
            hardware_id: hwid,
        }),
        bluetooth_classic: None,
        ble: None,
        mdns_service: Some(MDNS_PDL),
        wifi_direct: Some(WifiDirectIdentifier {
            protocol: WifiDirectProtocol::EpsonTprtTcp9100,
            ssid_prefixes: EPSON_SIMPLE_AP_PREFIXES,
            ssid_model_tokens,
            default_password_policy: WifiDirectPasswordPolicy::FixedOnce,
            default_password_hint: Some(EPSON_SIMPLE_AP_DEFAULT_PASSPHRASE),
            fallback_ip: None,
            tcp_port: 9100,
        }),
    }
}

pub(super) const fn id_epson_usb(
    mdl: &'static str,
    hwid: Option<&'static str>,
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: Some(EpsonUsbIdentifier {
            vid: EPSON_VID,
            pid: EPSON_PID,
            pids: EPSON_PIDS,
            device_id_model: mdl,
            hardware_id: hwid,
        }),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_ksun_usb(
    pids: &'static [u16],
    mdl: &'static str,
    hwid: &'static str,
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: Some(EpsonUsbIdentifier {
            vid: KSUN_VID,
            pid: pids[0],
            pids,
            device_id_model: mdl,
            hardware_id: Some(hwid),
        }),
        bluetooth_classic: None,
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_usb_bt(
    mdl: &'static str,
    hwid: Option<&'static str>,
    filters: &'static [&'static str],
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: Some(EpsonUsbIdentifier {
            vid: EPSON_VID,
            pid: EPSON_PID,
            pids: EPSON_PIDS,
            device_id_model: mdl,
            hardware_id: hwid,
        }),
        bluetooth_classic: Some(BluetoothClassicIdentifier {
            spp_uuid: SPP_UUID,
            name_filters: filters,
            status_command: "Q",
        }),
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_bt_only(
    filters: &'static [&'static str],
    status_command: &'static str,
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: None,
        bluetooth_classic: Some(BluetoothClassicIdentifier {
            spp_uuid: SPP_UUID,
            name_filters: filters,
            status_command,
        }),
        ble: None,
        mdns_service: None,
        wifi_direct: None,
    }
}

pub(super) const fn id_usb_ble(
    mdl: &'static str,
    hwid: &'static str,
    filter: &'static str,
    speed_type: u8,
) -> EpsonAgentIdentifiers {
    EpsonAgentIdentifiers {
        usb: Some(EpsonUsbIdentifier {
            vid: EPSON_VID,
            pid: EPSON_PID,
            pids: EPSON_PIDS,
            device_id_model: mdl,
            hardware_id: Some(hwid),
        }),
        bluetooth_classic: None,
        ble: Some(BleIdentifier {
            service_uuid: DSPS_SERVICE_UUID,
            tx_uuid: DSPS_TX_UUID,
            rx_uuid: DSPS_RX_UUID,
            flow_control_uuid: DSPS_FLOW_UUID,
            cccd_uuid: BLE_CCCD_UUID,
            name_filter: filter,
            speed_type,
        }),
        mdns_service: None,
        wifi_direct: None,
    }
}
