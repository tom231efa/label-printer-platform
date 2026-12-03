//! Deduplicated logging tracker for USB and Bluetooth Classic device enumeration changes.
//!
//! Logs initial discovery, additions, state/model updates, removals, and exact rejection reasons
//! for unrecognized devices without flooding logs during periodic Bluetooth polls.

use crate::{
    agent_info, agent_warn,
    ble::BleDeviceSummary,
    bt::BtClassicDeviceSummary,
    identify::{IdentifiedDevice, UsbDeviceSummary, UsbIdentifyReject},
    identify_ble::IdentifiedBleDevice,
    identify_bt::IdentifiedBtDevice,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct DiscoveryLogTracker {
    usb_initialized: bool,
    usb_recognized: BTreeMap<String, String>,
    usb_rejected: BTreeMap<String, String>,
    usb_last_error: Option<String>,
    bt_initialized: bool,
    bt_recognized: BTreeMap<String, String>,
    bt_rejected: BTreeMap<String, String>,
    bt_last_error: Option<String>,
    ble_initialized: bool,
    ble_recognized: BTreeMap<String, String>,
    ble_rejected: BTreeMap<String, String>,
    ble_last_error: Option<String>,
}

impl DiscoveryLogTracker {
    pub(crate) fn record_usb_error(&mut self, err: &str) {
        if self.usb_last_error.as_deref() != Some(err) {
            agent_warn!("usb", "USB 设备枚举失败 reason={err}");
            self.usb_last_error = Some(err.to_owned());
        }
    }

    pub(crate) fn record_usb_scan(
        &mut self,
        recognized: &[IdentifiedDevice],
        rejected: &[(&UsbDeviceSummary, UsbIdentifyReject)],
    ) {
        if self.usb_last_error.take().is_some() {
            agent_info!("usb", "USB 设备枚举已恢复");
        }

        let mut next_rec = BTreeMap::new();
        for dev in recognized {
            let desc = format_usb_recognized(dev);
            next_rec.insert(dev.summary.device_key.clone(), desc);
        }
        let mut next_rej = BTreeMap::new();
        for (summary, reason) in rejected {
            let desc = format_usb_rejected(summary, reason);
            next_rej.insert(summary.device_key.clone(), desc);
        }

        let first = !self.usb_initialized;
        self.usb_initialized = true;
        let changed = first || next_rec != self.usb_recognized || next_rej != self.usb_rejected;

        for (key, desc) in &next_rec {
            match self.usb_recognized.get(key) {
                None => agent_info!("usb", "发现 USB 打印机 {desc}"),
                Some(prev) if prev != desc => agent_info!("usb", "USB 打印机状态更新 {desc}"),
                Some(_) => {}
            }
        }
        for key in self.usb_recognized.keys() {
            if !next_rec.contains_key(key) {
                agent_info!("usb", "USB 打印机已移除 key={key}");
            }
        }
        for (key, desc) in &next_rej {
            match self.usb_rejected.get(key) {
                None => agent_info!("usb", "忽略未识别 USB 设备 {desc}"),
                Some(prev) if prev != desc => {
                    agent_info!("usb", "未识别 USB 设备原因变化 {desc}");
                }
                Some(_) => {}
            }
        }
        for key in self.usb_rejected.keys() {
            if !next_rej.contains_key(key) {
                agent_info!("usb", "未识别 USB 设备已移除 key={key}");
            }
        }
        if first || changed {
            agent_info!(
                "usb",
                "USB 枚举完成 recognized={} ignored={}",
                next_rec.len(),
                next_rej.len()
            );
        }

        self.usb_recognized = next_rec;
        self.usb_rejected = next_rej;
    }

    pub(crate) fn record_bt_error(&mut self, err: &str) {
        if self.bt_last_error.as_deref() != Some(err) {
            agent_warn!("bt", "蓝牙设备枚举失败 reason={err}");
            self.bt_last_error = Some(err.to_owned());
        }
    }

    pub(crate) fn record_bt_scan(
        &mut self,
        recognized: &[IdentifiedBtDevice],
        rejected: &[(&BtClassicDeviceSummary, String)],
    ) {
        if self.bt_last_error.take().is_some() {
            agent_info!("bt", "蓝牙设备枚举已恢复");
        }

        let mut next_rec = BTreeMap::new();
        for dev in recognized {
            let desc = format_bt_recognized(dev);
            next_rec.insert(dev.summary.device_key.clone(), desc);
        }
        let mut next_rej = BTreeMap::new();
        for (summary, reason) in rejected {
            let desc = format_bt_rejected(summary, reason);
            next_rej.insert(summary.device_key.clone(), desc);
        }

        let first = !self.bt_initialized;
        self.bt_initialized = true;
        let changed = first || next_rec != self.bt_recognized || next_rej != self.bt_rejected;

        for (key, desc) in &next_rec {
            match self.bt_recognized.get(key) {
                None => agent_info!("bt", "发现蓝牙打印机 {desc}"),
                Some(prev) if prev != desc => agent_info!("bt", "蓝牙打印机状态更新 {desc}"),
                Some(_) => {}
            }
        }
        for key in self.bt_recognized.keys() {
            if !next_rec.contains_key(key) {
                agent_info!("bt", "蓝牙打印机已移除 key={key}");
            }
        }
        for (key, desc) in &next_rej {
            match self.bt_rejected.get(key) {
                None => agent_info!("bt", "忽略未识别蓝牙设备 {desc}"),
                Some(prev) if prev != desc => {
                    agent_info!("bt", "未识别蓝牙设备原因变化 {desc}");
                }
                Some(_) => {}
            }
        }
        for key in self.bt_rejected.keys() {
            if !next_rej.contains_key(key) {
                agent_info!("bt", "未识别蓝牙设备已移除 key={key}");
            }
        }
        if first || changed {
            agent_info!(
                "bt",
                "蓝牙枚举完成 recognized={} ignored={}",
                next_rec.len(),
                next_rej.len()
            );
        }

        self.bt_recognized = next_rec;
        self.bt_rejected = next_rej;
    }

    pub(crate) fn record_ble_error(&mut self, err: &str) {
        if self.ble_last_error.as_deref() != Some(err) {
            agent_warn!("ble", "BLE 设备枚举失败 reason={err}");
            self.ble_last_error = Some(err.to_owned());
        }
    }

    pub(crate) fn record_ble_scan(
        &mut self,
        recognized: &[IdentifiedBleDevice],
        rejected: &[(&BleDeviceSummary, String)],
    ) {
        if self.ble_last_error.take().is_some() {
            agent_info!("ble", "BLE 设备枚举已恢复");
        }

        let mut next_rec = BTreeMap::new();
        for dev in recognized {
            let desc = format_ble_recognized(dev);
            next_rec.insert(dev.summary.device_key.clone(), desc);
        }
        let mut next_rej = BTreeMap::new();
        for (summary, reason) in rejected {
            let desc = format_ble_rejected(summary, reason);
            next_rej.insert(summary.device_key.clone(), desc);
        }

        let first = !self.ble_initialized;
        self.ble_initialized = true;
        let changed = first || next_rec != self.ble_recognized || next_rej != self.ble_rejected;

        for (key, desc) in &next_rec {
            match self.ble_recognized.get(key) {
                None => agent_info!("ble", "发现 BLE 打印机 {desc}"),
                Some(prev) if prev != desc => agent_info!("ble", "BLE 打印机状态更新 {desc}"),
                Some(_) => {}
            }
        }
        for key in self.ble_recognized.keys() {
            if !next_rec.contains_key(key) {
                agent_info!("ble", "BLE 打印机已移除 key={key}");
            }
        }
        for (key, desc) in &next_rej {
            match self.ble_rejected.get(key) {
                None => agent_info!("ble", "忽略未识别 BLE 设备 {desc}"),
                Some(prev) if prev != desc => {
                    agent_info!("ble", "未识别 BLE 设备原因变化 {desc}");
                }
                Some(_) => {}
            }
        }
        for key in self.ble_rejected.keys() {
            if !next_rej.contains_key(key) {
                agent_info!("ble", "未识别 BLE 设备已移除 key={key}");
            }
        }
        if first || changed {
            agent_info!(
                "ble",
                "BLE 枚举完成 recognized={} ignored={}",
                next_rec.len(),
                next_rej.len()
            );
        }

        self.ble_recognized = next_rec;
        self.ble_rejected = next_rej;
    }
}

pub(crate) fn format_usb_recognized(dev: &IdentifiedDevice) -> String {
    let model = dev
        .catalog_model
        .as_ref()
        .map(|m| m.model.as_str())
        .unwrap_or("待探测");
    let mdl = dev
        .ieee1284
        .as_ref()
        .and_then(|id| id.mdl.as_deref())
        .unwrap_or("-");
    format!(
        "key={} vid={:04x} pid={:04x} manufacturer={} model={} adapter={} confidence={:?} editor_lite={} mdl={}",
        dev.summary.device_key,
        dev.summary.vid,
        dev.summary.pid,
        dev.manufacturer,
        model,
        dev.adapter,
        dev.confidence,
        dev.editor_lite,
        mdl
    )
}

pub(crate) fn format_usb_rejected(
    summary: &UsbDeviceSummary,
    reason: &UsbIdentifyReject,
) -> String {
    let product = summary.product_string.as_deref().unwrap_or("-");
    let id1284 = summary.ieee1284_id.as_deref().unwrap_or("-");
    format!(
        "key={} vid={:04x} pid={:04x} class=0x{:02x} product={} ieee1284={} reason={reason}",
        summary.device_key, summary.vid, summary.pid, summary.interface_class, product, id1284
    )
}

fn format_bt_recognized(dev: &IdentifiedBtDevice) -> String {
    let name = dev.summary.name.as_deref().unwrap_or("-");
    let model = dev
        .catalog_model
        .as_ref()
        .map(|m| m.model.as_str())
        .unwrap_or("待探测");
    format!(
        "key={} name={} manufacturer={} model={} adapter={} confidence={:?} online={}",
        dev.summary.device_key,
        name,
        dev.manufacturer,
        model,
        dev.adapter,
        dev.confidence,
        dev.online
    )
}

fn format_bt_rejected(summary: &BtClassicDeviceSummary, reason: &str) -> String {
    let name = summary.name.as_deref().unwrap_or("-");
    format!(
        "key={} name={} paired={} has_spp={} reason={reason}",
        summary.device_key, name, summary.paired, summary.has_spp
    )
}

fn format_ble_recognized(dev: &IdentifiedBleDevice) -> String {
    let name = dev.summary.name.as_deref().unwrap_or("-");
    let model = dev
        .catalog_model
        .as_ref()
        .map(|m| m.model.as_str())
        .unwrap_or("待探测");
    format!(
        "key={} name={} paired={} manufacturer={} model={} adapter={} confidence={:?} online={}",
        dev.summary.device_key,
        name,
        dev.summary.paired,
        dev.manufacturer,
        model,
        dev.adapter,
        dev.confidence,
        dev.online
    )
}

fn format_ble_rejected(summary: &BleDeviceSummary, reason: &str) -> String {
    let name = summary.name.as_deref().unwrap_or("-");
    format!(
        "key={} name={} paired={} uuids={} reason={reason}",
        summary.device_key,
        name,
        summary.paired,
        summary.service_uuids.len()
    )
}
