//! Static catalog of all 30 supported Epson LabelWorks (and K-Sun regional alias) models.
//! Excludes OK500P, which uses the legacy ESC/P2 hybrid command set.
use super::Epson;
use super::hardware::*;
use crate::models::{Model, Profile, Proof};

macro_rules! epson_entry {
    (
        $mfg:expr, $name:expr, $group:expr, $hw:expr,
        $widths:expr, $dots:expr, $defw:expr, $proof:expr, $src:expr,
        $conn:expr, $ids:expr
    ) => {
        Model {
            adapter: "epson_labelworks",
            manufacturer: $mfg,
            name: $name,
            port: if $conn.has_network() { 9100 } else { 0 },
            widths: $widths,
            default_width: $defw,
            proof: $proof,
            source: $src,
            profile: Profile::Epson(
                &const { Epson::from_hardware($hw, $group, $dots, $conn, $ids) },
            ),
        }
    };
}

/// All 30 supported Epson LabelWorks (and K-Sun alias) models.
pub const MODELS: &[Model] = &[
    // F1: ESC/LW Level 4 (78B status, LAN + Wi-Fi + USB)
    epson_entry!(
        "Epson",
        "LW-Z5000",
        "LW-Z5000",
        HW_Z5000,
        WIDTHS_50,
        DOTS_300_Z5000,
        24,
        Proof::Device,
        SRC_Z5000,
        CONN_LAN_WIFI_USB,
        id_lan_usb(
            "LW-Z5000",
            Some("USBPRINT\\EPSONLW-Z50000014"),
            &["LW-Z5000", "Z5000"]
        )
    ),
    epson_entry!(
        "Epson",
        "LW-Z5010",
        "LW-Z5000",
        HW_Z5000,
        WIDTHS_50,
        DOTS_300_Z5000,
        24,
        Proof::Official,
        SRC_Z5000,
        CONN_LAN_WIFI_USB,
        id_lan_usb(
            "LW-Z5010",
            Some("USBPRINT\\EPSONLW-Z50109015"),
            &["LW-Z5010", "Z5010"]
        )
    ),
    // F2: ESC/LW Level 3 (20B status; LW-1000P family has LAN + Wi-Fi + USB, LW-Z900 family is USB-only)
    epson_entry!(
        "Epson",
        "LW-1000P",
        "LW-1000P",
        HW_1000P,
        WIDTHS_36_FROM_6,
        DOTS_360_36_FROM_6,
        24,
        Proof::Official,
        SRC_L3,
        CONN_LAN_WIFI_USB,
        id_lan_usb(
            "LW-1000P",
            Some("USBPRINT\\EPSONLW-1000P2D31"),
            &["LW-1000P"]
        )
    ),
    epson_entry!(
        "Epson",
        "OK1000P",
        "LW-1000P",
        HW_1000P,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L3,
        CONN_LAN_WIFI_USB,
        id_lan_usb("OK1000P", None, &["OK1000P"])
    ),
    epson_entry!(
        "Epson",
        "LW-PX800",
        "LW-1000P",
        HW_1000P,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L3,
        CONN_LAN_WIFI_USB,
        id_lan_usb(
            "LW-PX800",
            Some("USBPRINT\\EPSONLW-PX8006F11"),
            &["LW-PX800"]
        )
    ),
    epson_entry!(
        "Epson",
        "LW-Z900",
        "LW-Z900",
        HW_Z900,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L3,
        CONN_USB_ONLY,
        id_epson_usb("LW-Z900", Some("USBPRINT\\EPSONLW-Z90017F0"))
    ),
    epson_entry!(
        "Epson",
        "LW-PX900",
        "LW-Z900",
        HW_Z900,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L3,
        CONN_USB_ONLY,
        id_epson_usb("LW-PX900", Some("USBPRINT\\EPSONLW-PX900AF42"))
    ),
    // F3: ESC/LW Level 1 (8B USB / 64B ASCII Bluetooth Classic status, no H or s)
    epson_entry!(
        "Epson",
        "LW-600P",
        "LW-600P",
        HW_L1_180_SDK,
        WIDTHS_24_FROM_6,
        DOTS_180_24_FROM_6,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_BT,
        id_usb_bt(
            "LW-600P",
            Some("USBPRINT\\EPSONLW-600P6D3D"),
            &["LW-600P", "LW-600P@"]
        )
    ),
    epson_entry!(
        "Epson",
        "LW-PX400",
        "LW-600P",
        HW_L1_180_SDK,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_BT,
        id_usb_bt(
            "LW-PX400",
            Some("USBPRINT\\EPSONLW-PX4006CD1"),
            &["LW-PX400", "LW-PX400@"]
        )
    ),
    epson_entry!(
        "Epson",
        "OK600P",
        "LW-600P",
        HW_L1_180_SDK,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_BT,
        id_usb_bt("OK600P", None, &["OK600P", "OK600P@"])
    ),
    epson_entry!(
        "Epson",
        "LW-C410",
        "LW-C410",
        HW_L1_180_BT,
        WIDTHS_18,
        DOTS_180_18_HEAD96,
        12,
        Proof::Official,
        SRC_L1_180,
        CONN_BT_ONLY,
        id_bt_only(&["LW-C410", "LW-C410@"], "Q")
    ),
    epson_entry!(
        "Epson",
        "LW-Z710",
        "LW-Z710",
        HW_L1_180_SDK,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_BT,
        id_usb_bt(
            "LW-Z710",
            Some("USBPRINT\\EPSONLW-Z7104690"),
            &["LW-Z710", "LW-Z710@"]
        )
    ),
    epson_entry!(
        "Epson",
        "LW-700",
        "LW-700",
        HW_L1_180_USB,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_ONLY,
        id_epson_usb("LW-700", Some("USBPRINT\\EPSONLW-700BD92"))
    ),
    epson_entry!(
        "K-Sun",
        "2020LSTB",
        "LW-700",
        HW_L1_180_USB,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_ONLY,
        id_ksun_usb(
            &[0x2012],
            "LABELShop(R) GR",
            "USBPRINT\\K-SUNLABELShop(R)_GR0659"
        )
    ),
    epson_entry!(
        "Epson",
        "OK730",
        "LW-700",
        HW_L1_180_USB,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_ONLY,
        id_epson_usb("OK730", None)
    ),
    epson_entry!(
        "Epson",
        "LW-K740",
        "LW-K740",
        HW_L1_180_USB,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L1_180,
        CONN_USB_ONLY,
        id_epson_usb("LW-K740", Some("USBPRINT\\EPSONLW-K7402896"))
    ),
    epson_entry!(
        "Epson",
        "LW-900P",
        "LW-900P",
        HW_L1_360_HALFCUT,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L1_360,
        CONN_USB_ONLY,
        id_epson_usb("LW-900P", Some("USBPRINT\\EPSONLW-900P793E"))
    ),
    epson_entry!(
        "K-Sun",
        "PEARLabel 360",
        "LW-900P",
        HW_L1_360_HALFCUT,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L1_360,
        CONN_USB_ONLY,
        id_ksun_usb(
            &[0x2013],
            "PEARLabel 360",
            "USBPRINT\\K-SUNPEARLabel_360A4E6"
        )
    ),
    epson_entry!(
        "Epson",
        "OK900P",
        "LW-900P",
        HW_L1_360_HALFCUT,
        WIDTHS_36,
        DOTS_360_36,
        24,
        Proof::Official,
        SRC_L1_360,
        CONN_USB_ONLY,
        id_epson_usb("OK900P", None)
    ),
    epson_entry!(
        "K-Sun",
        "PEARLabel 270",
        "PEARLabel 270",
        HW_L1_270,
        WIDTHS_24,
        DOTS_270_24,
        24,
        Proof::Official,
        SRC_L1_270,
        CONN_USB_ONLY,
        id_ksun_usb(
            &[0x2014],
            "PEARLabel 270",
            "USBPRINT\\K-SUNPEARLabel_270F4B6"
        )
    ),
    // F4: ESC/LW USB 20-byte status with fixed speed (no H or s, supports half-cut)
    epson_entry!(
        "Epson",
        "LW-Z700",
        "LW-Z700",
        HW_USB20_NOSPEED,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_USB20,
        CONN_USB_ONLY,
        id_epson_usb("LW-Z700", Some("USBPRINT\\EPSONLW-Z700D491"))
    ),
    epson_entry!(
        "Epson",
        "LW-PX700",
        "LW-Z700",
        HW_USB20_NOSPEED,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_USB20,
        CONN_USB_ONLY,
        id_epson_usb("LW-PX700", Some("USBPRINT\\EPSONLW-PX7006C21"))
    ),
    epson_entry!(
        "Epson",
        "LW-K600",
        "LW-K600",
        HW_USB20_NOSPEED,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_USB20,
        CONN_USB_ONLY,
        id_epson_usb("LW-K600", None)
    ),
    epson_entry!(
        "Epson",
        "LW-PX750",
        "LW-K600",
        HW_USB20_NOSPEED,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_USB20,
        CONN_USB_ONLY,
        id_epson_usb("LW-PX750", Some("USBPRINT\\EPSONLW-PX7503C22"))
    ),
    // F5: ESC/LW Level 5 (Bluetooth Classic BT2 and USB + BLE)
    epson_entry!(
        "Epson",
        "LW-C610",
        "LW-C610",
        HW_L5_C610,
        WIDTHS_24,
        DOTS_360_24_HEAD256,
        24,
        Proof::Official,
        SRC_L5,
        CONN_BT_ONLY,
        id_bt_only(&["LW-C610", "LW-C610@"], "I")
    ),
    epson_entry!(
        "Epson",
        "LW-C630",
        "LW-C630",
        HW_L5_BLE_180,
        WIDTHS_24_FROM_6,
        DOTS_180_24_FROM_6,
        24,
        Proof::Official,
        SRC_L5,
        CONN_USB_BLE,
        id_usb_ble("LW-C630", "USBPRINT\\EPSONLW-C630B8C7", "LW-C630", 0)
    ),
    epson_entry!(
        "Epson",
        "LW-Z730",
        "LW-Z730",
        HW_L5_BLE_180,
        WIDTHS_24,
        DOTS_180_24,
        24,
        Proof::Official,
        SRC_L5,
        CONN_USB_BLE,
        id_usb_ble("LW-Z730", "USBPRINT\\EPSONLW-Z7302491", "LW-Z730", 0)
    ),
    epson_entry!(
        "Epson",
        "LW-C650",
        "LW-C650",
        HW_L5_BLE_360,
        WIDTHS_24,
        DOTS_360_24_HEAD256,
        24,
        Proof::Official,
        SRC_L5,
        CONN_USB_BLE,
        id_usb_ble("LW-C650", "USBPRINT\\EPSONLW-C65018C4", "LW-C650", 1)
    ),
    // F6: ESC/LW Level 2 wide-format (300 dpi, 24/50/100 mm, 12B status)
    epson_entry!(
        "Epson",
        "Pro100",
        "Pro100",
        HW_PRO100,
        WIDTHS_PRO100,
        DOTS_300_PRO100,
        24,
        Proof::Official,
        SRC_PRO100,
        CONN_USB_ONLY,
        id_epson_usb("Pro100", Some("USBPRINT\\EPSONPro1005F29"))
    ),
    epson_entry!(
        "K-Sun",
        "PEARLabel 400iXL",
        "Pro100",
        HW_PRO100,
        WIDTHS_PRO100,
        DOTS_300_PRO100,
        24,
        Proof::Official,
        SRC_PRO100,
        CONN_USB_ONLY,
        id_ksun_usb(
            &[0x2015],
            "PEARLabel 400iXL",
            "USBPRINT\\K-SUNPEARLabel_400iXA9F8"
        )
    ),
];

/// Confirmed Epson LabelWorks US regional `PX` aliases mapped to their canonical model name.
pub const ALIASES: &[(&str, &str)] = &[
    ("LW-Z5000PX", "LW-Z5000"),
    ("LW-Z5010PX", "LW-Z5010"),
    ("LW-C410PX", "LW-C410"),
    ("LW-C610PX", "LW-C610"),
    ("LW-K740PX", "LW-K740"),
    ("LW-Z730PX", "LW-Z730"),
];
