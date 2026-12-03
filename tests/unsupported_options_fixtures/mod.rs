//! Shared test environment, capability fixtures for all 7 native families, and option sample maps.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    model::{Printer, PrinterInput},
    models,
    protocol::{
        brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w, epson,
    },
};
use serde_json::{Value, json};
use std::{io::Cursor, path::PathBuf};
use tower::ServiceExt;

pub struct TestEnv {
    pub state: AppState,
    pub router: Router,
    pub db_path: PathBuf,
}

impl TestEnv {
    pub fn new() -> Self {
        let db_path =
            std::env::temp_dir().join(format!("lp-unsupported-opts-{}.db", uuid::Uuid::new_v4()));
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: db_path.clone(),
            token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
            allow_loopback: true,
            allow_http_login: false,
            workers: 2,
            public_origin: None,
            allowed_ports: vec![PortRange::range(1024, 65535)],
            job_payload_retention_days: 30,
            audit_retention_days: 180,
        })
        .unwrap();
        let router = api::router(state.clone());
        Self {
            state,
            router,
            db_path,
        }
    }

    pub async fn call(
        &self,
        method: Method,
        uri: &str,
        payload: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri).header(
            "authorization",
            format!("Bearer {}", self.state.config.token),
        );
        let body = match payload {
            Some(v) => {
                req = req.header("content-type", "application/json");
                Body::from(serde_json::to_vec(&v).unwrap())
            }
            None => Body::empty(),
        };
        let resp = self
            .router
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
        let val = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}))
        };
        (status, val)
    }

    pub async fn add_ready(&self, body: Value, cap: Value) -> Printer {
        let cfg: PrinterInput = serde_json::from_value(body).unwrap();
        self.state
            .config
            .printer(&cfg)
            .unwrap_or_else(|e| panic!("invalid fixture config {}: {e}", cfg.model));
        let p = self.state.store.add_printer(cfg).unwrap();
        self.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(cap),
                None,
            )
            .unwrap();
        self.state.store.printer(&p.id).unwrap().unwrap()
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut p = self.db_path.as_os_str().to_os_string();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }
}

pub fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for y in (height / 4)..(height * 3 / 4).max(1) {
        for x in (width / 4)..(width * 3 / 4).max(1) {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

pub fn png_b64_for_profile(caps: &Value) -> String {
    let mode = &caps["modes"][0];
    let h = mode["printable_height_points"].as_u64().unwrap() as u32;
    let min_l = mode["min_length_dots"].as_u64().unwrap_or(120) as u32;
    let max_l = mode["max_length_dots"].as_u64().unwrap_or(400) as u32;
    let upright = mode["upright_bitmap"] == true;
    let len = 300.clamp(min_l.max(1), max_l.max(1));
    let (w, ht) = if upright { (h, len) } else { (len, h) };
    STANDARD.encode(png_bytes(w, ht))
}

pub fn brother_pt_cap(model_code: u8, width: u8, media_type: u8) -> Value {
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = b'B';
    f[3] = b'0';
    f[4] = model_code;
    f[5] = b'0';
    f[10] = width;
    f[11] = media_type;
    f[24] = 0x01;
    f[25] = 0x08;
    let st = brother::parse_status(&f).unwrap();
    serde_json::to_value(&st).unwrap()
}

pub fn epson_cap(model: &str, width_code: u8, tr: u8) -> Value {
    let mut raw = [0u8; 78];
    raw[0] = if model == "LW-Z5000" { 78 } else { 20 };
    raw[3] = width_code;
    raw[4] = tr;
    let slice = &raw[..usize::from(raw[0])];
    let st = epson::parse_status_20_78(model, slice).unwrap();
    serde_json::to_value(&st).unwrap()
}

pub fn ql_cap(model_name: &str, matched_code: &str) -> Value {
    let ql = models::find(models::ADAPTER_BROTHER_QL, model_name)
        .unwrap()
        .brother_ql()
        .unwrap();
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = ql.series_code;
    f[4] = ql.model_code;
    f[5] = 0x30;
    f[6] = ql.protocol.status_byte6_reserved;
    f[10] = 62;
    f[11] = 0x0A;
    f[14] = ql.protocol.status_byte14_sensor.unwrap_or(0);
    let st = brother_ql::parse_status(&f).unwrap();
    let media = brother_ql::find_media(ql, matched_code).unwrap();
    let mut cap = serde_json::to_value(&st).unwrap();
    cap["source"] = json!("brother_ql_status");
    cap["loaded_media"] = json!({
        "kind": "continuous",
        "matched_code": media.code,
        "shape": media.shape,
        "two_color_detected": false,
    });
    cap["roll_media_kind"] = json!("dk_2205_mono");
    cap
}

pub fn ql2_cap(model_name: &str, matched_code: &str) -> Value {
    let ql2 = models::find(models::ADAPTER_BROTHER_QL2, model_name)
        .unwrap()
        .brother_ql2()
        .unwrap();
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = ql2.series_code;
    f[4] = ql2.model_code;
    f[5] = 0x30;
    f[10] = 62;
    f[11] = 0x0A;
    f[15] = 0x01;
    f[16] = 0x37;
    f[25] = 0x01;
    let st = brother_ql2::parse_status(&f).unwrap();
    let media = brother_ql2::find_media(ql2, matched_code).unwrap();
    let mut cap = serde_json::to_value(&st).unwrap();
    cap["source"] = json!("brother_ql2_status");
    cap["supports_mode9"] = json!(true);
    cap["loaded_media"] = json!({
        "kind": "continuous",
        "matched_code": media.code,
        "two_color_detected": false,
    });
    cap
}

pub fn fbpl_cap(model_name: &str) -> Value {
    let probe = brother_fbpl::FbplProbeStatus::from_immediate(
        brother_fbpl::FbplStatusSource::TcpImmediate,
        brother_fbpl::FbplImmediateStatus::decode(0x00),
        Some(model_name.to_owned()),
        None,
    );
    serde_json::to_value(&probe).unwrap()
}

pub fn tdrj_cap(model_name: &str) -> Value {
    let spec = models::find(models::ADAPTER_BROTHER_TDRJ, model_name)
        .unwrap()
        .brother_tdrj()
        .unwrap();
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = spec.series_code;
    f[4] = spec.model_code;
    f[5] = 0x30;
    f[10] = 102;
    f[11] = 0x4A;
    f[14] = 0x3F;
    f[15] = spec.capabilities.expected_mode_byte.unwrap_or(0);
    let st = brother_tdrj::parse_status(&f).unwrap();
    let mut cap = serde_json::to_value(&st).unwrap();
    cap["source"] = json!("brother_tdrj_status");
    cap["loaded_media"] = json!({"kind": "continuous", "sensor_reported": false});
    cap
}

pub fn vc500w_cap() -> Value {
    let cfg_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <model_name>VC-500W</model_name>
  <serial_number>SNVC500W01</serial_number>
  <fw_version_number>2025060100</fw_version_number>
  <wlan0_mac_address>02:00:00:00:00:99</wlan0_mac_address>
  <crossweb_dpi>313</crossweb_dpi>
  <maxprintsize>432</maxprintsize>
  <idle_off_timeout>60</idle_off_timeout>
  <user_speed>normal</user_speed>
  <tab_length_mm>10</tab_length_mm>
  <tracking_width_offset>0</tracking_width_offset>
  <fullcut_trim>-1</fullcut_trim>
  <kisscut_trim_lead>2</kisscut_trim_lead>
  <kisscut_trim_trail>-2</kisscut_trim_trail>
  <cutmode>full</cutmode>
  <brightness>0</brightness>
  <color_balance_red>0</color_balance_red>
  <color_balance_green>0</color_balance_green>
  <color_balance_blue>0</color_balance_blue>
  <media_feature>
    <cassette_type>2</cassette_type>
    <cassette_sn>CASS50</cassette_sn>
    <width_inches>2.0</width_inches>
    <media_id>CZ1005001</media_id>
    <media_length_initial>197</media_length_initial>
    <tape_lane_id>LANE1</tape_lane_id>
    <adhesive>standard</adhesive>
    <topcoat>gloss</topcoat>
  </media_feature>
  <media_modes>
    <media_mode><mode>vivid</mode><speed>0</speed><lpi>313</lpi></media_mode>
    <media_mode><mode>color</mode><speed>1</speed><lpi>313</lpi></media_mode>
  </media_modes>
</config>"#;
    let status_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <print_state>IDLE</print_state>
  <print_job_stage>READY FOR PRINT</print_job_stage>
  <print_job_error>NONE</print_job_error>
  <remain>120</remain>
  <print_line>0</print_line>
  <print_num>0</print_num>
</status>"#;
    let cfg = brother_vc500w::parse_config_xml(cfg_xml.as_bytes()).unwrap();
    let status = brother_vc500w::parse_status_xml(status_xml.as_bytes()).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["config"] = serde_json::to_value(&cfg).unwrap();
    cap
}

pub fn assert_concise_zh_error(resp: &Value, context: &str) {
    let msg = resp["error"]
        .as_str()
        .unwrap_or_else(|| panic!("{context}: missing error string in {resp}"));
    let chars = msg.chars().count();
    assert!(
        (2..=28).contains(&chars),
        "{context}: error message too long or empty ({chars} chars): {msg:?}"
    );
    for forbidden in [
        "brother_raster",
        "epson_labelworks",
        "brother_ql",
        "OptionSupport",
        "serde",
    ] {
        assert!(
            !msg.contains(forbidden),
            "{context}: technical jargon {forbidden:?} leaked in {msg:?}"
        );
    }
}

pub fn active_sample_for_field(field: &str) -> Option<(&'static str, Value)> {
    Some(match field {
        "density" => ("density", json!(3)),
        "cut_every_n" => ("cut_every_n", json!(2)),
        "half_cut" => ("half_cut", json!(true)),
        "half_cut_continuous" => ("half_cut_continuous", json!(true)),
        "half_cut_error_detection" => ("half_cut_error_detection", json!(true)),
        "drop_stop" => ("drop_stop", json!(true)),
        "chain_print" => ("chain_print", json!(true)),
        "special_tape_no_cut" => ("special_tape_no_cut", json!(true)),
        "margin_mm" => ("margin_mm", json!(4.0)),
        "mirror" => ("mirror", json!(true)),
        "reverse_order" => ("reverse_order", json!(true)),
        "expected_media_type" => ("expected_media_type", json!(1)),
        "acknowledge_media_recommendations" => ("acknowledge_media_recommendations", json!(true)),
        "media_code" => ("media_code", json!("62")),
        "cut_at_end" => ("cut_at_end", json!(true)),
        "label_width_mm" => ("label_width_mm", json!(50.0)),
        "label_length_mm" => ("label_length_mm", json!(30.0)),
        "media_sense" => ("media_sense", json!("gap")),
        "gap_mm" => ("gap_mm", json!(3.0)),
        "gap_offset_mm" => ("gap_offset_mm", json!(1.0)),
        "speed_ips" => ("speed_ips", json!("4")),
        "rotate_180" => ("rotate_180", json!(true)),
        "thermal_mode" => ("thermal_mode", json!("thermal_transfer")),
        "post_print" => ("post_print", json!("tear_off")),
        "backfeed_after_cut" => ("backfeed_after_cut", json!(true)),
        "fbpl_quality" => ("fbpl_quality", json!("optimum")),
        "rfid_media" => ("rfid_media", json!(true)),
        "peeler" => ("peeler", json!(true)),
        "wait_sec" => ("wait_sec", json!(1.5)),
        "media_block_base64" => ("media_block_base64", json!("AAAA")),
        "two_color" => ("two_color", json!(true)),
        "bicolor_dither" => ("bicolor_dither", json!(true)),
        "brightness" => ("brightness", json!(2)),
        "color_balance" => ("color_balance", json!([1, 0, -1])),
        "custom_record" => ("custom_record", json!("TAG-01")),
        "die_cut_width_offset" => ("die_cut_width_offset", json!(2)),
        "die_cut_length_offset" => ("die_cut_length_offset", json!(-2)),
        "pre_print_cut" => ("pre_print_cut", json!(false)),
        _ => return None,
    })
}

pub fn explicit_unset_sample_for_field(field: &str) -> Option<Value> {
    Some(match field {
        "half_cut"
        | "half_cut_continuous"
        | "half_cut_error_detection"
        | "drop_stop"
        | "chain_print"
        | "special_tape_no_cut"
        | "mirror"
        | "reverse_order"
        | "acknowledge_media_recommendations"
        | "cut_at_end"
        | "rotate_180"
        | "backfeed_after_cut"
        | "rfid_media"
        | "peeler"
        | "two_color"
        | "bicolor_dither" => json!(false),
        "margin_mm" | "gap_mm" | "gap_offset_mm" | "wait_sec" => json!(0.0),
        "brightness" | "die_cut_width_offset" | "die_cut_length_offset" => json!(0),
        "color_balance" => json!([0, 0, 0]),
        "custom_record" => json!(""),
        _ => return None,
    })
}

pub fn png_b64_for_resolved_profile(
    profile: &label_printer_platform::print_profiles::PrintProfile,
) -> String {
    let (w, h) = if profile.upright_bitmap {
        (
            profile
                .max_bitmap_width_dots
                .unwrap_or(profile.printable_height_points),
            profile
                .max_bitmap_height_dots
                .unwrap_or(profile.max_length_dots),
        )
    } else {
        let desired = (profile.feed_dpi * 5 / 2).max(300);
        let len = desired.clamp(
            profile.min_length_dots.max(1),
            profile.max_length_dots.max(1),
        );
        (len, profile.printable_height_points)
    };
    STANDARD.encode(png_bytes(w, h))
}

pub fn populated_source_settings(key: &str, caps: &Value) -> Value {
    let mut obj = caps["default_settings"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let patch = match key {
        "pt" => json!({
            "mode": "standard", "half_cut": true, "chain_print": true,
            "special_tape_no_cut": true, "cut_mode": "every_n", "cut_every_n": 3,
            "margin_mm": 5.0, "mirror": true, "reverse_order": true, "collate": true,
        }),
        "epson" => json!({
            "mode": "slow", "density": 2, "half_cut": true, "half_cut_continuous": true,
            "half_cut_error_detection": true, "drop_stop": true, "cut_mode": "every_n",
            "cut_every_n": 2, "pre_print_cut": false, "mirror": true, "reverse_order": true,
            "collate": true,
        }),
        "ql" => json!({
            "mode": "standard", "two_color": true, "bicolor_dither": true,
            "cut_mode": "every_n", "cut_every_n": 3, "cut_at_end": true,
            "margin_mm": 5.0, "mirror": true, "reverse_order": true, "collate": true,
        }),
        "ql2" => json!({
            "mode": "standard", "cut_mode": "every_n", "cut_every_n": 2,
            "cut_at_end": true, "margin_mm": 4.0, "custom_record": "REC-7X7",
            "mirror": true, "reverse_order": true, "collate": true,
        }),
        "fbpl_rfid" => json!({
            "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap",
            "gap_mm": 2.0, "gap_offset_mm": 1.0, "density": 10, "post_print": "tear_on",
            "rfid_media": true, "rotate_180": true, "mirror": true,
            "reverse_order": true, "collate": true,
        }),
        "fbpl" => json!({
            "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap",
            "gap_mm": 2.0, "gap_offset_mm": 1.0, "density": 10, "post_print": "full_cutter",
            "cut_mode": "every_n", "cut_every_n": 2, "backfeed_after_cut": true,
            "rotate_180": true, "mirror": true, "reverse_order": true, "collate": true,
        }),
        "tdrj" => json!({
            "media_code": "custom", "media_sense": "black_mark", "label_width_mm": 58.0,
            "label_length_mm": 40.0, "gap_mm": 3.0, "gap_offset_mm": 1.0,
            "cut_mode": "every_n", "cut_every_n": 2, "cut_at_end": true,
            "peeler": false, "rotate_180": true, "mirror": true,
            "reverse_order": true, "collate": true,
        }),
        "vc" => json!({
            "mode": "vivid", "half_cut": true, "brightness": 2, "color_balance": [2, -1, 1],
        }),
        other => panic!("unknown family fixture key: {other}"),
    };
    for (k, v) in patch.as_object().unwrap() {
        obj.insert(k.clone(), v.clone());
    }
    Value::Object(obj)
}

/// Invokes the real frontend `web/print-coordination.js::adaptPrintSettings` across all
/// `(src, dst)` pairs in `caps_by_key` and returns `(src_key, dst_key, adapted_settings_json)`.
pub fn run_frontend_adapt_matrix(
    keys: &[&str],
    sources: &serde_json::Map<String, Value>,
    caps: &serde_json::Map<String, Value>,
) -> Vec<(String, String, Value)> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let script = r#"
import { adaptPrintSettings } from './web/print-coordination.js';
let raw = '';
for await (const chunk of process.stdin) raw += chunk;
const { keys, sources, caps } = JSON.parse(raw);
const out = [];
for (const from of keys) {
  for (const to of keys) {
    const srcCaps = caps[from];
    const dstCaps = caps[to];
    const src = srcCaps.adapter !== dstCaps.adapter
      ? { ...sources[from], expected_media_type: null }
      : sources[from];
    const adapted = adaptPrintSettings(src, dstCaps).settings;
    out.push([from, to, adapted]);
  }
}
process.stdout.write(JSON.stringify(out));
"#;
    let payload = serde_json::to_vec(&json!({
        "keys": keys,
        "sources": sources,
        "caps": caps,
    }))
    .unwrap();
    let mut child = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn node for web/print-coordination.js matrix");
    child.stdin.take().unwrap().write_all(&payload).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "node matrix failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pairs: Vec<(String, String, Value)> = serde_json::from_slice(&output.stdout).unwrap();
    pairs
}

pub async fn add_all_family_printers(env: &TestEnv) -> Vec<(&'static str, Printer)> {
    vec![
        (
            "pt",
            env.add_ready(
                json!({
                    "name": "PT-P950NW", "manufacturer": "Brother", "model": "PT-P950NW",
                    "adapter": "brother_raster", "endpoint": "tcp://127.0.0.1:19201",
                    "media_width_mm": 24, "enabled": true,
                }),
                brother_pt_cap(0x70, 24, 1),
            )
            .await,
        ),
        (
            "epson",
            env.add_ready(
                json!({
                    "name": "LW-Z5000", "manufacturer": "Epson", "model": "LW-Z5000",
                    "adapter": "epson_labelworks", "endpoint": "tcp://127.0.0.2:9100",
                    "media_width_mm": 24, "enabled": true,
                }),
                epson_cap("LW-Z5000", 5, 0),
            )
            .await,
        ),
        ("ql", {
            let mut cap = ql_cap("QL-820NWB", "62");
            cap["roll_media_kind"] = json!("dk_2251_bicolor");
            env.add_ready(
                json!({
                    "name": "QL-820NWB", "manufacturer": "Brother", "model": "QL-820NWB",
                    "adapter": "brother_ql", "endpoint": "tcp://127.0.0.1:19203",
                    "media_width_mm": 62, "enabled": true,
                }),
                cap,
            )
            .await
        }),
        (
            "ql2",
            env.add_ready(
                json!({
                    "name": "QL-2150NWB", "manufacturer": "Brother", "model": "QL-2150NWB",
                    "adapter": "brother_ql2", "endpoint": "tcp://127.0.0.1:19204",
                    "media_width_mm": 62, "enabled": true,
                }),
                ql2_cap("QL-2150NWB", "62"),
            )
            .await,
        ),
        (
            "fbpl",
            env.add_ready(
                json!({
                    "name": "TD-4420TN", "manufacturer": "Brother", "model": "TD-4420TN",
                    "adapter": "brother_fbpl", "endpoint": "tcp://127.0.0.1:19205",
                    "media_width_mm": null, "enabled": true,
                }),
                fbpl_cap("TD-4420TN"),
            )
            .await,
        ),
        (
            "fbpl_rfid",
            env.add_ready(
                json!({
                    "name": "TD-4750TNWBR", "manufacturer": "Brother", "model": "TD-4750TNWBR",
                    "adapter": "brother_fbpl", "endpoint": "tcp://127.0.0.1:19206",
                    "media_width_mm": null, "enabled": true,
                }),
                fbpl_cap("TD-4750TNWBR"),
            )
            .await,
        ),
        (
            "tdrj",
            env.add_ready(
                json!({
                    "name": "TD-4550DNWB", "manufacturer": "Brother", "model": "TD-4550DNWB",
                    "adapter": "brother_tdrj", "endpoint": "tcp://127.0.0.1:19207",
                    "media_width_mm": null, "enabled": true,
                }),
                tdrj_cap("TD-4550DNWB"),
            )
            .await,
        ),
        (
            "vc",
            env.add_ready(
                json!({
                    "name": "VC-500W", "manufacturer": "Brother", "model": "VC-500W",
                    "adapter": "brother_vc500w", "endpoint": "tcp://127.0.0.1:19208",
                    "media_width_mm": 50, "enabled": true,
                }),
                vc500w_cap(),
            )
            .await,
        ),
    ]
}
