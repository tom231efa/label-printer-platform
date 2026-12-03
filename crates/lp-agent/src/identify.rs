//! Strict whitelist USB device identification, IEEE-1284 parsing, and Brother Editor Lite
//! detection. Non-whitelisted devices are never opened and never reported.

use lp_agent_proto::{
    ALLOWED_USB_VENDORS, AgentCatalog, CatalogModel, IdentificationConfidence, ReportedDevice,
    TransportKind, USB_CLASS_MASS_STORAGE, USB_CLASS_PRINTER, VENDOR_BROTHER, VENDOR_EPSON,
    VENDOR_KSUN,
};
use std::path::PathBuf;

/// Inclusive Brother label printer USB Product ID range used when identifying generic
/// Brother Editor Lite (USB Mass Storage) mode devices.
const BROTHER_LABEL_PID_MIN: u16 = 0x2000;
const BROTHER_LABEL_PID_MAX: u16 = 0x2FFF;

/// Brother USB adapters recognized by the local agent.
pub(crate) fn is_brother_usb_adapter(adapter: &str) -> bool {
    matches!(
        adapter,
        "brother_raster"
            | "brother_ql"
            | "brother_ql2"
            | "brother_tdrj"
            | "brother_fbpl"
            | "brother_vc500w"
    )
}

/// Brother Bluetooth Classic (SPP / RFCOMM) adapters recognized by the local agent.
pub(crate) fn is_brother_bt_adapter(adapter: &str) -> bool {
    matches!(
        adapter,
        "brother_raster" | "brother_ql" | "brother_ql2" | "brother_tdrj" | "brother_fbpl"
    )
}

/// Brother adapters speaking the 32-byte `ESC i S` status protocol.
pub(crate) fn is_brother_32b_adapter(adapter: &str) -> bool {
    matches!(
        adapter,
        "brother_raster" | "brother_ql" | "brother_ql2" | "brother_tdrj"
    )
}

/// Parsed fields of an IEEE-1284 Device ID string (`MFG:...;MDL:...;CMD:...;`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ieee1284Id {
    pub mfg: Option<String>,
    pub mdl: Option<String>,
    pub cmd: Option<String>,
    pub raw: String,
}

/// Parses an IEEE-1284 Device ID byte payload (either with the 2-byte big-endian length prefix
/// defined by USB Printer Class `GET_DEVICE_ID`, or raw ASCII without prefix).
pub fn parse_ieee1284_bytes(bytes: &[u8]) -> Option<Ieee1284Id> {
    if bytes.is_empty() {
        return None;
    }
    let body = if bytes.len() >= 2 {
        let be_len = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
        if be_len >= 2 && be_len <= bytes.len() && bytes[2..be_len].contains(&b':') {
            &bytes[2..be_len]
        } else {
            bytes
        }
    } else {
        bytes
    };
    let trimmed_nul = match body.iter().position(|&b| b == 0) {
        Some(pos) => &body[..pos],
        None => body,
    };
    let text = std::str::from_utf8(trimmed_nul).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(parse_ieee1284_str(text))
}

/// Parses an ASCII IEEE-1284 Device ID string (`MFG:EPSON;MDL:LW-Z5000;...`).
pub fn parse_ieee1284_str(raw: &str) -> Ieee1284Id {
    let mut id = Ieee1284Id {
        raw: raw.trim().to_owned(),
        ..Default::default()
    };
    for part in raw.split(';') {
        let Some((key, val)) = part.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("MFG") || key.eq_ignore_ascii_case("MANUFACTURER") {
            id.mfg = Some(val.to_owned());
        } else if key.eq_ignore_ascii_case("MDL") || key.eq_ignore_ascii_case("MODEL") {
            id.mdl = Some(val.to_owned());
        } else if key.eq_ignore_ascii_case("CMD") || key.eq_ignore_ascii_case("COMMAND SET") {
            id.cmd = Some(val.to_owned());
        }
    }
    id
}

/// Raw OS-independent USB device descriptor summary provided by a USB transport backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDeviceSummary {
    pub device_key: String,
    pub vid: u16,
    pub pid: u16,
    pub interface_class: u8,
    pub interface_number: u8,
    pub serial: Option<String>,
    pub port_path: Option<String>,
    /// OS-level physical device container GUID (e.g. Windows `DEVPKEY_Device_ContainerId`), used
    /// to correlate a Brother printer across Editor Lite (Mass Storage -> Printer) re-enumeration.
    pub container_id: Option<String>,
    pub location_warning: Option<String>,
    pub manufacturer_string: Option<String>,
    pub product_string: Option<String>,
    pub ieee1284_id: Option<String>,
    pub hardware_id: Option<String>,
    /// Optional mounted volume path when the device is in Brother Editor Lite (UMS) mode.
    pub mount_path: Option<PathBuf>,
}

/// Result of matching a USB device against the immutable hardware gate and active catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifiedDevice {
    pub summary: UsbDeviceSummary,
    pub ieee1284: Option<Ieee1284Id>,
    pub manufacturer: String,
    pub adapter: String,
    pub catalog_model: Option<CatalogModel>,
    pub editor_lite: bool,
    pub confidence: IdentificationConfidence,
}

impl IdentifiedDevice {
    pub fn to_reported_device(&self, online: bool) -> ReportedDevice {
        ReportedDevice {
            device_key: self.summary.device_key.clone(),
            transport: TransportKind::Usb,
            online,
            vid: Some(self.summary.vid),
            pid: Some(self.summary.pid),
            ieee1284_mfg: self.ieee1284.as_ref().and_then(|id| id.mfg.clone()),
            ieee1284_mdl: self.ieee1284.as_ref().and_then(|id| id.mdl.clone()),
            serial: self.summary.serial.clone(),
            port_path: self.summary.port_path.clone(),
            adapter_id: None,
            location_warning: self.summary.location_warning.clone(),
            manufacturer: Some(self.manufacturer.clone()),
            model: self.catalog_model.as_ref().map(|m| m.model.clone()),
            adapter: Some(self.adapter.clone()),
            protocol_family: self
                .catalog_model
                .as_ref()
                .and_then(|m| m.protocol_family.clone()),
            editor_lite: self.editor_lite,
            identification_confidence: self.confidence,
            wifi_direct: None,
        }
    }
}

/// Checks whether `(vid, interface_class)` passes the immutable hardware boundary before any I/O.
pub fn passes_hardware_gate(vid: u16, interface_class: u8) -> bool {
    if !ALLOWED_USB_VENDORS.contains(&vid) {
        return false;
    }
    interface_class == USB_CLASS_PRINTER
        || (vid == VENDOR_BROTHER && interface_class == USB_CLASS_MASS_STORAGE)
}

/// Reason why a USB device was not recognized as a whitelisted printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbIdentifyReject {
    VendorNotAllowed,
    UnsupportedInterfaceClass(u8),
    NoCatalogRuleForPid,
    MdlNotInCatalog(String),
    ProductNotInCatalog(String),
    MissingDisambiguationInfo,
}

impl std::fmt::Display for UsbIdentifyReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VendorNotAllowed => write!(f, "厂商 VID 不在白名单内"),
            Self::UnsupportedInterfaceClass(cls) => {
                write!(f, "USB 接口类 0x{cls:02x} 非打印类")
            }
            Self::NoCatalogRuleForPid => write!(f, "PID 未匹配白名单机型"),
            Self::MdlNotInCatalog(mdl) => write!(f, "IEEE-1284 型号 {mdl} 不在白名单内"),
            Self::ProductNotInCatalog(prod) => write!(f, "USB 产品名 {prod} 不在白名单内"),
            Self::MissingDisambiguationInfo => {
                write!(f, "共享 PID 缺少 IEEE-1284 MDL 或产品名，无法消歧")
            }
        }
    }
}

/// Evaluates a USB device against the hardcoded hardware gate and the active whitelist catalog,
/// returning a diagnostic rejection reason when not recognized.
pub fn diagnose_usb_device(
    catalog: &AgentCatalog,
    summary: &UsbDeviceSummary,
) -> Result<IdentifiedDevice, UsbIdentifyReject> {
    if !ALLOWED_USB_VENDORS.contains(&summary.vid) {
        return Err(UsbIdentifyReject::VendorNotAllowed);
    }
    if !passes_hardware_gate(summary.vid, summary.interface_class) {
        return Err(UsbIdentifyReject::UnsupportedInterfaceClass(
            summary.interface_class,
        ));
    }
    let ieee1284 = summary
        .ieee1284_id
        .as_deref()
        .map(parse_ieee1284_str)
        .filter(|parsed| !parsed.raw.is_empty());

    // Brother Editor Lite (USB Mass Storage) detection: never misclassify as unknown.
    if summary.vid == VENDOR_BROTHER && is_brother_editor_lite(catalog, summary) {
        let model_hint = find_brother_editor_lite_model(catalog, summary);
        let adapter = model_hint
            .as_ref()
            .map(|m| m.adapter.clone())
            .unwrap_or_else(|| "brother_raster".into());
        return Ok(IdentifiedDevice {
            summary: summary.clone(),
            ieee1284,
            manufacturer: "Brother".into(),
            adapter,
            catalog_model: model_hint,
            editor_lite: true,
            confidence: IdentificationConfidence::EditorLite,
        });
    }

    if summary.interface_class != USB_CLASS_PRINTER {
        return Err(UsbIdentifyReject::UnsupportedInterfaceClass(
            summary.interface_class,
        ));
    }

    match summary.vid {
        VENDOR_EPSON | VENDOR_KSUN => diagnose_epson_or_ksun(catalog, summary, ieee1284),
        VENDOR_BROTHER => diagnose_brother_printer(catalog, summary, ieee1284),
        _ => Err(UsbIdentifyReject::VendorNotAllowed),
    }
}

/// Evaluates a USB device against the hardcoded hardware gate and the active whitelist catalog.
///
/// Returns `None` for any non-whitelisted device so callers neither open nor report it.
pub fn identify_usb_device(
    catalog: &AgentCatalog,
    summary: &UsbDeviceSummary,
) -> Option<IdentifiedDevice> {
    diagnose_usb_device(catalog, summary).ok()
}

/// Refines a Brother 32-byte raster device's identity using the authoritative
/// `(series_code, model_code)` bytes read from `ESC i S` across all 32-byte Brother families
/// (`brother_raster`, `brother_ql`, `brother_tdrj`).
pub fn refine_brother_by_status(
    catalog: &AgentCatalog,
    series_code: u8,
    model_code: u8,
) -> Option<CatalogModel> {
    catalog
        .models
        .iter()
        .find(|entry| {
            is_brother_32b_adapter(&entry.adapter)
                && (entry.usb.as_ref().is_some_and(|usb| {
                    usb.series_code == Some(series_code) && usb.model_code == Some(model_code)
                }) || entry.bluetooth_classic.as_ref().is_some_and(|bt| {
                    bt.series_code == Some(series_code) && bt.model_code == Some(model_code)
                }) || entry.ble.as_ref().is_some_and(|ble| {
                    ble.series_code == Some(series_code) && ble.model_code == Some(model_code)
                }))
        })
        .cloned()
}

/// Refines a Brother USB device's identity using `(series_code, model_code)` from a 32-byte
/// `ESC i S` reply, restricting to models with USB catalog rules.
pub fn refine_brother_usb_by_status(
    catalog: &AgentCatalog,
    series_code: u8,
    model_code: u8,
) -> Option<CatalogModel> {
    catalog
        .models
        .iter()
        .find(|entry| {
            is_brother_32b_adapter(&entry.adapter)
                && entry.usb.as_ref().is_some_and(|usb| {
                    usb.series_code == Some(series_code) && usb.model_code == Some(model_code)
                })
        })
        .cloned()
}

/// Refines a Brother Bluetooth Classic device's identity using `(series_code, model_code)` from
/// a 32-byte `ESC i S` reply, restricting to models with Bluetooth Classic catalog rules.
pub fn refine_brother_bt_by_status(
    catalog: &AgentCatalog,
    series_code: u8,
    model_code: u8,
) -> Option<CatalogModel> {
    catalog
        .models
        .iter()
        .find(|entry| {
            is_brother_32b_adapter(&entry.adapter)
                && entry.bluetooth_classic.as_ref().is_some_and(|bt| {
                    bt.series_code == Some(series_code) && bt.model_code == Some(model_code)
                })
        })
        .cloned()
}

/// Refines a Brother BLE device's identity using `(series_code, model_code)` from a 32-byte
/// `ESC i S` reply, restricting to models with BLE catalog rules.
pub fn refine_brother_ble_by_status(
    catalog: &AgentCatalog,
    series_code: u8,
    model_code: u8,
) -> Option<CatalogModel> {
    catalog
        .models
        .iter()
        .find(|entry| {
            is_brother_32b_adapter(&entry.adapter)
                && entry.ble.as_ref().is_some_and(|ble| {
                    ble.series_code == Some(series_code) && ble.model_code == Some(model_code)
                })
        })
        .cloned()
}

/// Identifies a Brother FBPL model from an ASCII model string (`~!T`, IEEE-1284 `MDL:`, or USB
/// product string), picking the longest boundary-aligned token so e.g. `TD-4650TNWBR` wins over
/// `TD-4650TNWB`.
pub fn refine_brother_fbpl_by_model_str(
    catalog: &AgentCatalog,
    reported: &str,
) -> Option<CatalogModel> {
    refine_brother_fbpl_filtered(catalog, reported, |entry| {
        entry.usb.as_ref().is_some_and(|u| u.vid == VENDOR_BROTHER)
            || entry.bluetooth_classic.is_some()
    })
}

/// Identifies a Brother FBPL model with Bluetooth Classic support from a paired BT name or `~!T`
/// reply, picking the longest boundary-aligned token.
pub fn refine_brother_fbpl_bt_by_model_str(
    catalog: &AgentCatalog,
    reported: &str,
) -> Option<CatalogModel> {
    refine_brother_fbpl_filtered(catalog, reported, |entry| entry.bluetooth_classic.is_some())
}

fn refine_brother_fbpl_filtered<F>(
    catalog: &AgentCatalog,
    reported: &str,
    predicate: F,
) -> Option<CatalogModel>
where
    F: Fn(&CatalogModel) -> bool,
{
    let normalized = reported.trim();
    if normalized.is_empty() {
        return None;
    }
    let fbpl_models: Vec<&CatalogModel> = catalog
        .models
        .iter()
        .filter(|entry| entry.adapter == "brother_fbpl" && predicate(entry))
        .collect();
    if let Some(exact) = fbpl_models
        .iter()
        .copied()
        .find(|m| matches_model_name(m, normalized))
    {
        return Some(exact.clone());
    }
    let upper = normalized.to_ascii_uppercase();
    let mut best: Option<(&CatalogModel, usize)> = None;
    for entry in fbpl_models {
        let token = entry.model.to_ascii_uppercase();
        if let Some(pos) = upper.find(&token) {
            let before_ok = pos == 0 || !upper.as_bytes()[pos - 1].is_ascii_alphanumeric();
            let after_idx = pos + token.len();
            let after_ok =
                after_idx == upper.len() || !upper.as_bytes()[after_idx].is_ascii_alphanumeric();
            if before_ok && after_ok && best.is_none_or(|(_, len)| len < token.len()) {
                best = Some((entry, token.len()));
            }
        }
    }
    best.map(|(m, _)| m.clone())
}

fn is_brother_editor_lite(catalog: &AgentCatalog, summary: &UsbDeviceSummary) -> bool {
    let known_el_pid = catalog.models.iter().any(|m| {
        m.usb
            .as_ref()
            .is_some_and(|u| u.vid == VENDOR_BROTHER && u.editor_lite_pids.contains(&summary.pid))
    });
    if known_el_pid {
        return true;
    }
    if summary.interface_class == USB_CLASS_MASS_STORAGE {
        return (BROTHER_LABEL_PID_MIN..=BROTHER_LABEL_PID_MAX).contains(&summary.pid)
            || summary
                .mount_path
                .as_ref()
                .is_some_and(|p| p.join("ptlite.prn").is_file());
    }
    false
}

fn find_brother_editor_lite_model(
    catalog: &AgentCatalog,
    summary: &UsbDeviceSummary,
) -> Option<CatalogModel> {
    if let Some(m) = catalog.models.iter().find(|m| {
        m.usb
            .as_ref()
            .is_some_and(|u| u.vid == VENDOR_BROTHER && u.editor_lite_pids.contains(&summary.pid))
    }) {
        return Some(m.clone());
    }
    summary.product_string.as_deref().and_then(|prod| {
        catalog
            .models
            .iter()
            .find(|m| {
                matches!(m.adapter.as_str(), "brother_raster" | "brother_ql")
                    && matches_model_name(m, prod)
            })
            .cloned()
    })
}

fn diagnose_epson_or_ksun(
    catalog: &AgentCatalog,
    summary: &UsbDeviceSummary,
    ieee1284: Option<Ieee1284Id>,
) -> Result<IdentifiedDevice, UsbIdentifyReject> {
    let candidates: Vec<&CatalogModel> = catalog
        .models
        .iter()
        .filter(|entry| {
            entry.usb.as_ref().is_some_and(|usb| {
                usb.vid == summary.vid && (usb.pids.is_empty() || usb.pids.contains(&summary.pid))
            })
        })
        .collect();
    if candidates.is_empty() {
        return Err(UsbIdentifyReject::NoCatalogRuleForPid);
    }

    // All Epson-branded printers share VID 0x04B8 / PID 0x0705: disambiguate strictly by MDL /
    // hardware ID / product string. If MDL is present and doesn't match, reject strictly.
    if let Some(mdl) = ieee1284.as_ref().and_then(|id| id.mdl.as_deref()) {
        let Some(matched) = candidates
            .iter()
            .copied()
            .find(|m| matches_model_name(m, mdl))
        else {
            return Err(UsbIdentifyReject::MdlNotInCatalog(mdl.to_owned()));
        };
        return Ok(confirmed_device(summary, ieee1284, matched));
    }

    if let Some(hwid) = summary.hardware_id.as_deref()
        && let Some(matched) = candidates.iter().copied().find(|m| {
            m.usb.as_ref().is_some_and(|u| {
                u.hardware_ids
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(hwid.trim()))
            })
        })
    {
        return Ok(confirmed_device(summary, ieee1284, matched));
    }

    if let Some(prod) = summary.product_string.as_deref()
        && !is_generic_usb_product_name(prod)
    {
        let Some(matched) = candidates
            .iter()
            .copied()
            .find(|m| matches_model_name(m, prod))
        else {
            return Err(UsbIdentifyReject::ProductNotInCatalog(prod.to_owned()));
        };
        return Ok(confirmed_device(summary, ieee1284, matched));
    }

    // Only accept a PID-only match when the PID uniquely identifies one non-shared model (K-Sun).
    if candidates.len() == 1
        && candidates[0]
            .usb
            .as_ref()
            .is_some_and(|u| !u.requires_disambiguation)
    {
        return Ok(IdentifiedDevice {
            summary: summary.clone(),
            ieee1284,
            manufacturer: candidates[0].manufacturer.clone(),
            adapter: candidates[0].adapter.clone(),
            catalog_model: Some(candidates[0].clone()),
            editor_lite: false,
            confidence: IdentificationConfidence::Candidate,
        });
    }

    Err(UsbIdentifyReject::MissingDisambiguationInfo)
}

fn diagnose_brother_printer(
    catalog: &AgentCatalog,
    summary: &UsbDeviceSummary,
    ieee1284: Option<Ieee1284Id>,
) -> Result<IdentifiedDevice, UsbIdentifyReject> {
    let brother_models: Vec<&CatalogModel> = catalog
        .models
        .iter()
        .filter(|entry| {
            is_brother_usb_adapter(&entry.adapter)
                && entry.usb.as_ref().is_some_and(|u| u.vid == VENDOR_BROTHER)
        })
        .collect();
    if brother_models.is_empty() {
        return Err(UsbIdentifyReject::NoCatalogRuleForPid);
    }

    // Priority 1: IEEE-1284 MDL match (works even if PID is unknown or shared/colliding).
    if let Some(mdl) = ieee1284.as_ref().and_then(|id| id.mdl.as_deref()) {
        return match_brother_by_name(catalog, &brother_models, summary, ieee1284.clone(), mdl)
            .ok_or_else(|| UsbIdentifyReject::MdlNotInCatalog(mdl.to_owned()));
    }

    // Priority 2: USB product string match.
    if let Some(prod) = summary.product_string.as_deref()
        && !is_generic_usb_product_name(prod)
    {
        return match_brother_by_name(catalog, &brother_models, summary, ieee1284, prod)
            .ok_or_else(|| UsbIdentifyReject::ProductNotInCatalog(prod.to_owned()));
    }

    // Priority 3: PID hint match (never treated as Confirmed because Brother PIDs can collide;
    // ambiguous collisions or unknown-PID labeler models in 0x2000..=0x2FFF keep
    // `catalog_model = None` until `MDL:` or protocol status confirms).
    let has_pidless_brother = brother_models
        .iter()
        .any(|m| m.usb.as_ref().is_some_and(|u| u.pids.is_empty()));
    let pid_matches: Vec<&CatalogModel> = brother_models
        .into_iter()
        .filter(|m| {
            m.usb
                .as_ref()
                .is_some_and(|u| u.pids.contains(&summary.pid))
        })
        .collect();

    match pid_matches.as_slice() {
        [] if has_pidless_brother
            && (BROTHER_LABEL_PID_MIN..=BROTHER_LABEL_PID_MAX).contains(&summary.pid) =>
        {
            Ok(IdentifiedDevice {
                summary: summary.clone(),
                ieee1284,
                manufacturer: "Brother".into(),
                adapter: "brother_raster".into(),
                catalog_model: None,
                editor_lite: false,
                confidence: IdentificationConfidence::Candidate,
            })
        }
        [] => Err(UsbIdentifyReject::NoCatalogRuleForPid),
        [single]
            if !single
                .usb
                .as_ref()
                .is_some_and(|u| u.requires_disambiguation) =>
        {
            Ok(IdentifiedDevice {
                summary: summary.clone(),
                ieee1284,
                manufacturer: single.manufacturer.clone(),
                adapter: single.adapter.clone(),
                catalog_model: Some((*single).clone()),
                editor_lite: false,
                confidence: IdentificationConfidence::Candidate,
            })
        }
        matches => {
            let adapter = common_adapter(matches).unwrap_or("brother_raster");
            Ok(IdentifiedDevice {
                summary: summary.clone(),
                ieee1284,
                manufacturer: "Brother".into(),
                adapter: adapter.to_owned(),
                catalog_model: None,
                editor_lite: false,
                confidence: IdentificationConfidence::Candidate,
            })
        }
    }
}

fn match_brother_by_name(
    catalog: &AgentCatalog,
    brother_models: &[&CatalogModel],
    summary: &UsbDeviceSummary,
    ieee1284: Option<Ieee1284Id>,
    reported: &str,
) -> Option<IdentifiedDevice> {
    let matches: Vec<&CatalogModel> = brother_models
        .iter()
        .copied()
        .filter(|m| matches_model_name(m, reported))
        .collect();
    match matches.as_slice() {
        [single] => Some(confirmed_device(summary, ieee1284, single)),
        [_, _, ..] => {
            let adapter = common_adapter(&matches).unwrap_or("brother_raster");
            Some(IdentifiedDevice {
                summary: summary.clone(),
                ieee1284,
                manufacturer: "Brother".into(),
                adapter: adapter.to_owned(),
                catalog_model: None,
                editor_lite: false,
                confidence: IdentificationConfidence::Candidate,
            })
        }
        [] => refine_brother_fbpl_by_model_str(catalog, reported)
            .map(|fbpl| confirmed_device(summary, ieee1284, &fbpl)),
    }
}

fn common_adapter<'a>(models: &[&'a CatalogModel]) -> Option<&'a str> {
    let first = models.first()?.adapter.as_str();
    models.iter().all(|m| m.adapter == first).then_some(first)
}

fn confirmed_device(
    summary: &UsbDeviceSummary,
    ieee1284: Option<Ieee1284Id>,
    model: &CatalogModel,
) -> IdentifiedDevice {
    IdentifiedDevice {
        summary: summary.clone(),
        ieee1284,
        manufacturer: model.manufacturer.clone(),
        adapter: model.adapter.clone(),
        catalog_model: Some(model.clone()),
        editor_lite: false,
        confidence: IdentificationConfidence::Confirmed,
    }
}

fn strip_vendor_prefix<'a>(raw: &'a str, manufacturer: &str) -> &'a str {
    let trimmed = raw.trim();
    for prefix in [manufacturer, "EPSON", "K-SUN", "Brother"] {
        if let Some(head) = trimmed.get(..prefix.len())
            && head.eq_ignore_ascii_case(prefix)
        {
            let rest = trimmed[prefix.len()..].trim_start();
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    trimmed
}

fn matches_model_name(entry: &CatalogModel, reported: &str) -> bool {
    let candidate = strip_vendor_prefix(reported, &entry.manufacturer);
    if candidate.eq_ignore_ascii_case(&entry.model) {
        return true;
    }
    entry.usb.as_ref().is_some_and(|usb| {
        usb.device_id_models
            .iter()
            .any(|alias| candidate.eq_ignore_ascii_case(alias))
    })
}

fn is_generic_usb_product_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || matches!(
            lower.as_str(),
            "usb printer"
                | "usb printing support"
                | "epson"
                | "brother"
                | "k-sun"
                | "label printer"
        )
}

#[cfg(test)]
#[path = "identify_tests.rs"]
mod tests;
