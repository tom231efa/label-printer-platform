//! Consumables catalogue: status colour codes, display RGB approximations, and media each model
//! accepts. The web client draws every illustration from this data, so no vendor artwork is stored
//! or served.
use crate::{AppState, model::Printer, models, protocol::brother::media as reference};
use axum::{Router, http::HeaderMap, routing::get};
use serde_json::{Value, json};
use std::sync::OnceLock;

mod brother;
mod brother_ql2;
mod brother_ql_fbpl;
mod brother_tdrj;
mod brother_vc500w;
mod colors;
mod epson;

pub use colors::{NormalizedColor, NormalizedMediaColors, normalized_colors, reported_width_mm};

/// How a surface is drawn. `Other` is a cassette whose colour the device does not report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    Plain,
    Clear,
    Matte,
    MatteClear,
    Metallic,
    Fluorescent,
    Other,
    /// Cleaning, stencil and incompatible cassettes: recognised, never printed as a label.
    Special,
}

impl Finish {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Clear => "clear",
            Self::Matte => "matte",
            Self::MatteClear => "matte_clear",
            Self::Metallic => "metallic",
            Self::Fluorescent => "fluorescent",
            Self::Other => "other",
            Self::Special => "special",
        }
    }
}

/// One entry of the consumable colour table. `code` is what the device status reports.
#[derive(Debug)]
pub struct Colour {
    pub code: u8,
    pub rgb: [u8; 3],
    pub finish: Finish,
    /// The name, where the command reference of the series has none for this code.
    pub name: Option<&'static str>,
}

impl Colour {
    fn hex(&self) -> String {
        let [r, g, b] = self.rgb;
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    fn view(&self, reference_name: Option<&'static str>) -> Value {
        json!({"code":self.code,"name":reference_name.or(self.name),"rgb":self.hex(),
            "finish":self.finish.name()})
    }
}

/// A standard tape and text colour pair for a kind of medium.
#[derive(Debug)]
pub struct Combination {
    /// Stable combination identifier.
    pub id: &'static str,
    pub text: u8,
    pub tape: u8,
    /// How the medium is drawn: tape, fabric, ribbon, flexible, tube, stencil.
    pub kind: &'static str,
    pub family: &'static str,
}

/// A medium supported by one or more models.
#[derive(Debug)]
pub struct Medium {
    /// Optional media catalogue identifier.
    pub id: Option<u16>,
    pub name: &'static str,
    pub kind: &'static str,
    pub width_mm: f32,
    /// Fixed length of a pre-cut medium.
    pub length_mm: Option<f32>,
    pub models: &'static [&'static str],
}

fn colours(table: &[Colour], reference_name: fn(u8) -> Option<&'static str>) -> Vec<Value> {
    table
        .iter()
        .map(|colour| colour.view(reference_name(colour.code)))
        .collect()
}

fn symmetric_cross_min_mm(tape_width_mm: f64, printable_dots: u32, head_dpi: u32) -> f64 {
    let printable_mm = f64::from(printable_dots) * 25.4 / f64::from(head_dpi);
    ((tape_width_mm - printable_mm) / 2.0).max(0.0)
}

fn epson_media_spec(
    model: &models::Model,
    epson: &models::Epson,
    adapter: &str,
    medium: &Medium,
) -> Option<(Option<u8>, Value)> {
    use crate::models::EpsonFamily;
    use crate::protocol::epson as proto;

    let dpi = u32::from(epson.resolution_dpi);
    let max_len = proto::max_length_dots(epson).min(crate::imaging::MAX_EDGE);
    let cont_spec = |media_type: u8, width_code: u8, dots: u32, tape_mm: f64, cross_mm: f64| {
        (
            Some(media_type),
            json!({
                "media_type": media_type,
                "width_code": width_code,
                "head_dpi": dpi,
                "feed_dpi": dpi,
                "printable_height_points": dots,
                "min_length_dots": 1,
                "max_length_dots": max_len,
                "margin_dots": 0,
                "max_margin_dots": 0,
                "device_margin_supported": false,
                "tape_width_mm": tape_mm,
                "cross_min_margin_mm": cross_mm,
            }),
        )
    };
    let fixed_spec = |media_type: u8,
                      width_code: u8,
                      dots: u32,
                      length_dots: u32,
                      tape_mm: f64,
                      cross_mm: f64| {
        (
            Some(media_type),
            json!({
                "media_type": media_type,
                "width_code": width_code,
                "head_dpi": dpi,
                "feed_dpi": dpi,
                "printable_height_points": dots,
                "min_length_dots": length_dots,
                "max_length_dots": length_dots,
                "margin_dots": 0,
                "max_margin_dots": 0,
                "device_margin_supported": false,
                "tape_width_mm": tape_mm,
                "cross_min_margin_mm": cross_mm,
            }),
        )
    };

    match medium.kind {
        "tape" => {
            let &(width_code, dots) = epson.printable_dots.iter().find(|(width, _)| {
                models::width_mm(adapter, *width) == f64::from(medium.width_mm)
            })?;
            let tape_mm = models::width_mm(adapter, width_code);
            let cross_mm = symmetric_cross_min_mm(tape_mm, u32::from(dots), dpi);
            Some((
                Some(0),
                json!({
                    "width_code": width_code,
                    "head_dpi": dpi,
                    "feed_dpi": dpi,
                    "printable_height_points": u32::from(dots),
                    "min_length_dots": 1,
                    "max_length_dots": max_len,
                    "margin_dots": 0,
                    "max_margin_dots": 0,
                    "device_margin_supported": false,
                    "tape_width_mm": tape_mm,
                    "cross_min_margin_mm": cross_mm,
                }),
            ))
        }
        "folder" | "self_laminating" => {
            if medium.kind == "self_laminating"
                && epson.family == EpsonFamily::L4_78b
                && let Some(id @ 71..=74) = medium.id
            {
                let btk = id - 71 + 100;
                let spec = proto::options::big_roll_die_cut_spec(btk)?;
                return Some(fixed_spec(
                    151,
                    50,
                    spec.printable_height,
                    spec.fixed_length_dots,
                    spec.label_width_mm,
                    0.0,
                ));
            }
            let tr = if medium.kind == "folder" { 17 } else { 16 };
            let &(width_code, dots) = epson.printable_dots.iter().find(|(width, _)| {
                models::width_mm(adapter, *width) == f64::from(medium.width_mm)
            })?;
            if !proto::options::supported_widths_for_media(model, epson, tr).contains(&width_code) {
                return None;
            }
            let tape_mm = models::width_mm(adapter, width_code);
            let cross_mm = symmetric_cross_min_mm(tape_mm, u32::from(dots), dpi);
            Some(cont_spec(
                tr,
                width_code,
                u32::from(dots),
                tape_mm,
                cross_mm,
            ))
        }
        "tube" => {
            if epson.family == EpsonFamily::L4_78b
                && let Some(id @ 75..=76) = medium.id
            {
                let btk = id - 71 + 100;
                let spec = proto::options::big_roll_die_cut_spec(btk)?;
                let cross_mm =
                    symmetric_cross_min_mm(spec.label_width_mm, spec.printable_height, dpi);
                return Some(fixed_spec(
                    151,
                    50,
                    spec.printable_height,
                    spec.fixed_length_dots,
                    spec.label_width_mm,
                    cross_mm,
                ));
            }
            if epson.family == EpsonFamily::L2Pro100_12b {
                let width_code = match medium.id {
                    Some(313) => 24,
                    Some(314) => 50,
                    _ => return None,
                };
                let spec = proto::options::codec_l2::media_spec(width_code, 82, false).ok()?;
                let tape_mm = models::width_mm(adapter, width_code);
                return Some(cont_spec(
                    82,
                    width_code,
                    spec.printable_height,
                    tape_mm,
                    spec.cross_margin_mm,
                ));
            }
            let (tr, width_code) = match medium.id {
                Some(5) => (113, 6),
                Some(6) => (114, 6),
                Some(7) => (115, 12),
                Some(8) => (116, 12),
                Some(12) => (117, 18),
                Some(13) => (118, 24),
                _ => return None,
            };
            if !proto::options::supported_widths_for_media(model, epson, tr).contains(&width_code) {
                return None;
            }
            let dots = proto::printable_height(epson, width_code).ok()?;
            let tape_mm = models::width_mm(adapter, width_code);
            let cross_mm = symmetric_cross_min_mm(tape_mm, dots, dpi);
            Some(cont_spec(tr, width_code, dots, tape_mm, cross_mm))
        }
        "die_cut_round" | "die_cut_oval" | "die_cut" => match (epson.family, medium.id) {
            (EpsonFamily::Usb20bZ900, Some(id @ 299..=301)) => {
                let tr = (id - 299 + 96) as u8;
                let spec = proto::options::codec_z900::die_cut_spec(36, tr)?;
                let cross_mm =
                    symmetric_cross_min_mm(spec.label_width_mm, spec.printable_height, dpi);
                Some(fixed_spec(
                    tr,
                    36,
                    spec.printable_height,
                    spec.fixed_length_dots,
                    spec.label_width_mm,
                    cross_mm,
                ))
            }
            (EpsonFamily::L2Pro100_12b, Some(id)) => {
                let (width_code, tr, precut) = match id {
                    311 => (100, 0, true),
                    315 => (100, 84, false),
                    316 => (100, 85, false),
                    317 => (100, 86, false),
                    318 => (100, 87, false),
                    319 => (50, 88, false),
                    _ => return None,
                };
                let spec = proto::options::codec_l2::media_spec(width_code, tr, precut).ok()?;
                let fixed_len = spec.fixed_length_dots?;
                let tape_mm = spec
                    .label_width_mm
                    .unwrap_or_else(|| models::width_mm(adapter, width_code));
                Some(fixed_spec(
                    tr,
                    width_code,
                    spec.printable_height,
                    fixed_len,
                    tape_mm,
                    spec.cross_margin_mm,
                ))
            }
            _ => None,
        },
        _ => None,
    }
}

fn media_spec(
    model: &models::Model,
    adapter: &str,
    medium: &Medium,
) -> Option<(Option<u8>, Value)> {
    if let Some(epson) = model.epson() {
        return epson_media_spec(model, epson, adapter, medium);
    }
    match medium.kind {
        "tape" => {
            if let Some(brother) = model.brother() {
                let series = brother.series;
                let &(width_code, pins, _) = series.tapes.iter().find(|(width, _, _)| {
                    models::width_mm(adapter, *width) == f64::from(medium.width_mm)
                })?;
                let margin = series.standard.margin.0;
                let max_margin = series.standard.margin.1;
                let max_len = (series.standard.length.1 - 2 * u32::from(margin))
                    .min(crate::imaging::MAX_EDGE);
                let tape_mm = models::width_mm(adapter, width_code);
                let cross_mm = symmetric_cross_min_mm(tape_mm, pins, series.head_dpi);
                Some((
                    None,
                    json!({
                        "width_code": width_code,
                        "head_dpi": series.head_dpi,
                        "feed_dpi": series.standard.dpi,
                        "printable_height_points": pins,
                        "min_length_dots": series.standard.length.0,
                        "max_length_dots": max_len,
                        "margin_dots": margin,
                        "max_margin_dots": max_margin,
                        "device_margin_supported": true,
                        "tape_width_mm": tape_mm,
                        "cross_min_margin_mm": cross_mm,
                    }),
                ))
            } else {
                None
            }
        }
        // A heat-shrink tube (2:1 or 3:1) the series of the model has a print area for.
        "tube" => {
            let series = model.brother()?.series;
            for tubes in series.tubes {
                if let Some(&(width_code, _, pins, _)) =
                    tubes.sizes.iter().find(|size| size.1 == medium.width_mm)
                {
                    let max_len = (tubes.length.1 - 2 * u32::from(tubes.margin))
                        .min(crate::imaging::MAX_EDGE);
                    let tape_mm = f64::from(medium.width_mm);
                    let cross_mm = symmetric_cross_min_mm(tape_mm, pins, series.head_dpi);
                    return Some((
                        Some(tubes.media_type),
                        json!({
                            "media_type": tubes.media_type,
                            "width_code": width_code,
                            "head_dpi": series.head_dpi,
                            "feed_dpi": series.standard.dpi,
                            "printable_height_points": pins,
                            "min_length_dots": tubes.length.0,
                            "max_length_dots": max_len,
                            "margin_dots": tubes.margin,
                            "max_margin_dots": series.standard.margin.1,
                            "device_margin_supported": true,
                            "tape_width_mm": tape_mm,
                            "cross_min_margin_mm": cross_mm,
                        }),
                    ));
                }
            }
            None
        }
        // FLe die-cut flag 21 × 45 mm, where the series supports it.
        "flag" => {
            let series = model.brother()?.series;
            let fle = series.fle?;
            if f32::from(fle.width_code) == medium.width_mm
                && medium.length_mm == Some(f32::from(fle.length_mm))
            {
                let tape_mm = f64::from(fle.width_code);
                let cross_mm = symmetric_cross_min_mm(tape_mm, fle.printable_pins, series.head_dpi);
                Some((
                    Some(fle.media_type),
                    json!({
                        "media_type": fle.media_type,
                        "width_code": fle.width_code,
                        "head_dpi": series.head_dpi,
                        "feed_dpi": series.standard.dpi,
                        "printable_height_points": fle.printable_pins,
                        "min_length_dots": fle.raster_lines,
                        "max_length_dots": fle.raster_lines,
                        "margin_dots": fle.margin,
                        "max_margin_dots": fle.margin,
                        "continuous_min_margin_dots": series.standard.margin.0,
                        "continuous_max_margin_dots": series.standard.margin.1,
                        "device_margin_supported": true,
                        "tape_width_mm": tape_mm,
                        "cross_min_margin_mm": cross_mm,
                    }),
                ))
            } else {
                None
            }
        }
        // Self-laminating cable tape (16h, 24 / 36 mm) on Brother models that support it.
        "self_laminating" => {
            let series = model.brother()?.series;
            if !crate::protocol::brother::options::supports_self_laminating_model(model.name) {
                return None;
            }
            let &(width_code, pins, _) = series.tapes.iter().find(|(width, _, _)| {
                matches!(*width, 24 | 36)
                    && models::width_mm(adapter, *width) == f64::from(medium.width_mm)
            })?;
            let margin = series.standard.margin.0;
            let max_margin = series.standard.margin.1;
            let max_len =
                (series.standard.length.1 - 2 * u32::from(margin)).min(crate::imaging::MAX_EDGE);
            let tape_mm = models::width_mm(adapter, width_code);
            let cross_mm = symmetric_cross_min_mm(tape_mm, pins, series.head_dpi);
            Some((
                Some(0x16),
                json!({
                    "media_type": 0x16,
                    "width_code": width_code,
                    "head_dpi": series.head_dpi,
                    "feed_dpi": series.standard.dpi,
                    "printable_height_points": pins,
                    "min_length_dots": series.standard.length.0,
                    "max_length_dots": max_len,
                    "margin_dots": margin,
                    "max_margin_dots": max_margin,
                    "device_margin_supported": true,
                    "tape_width_mm": tape_mm,
                    "cross_min_margin_mm": cross_mm,
                }),
            ))
        }
        // PVC industrial tube (12h, Dia 2.5–6.5 mm) on dedicated 144-pin tube models.
        "pvc_tube" => {
            let series = model.brother()?.series;
            if !crate::protocol::brother::options::supports_pvc_tube_model(model.name) {
                return None;
            }
            let size = crate::protocol::brother::options::pvc_tube_by_diameter(medium.width_mm)?;
            let margin = crate::protocol::brother::options::PVC_TUBE_MIN_MARGIN_DOTS;
            let max_margin = crate::protocol::brother::options::PVC_TUBE_MAX_MARGIN_DOTS;
            let min_len = crate::protocol::brother::options::pvc_min_length_dots(margin);
            let max_len = crate::protocol::brother::options::pvc_max_length_dots(margin)
                .min(crate::imaging::MAX_EDGE);
            let tape_mm = f64::from(size.diameter_mm);
            let cross_mm = symmetric_cross_min_mm(tape_mm, size.printable_pins, series.head_dpi);
            Some((
                Some(0x12),
                json!({
                    "media_type": 0x12,
                    "width_code": size.width_code,
                    "head_dpi": series.head_dpi,
                    "feed_dpi": series.standard.dpi,
                    "printable_height_points": size.printable_pins,
                    "min_length_dots": min_len,
                    "max_length_dots": max_len,
                    "margin_dots": margin,
                    "max_margin_dots": max_margin,
                    "device_margin_supported": true,
                    "tape_width_mm": tape_mm,
                    "cross_min_margin_mm": cross_mm,
                }),
            ))
        }
        _ => None,
    }
}

fn media(adapter: &str, table: &[Medium]) -> Vec<Value> {
    table
        .iter()
        .map(|medium| {
            // Natively printed: a medium whose print area the encoder of the model accepts.
            let mut native = Vec::new();
            let mut specs = serde_json::Map::new();
            let mut media_type: Option<u8> = None;
            for &name in medium.models {
                let Some(model) = models::find(adapter, name) else {
                    continue;
                };
                if let Some((kind_code, spec)) = media_spec(model, adapter, medium) {
                    native.push(name);
                    if media_type.is_none() {
                        media_type = kind_code;
                    }
                    specs.insert(name.to_owned(), spec);
                }
            }
            json!({"id":medium.id,"name":medium.name,"kind":medium.kind,"width_mm":medium.width_mm,
                "length_mm":medium.length_mm,"media_type":media_type,"models":medium.models,
                "native_models":native,"native_specs":specs})
        })
        .collect()
}

fn kinds(table: &[(u8, &str)], name: fn(u8) -> Option<&'static str>) -> Vec<Value> {
    table
        .iter()
        .map(|&(code, kind)| json!({"code":code,"kind":kind,"name":name(code)}))
        .collect()
}

fn brother_catalogue() -> Value {
    let combinations: Vec<Value> = brother::COMBINATIONS
        .iter()
        .map(|c| json!({"id":c.id,"text":c.text,"tape":c.tape,"kind":c.kind,"family":c.family}))
        .collect();
    json!({"manufacturer":"Brother","adapter":"brother_raster","source":brother::SOURCE,
        "tape_colors":colours(brother::TAPE, reference::tape_color_name),
        "text_colors":colours(brother::TEXT, reference::text_color_name),
        "kinds":kinds(brother::KINDS, reference::media_name),"combinations":combinations,
        "media":media("brother_raster", brother::MEDIA)})
}

fn epson_catalogue() -> Value {
    json!({"manufacturer":"Epson","adapter":"epson_labelworks","source":epson::SOURCE,
        "tape_colors":colours(epson::TAPE, |_| None),"text_colors":colours(epson::TEXT, |_| None),
        "kinds":kinds(epson::KINDS, crate::protocol::epson::media_name),"combinations":[],
        "media":media("epson_labelworks", epson::MEDIA)})
}

/// The whole catalogue, one entry per manufacturer.
pub fn catalogue() -> Value {
    json!({
        "manufacturers": [
            brother_catalogue(),
            epson_catalogue(),
            brother_ql_fbpl::ql_catalogue(),
            brother_ql2::ql2_catalogue(),
            brother_ql_fbpl::fbpl_catalogue(),
            brother_tdrj::tdrj_catalogue(),
            brother_vc500w::vc500w_catalogue(),
        ],
        "note": ""
    })
}

fn kind_of(table: &[(u8, &'static str)], code: Option<u8>) -> &'static str {
    code.and_then(|code| table.iter().find(|(known, _)| *known == code))
        .map_or("tape", |(_, kind)| kind)
}

fn brother_look(printer: &Printer) -> Option<Value> {
    let cap = &printer.capabilities;
    let on_paper = |width: u8| models::width_mm("brother_raster", width);
    let configured = printer.config.media_width_mm.map(on_paper);
    if cap["source"] == "brother_web" {
        // The status web page gives the width alone.
        let width = cap["width_mm"].as_f64().filter(|width| *width > 0.0);
        return Some(
            json!({"kind":"tape","kind_name":null,"width_mm":width.or(configured)?,
            "tape":null,"text":null}),
        );
    }
    let byte = |name: &str| {
        cap[name]
            .as_u64()
            .and_then(|value| u8::try_from(value).ok())
    };
    let kind = byte("media_type").filter(|code| *code != 0);
    let width = match (kind, byte("media_width_mm").filter(|code| *code != 0)) {
        (Some(kind), Some(code)) => {
            let length = byte("media_length_mm").unwrap_or(0);
            Some(
                reference::physical_size(kind, code, length)
                    .0
                    .unwrap_or(on_paper(code)),
            )
        }
        (None, Some(code)) => Some(on_paper(code)),
        _ => configured,
    }?;
    let colour = |table: &[Colour], code: Option<u8>, name: fn(u8) -> Option<&'static str>| {
        let entry = table.iter().find(|colour| Some(colour.code) == code)?;
        Some(entry.view(name(entry.code)))
    };
    Some(
        json!({"kind":kind_of(brother::KINDS, kind),"kind_name":kind.and_then(reference::media_name),
        "width_mm":width,
        "tape":colour(brother::TAPE, byte("tape_color"), reference::tape_color_name),
        "text":colour(brother::TEXT, byte("text_color"), reference::text_color_name)}),
    )
}

fn epson_look(printer: &Printer) -> Option<Value> {
    let cap = &printer.capabilities;
    let width = cap["media_width_mm"]
        .as_f64()
        .filter(|width| *width > 0.0)
        .or(printer.config.media_width_mm.map(f64::from))?;
    let kind = cap["media_type"]
        .as_u64()
        .and_then(|code| u8::try_from(code).ok());
    let (tape, text) = if epson::supports_colour_sensing(&printer.config.model) {
        epson::colours(cap)
    } else {
        (None, None)
    };
    let kind_key = if kind == Some(151)
        && cap["is_big_roll"] == true
        && let Some(btk) = cap["raw_fields"]["BTK"]
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
        && let Some(spec) = crate::protocol::epson::options::big_roll_die_cut_spec(btk)
    {
        if spec.white_cross_mm.is_some() {
            "self_laminating"
        } else {
            "tube"
        }
    } else {
        kind_of(epson::KINDS, kind)
    };
    Some(json!({"kind":kind_key,
        "kind_name":kind.and_then(crate::protocol::epson::media_name),
        "width_mm":width,"tape":tape,"text":text}))
}

/// What the loaded consumable of a printer looks like, from its last status: kind, width, and the
/// tape and text colour where the device reports them. Null for a printer without a native status.
pub fn look(printer: &Printer) -> Value {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_look(printer),
        "brother_ql" => brother_ql_fbpl::ql_look(printer),
        "brother_ql2" => brother_ql2::ql2_look(printer),
        "brother_fbpl" => brother_ql_fbpl::fbpl_look(printer),
        "brother_tdrj" => brother_tdrj::tdrj_look(printer),
        "brother_vc500w" => brother_vc500w::vc500w_look(printer),
        "epson_labelworks" => epson_look(printer),
        _ => None,
    }
    .unwrap_or(Value::Null)
}

/// A printer as the web client receives it: its stored record and the look of its consumable.
pub fn with_look(printer: &Printer) -> Value {
    let mut value = serde_json::to_value(printer).unwrap_or(Value::Null);
    if value.is_object() {
        value["supply"] = look(printer);
        value["media_color"] = json!(normalized_colors(printer));
        // The registered width as it is on paper; see `models::width_mm`.
        value["tape_width_mm"] = json!(
            printer
                .config
                .media_width_mm
                .map(|width| models::width_mm(&printer.config.adapter, width))
        );
        value["color_capability"] = json!(crate::imaging::color_capability_for_printer(printer));
        if printer.config.adapter == models::ADAPTER_BROTHER_QL {
            value["roll_media_kind"] = json!(crate::print_profiles::ql_roll_media_kind(printer));
            value["roll_media_confirmable"] =
                json!(crate::print_profiles::ql_is_roll_media_confirmable(printer));
        }
    }
    value
}

/// Extends `with_look` with server-evaluated print-pool readiness and queue counts so the UI
/// enforces the exact same availability rules as `scheduling::evaluate_with_options`.
pub fn with_pool_status(
    printer: &Printer,
    load: Option<&crate::scheduling::QueueLoad>,
    at: i64,
) -> Value {
    let mut value = with_look(printer);
    if value.is_object() {
        let pool = crate::scheduling::printer_pool_status(printer, load, at);
        value["media_signature"] = json!(pool.media_signature);
        value["unsettled_jobs"] = json!(pool.unsettled_jobs);
        value["queue_pages"] = json!(pool.queue_pages);
        value["pool_ready"] = json!(pool.ready);
        value["pool_reason"] = json!(pool.reason);
    }
    value
}

fn cached_catalogue() -> &'static crate::web_assets::CachedJson {
    static CACHE: OnceLock<crate::web_assets::CachedJson> = OnceLock::new();
    CACHE.get_or_init(|| crate::web_assets::CachedJson::from_value(&catalogue()))
}

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/supplies",
        get(|headers: HeaderMap| async move { cached_catalogue().response(&headers) }),
    )
}

#[cfg(test)]
#[path = "supplies_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "supplies_tests_epson.rs"]
mod tests_epson;
