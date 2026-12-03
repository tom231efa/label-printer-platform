//! Actual loopback HTTP checks for editing, importing, and atomic print batches.
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{AppState, api, config::Config};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{
    io::{Cursor, Write},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    task::JoinHandle,
    time::{sleep, timeout},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

struct Server {
    state: AppState,
    base: String,
    client: Client,
    task: JoinHandle<()>,
}
impl Server {
    async fn start() -> Self {
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
            allow_loopback: true,
            allow_http_login: false,
            workers: 2,
            public_origin: None,
            allowed_ports: vec![label_printer_platform::config::PortRange::range(
                1024, 65535,
            )],
            job_payload_retention_days: 30,
            audit_retention_days: 180,
        })
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(state.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(45))
            .build()
            .unwrap();
        Self {
            state,
            base,
            client,
            task,
        }
    }
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        request(
            &self.client,
            &self.base,
            &self.state.config.token,
            method,
            path,
            body,
        )
        .await
    }
    async fn raw_printer(&self) -> String {
        let (status, response) = self.call(Method::POST, "/api/printers", Some(json!({
            "name":"Batch fixture", "manufacturer":"Simulator", "model":"Fixture",
            "location":"Test only", "adapter":"raw_tcp", "endpoint":"tcp://192.168.80.10:9100",
            "web_url":null, "media_width_mm":null, "enabled":true,
        }))).await;
        assert_eq!(status, StatusCode::CREATED, "{response}");
        response["id"].as_str().unwrap().into()
    }
    async fn job_count(&self) -> u64 {
        let (status, result) = self.call(Method::GET, "/api/jobs", None).await;
        assert_eq!(status, StatusCode::OK);
        result["total"].as_u64().unwrap()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn request(
    client: &Client,
    base: &str,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = client
        .request(method, format!("{base}{path}"))
        .header("authorization", format!("Bearer {token}"));
    if let Some(body) = body {
        request = request
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&body).unwrap());
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let bytes = response.bytes().await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"raw_response":String::from_utf8_lossy(&bytes)}))
    };
    (status, value)
}

fn png(image: GrayImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}
fn document() -> Value {
    json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"type_id":"general","objects":[],"image_settings":{}})
}
fn job(printer_id: &str, index: usize) -> Value {
    json!({"printer_id":printer_id,"name":format!("fixture-{index}"),"document_format":"application/octet-stream",
        "copies":1,"payload_base64":STANDARD.encode(b"fixture-device-language"),"idempotency_key":format!("editor-job-{index:04}")})
}

#[tokio::test]
async fn monochrome_http_returns_binary_png_and_requires_authentication() {
    let server = Server::start().await;
    let source = png(GrayImage::from_fn(4, 1, |x, _| {
        Luma([[0, 127, 128, 255][x as usize]])
    }));
    let input = json!({"payload_base64":STANDARD.encode(source),"settings":{"algorithm":"threshold","threshold":128}});
    let unauthenticated = server
        .client
        .post(format!("{}/api/images/monochrome", server.base))
        .header("content-type", "application/json")
        .body(input.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
    let (status, result) = server
        .call(Method::POST, "/api/images/monochrome", Some(input))
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["width"], 4);
    assert_eq!(result["height"], 1);
    assert_eq!(result["black_ratio"], 0.5);
    let decoded = image::load_from_memory(
        &STANDARD
            .decode(result["png_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(decoded.color(), image::ColorType::L8);
    assert_eq!(decoded.into_luma8().into_raw(), [0, 0, 255, 255]);
}

#[tokio::test]
async fn admission_returns_429_and_disconnect_keeps_running_cpu_work_admitted() {
    let server = Server::start().await;
    let tiny =
        json!({"payload_base64":STANDARD.encode(png(GrayImage::from_pixel(1,1,Luma([255]))))});
    let all = server
        .state
        .processing
        .clone()
        .try_acquire_many_owned(2)
        .unwrap();
    assert_eq!(
        server
            .call(Method::POST, "/api/images/monochrome", Some(tiny.clone()))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    drop(all);
    // Keep one of the two public admission slots occupied. The other is consumed
    // by an actual image request with enough work to observe client disconnect.
    let one = server.state.processing.clone().try_acquire_owned().unwrap();
    let large = png(GrayImage::from_pixel(4000, 3000, Luma([127])));
    let input = json!({"payload_base64":STANDARD.encode(large),"settings":{"sharpen":2,"algorithm":"sauvola"}});
    let (client, base, token) = (
        server.client.clone(),
        server.base.clone(),
        server.state.config.token.clone(),
    );
    let caller = tokio::spawn(async move {
        request(
            &client,
            &base,
            &token,
            Method::POST,
            "/api/images/monochrome",
            Some(input),
        )
        .await
    });
    timeout(Duration::from_secs(10), async {
        while server.state.processing.available_permits() != 0 {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
    caller.abort();
    let _ = caller.await;
    assert_eq!(
        server.state.processing.available_permits(),
        0,
        "dropping the HTTP caller must not free running CPU work"
    );
    assert_eq!(
        server
            .call(Method::POST, "/api/images/monochrome", Some(tiny.clone()))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    timeout(Duration::from_secs(45), async {
        while server.state.processing.available_permits() != 1 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(one);
    assert_eq!(
        server
            .call(Method::POST, "/api/images/monochrome", Some(tiny))
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn templates_roundtrip_with_optimistic_updates_and_revision_checked_deletion() {
    let server = Server::start().await;
    let original = document();
    let (status, saved) = server
        .call(
            Method::POST,
            "/api/templates",
            Some(json!({"name":"Network label","document":original})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["revision"], 1);
    let path = format!("/api/templates/{}", saved["id"].as_str().unwrap());
    assert_eq!(
        server.call(Method::GET, &path, None).await.1["document"],
        original
    );
    let mut changed = original.clone();
    changed["width_mm"] = json!(60);
    let update = json!({"name":"Updated label","document":changed,"revision":1});
    let (status, updated) = server.call(Method::PUT, &path, Some(update.clone())).await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["revision"], 2);
    assert_eq!(
        server.call(Method::PUT, &path, Some(update)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        server
            .call(Method::DELETE, &format!("{path}?revision=1"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        server.call(Method::GET, &path, None).await.1["document"]["width_mm"],
        60
    );
    assert_eq!(
        server
            .call(Method::DELETE, &format!("{path}?revision=2"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.call(Method::GET, &path, None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn dataset_list_has_only_metadata_while_detail_preserves_text_cells() {
    let server = Server::start().await;
    let rows: Vec<Value> = (0..100)
        .map(|n| json!([format!("{n:06}"), "线缆名称".repeat(100)]))
        .collect();
    let data = json!({"columns":["编号","名称"],"rows":rows});
    let (status, saved) = server
        .call(
            Method::POST,
            "/api/datasets",
            Some(json!({"name":"Cable source","data":data})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let (status, list) = server.call(Method::GET, "/api/datasets", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(list[0].get("data").is_none());
    assert!(list[0].get("rows").is_none());
    assert_eq!(list[0]["summary"]["rows"], 100);
    assert!(list.to_string().len() < 1000);
    let path = format!("/api/datasets/{}", saved["id"].as_str().unwrap());
    let (status, detail) = server.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["data"], data);
    assert_eq!(detail["data"]["rows"][0][0], "000000");
}

#[tokio::test]
async fn batches_enforce_limit_atomicity_retry_idempotency_and_content_conflicts() {
    let server = Server::start().await;
    let printer = server.raw_printer().await;
    let excessive: Vec<Value> = (0..101).map(|n| job(&printer, n)).collect();
    assert_eq!(
        server
            .call(
                Method::POST,
                "/api/jobs/batch",
                Some(json!({"batch_id":"batch-too-many","jobs":excessive}))
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(server.job_count().await, 0);
    let mut invalid = job(&printer, 1);
    invalid["payload_base64"] = json!(STANDARD.encode(b"%PDF-not-raw"));
    assert_eq!(
        server
            .call(
                Method::POST,
                "/api/jobs/batch",
                Some(json!({"batch_id":"batch-invalid","jobs":[job(&printer,0),invalid]}))
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        server.job_count().await,
        0,
        "validation failure must not enqueue a valid prefix"
    );
    let jobs: Vec<Value> = (0..100).map(|n| job(&printer, n)).collect();
    let batch = json!({"batch_id":"batch-accepted","jobs":jobs});
    let (status, accepted) = server
        .call(Method::POST, "/api/jobs/batch", Some(batch.clone()))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{accepted}");
    assert_eq!(accepted["created"], true);
    assert_eq!(accepted["jobs"].as_array().unwrap().len(), 100);
    let (status, replay) = server
        .call(Method::POST, "/api/jobs/batch", Some(batch.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["created"], false);
    assert_eq!(replay["jobs"], accepted["jobs"]);
    assert_eq!(server.job_count().await, 100);
    let mut conflict = batch;
    conflict["jobs"][0]["name"] = json!("different content");
    assert_eq!(
        server
            .call(Method::POST, "/api/jobs/batch", Some(conflict))
            .await
            .0,
        StatusCode::CONFLICT
    );
    // Store-stage conflict must also roll back the entire batch, including a new
    // valid prefix before an idempotency key used by a previous batch.
    let conflict =
        json!({"batch_id":"batch-key-conflict","jobs":[job(&printer,101),job(&printer,1)]});
    assert_eq!(
        server
            .call(Method::POST, "/api/jobs/batch", Some(conflict))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(server.job_count().await, 100);
    let duplicate =
        json!({"batch_id":"batch-internal-duplicate","jobs":[job(&printer,102),job(&printer,102)]});
    assert_eq!(
        server
            .call(Method::POST, "/api/jobs/batch", Some(duplicate))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(server.job_count().await, 100);
}

#[tokio::test]
async fn chinese_qr_code_is_generated_and_decoded_through_http() {
    let server = Server::start().await;
    let text = "配线架-A01/设备编号00042";
    let (status, generated) = server
        .call(
            Method::POST,
            "/api/barcodes",
            Some(json!({"symbology":"QR_CODE","text":text,"scale":3,"height":60})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{generated}");
    let (status, decoded) = server
        .call(
            Method::POST,
            "/api/barcodes/decode",
            Some(json!({"payload_base64":generated["png_base64"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decoded}");
    assert!(
        decoded["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["symbology"] == "QR_CODE" && v["text"] == text),
        "{decoded}"
    );
}

#[tokio::test]
async fn pdf_has_exact_millimeter_page_geometry_and_rejects_unpreviewed_gray() {
    let server = Server::start().await;
    let binary = STANDARD.encode(png(GrayImage::from_fn(16, 8, |x, _| {
        Luma([if x < 8 { 0 } else { 255 }])
    })));
    let (status, result) = server
        .call(
            Method::POST,
            "/api/export/pdf",
            Some(json!({"title":"Geometry fixture","pages":[
                {"png_base64":binary,"width_mm":50.8,"height_mm":25.4},
                {"png_base64":binary,"width_mm":25.4,"height_mm":25.4}
            ]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["pages"], 2);
    let pdf = STANDARD
        .decode(result["pdf_base64"].as_str().unwrap())
        .unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&pdf);
    let boxes: Vec<Vec<f64>> = text
        .split("/MediaBox")
        .skip(1)
        .map(|part| {
            part.split('[')
                .nth(1)
                .unwrap()
                .split(']')
                .next()
                .unwrap()
                .split_whitespace()
                .map(|n| n.parse().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(boxes.len(), 2);
    for (actual, expected) in boxes
        .iter()
        .zip([[0.0, 0.0, 144.0, 72.0], [0.0, 0.0, 72.0, 72.0]])
    {
        assert_eq!(actual.len(), 4);
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 0.001, "{actual:?}");
        }
    }
    assert!(text.contains("/BitsPerComponent 1"));
    let gray = STANDARD.encode(png(GrayImage::from_pixel(8, 8, Luma([128]))));
    let (status, error) = server
        .call(
            Method::POST,
            "/api/export/pdf",
            Some(json!({"pages":[{"png_base64":gray,"width_mm":50.8,"height_mm":25.4}]})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert!(error["error"].as_str().unwrap().contains("纯黑白"));
}

// Minimal LBX XML fixture using Brother's 2007 LBX namespaces.
fn lbx_xml(text: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main" xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style" xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text" xmlns:image="http://schemas.brother.info/ptouch/2007/lbx/image" version="1.5"><pt:body><style:sheet><style:paper width="72pt" height="144pt" orientation="landscape"/><pt:objects><text:text><pt:objectStyle x="7.2pt" y="14.4pt" width="72pt" height="14.4pt" angle="0"/><text:ptFontInfo><text:logFont name="Helsinki" weight="700" italic="true"/><text:fontExt size="12pt" underline="0"/></text:ptFontInfo><text:textAlign horizontalAlignment="CENTER"/><pt:data>{text}</pt:data></text:text><image:image/></pt:objects></style:sheet></pt:body></pt:document>"#
    )
}
fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, contents) in entries {
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(contents).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
async fn identify(server: &Server, bytes: &[u8]) -> (StatusCode, Value) {
    server
        .call(
            Method::POST,
            "/api/labels/identify",
            Some(json!({"filename":"fixture.lbx","payload_base64":STANDARD.encode(bytes)})),
        )
        .await
}

#[tokio::test]
async fn lbx_observed_text_subset_imports_but_dtd_entities_and_path_traversal_are_rejected() {
    let server = Server::start().await;
    let xml = lbx_xml("A&amp;B &#x4E2D;");
    let (status, result) = identify(&server, &archive(&[("label.xml", xml.as_bytes())])).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["format"], "brother_lbx_subset");
    assert_eq!(result["editable"], true);
    let doc = &result["document"];
    assert!((doc["width_mm"].as_f64().unwrap() - 50.8).abs() < 0.00001);
    assert!((doc["height_mm"].as_f64().unwrap() - 25.4).abs() < 0.00001);
    let object = &doc["objects"][0];
    assert_eq!(object["text"], "A&B 中");
    let nested = xml
        .replace("<text:text>", "<text:text><text:text>")
        .replace("</text:text>", "</text:text></text:text>");
    let (status, _) = identify(&server, &archive(&[("label.xml", nested.as_bytes())])).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a parent cannot borrow its child's object style and text"
    );
    assert_eq!(object["bold"], true);
    assert_eq!(object["italic"], true);
    assert_eq!(object["align"], "center");
    assert!((object["x_mm"].as_f64().unwrap() - 2.54).abs() < 0.00001);
    assert!(
        result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("图片"))
    );
    let with_dtd = xml.replacen("?><pt:document", "?><!DOCTYPE pt:document [<!ENTITY external SYSTEM 'file:///never-read-fixture'>]><pt:document", 1);
    assert_eq!(
        identify(&server, &archive(&[("label.xml", with_dtd.as_bytes())]))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let entity = lbx_xml("&customEntity;");
    assert_eq!(
        identify(&server, &archive(&[("label.xml", entity.as_bytes())]))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        identify(
            &server,
            &archive(&[
                ("../outside-fixture", b"unused"),
                ("label.xml", xml.as_bytes())
            ])
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn lbx_declared_expansion_file_count_and_xml_size_limits_precede_import() {
    let server = Server::start().await;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "oversized.bin",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
    let block = [0_u8; 64 * 1024];
    for _ in 0..513 {
        writer.write_all(&block).unwrap();
    }
    let bomb = writer.finish().unwrap().into_inner();
    assert!(bomb.len() < 100_000, "fixture should be highly compressed");
    let (status, error) = identify(&server, &bomb).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert!(error["error"].as_str().unwrap().contains("32 MB"));
    let large_xml = vec![b' '; 4 * 1024 * 1024 + 1];
    let (status, error) = identify(&server, &archive(&[("label.xml", &large_xml)])).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert!(error["error"].as_str().unwrap().contains("4 MB"));
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for n in 0..501 {
        writer
            .start_file(format!("entry-{n}"), SimpleFileOptions::default())
            .unwrap();
    }
    assert_eq!(
        identify(&server, &writer.finish().unwrap().into_inner())
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

fn png_chunk(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let mut crc = u32::MAX;
    for byte in kind.iter().chain(contents) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320_u32.wrapping_mul(crc & 1));
        }
    }
    let mut bytes = (contents.len() as u32).to_be_bytes().to_vec();
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(contents);
    bytes.extend_from_slice(&(!crc).to_be_bytes());
    bytes
}

fn one_frame_apng() -> Vec<u8> {
    let original = png(GrayImage::from_pixel(8, 8, Luma([0])));
    // APNG field layout is verified against png 0.18.1's write_actl/write_fctl
    // fixtures. One declared frame still uses the APNG animation container.
    let animation = png_chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]);
    let mut frame = Vec::new();
    for value in [0_u32, 8, 8, 0, 0] {
        frame.extend_from_slice(&value.to_be_bytes());
    }
    frame.extend_from_slice(&[0, 1, 0, 10, 0, 0]);
    let frame = png_chunk(b"fcTL", &frame);
    let mut result = original[..8].to_vec();
    let mut offset = 8;
    let mut inserted = false;
    while offset < original.len() {
        let length = u32::from_be_bytes(original[offset..offset + 4].try_into().unwrap()) as usize;
        if &original[offset + 4..offset + 8] == b"IDAT" && !inserted {
            result.extend_from_slice(&animation);
            result.extend_from_slice(&frame);
            inserted = true;
        }
        result.extend_from_slice(&original[offset..offset + length + 12]);
        offset += length + 12;
    }
    assert!(inserted);
    result
}

#[tokio::test]
async fn pdf_rejects_a_valid_apng_instead_of_exporting_its_default_frame() {
    let server = Server::start().await;
    let animated = one_frame_apng();
    assert!(
        image::codecs::png::PngDecoder::new(Cursor::new(&animated))
            .unwrap()
            .is_apng()
            .unwrap()
    );
    assert!(
        image::load_from_memory(&animated).is_ok(),
        "fixture must be decodable PNG, not malformed bytes"
    );
    let (status, result) = server
        .call(
            Method::POST,
            "/api/export/pdf",
            Some(json!({"pages":[{
                "png_base64":STANDARD.encode(animated),"width_mm":25.4,"height_mm":25.4
            }]})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{result}");
    assert!(result["error"].as_str().unwrap().contains("动态图片"));
}

#[tokio::test]
async fn lbx_known_namespaces_cannot_be_forged_omitted_or_shadowed() {
    let server = Server::start().await;
    let xml = lbx_xml("Verified text");
    let text_uri = "http://schemas.brother.info/ptouch/2007/lbx/text";
    let cases = [
        xml.replace(
            "http://schemas.brother.info/ptouch/2007/lbx/style",
            "urn:fixture:foreign-style",
        ),
        xml.replace(&format!(" xmlns:text=\"{text_uri}\""), ""),
        xml.replace(
            "<text:text>",
            "<text:text xmlns:text=\"urn:fixture:foreign-text\">",
        ),
        xml.replace(
            "<pt:objects>",
            "<pt:objects xmlns:pt=\"urn:fixture:foreign-main\">",
        ),
    ];
    for malformed in cases {
        let (status, result) =
            identify(&server, &archive(&[("label.xml", malformed.as_bytes())])).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{result}");
        assert!(result["error"].as_str().unwrap().contains("格式不受支持"));
    }
    // A redundant declaration of the same observed namespace is not rebinding.
    let same_namespace = xml.replace(
        "<text:text>",
        &format!("<text:text xmlns:text=\"{text_uri}\">"),
    );
    let (status, result) = identify(
        &server,
        &archive(&[("label.xml", same_namespace.as_bytes())]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["document"]["objects"][0]["text"], "Verified text");
}

#[tokio::test]
async fn templates_preserve_page_layout_fields_and_reject_invalid_margins() {
    let server = Server::start().await;
    let doc = json!({
        "schema_version": 1,
        "width_mm": 18,
        "height_mm": 60,
        "dpi": 360,
        "type_id": "general",
        "orientation": "portrait",
        "length_mode": "auto",
        "margin_uniform": false,
        "margins_mm": {"top": 4.5, "right": 1.0, "bottom": 2.0, "left": 1.0},
        "objects": [],
        "image_settings": {}
    });
    let (status, saved) = server
        .call(
            Method::POST,
            "/api/templates",
            Some(json!({"name": "Portrait margins", "document": doc})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let path = format!("/api/templates/{}", saved["id"].as_str().unwrap());
    let (status, loaded) = server.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(loaded["document"], doc);

    let mut bad = doc;
    bad["margins_mm"] = json!({"top": 30.0, "right": 0.0, "bottom": 30.0, "left": 0.0});
    let (status, err) = server
        .call(
            Method::POST,
            "/api/templates",
            Some(json!({"name": "Oversized margins", "document": bad})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert!(err["error"].as_str().unwrap().contains("边距"));
}
