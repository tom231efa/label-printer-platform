use crate::{
    model::now,
    protocol::epson::{DeviceSettings, SettingWriteResult, frames::DeviceSetting},
};
use std::{collections::HashMap, sync::Mutex};

const MAX_CACHED_SETTINGS: usize = 256;

#[derive(Debug, Clone, Copy)]
pub struct CachedDeviceSettings {
    pub settings: DeviceSettings,
    pub observed_at: i64,
}

#[derive(Clone)]
struct CachedSettingsEntry {
    target_fingerprint: String,
    settings: DeviceSettings,
    observed_at: i64,
}

/// Process-local cache of last-read Epson device settings keyed by printer ID and target fingerprint.
#[derive(Default)]
pub struct DeviceSettingsCache {
    entries: Mutex<HashMap<String, CachedSettingsEntry>>,
}

impl DeviceSettingsCache {
    fn insert_bounded(
        entries: &mut HashMap<String, CachedSettingsEntry>,
        printer_id: &str,
        entry: CachedSettingsEntry,
    ) {
        if !entries.contains_key(printer_id)
            && entries.len() >= MAX_CACHED_SETTINGS
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, item)| item.observed_at)
                .map(|(key, _)| key.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(printer_id.to_owned(), entry);
    }

    pub fn get(&self, printer_id: &str, target_fingerprint: &str) -> Option<CachedDeviceSettings> {
        let entries = self.entries.lock().ok()?;
        let entry = entries.get(printer_id)?;
        (entry.target_fingerprint == target_fingerprint).then_some(CachedDeviceSettings {
            settings: entry.settings,
            observed_at: entry.observed_at,
        })
    }

    pub fn store(
        &self,
        printer_id: &str,
        target_fingerprint: &str,
        settings: DeviceSettings,
    ) -> i64 {
        let at = now();
        if let Ok(mut entries) = self.entries.lock() {
            Self::insert_bounded(
                &mut entries,
                printer_id,
                CachedSettingsEntry {
                    target_fingerprint: target_fingerprint.to_owned(),
                    settings,
                    observed_at: at,
                },
            );
        }
        at
    }

    pub fn merge_written(
        &self,
        printer_id: &str,
        target_fingerprint: &str,
        results: &[SettingWriteResult],
    ) {
        if results.is_empty() {
            return;
        }
        let at = now();
        if let Ok(mut entries) = self.entries.lock() {
            let mut merged = entries
                .get(printer_id)
                .filter(|entry| entry.target_fingerprint == target_fingerprint)
                .map_or(
                    DeviceSettings {
                        half_cut_depth: None,
                        power_off: None,
                    },
                    |entry| entry.settings,
                );
            for item in results {
                match item.setting {
                    DeviceSetting::HalfCutDepth => merged.half_cut_depth = Some(item.value),
                    DeviceSetting::PowerOffTimer => merged.power_off = Some(item.value),
                }
            }
            Self::insert_bounded(
                &mut entries,
                printer_id,
                CachedSettingsEntry {
                    target_fingerprint: target_fingerprint.to_owned(),
                    settings: merged,
                    observed_at: at,
                },
            );
        }
    }

    /// Transfers cached device settings from an absorbed printer to the kept printer when the
    /// kept printer has no valid cached entry yet, and removes the absorbed printer's entry.
    pub fn merge_printer(&self, from_id: &str, to_id: &str, to_target_fingerprint: &str) {
        if let Ok(mut entries) = self.entries.lock() {
            let Some(removed) = entries.remove(from_id) else {
                return;
            };
            let to_has_valid = entries
                .get(to_id)
                .is_some_and(|e| e.target_fingerprint == to_target_fingerprint);
            if !to_has_valid {
                Self::insert_bounded(
                    &mut entries,
                    to_id,
                    CachedSettingsEntry {
                        target_fingerprint: to_target_fingerprint.to_owned(),
                        settings: removed.settings,
                        observed_at: removed.observed_at,
                    },
                );
            }
        }
    }
}
