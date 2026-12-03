//! Restricted parser for the /general/status.html page observed on the PT-P950NW. The page of another
//! model in the table is only accepted when it names that model and has exactly the same fields.
//! No navigation, credential handling, script execution, or printer mutation.
use anyhow::{Context, Result, ensure};
use quick_xml::{Reader, events::Event};
use serde_json::{Value, json};

fn visible_text(html: &str) -> Result<(Option<String>, Vec<String>)> {
    let mut source = html.to_owned();
    for tag in ["script", "style"] {
        loop {
            let lower = source.to_ascii_lowercase();
            let Some(start) = lower.find(&format!("<{tag}")) else {
                break;
            };
            let end = lower[start..]
                .find(&format!("</{tag}>"))
                .map(|end| start + end + tag.len() + 3)
                .context("设备状态解析失败")?;
            source.replace_range(start..end, "");
        }
    }
    let mut reader = Reader::from_str(&source);
    reader.config_mut().check_end_names = false;
    reader.config_mut().allow_unmatched_ends = true;
    let mut text = String::new();
    let mut tokens = Vec::new();
    let mut title = None;
    let mut in_title = false;
    loop {
        let event = reader.read_event()?;
        let starts_title =
            matches!(&event,Event::Start(e) if e.name().as_ref().eq_ignore_ascii_case("title"));
        let ends_title =
            matches!(&event,Event::End(e) if e.name().as_ref().eq_ignore_ascii_case("title"));
        match event {
            Event::Text(value) => text.push_str(&value.xml10_content()),
            Event::GeneralRef(value) => {
                if let Some(character) = value.resolve_char_ref()? {
                    text.push(character);
                } else {
                    text.push_str(match value.as_ref() {
                        "nbsp" => " ",
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "[unknown entity]",
                    });
                }
            }
            Event::Start(_) | Event::End(_) | Event::Empty(_) | Event::Eof => {
                let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !normalized.is_empty() {
                    if in_title {
                        ensure!(title.is_none(), "设备状态解析失败");
                        title = Some(normalized.clone());
                    }
                    tokens.push(normalized);
                }
                text.clear();
                if reader.buffer_position() as usize >= source.len() {
                    break;
                }
            }
            _ => {}
        }
        if starts_title {
            in_title = true;
        } else if ends_title {
            in_title = false;
        }
    }
    Ok((title, tokens))
}

/// `model` is the configured model; a page that names anything else is not evidence about it.
pub fn web_status(html: &str, model: &str) -> Result<Value> {
    ensure!(html.len() <= 256 * 1024, "设备状态响应过大");
    ensure!(
        crate::models::find("brother_raster", model).is_some(),
        "不支持该机型"
    );
    let (title, tokens) = visible_text(html)?;
    ensure!(
        title.as_deref() == Some(&format!("Brother {model}")),
        "设备型号与所选机型不符"
    );
    let field = |key: &str| -> Result<String> {
        let positions: Vec<usize> = tokens
            .iter()
            .enumerate()
            .filter(|(_, s)| s.trim_end_matches(':') == key)
            .map(|(i, _)| i)
            .collect();
        ensure!(positions.len() == 1, "设备状态解析失败");
        let value = tokens.get(positions[0] + 1).context("设备状态解析失败")?;
        ensure!(!value.is_empty() && value.len() <= 128, "设备状态解析失败");
        Ok(value.clone())
    };
    let status = field("Device Status")?;
    let mode = field("Emulation")?;
    let media_status = field("Media Status")?;
    let media_label = field("Media Type")?;
    let width = media_label
        .split_once("mm")
        .and_then(|(value, _)| value.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 255.0);
    Ok(
        json!({"source":"brother_web","recognized":true,"model_name":model,
        "device_status":status,"command_mode":mode,"web_media_status":media_status,"web_media_label":media_label,
        "width_mm":width,"length_mm":null,"media_type":null,"media_name":null,
        "tape_color_code":null,"tape_color_name":null,"text_color_code":null,"text_color_name":null,
        "native_encoding_supported":false,"native_print_allowed":false,"hardware_calibrated":false,
        "raw":{"device_status":status,"emulation":mode,"media_status":media_status,"media_type_label":media_label},
        "warnings":[]}),
    )
}
