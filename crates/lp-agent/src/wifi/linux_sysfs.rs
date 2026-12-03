//! Read-only `/sys/class/net` physical wired Ethernet verification for [`crate::wifi::linux`].
//!
//! Virtual interfaces (`/sys/devices/virtual/`), missing hardware `/device` symlinks, hypervisor
//! paravirtual buses (`virtio`, `vmbus`, `xen`), bridges, bonds, VLANs, stacked `lower_*`
//! interfaces, tunnels, and USB phone-tethering / cellular / wireless links NEVER satisfy
//! [`is_proven_physical_wired_ethernet`].

use crate::wifi::{PrimaryUplinkKind, uplink::is_virtual_wifi_name};
use std::{fs, path::Path};

const ARPHRD_ETHER: u32 = 1;

/// Physical hardware evidence read from `/sys/class/net/<if_name>`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LinuxSysfsNicEvidence {
    pub if_name: String,
    pub sysfs_real_path: Option<String>,
    pub has_device_link: bool,
    pub bus_subsystem: Option<String>,
    pub driver: Option<String>,
    pub uevent_devtype: Option<String>,
    pub arphrd_type: Option<u32>,
    pub has_wireless: bool,
    pub has_bridge_or_bond_or_tun: bool,
    pub has_lower_iface: bool,
    pub operstate: Option<String>,
    pub carrier: Option<u8>,
}

impl LinuxSysfsNicEvidence {
    /// Constructs proven physical wired Ethernet evidence for unit tests.
    #[cfg(test)]
    pub(crate) fn proven_wired_for_tests(if_name: &str) -> Self {
        Self {
            if_name: if_name.to_owned(),
            sysfs_real_path: Some(format!(
                "/sys/devices/pci0000:00/0000:00:1f.6/net/{if_name}"
            )),
            has_device_link: true,
            bus_subsystem: Some("pci".to_owned()),
            driver: Some("e1000e".to_owned()),
            uevent_devtype: None,
            arphrd_type: Some(ARPHRD_ETHER),
            has_wireless: false,
            has_bridge_or_bond_or_tun: false,
            has_lower_iface: false,
            operstate: Some("up".to_owned()),
            carrier: Some(1),
        }
    }
}

const ALLOWED_PHYSICAL_BUSES: &[&str] = &[
    "pci", "usb", "acpi", "of", "mdio_bus", "platform", "sdio", "bcma", "ssb", "pcmcia", "fsl-mc",
    "ccwgroup", "dpaa2",
];

/// USB NIC drivers that positively identify dedicated physical wired Ethernet controllers (as
/// opposed to generic CDC NCM/ECM/EEM/usbnet gadgets or phone tethering).
const PROVEN_USB_WIRED_ETHERNET_DRIVERS: &[&str] = &[
    "r8152",
    "rtl8150",
    "asix",
    "ax88179_178a",
    "smsc75xx",
    "smsc95xx",
    "lan78xx",
    "aqc111",
    "pegasus",
    "mcs7830",
    "dm9601",
    "sr9700",
    "sr9800",
    "ch9200",
    "kaweth",
    "catc",
];

/// Generic USB networking drivers whose underlying physical medium cannot be proven wired Ethernet
/// (e.g. CDC NCM/ECM/EEM, usbnet, USB gadget), so they fail closed as `Unknown`.
const REJECTED_GENERIC_USB_NET_DRIVERS: &[&str] = &[
    "cdc_ncm",
    "cdc_ether",
    "cdc_eem",
    "cdc_subset",
    "usbnet",
    "g_ether",
    "ncm",
];

const REJECTED_VIRTUAL_OR_TETHER_DRIVERS: &[&str] = &[
    "veth",
    "bridge",
    "dummy",
    "tun",
    "tap",
    "wireguard",
    "vxlan",
    "macvlan",
    "macvtap",
    "ipvlan",
    "bonding",
    "team",
    "8021q",
    "gre",
    "ipip",
    "sit",
    "xfrm",
    "geneve",
    "ifb",
    "nlmon",
    "vrf",
    "bareudp",
    "batman-adv",
    "virtio_net",
    "vmxnet3",
    "hv_netvsc",
    "xen-netfront",
    "xen_netfront",
    "vboxnet",
    "rndis_host",
    "ipheth",
    "cdc_mbim",
    "qmi_wwan",
    "huawei_cdc_ncm",
    "sierra_net",
    "kalmia",
    "cdc_phonet",
    "wwan",
    "mac80211_hwsim",
    "cfg80211",
    "iwlwifi",
    "brcmfmac",
    "brcmsmac",
    "wl",
];

const WIRELESS_DRIVER_PREFIXES: &[&str] = &[
    "iwl", "ath", "rtw", "rtl8", "mt76", "brcm", "mwifiex", "marvell", "qca", "wl1", "wlcore",
    "wwan", "qmi_wwan", "cdc_mbim",
];

fn is_allowed_physical_bus(bus: &str) -> bool {
    let lower = bus.trim().to_ascii_lowercase();
    ALLOWED_PHYSICAL_BUSES.contains(&lower.as_str())
}

fn is_wireless_driver(driver: &str) -> bool {
    let lower = driver.trim().to_ascii_lowercase();
    if PROVEN_USB_WIRED_ETHERNET_DRIVERS.contains(&lower.as_str()) {
        return false;
    }
    if matches!(
        lower.as_str(),
        "iwlwifi"
            | "brcmfmac"
            | "brcmsmac"
            | "wl"
            | "cfg80211"
            | "mac80211_hwsim"
            | "qmi_wwan"
            | "cdc_mbim"
            | "wwan"
            | "sierra_net"
            | "kalmia"
            | "cdc_phonet"
            | "huawei_cdc_ncm"
            | "rndis_host"
            | "ipheth"
    ) {
        return true;
    }
    WIRELESS_DRIVER_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn is_rejected_linux_driver(driver: &str) -> bool {
    let lower = driver.trim().to_ascii_lowercase();
    REJECTED_VIRTUAL_OR_TETHER_DRIVERS.contains(&lower.as_str())
        || REJECTED_GENERIC_USB_NET_DRIVERS.contains(&lower.as_str())
        || is_wireless_driver(&lower)
}

fn is_proven_usb_wired_ethernet_driver(driver: &str) -> bool {
    let lower = driver.trim().to_ascii_lowercase();
    PROVEN_USB_WIRED_ETHERNET_DRIVERS.contains(&lower.as_str())
}

/// Returns `true` when sysfs evidence positively identifies a wireless/cellular/tethered interface.
pub(crate) fn is_known_wireless_sysfs(ev: &LinuxSysfsNicEvidence) -> bool {
    if ev.has_wireless {
        return true;
    }
    if ev
        .uevent_devtype
        .as_deref()
        .is_some_and(|dt| matches!(dt.to_ascii_lowercase().as_str(), "wlan" | "wwan" | "wimax"))
    {
        return true;
    }
    ev.driver.as_deref().is_some_and(is_wireless_driver)
}

/// Returns `true` ONLY when sysfs evidence proves a physical, active wired Ethernet NIC.
pub(crate) fn is_proven_physical_wired_ethernet(ev: &LinuxSysfsNicEvidence) -> bool {
    if ev.if_name.trim().is_empty() || is_virtual_wifi_name(&ev.if_name) {
        return false;
    }
    let Some(real_path) = ev.sysfs_real_path.as_deref() else {
        return false;
    };
    if !real_path.starts_with("/sys/devices/") || real_path.starts_with("/sys/devices/virtual/") {
        return false;
    }
    if !ev.has_device_link
        || ev.arphrd_type != Some(ARPHRD_ETHER)
        || ev.has_wireless
        || ev.has_bridge_or_bond_or_tun
        || ev.has_lower_iface
        || ev.carrier != Some(1)
    {
        return false;
    }
    if !ev
        .operstate
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("up"))
    {
        return false;
    }
    if let Some(dt) = ev.uevent_devtype.as_deref()
        && !dt.is_empty()
        && !dt.eq_ignore_ascii_case("ethernet")
    {
        return false;
    }
    let Some(bus) = ev.bus_subsystem.as_deref() else {
        return false;
    };
    if !is_allowed_physical_bus(bus) {
        return false;
    }
    let Some(driver) = ev
        .driver
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    else {
        return false;
    };
    if is_rejected_linux_driver(driver) {
        return false;
    }
    // USB network adapters MUST positively prove a dedicated physical wired Ethernet controller
    // driver; generic CDC NCM/ECM/EEM/usbnet or unknown USB network drivers fail closed.
    if bus.trim().eq_ignore_ascii_case("usb") && !is_proven_usb_wired_ethernet_driver(driver) {
        return false;
    }
    true
}

/// Classifies an interface solely from its sysfs evidence.
pub(crate) fn classify_sysfs_medium(ev: &LinuxSysfsNicEvidence) -> PrimaryUplinkKind {
    if is_known_wireless_sysfs(ev) {
        return PrimaryUplinkKind::Wireless;
    }
    if is_proven_physical_wired_ethernet(ev) {
        return PrimaryUplinkKind::Wired;
    }
    PrimaryUplinkKind::Unknown
}

/// Reads `/sys/class/net/<if_name>` metadata read-only to prove or reject physical wired Ethernet.
pub(crate) fn probe_sysfs_nic_evidence(if_name: &str) -> LinuxSysfsNicEvidence {
    let trimmed = if_name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\0')
        || trimmed == "."
        || trimmed == ".."
    {
        return LinuxSysfsNicEvidence {
            if_name: trimmed.to_owned(),
            ..Default::default()
        };
    }
    probe_sysfs_nic_evidence_under(Path::new("/sys/class/net"), trimmed)
}

pub(crate) fn probe_sysfs_nic_evidence_under(
    sys_class_net: &Path,
    if_name: &str,
) -> LinuxSysfsNicEvidence {
    let base = sys_class_net.join(if_name);
    let sysfs_real_path = fs::canonicalize(&base)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned));
    let device_path = base.join("device");
    let has_device_link = device_path.exists();
    let bus_subsystem = fs::canonicalize(device_path.join("subsystem"))
        .ok()
        .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned));
    let driver = fs::canonicalize(device_path.join("driver"))
        .ok()
        .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned));
    let uevent_devtype = fs::read_to_string(base.join("uevent"))
        .ok()
        .and_then(|txt| {
            txt.lines().find_map(|line| {
                line.strip_prefix("DEVTYPE=")
                    .map(|val| val.trim().to_owned())
            })
        });
    let arphrd_type = fs::read_to_string(base.join("type"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    let has_wireless = base.join("wireless").exists() || base.join("phy80211").exists();
    let has_bridge_or_bond_or_tun = base.join("bridge").exists()
        || base.join("bonding").exists()
        || base.join("brif").exists()
        || base.join("tun_flags").exists();
    let has_lower_iface = fs::read_dir(&base)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("lower_"))
        });
    let operstate = fs::read_to_string(base.join("operstate"))
        .ok()
        .map(|s| s.trim().to_owned());
    let carrier = fs::read_to_string(base.join("carrier"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok());

    LinuxSysfsNicEvidence {
        if_name: if_name.to_owned(),
        sysfs_real_path,
        has_device_link,
        bus_subsystem,
        driver,
        uevent_devtype,
        arphrd_type,
        has_wireless,
        has_bridge_or_bond_or_tun,
        has_lower_iface,
        operstate,
        carrier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysfs_proof_accepts_physical_pci_and_usb_ethernet_and_rejects_virtual_bridge_tether() {
        let pci_eth = LinuxSysfsNicEvidence::proven_wired_for_tests("enp0s31f6");
        assert!(is_proven_physical_wired_ethernet(&pci_eth));
        assert_eq!(classify_sysfs_medium(&pci_eth), PrimaryUplinkKind::Wired);

        let mut usb_eth = LinuxSysfsNicEvidence::proven_wired_for_tests("enx020000112233");
        usb_eth.bus_subsystem = Some("usb".into());
        usb_eth.driver = Some("r8152".into());
        assert!(is_proven_physical_wired_ethernet(&usb_eth));

        // Virtual path (/sys/devices/virtual/) -> rejected -> Unknown.
        let mut virt_eth = pci_eth.clone();
        virt_eth.sysfs_real_path = Some("/sys/devices/virtual/net/veth0".into());
        assert!(!is_proven_physical_wired_ethernet(&virt_eth));
        assert_eq!(classify_sysfs_medium(&virt_eth), PrimaryUplinkKind::Unknown);

        // Bridge / stacked lower_* / virtio_net / carrier 0 -> rejected -> Unknown.
        let mut bridge = pci_eth.clone();
        bridge.has_bridge_or_bond_or_tun = true;
        assert!(!is_proven_physical_wired_ethernet(&bridge));

        let mut vlan = pci_eth.clone();
        vlan.has_lower_iface = true;
        assert!(!is_proven_physical_wired_ethernet(&vlan));

        let mut vm_virtio = pci_eth.clone();
        vm_virtio.bus_subsystem = Some("virtio".into());
        vm_virtio.driver = Some("virtio_net".into());
        assert!(!is_proven_physical_wired_ethernet(&vm_virtio));

        let mut no_carrier = pci_eth.clone();
        no_carrier.carrier = Some(0);
        assert!(!is_proven_physical_wired_ethernet(&no_carrier));

        // Phone USB tethering (`rndis_host`, `ipheth`) and Wi-Fi (`has_wireless`) -> Wireless.
        let mut tether = usb_eth.clone();
        tether.driver = Some("rndis_host".into());
        assert!(!is_proven_physical_wired_ethernet(&tether));
        assert_eq!(classify_sysfs_medium(&tether), PrimaryUplinkKind::Wireless);

        let mut wifi = pci_eth.clone();
        wifi.has_wireless = true;
        wifi.driver = Some("iwlwifi".into());
        assert!(!is_proven_physical_wired_ethernet(&wifi));
        assert_eq!(classify_sysfs_medium(&wifi), PrimaryUplinkKind::Wireless);
    }
}
