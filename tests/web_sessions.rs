use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use label_printer_platform::{AppState, api, config::Config};
use serde_json::{Value, json};
use tower::ServiceExt;

fn app(public: bool) -> (AppState, Router) {
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: public.then(|| "https://labels.example.test".into()),
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    (state.clone(), api::router(state))
}
async fn call(
    router: &Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        req = req.header("host", "127.0.0.1:8080");
    }
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let data = if let Some(body) = body {
        req = req.header("content-type", "application/json");
        body.to_string()
    } else {
        String::new()
    };
    let response = router
        .clone()
        .oneshot(req.body(Body::from(data)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), 30 * 1024 * 1024)
        .await
        .unwrap();
    let data = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, headers, data)
}
async fn login(s: &AppState, router: &Router, origin: &str) -> (String, String) {
    let (status, headers, data) = call(
        router,
        Method::POST,
        "/auth/login",
        &[("origin", origin)],
        Some(json!({"access_key":s.config.token})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    (cookie, data["csrf_token"].as_str().unwrap().to_owned())
}
fn doc() -> Value {
    json!({"schema_version":1,"width_mm":60,"height_mm":24,"dpi":300,"type_id":"asset","objects":[]})
}

#[tokio::test]
async fn public_session_requires_origin_csrf_and_revocation_but_retains_machine_bearer_api() {
    let (s, router) = app(true);
    let origin = "https://labels.example.test";
    let (denied, _, denied_body) = call(
        &router,
        Method::POST,
        "/auth/login",
        &[("origin", "https://attacker.example")],
        Some(json!({"access_key":s.config.token})),
    )
    .await;
    assert_eq!(denied, StatusCode::FORBIDDEN);
    assert!(
        denied_body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("站点配置不符"),
        "{denied_body}"
    );
    let (cookie, csrf) = login(&s, &router, origin).await;
    assert!(cookie.starts_with("__Host-lp_session="));
    let (status, _, session) = call(
        &router,
        Method::GET,
        "/auth/session",
        &[("cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(session["csrf_token"], csrf);
    assert_eq!(
        call(
            &router,
            Method::GET,
            "/api/overview",
            &[("cookie", &cookie)],
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &router,
            Method::GET,
            "/api/overview",
            &[("cookie", &cookie), ("sec-fetch-site", "cross-site")],
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let body = json!({"name":"会话测试","document":doc()});
    for headers in [
        vec![("cookie", cookie.as_str())],
        vec![
            ("cookie", cookie.as_str()),
            ("origin", origin),
            ("x-csrf-token", "wrong"),
        ],
        vec![
            ("cookie", cookie.as_str()),
            ("origin", "https://other.example"),
            ("x-csrf-token", csrf.as_str()),
        ],
    ] {
        let (write_status, _, write_body) = call(
            &router,
            Method::POST,
            "/api/templates",
            &headers,
            Some(body.clone()),
        )
        .await;
        assert_eq!(write_status, StatusCode::FORBIDDEN);
        assert_eq!(write_body["error"], "会话校验失败，请刷新重试");
    }
    let headers = [
        ("cookie", cookie.as_str()),
        ("origin", origin),
        ("x-csrf-token", csrf.as_str()),
    ];
    assert_eq!(
        call(
            &router,
            Method::POST,
            "/api/templates",
            &headers,
            Some(body)
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let (status, headers, _) = call(&router, Method::POST, "/auth/logout", &headers, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let (revoked_status, _, revoked_body) = call(
        &router,
        Method::GET,
        "/api/overview",
        &[("cookie", &cookie)],
        None,
    )
    .await;
    assert_eq!(revoked_status, StatusCode::UNAUTHORIZED);
    assert_eq!(revoked_body["error"], "登录已过期，请重新登录");
    assert_eq!(revoked_body["error_category"], "session_expired");
    assert!(revoked_body["occurred_at"].as_i64().unwrap_or(0) > 0);
    let bearer = format!("Bearer {}", s.config.token);
    assert_eq!(
        call(
            &router,
            Method::GET,
            "/api/overview",
            &[("authorization", &bearer)],
            None
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn session_rotation_cookie_flags_localhost_policy_and_login_budget() {
    let (s, router) = app(true);
    let (status, headers, data) = call(
        &router,
        Method::POST,
        "/auth/login",
        &[("origin", "https://labels.example.test")],
        Some(json!({"access_key":s.config.token})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let raw = headers[header::SET_COOKIE].to_str().unwrap();
    for flag in [
        "HttpOnly",
        "SameSite=Strict",
        "Secure",
        "Path=/",
        "Max-Age=28800",
    ] {
        assert!(raw.contains(flag));
    }
    assert!(!raw.contains("Domain="));
    assert_eq!(data["role"], "administrator");
    let old = raw.split(';').next().unwrap();
    assert_eq!(
        call(
            &router,
            Method::POST,
            "/auth/login",
            &[("origin", "https://labels.example.test"), ("cookie", old)],
            Some(json!({"access_key":s.config.token}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (rotated_status, _, rotated_body) = call(
        &router,
        Method::GET,
        "/api/overview",
        &[("cookie", old)],
        None,
    )
    .await;
    assert_eq!(rotated_status, StatusCode::UNAUTHORIZED);
    assert_eq!(rotated_body["error"], "登录已过期，请重新登录");
    assert_eq!(rotated_body["error_category"], "session_expired");
    assert!(rotated_body["occurred_at"].as_i64().unwrap_or(0) > 0);
    let (local, router) = app(false);
    let (lan_denied, _, lan_body) = call(
        &router,
        Method::POST,
        "/auth/login",
        &[
            ("host", "192.0.2.10:8080"),
            ("origin", "http://192.0.2.10:8080"),
        ],
        Some(json!({"access_key":local.config.token})),
    )
    .await;
    assert_eq!(lan_denied, StatusCode::FORBIDDEN);
    let lan_msg = lan_body["error"].as_str().unwrap_or_default();
    assert!(lan_msg.contains("加密连接"), "{lan_msg}");
    assert_eq!(lan_body["error_category"], "auth_failed");
    let (unauth_api, _, unauth_api_body) =
        call(&router, Method::GET, "/api/overview", &[], None).await;
    assert_eq!(unauth_api, StatusCode::UNAUTHORIZED);
    assert_eq!(unauth_api_body["error"], "请登录管理平台");
    assert_eq!(unauth_api_body["error_category"], "not_logged_in");
    assert!(unauth_api_body["occurred_at"].as_i64().unwrap_or(0) > 0);
    let (cookie, _) = login(&local, &router, "http://127.0.0.1:8080").await;
    assert!(cookie.starts_with("lp_local_session="));
    let duplicate = format!("{cookie}; {cookie}");
    let (dup_status, _, dup_body) = call(
        &router,
        Method::GET,
        "/auth/session",
        &[("cookie", &duplicate)],
        None,
    )
    .await;
    assert_eq!(dup_status, StatusCode::UNAUTHORIZED);
    assert_eq!(dup_body["error_category"], "session_expired");
    for _ in 0..label_printer_platform::auth::LOGIN_SOURCE_LIMIT {
        let (bad_status, _, bad_body) = call(
            &router,
            Method::POST,
            "/auth/login",
            &[("origin", "http://127.0.0.1:8080")],
            Some(json!({"access_key":"invalid-test-only"})),
        )
        .await;
        assert_eq!(bad_status, StatusCode::UNAUTHORIZED);
        assert_eq!(bad_body["error"], "访问密钥不正确");
        assert_eq!(bad_body["error_category"], "auth_failed");
    }
    // Hard cap rejects both wrong and correct keys within the window, while an active cookie
    // session keeps working and the window expires cleanly without permanent lockout.
    for key in ["invalid-test-only", local.config.token.as_str()] {
        let (status, headers, body) = call(
            &router,
            Method::POST,
            "/auth/login",
            &[("origin", "http://127.0.0.1:8080")],
            Some(json!({"access_key": key})),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        let retry: u64 = headers[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=60).contains(&retry), "{retry}");
        assert_eq!(body["error"], "登录过于频繁，请一分钟后重试");
        assert_eq!(body["error_category"], "rate_limited");
        assert!(body["occurred_at"].as_i64().unwrap_or(0) > 0);
    }
    assert_eq!(
        call(
            &router,
            Method::GET,
            "/api/overview",
            &[("cookie", &cookie)],
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    local
        .sessions
        .advance_clock(label_printer_platform::auth::LOGIN_WINDOW);
    let (_, _) = login(&local, &router, "http://127.0.0.1:8080").await;
}

#[test]
fn public_origin_is_explicit_https_and_has_no_path_or_credentials() {
    assert_eq!(
        Config::web_origin("https://labels.example.test/").unwrap(),
        "https://labels.example.test"
    );
    for value in [
        "http://labels.example.test",
        "https://user:pass@labels.example.test",
        "https://labels.example.test/app",
        "https://labels.example.test/?x=1",
        "https://labels.example.test/#fragment",
        "not an origin",
    ] {
        assert!(Config::web_origin(value).is_err(), "{value}");
    }
}

#[tokio::test]
async fn drafts_preserve_unsaved_cells_conflict_without_overwrite_and_create_replay_is_idempotent()
{
    let (s, router) = app(false);
    let bearer = format!("Bearer {}", s.config.token);
    let headers = [("authorization", bearer.as_str())];
    let id = uuid::Uuid::new_v4().to_string();
    let path = format!("/api/drafts/{id}");
    let snapshot = json!({"document":doc(),"name":"未命名标签","template":null,"dataset":{"data":{"columns":["编号","文字"],"rows":[["000001","引号\"\n下一行"]]}},"preview_row":0});
    let mut body = json!({"name":"可恢复草稿","snapshot":snapshot,"revision":0});
    assert_eq!(
        call(&router, Method::PUT, &path, &[], Some(body.clone()))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, _, saved) = call(&router, Method::PUT, &path, &headers, Some(body.clone())).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(saved["revision"], 1);
    assert_eq!(
        call(&router, Method::PUT, &path, &headers, Some(body.clone()))
            .await
            .0,
        StatusCode::OK
    );
    let (_, _, list) = call(&router, Method::GET, "/api/drafts", &headers, None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(list[0].get("snapshot").is_none());
    assert_eq!(list[0]["summary"]["rows"], 1);
    assert_eq!(list[0]["summary"]["width_mm"], 60);
    assert_eq!(list[0]["summary"]["height_mm"], 24);
    body["revision"] = json!(1);
    body["snapshot"]["dataset"]["data"]["rows"][0][0] = json!("000002");
    assert_eq!(
        call(&router, Method::PUT, &path, &headers, Some(body.clone()))
            .await
            .2["revision"],
        2
    );
    let (replay_status, _, replay) =
        call(&router, Method::PUT, &path, &headers, Some(body.clone())).await;
    assert_eq!(replay_status, StatusCode::OK);
    assert_eq!(
        replay["revision"], 2,
        "a lost update response must not create another revision"
    );
    body["snapshot"]["dataset"]["data"]["rows"][0][0] = json!("must not overwrite");
    assert_eq!(
        call(&router, Method::PUT, &path, &headers, Some(body))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let current = call(&router, Method::GET, &path, &headers, None).await.2;
    assert_eq!(
        current["snapshot"]["dataset"]["data"]["rows"][0],
        json!(["000002", "引号\"\n下一行"])
    );
    assert_eq!(
        call(
            &router,
            Method::DELETE,
            &format!("{path}?revision=1"),
            &headers,
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &router,
            Method::DELETE,
            &format!("{path}?revision=2"),
            &headers,
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&router, Method::GET, &path, &headers, None).await.0,
        StatusCode::NOT_FOUND
    );
    let invalid = json!({"name":"失效","snapshot":{"document":doc(),"dataset":{"data":{"columns":["编号"],"rows":[[123]]}}},"revision":0});
    assert_eq!(
        call(&router, Method::PUT, &path, &headers, Some(invalid))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn plain_http_login_from_other_hosts_is_an_explicit_opt_in_and_stays_same_origin() {
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: true,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let router = api::router(state.clone());
    let lan = [
        ("host", "192.0.2.10:8080"),
        ("origin", "http://192.0.2.10:8080"),
    ];
    let key = Some(json!({"access_key":state.config.token}));
    let (status, headers, data) =
        call(&router, Method::POST, "/auth/login", &lan, key.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.starts_with("lp_local_session="), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Strict"));
    assert!(!set_cookie.contains("Secure"));
    let cookie = set_cookie.split(';').next().unwrap().to_owned();
    let csrf = data["csrf_token"].as_str().unwrap().to_owned();

    // The session works for writes from the same page, and only from it.
    let mut same = lan.to_vec();
    same.extend([("cookie", cookie.as_str()), ("x-csrf-token", csrf.as_str())]);
    let (logout_foreign, _, _) = call(
        &router,
        Method::POST,
        "/auth/logout",
        &[
            ("host", "192.0.2.10:8080"),
            ("origin", "http://other.example.test"),
            ("cookie", cookie.as_str()),
            ("x-csrf-token", csrf.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(logout_foreign, StatusCode::FORBIDDEN);
    let (session, _, _) = call(&router, Method::GET, "/auth/session", &same, None).await;
    assert_eq!(session, StatusCode::OK);

    // A page on another origin cannot log in, with or without the browser's cross-site marker.
    for extra in [None, Some(("sec-fetch-site", "cross-site"))] {
        let mut foreign = vec![
            ("host", "192.0.2.10:8080"),
            ("origin", "http://other.example.test"),
        ];
        foreign.extend(extra);
        let (denied, _, _) =
            call(&router, Method::POST, "/auth/login", &foreign, key.clone()).await;
        assert_eq!(denied, StatusCode::FORBIDDEN);
    }
}
