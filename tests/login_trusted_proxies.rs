//! Regression tests for trusted-proxy client IP extraction in login and Bearer rate limiting.
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
};
use label_printer_platform::{
    AppState,
    agent::rate_limit::ENROLL_SOURCE_LIMIT,
    api,
    auth::{LOGIN_GLOBAL_LIMIT, LOGIN_SOURCE_LIMIT},
    config::Config,
};
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use tower::ServiceExt;

fn make_state(trusted_proxies: Option<&str>) -> AppState {
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token,
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: Some("https://labels.example.test".into()),
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    if let Some(raw) = trusted_proxies {
        state
            .sessions
            .set_trusted_proxies(Config::parse_trusted_proxies(Some(raw)).unwrap());
    }
    state
}

async fn post_login(router: &Router, peer: IpAddr, xff: &[&str], access_key: &str) -> StatusCode {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri("/auth/login")
        .header("host", "labels.example.test")
        .header("origin", "https://labels.example.test")
        .header("content-type", "application/json");
    for val in xff {
        builder = builder.header("x-forwarded-for", *val);
    }
    let mut req = builder
        .body(Body::from(json!({"access_key": access_key}).to_string()))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 41234)));
    router.clone().oneshot(req).await.unwrap().status()
}

async fn get_bearer(router: &Router, peer: IpAddr, xff: &[&str], token: &str) -> StatusCode {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/api/overview")
        .header("host", "labels.example.test")
        .header("authorization", format!("Bearer {token}"));
    for val in xff {
        builder = builder.header("x-forwarded-for", *val);
    }
    let mut req = builder.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 41235)));
    router.clone().oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn default_empty_trusted_proxies_ignores_forged_forwarded_headers() {
    let state = make_state(None);
    let router = api::router(state.clone());
    let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    // Rotating X-Forwarded-For values must have no effect when LP_TRUSTED_PROXIES is unset.
    for i in 0..LOGIN_SOURCE_LIMIT {
        let fake_ip = format!("203.0.113.{}", i + 1);
        assert_eq!(
            post_login(&router, peer, &[&fake_ip], "wrong-key").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post_login(&router, peer, &["203.0.113.200"], &state.config.token).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn trusted_proxy_separates_clients_and_preserves_global_limit_and_bearer_parity() {
    let state = make_state(Some("192.0.2.0/24, 2001:db8:1::/48"));
    let router = api::router(state.clone());
    let gateway_v4 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    let gateway_v6 = IpAddr::V6("2001:db8:1::2".parse::<Ipv6Addr>().unwrap());

    // Attacker A behind gateway exhausts the per-source cap (10).
    for _ in 0..LOGIN_SOURCE_LIMIT {
        assert_eq!(
            post_login(&router, gateway_v4, &["203.0.113.10"], "wrong-key").await,
            StatusCode::UNAUTHORIZED
        );
    }
    // Attacker A is blocked for both login (including IPv4-mapped form) and Bearer auth.
    assert_eq!(
        post_login(&router, gateway_v4, &["203.0.113.10"], &state.config.token).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        post_login(
            &router,
            gateway_v4,
            &["::ffff:203.0.113.10"],
            &state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        get_bearer(&router, gateway_v4, &["203.0.113.10"], &state.config.token).await,
        StatusCode::TOO_MANY_REQUESTS
    );

    // Admin B behind the same gateway logs in and calls Bearer API unaffected.
    assert_eq!(
        post_login(&router, gateway_v4, &["203.0.113.20"], &state.config.token).await,
        StatusCode::OK
    );
    assert_eq!(
        get_bearer(&router, gateway_v4, &["203.0.113.20"], &state.config.token).await,
        StatusCode::OK
    );

    // IPv6 gateway separates IPv6 clients independently too.
    for _ in 0..LOGIN_SOURCE_LIMIT {
        assert_eq!(
            post_login(&router, gateway_v6, &["2001:db8:2::1"], "wrong-v6").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post_login(&router, gateway_v6, &["2001:db8:2::1"], &state.config.token).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        post_login(&router, gateway_v6, &["2001:db8:2::2"], &state.config.token).await,
        StatusCode::OK
    );

    // Global cap (30/min) is still enforced across distinct clients behind the gateway.
    // 20 failures already recorded (10 from 203.0.113.10 + 10 from 2001:db8:2::1).
    let remaining_global = LOGIN_GLOBAL_LIMIT - 2 * LOGIN_SOURCE_LIMIT;
    for i in 0..remaining_global {
        let client = format!("198.51.100.{}", i + 1);
        assert_eq!(
            post_login(&router, gateway_v4, &[&client], "wrong-global").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post_login(&router, gateway_v4, &["203.0.113.99"], &state.config.token).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn untrusted_peer_ignores_forwarded_header_even_when_trusted_proxies_configured() {
    let state = make_state(Some("192.0.2.0/24"));
    let router = api::router(state.clone());
    let untrusted_peer = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 5));
    let gateway = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    // Untrusted peer tries to impersonate admin (203.0.113.20) and rotating IPs.
    for i in 0..LOGIN_SOURCE_LIMIT {
        let spoofed = if i == 0 {
            "203.0.113.20".to_owned()
        } else {
            format!("203.0.113.{}", 50 + i)
        };
        assert_eq!(
            post_login(&router, untrusted_peer, &[&spoofed], "wrong-untrusted").await,
            StatusCode::UNAUTHORIZED
        );
    }
    // Untrusted peer itself is blocked despite supplying another forged X-Forwarded-For.
    assert_eq!(
        post_login(
            &router,
            untrusted_peer,
            &["203.0.113.250"],
            &state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Real admin arriving via the trusted gateway was NOT polluted by the untrusted peer.
    assert_eq!(
        post_login(&router, gateway, &["203.0.113.20"], &state.config.token).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn multi_address_forwarded_header_uses_rightmost_untrusted_hop_and_handles_edge_cases() {
    let state = make_state(Some("192.0.2.0/24, 198.51.100.5/32"));
    let router = api::router(state.clone());
    let gateway = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    // 1. Client prepends rotating spoofed IPs on the left; proxy appends real client IP on the right.
    // Backend walks right-to-left and extracts 203.0.113.40 every time.
    for i in 0..LOGIN_SOURCE_LIMIT {
        let xff = format!("198.51.100.{}, 203.0.113.40", 10 + i);
        assert_eq!(
            post_login(&router, gateway, &[&xff], "wrong-multi").await,
            StatusCode::UNAUTHORIZED
        );
    }
    // Real client 203.0.113.40 is blocked regardless of single or split X-Forwarded-For headers.
    assert_eq!(
        post_login(
            &router,
            gateway,
            &["198.51.100.99", "203.0.113.40"],
            &state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Multi-hop trusted proxy chain skips trusted hop 198.51.100.5 and still lands on 203.0.113.40.
    assert_eq!(
        post_login(
            &router,
            gateway,
            &["198.51.100.99, 203.0.113.40, 198.51.100.5"],
            &state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Spoofed left-hand address 198.51.100.10 was NOT penalized.
    assert_eq!(
        post_login(&router, gateway, &["198.51.100.10"], &state.config.token).await,
        StatusCode::OK
    );

    // 2. Malformed rightmost entry falls back to gateway peer instead of trusting left spoofed IP.
    let malformed_state = make_state(Some("192.0.2.0/24"));
    let malformed_router = api::router(malformed_state.clone());
    for i in 0..LOGIN_SOURCE_LIMIT {
        let xff = format!("198.51.100.{}, not-an-ip", 10 + i);
        assert_eq!(
            post_login(&malformed_router, gateway, &[&xff], "wrong-bad-xff").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post_login(
            &malformed_router,
            gateway,
            &["198.51.100.200, not-an-ip"],
            &malformed_state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );

    // 3. Client inside trusted CIDR (e.g. `private_ranges` LAN client with Caddy single-IP overwrite)
    // still gets per-client isolation via leftmost fallback.
    let private_state = make_state(Some("private_ranges"));
    let private_router = api::router(private_state.clone());
    let docker_gw = IpAddr::V4(Ipv4Addr::new(172, 18, 0, 2));
    let lan_a = Ipv4Addr::new(192, 168, 1, 50).to_string();
    let lan_b = Ipv4Addr::new(192, 168, 1, 51).to_string();
    for _ in 0..LOGIN_SOURCE_LIMIT {
        assert_eq!(
            post_login(&private_router, docker_gw, &[&lan_a], "wrong-lan").await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        post_login(
            &private_router,
            docker_gw,
            &[&lan_a],
            &private_state.config.token
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        post_login(
            &private_router,
            docker_gw,
            &[&lan_b],
            &private_state.config.token
        )
        .await,
        StatusCode::OK
    );
}

async fn post_enroll(router: &Router, peer: IpAddr, xff: &str) -> StatusCode {
    let body = json!({
        "pair_code": "WRONG-CODE",
        "hostname": "host.example.test",
        "os": "linux",
        "arch": "x86_64",
        "agent_version": "0.1.0",
        "transports": ["usb"],
    });
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/agents/enroll")
        .header("host", "labels.example.test")
        .header("content-type", "application/json")
        .header("x-forwarded-for", xff)
        .body(Body::from(body.to_string()))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 41236)));
    router.clone().oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn agent_enrolment_limit_counts_by_the_forwarded_client_behind_a_trusted_proxy() {
    let gateway = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    for (trusted, second_client_blocked) in [(Some("192.0.2.0/24"), false), (None, true)] {
        let router = api::router(make_state(trusted));
        let mut last = StatusCode::OK;
        for _ in 0..ENROLL_SOURCE_LIMIT {
            last = post_enroll(&router, gateway, "203.0.113.7").await;
            assert_ne!(last, StatusCode::TOO_MANY_REQUESTS);
        }
        assert_ne!(last, StatusCode::OK);
        assert_eq!(
            post_enroll(&router, gateway, "203.0.113.7").await,
            StatusCode::TOO_MANY_REQUESTS
        );
        let other = post_enroll(&router, gateway, "203.0.113.8").await;
        assert_eq!(
            other == StatusCode::TOO_MANY_REQUESTS,
            second_client_blocked,
            "trusted={trusted:?}"
        );
    }
}

#[test]
fn public_compose_and_caddyfile_wire_trusted_proxies_and_overwrite_forwarded_for() {
    let caddyfile = include_str!("../deploy/caddy/Caddyfile");
    assert!(
        caddyfile.contains("header_up X-Forwarded-For {remote_host}"),
        "Caddyfile must overwrite X-Forwarded-For with {{remote_host}}"
    );
    assert!(
        !caddyfile.contains("header_up +X-Forwarded-For"),
        "Caddyfile must not append to client-supplied X-Forwarded-For"
    );

    let compose = include_str!("../compose.public.yaml");
    let line = compose
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("LP_TRUSTED_PROXIES:"))
        .expect("compose.public.yaml must configure LP_TRUSTED_PROXIES");
    let default_val = line
        .split_once(":-")
        .and_then(|(_, rest)| rest.split('}').next())
        .expect("compose.public.yaml LP_TRUSTED_PROXIES must have a default value");
    let parsed = Config::parse_trusted_proxies(Some(default_val)).unwrap();
    assert!(!parsed.is_empty());
    assert!(parsed.contains(IpAddr::V4(Ipv4Addr::new(172, 18, 0, 2))));
    assert!(parsed.contains(IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2))));
}
