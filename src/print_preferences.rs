//! Last confirmed completed native settings, stored atomically with completion.
use crate::{model::Printer, print_settings::PrintSettings, store::Store};
use anyhow::Result;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PrintPreference {
    pub settings: PrintSettings,
    pub adapter: String,
    pub model: String,
    pub media_width_mm: Option<u8>,
}

impl Store {
    pub fn print_preference(&self, printer: &Printer) -> Result<Option<(PrintPreference, i64)>> {
        let connection = self.lock()?;
        let row: Option<(String, i64)> = connection
            .query_row(
                "SELECT data,updated_at FROM printer_print_preferences WHERE printer_id=?1",
                [&printer.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((data, at)) = row else {
            return Ok(None);
        };
        let mut preference: PrintPreference = serde_json::from_str(&data)?;
        if preference.adapter != printer.config.adapter || preference.model != printer.config.model
        {
            return Ok(None);
        }
        preference.settings.cut_first_group_n = None;
        crate::print_profiles::adapt_for_printer(printer, &mut preference.settings);
        Ok(Some((preference, at)))
    }
}
