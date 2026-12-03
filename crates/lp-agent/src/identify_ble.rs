//! Table-driven whitelist pre-filtering and model identification for Bluetooth Low Energy (BLE
//! GATT) printers.
//!
//! - All vendor service UUIDs, characteristic UUIDs, and name filters come from the active
//!   [`AgentCatalog`] (`CatalogModel.ble`); no model names are hardcoded here.
//! - Epson DSPS models are matched by catalog `name_filters` (`<MODEL>` / `<MODEL>@`) and DSPS
//!   service UUID (when reported by OS enumeration or scan advertisements).
//! - Brother BLE GATT models are pre-filtered by Brother BLE service UUID and/or local name
//!   matching the official mobile local-name pattern (`<MODEL>[_][0-9]{4}`), and still require
//!   authoritative 32-byte `ESC i S` `(series_code, model_code)` confirmation.

use crate::ble::{BleDeviceSummary, normalize_uuid, uuid_eq};
use lp_agent_proto::{
    AgentCatalog, CatalogBleProtocol, CatalogBleRule, CatalogModel, IdentificationConfidence,
    ReportedDevice, TransportKind,
};

/// Whitelisted (or Brother pre-filter candidate) BLE GATT printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifiedBleDevice {
    pub summary: BleDeviceSummary,
    pub manufacturer: String,
    pub adapter: String,
    pub catalog_model: Option<CatalogModel>,
    pub confidence: IdentificationConfidence,
    pub online: bool,
}

impl IdentifiedBleDevice {
    pub fn to_reported_device(&self) -> ReportedDevice {
        ReportedDevice {
            device_key: self.summary.device_key.clone(),
            transport: TransportKind::Ble,
            online: self.online,
            vid: None,
            pid: None,
            ieee1284_mfg: None,
            ieee1284_mdl: None,
            serial: None,
            port_path: self.summary.address.clone(),
            location_warning: None,
            manufacturer: Some(self.manufacturer.clone()),
            model: self.catalog_model.as_ref().map(|m| m.model.clone()),
            adapter: Some(self.adapter.clone()),
            adapter_id: None,
            protocol_family: self
                .catalog_model
                .as_ref()
                .and_then(|m| m.protocol_family.clone()),
            editor_lite: false,
            identification_confidence: self.confidence,
            wifi_direct: None,
        }
    }

    /// Returns the catalog BLE GATT rule when the model has already been resolved.
    pub fn ble_rule(&self) -> Option<&CatalogBleRule> {
        self.catalog_model.as_ref()?.ble.as_ref()
    }
}

/// Pre-filter outcome for one BLE peripheral before any GATT I/O occurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlePreFilterMatch {
    /// Confirmed Epson DSPS BLE model matched by catalog `name_filters` + DSPS service rule.
    EpsonConfirmed(IdentifiedBleDevice),
    /// Brother BLE candidate matched by Brother BLE service UUID and/or local-name rule;
    /// requires authoritative `ESC i S` 32-byte status confirmation.
    BrotherCandidate(IdentifiedBleDevice),
}

/// Diagnostic reason why a BLE peripheral was excluded during pre-filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlePrefilterReject {
    UnmatchedServiceUuid,
    MissingName,
    NameNotWhitelisted(String),
}

impl std::fmt::Display for BlePrefilterReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnmatchedServiceUuid => write!(f, "未提供受支持的打印 BLE 服务 UUID"),
            Self::MissingName => write!(f, "缺少设备名称"),
            Self::NameNotWhitelisted(name) => write!(f, "设备名 {name} 未匹配 BLE 白名单"),
        }
    }
}

/// Collects deduplicated lowercase BLE GATT service UUIDs across all catalog models with BLE rules.
pub fn catalog_ble_service_uuids(catalog: &AgentCatalog) -> Vec<String> {
    let mut out = Vec::new();
    for entry in &catalog.models {
        if let Some(ble) = &entry.ble {
            let norm = normalize_uuid(&ble.service_uuid);
            if !norm.is_empty() && !out.contains(&norm) {
                out.push(norm);
            }
        }
    }
    out
}

/// Returns the shared Brother BLE GATT service/characteristic descriptor from the active catalog.
pub fn brother_ble_default_rule(catalog: &AgentCatalog) -> Option<&CatalogBleRule> {
    catalog.models.iter().find_map(|entry| {
        entry
            .ble
            .as_ref()
            .filter(|b| b.protocol == CatalogBleProtocol::BrotherGatt)
    })
}

/// Strips the trailing 4-digit suffix (with optional underscore) used by official Brother BLE
/// advertisements, e.g. `PT-P320BT1234` -> `PT-P320BT`, `PT-N25BT_5678` -> `PT-N25BT`.
pub fn strip_brother_ble_name_suffix(name: &str) -> &str {
    let trimmed = name.trim();
    if trimmed.len() >= 5 {
        let split = trimmed.len() - 4;
        if trimmed.is_char_boundary(split) && trimmed[split..].bytes().all(|b| b.is_ascii_digit()) {
            let head = &trimmed[..split];
            let without_sep = head.strip_suffix('_').unwrap_or(head);
            if !without_sep.is_empty() {
                return without_sep;
            }
        }
    }
    trimmed
}

/// Evaluates one BLE peripheral against the active whitelist catalog without opening a GATT link.
pub fn diagnose_ble_device(
    catalog: &AgentCatalog,
    summary: &BleDeviceSummary,
) -> Result<BlePreFilterMatch, BlePrefilterReject> {
    let trimmed_name = summary
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // 1. Epson DSPS BLE match against catalog `ble.protocol == EpsonDsps` rules.
    if let Some(name) = trimmed_name
        && let Some(model) = match_epson_ble_model(catalog, summary, name)
    {
        return Ok(BlePreFilterMatch::EpsonConfirmed(IdentifiedBleDevice {
            summary: summary.clone(),
            manufacturer: model.manufacturer.clone(),
            adapter: model.adapter.clone(),
            catalog_model: Some(model.clone()),
            confidence: IdentificationConfidence::Confirmed,
            online: summary.connected,
        }));
    }

    // 2. Brother BLE GATT match against catalog `ble.protocol == BrotherGatt` rules.
    let brother_models: Vec<&CatalogModel> = catalog
        .models
        .iter()
        .filter(|entry| {
            entry
                .ble
                .as_ref()
                .is_some_and(|b| b.protocol == CatalogBleProtocol::BrotherGatt)
        })
        .collect();

    if !brother_models.is_empty() {
        let has_brother_svc = brother_models.iter().any(|m| {
            let svc = &m.ble.as_ref().expect("checked").service_uuid;
            summary.service_uuids.iter().any(|u| uuid_eq(u, svc))
        });

        let name_matches_brother = trimmed_name.is_some_and(|name| {
            let stripped = strip_brother_ble_name_suffix(name);
            brother_models.iter().any(|m| {
                let rule = m.ble.as_ref().expect("checked");
                stripped.eq_ignore_ascii_case(&m.model)
                    || rule.name_filters.iter().any(|f| {
                        matches_ble_name_filter(name, f) || stripped.eq_ignore_ascii_case(f)
                    })
            })
        });

        // Accept when:
        // - The peripheral explicitly advertises the proprietary Brother BLE service UUID, OR
        // - It is OS-paired without cached service UUIDs (common on Windows before GATT connect)
        //   AND its local name strictly matches a whitelisted Brother BLE catalog model.
        let accept_brother = has_brother_svc
            || (summary.paired && summary.service_uuids.is_empty() && name_matches_brother);
        if accept_brother {
            let adapter = brother_models[0].adapter.clone();
            return Ok(BlePreFilterMatch::BrotherCandidate(IdentifiedBleDevice {
                summary: summary.clone(),
                manufacturer: "Brother".into(),
                adapter,
                catalog_model: None,
                confidence: IdentificationConfidence::Candidate,
                online: summary.connected,
            }));
        }
    }

    if !summary.service_uuids.is_empty() && trimmed_name.is_none() {
        return Err(BlePrefilterReject::UnmatchedServiceUuid);
    }
    match trimmed_name {
        None => Err(BlePrefilterReject::MissingName),
        Some(_) if !summary.service_uuids.is_empty() => {
            Err(BlePrefilterReject::UnmatchedServiceUuid)
        }
        Some(name) => Err(BlePrefilterReject::NameNotWhitelisted(name.to_owned())),
    }
}

/// Evaluates one BLE peripheral against the active whitelist catalog, returning `None` if excluded.
pub fn prefilter_ble_device(
    catalog: &AgentCatalog,
    summary: &BleDeviceSummary,
) -> Option<BlePreFilterMatch> {
    diagnose_ble_device(catalog, summary).ok()
}

fn match_epson_ble_model<'a>(
    catalog: &'a AgentCatalog,
    summary: &BleDeviceSummary,
    name: &str,
) -> Option<&'a CatalogModel> {
    catalog.models.iter().find(|entry| {
        let Some(ble) = &entry.ble else {
            return false;
        };
        if ble.protocol != CatalogBleProtocol::EpsonDsps {
            return false;
        }
        let name_ok = ble
            .name_filters
            .iter()
            .any(|filter| matches_ble_name_filter(name, filter));
        if !name_ok {
            return false;
        }
        if summary.service_uuids.is_empty() {
            // Windows paired BLE enumeration often omits service UUIDs before GATT connect.
            summary.paired
        } else {
            summary
                .service_uuids
                .iter()
                .any(|u| uuid_eq(u, &ble.service_uuid))
        }
    })
}

fn matches_ble_name_filter(device_name: &str, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return false;
    }
    let Some(head) = device_name.get(..filter.len()) else {
        return false;
    };
    if !head.eq_ignore_ascii_case(filter) {
        return false;
    }
    if filter.ends_with('@') {
        return true;
    }
    match device_name.as_bytes().get(filter.len()) {
        None => true,
        Some(b'@' | b' ' | b'_' | b'-') => true,
        Some(b) if b.is_ascii_digit() => {
            // Official Brother BLE local names may append 4 digits directly (`PT-P320BT1234`).
            let rest = &device_name[filter.len()..];
            rest.len() == 4 && rest.bytes().all(|c| c.is_ascii_digit())
        }
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ble::mock::MockBleDevice, catalog::load_embedded_catalog};

    #[test]
    fn strips_brother_ble_four_digit_suffix_cleanly() {
        assert_eq!(strip_brother_ble_name_suffix("PT-P320BT1234"), "PT-P320BT");
        assert_eq!(strip_brother_ble_name_suffix("PT-N25BT_5678"), "PT-N25BT");
        assert_eq!(strip_brother_ble_name_suffix("PT-P320BT"), "PT-P320BT");
        assert_eq!(strip_brother_ble_name_suffix("PT-N25BT_12"), "PT-N25BT_12");
    }

    #[test]
    fn filters_brother_and_epson_ble_printers_and_rejects_unrelated_peripherals() {
        let catalog = load_embedded_catalog();

        let uuids = catalog_ble_service_uuids(&catalog);
        assert!(uuids.contains(&"a76eb9e0-f3ac-4990-84cf-3a94d2426b2b".to_owned()));
        assert!(uuids.contains(&"0783b03e-8535-b5a0-7140-a304d2495cb7".to_owned()));

        // Brother BLE candidates match by proprietary service UUID (and paired name when UUIDs empty).
        let p320 = MockBleDevice::brother_pt_p320bt(1);
        assert!(matches!(
            prefilter_ble_device(&catalog, &p320.summary),
            Some(BlePreFilterMatch::BrotherCandidate(dev))
                if dev.adapter == "brother_raster"
                    && dev.catalog_model.is_none()
                    && dev.confidence == IdentificationConfidence::Candidate
        ));

        let mut p320_win_paired = MockBleDevice::brother_pt_p320bt(2);
        p320_win_paired.summary.service_uuids.clear();
        assert!(matches!(
            prefilter_ble_device(&catalog, &p320_win_paired.summary),
            Some(BlePreFilterMatch::BrotherCandidate(_))
        ));

        let mut n25_win_paired = MockBleDevice::brother_pt_n25bt(3);
        n25_win_paired.summary.service_uuids.clear();
        assert!(matches!(
            prefilter_ble_device(&catalog, &n25_win_paired.summary),
            Some(BlePreFilterMatch::BrotherCandidate(_))
        ));

        // Epson DSPS models confirm immediately from catalog rules.
        for (dev, expected) in [
            (MockBleDevice::epson_lw_c630(4), "LW-C630"),
            (MockBleDevice::epson_lw_z730(5), "LW-Z730"),
            (MockBleDevice::epson_lw_c650(6), "LW-C650"),
        ] {
            match prefilter_ble_device(&catalog, &dev.summary).unwrap() {
                BlePreFilterMatch::EpsonConfirmed(id) => {
                    assert_eq!(id.catalog_model.as_ref().unwrap().model, expected);
                    assert_eq!(id.confidence, IdentificationConfidence::Confirmed);
                    assert!(!id.online);
                }
                _ => panic!("expected EpsonConfirmed for {expected}"),
            }
        }

        // Windows paired Epson BLE with empty service_uuids still matches strictly by paired name.
        let mut c650_win = MockBleDevice::epson_lw_c650(7);
        c650_win.summary.service_uuids.clear();
        assert!(matches!(
            prefilter_ble_device(&catalog, &c650_win.summary),
            Some(BlePreFilterMatch::EpsonConfirmed(dev))
                if dev.catalog_model.as_ref().unwrap().model == "LW-C650"
        ));

        // Unrelated peripherals, fake Epson names, or mismatched service UUIDs are rejected.
        let beacon = MockBleDevice::non_printer(8, "SmartWatch", true);
        assert!(prefilter_ble_device(&catalog, &beacon.summary).is_none());

        let fake_epson = MockBleDevice::non_printer(9, "LW-C630@FAKE", true);
        assert!(prefilter_ble_device(&catalog, &fake_epson.summary).is_none());

        let fake_brother_dual = MockBleDevice::non_printer(10, "PT-P710BT1234", true);
        assert!(prefilter_ble_device(&catalog, &fake_brother_dual.summary).is_none());

        let mut unpaired_no_uuid = MockBleDevice::epson_lw_c630(11);
        unpaired_no_uuid.summary.paired = false;
        unpaired_no_uuid.summary.service_uuids.clear();
        assert!(prefilter_ble_device(&catalog, &unpaired_no_uuid.summary).is_none());
    }
}
