//! Browser sessions are opaque, bounded and process-local. Restart revokes them.
use crate::{
    AppState,
    config::{Config, TrustedProxies},
    error::{ApiResult, AppError},
    model::now,
};
use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Request, State},
    http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{Mutex, RwLock},
    time::{Duration, Instant},
};

const TTL: i64 = 8 * 60 * 60;
pub const LOGIN_WINDOW: Duration = Duration::from_secs(60);
pub const LOGIN_SOURCE_LIMIT: usize = 10;
pub const LOGIN_GLOBAL_LIMIT: usize = 30;
const MAX_TRACKED_SOURCES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum LoginSource {
    Ip(IpAddr),
    Unknown,
}

struct ClientSource(LoginSource);

impl FromRequestParts<AppState> for ClientSource {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            state
                .sessions
                .extract_source(&parts.extensions, &parts.headers),
        ))
    }
}

fn forwarded_client_ip(headers: &HeaderMap, trusted: &TrustedProxies) -> Option<IpAddr> {
    let mut hops = Vec::new();
    for value in headers.get_all("x-forwarded-for") {
        let text = value.to_str().ok()?;
        for part in text.split(',') {
            hops.push(part.trim());
        }
    }
    if hops.is_empty() {
        return None;
    }
    let mut fallback_trusted = None;
    for raw in hops.into_iter().rev() {
        let Ok(ip) = raw.parse::<IpAddr>() else {
            // Stop at the first malformed hop from the right so an attacker cannot hide
            // behind garbage to make an untrusted left-hand entry take effect.
            return fallback_trusted;
        };
        let ip = ip.to_canonical();
        if !trusted.contains(ip) {
            return Some(ip);
        }
        fallback_trusted = Some(ip);
    }
    fallback_trusted
}

fn extract_source(
    extensions: &Extensions,
    headers: &HeaderMap,
    trusted: &TrustedProxies,
) -> LoginSource {
    let Some(peer) = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_canonical())
    else {
        return LoginSource::Unknown;
    };
    if trusted.contains(peer)
        && let Some(client_ip) = forwarded_client_ip(headers, trusted)
    {
        return LoginSource::Ip(client_ip);
    }
    LoginSource::Ip(peer)
}

#[derive(Clone)]
struct Session {
    csrf: String,
    expires_at: i64,
}
#[derive(Default)]
pub struct Sessions {
    inner: Mutex<SessionState>,
    trusted_proxies: RwLock<TrustedProxies>,
}
#[derive(Default)]
struct SessionState {
    items: HashMap<Vec<u8>, Session>,
    global_failures: VecDeque<Instant>,
    source_failures: HashMap<LoginSource, VecDeque<Instant>>,
    time_offset: Duration,
}

impl SessionState {
    fn now_instant(&self) -> Instant {
        Instant::now() + self.time_offset
    }

    fn prune_failures(&mut self, at: Instant) {
        while self
            .global_failures
            .front()
            .is_some_and(|recorded| at.saturating_duration_since(*recorded) >= LOGIN_WINDOW)
        {
            self.global_failures.pop_front();
        }
        self.source_failures.retain(|_, queue| {
            while queue
                .front()
                .is_some_and(|recorded| at.saturating_duration_since(*recorded) >= LOGIN_WINDOW)
            {
                queue.pop_front();
            }
            !queue.is_empty()
        });
    }

    fn retry_after_for(queue: &VecDeque<Instant>, at: Instant) -> u64 {
        queue
            .front()
            .map(|oldest| {
                let elapsed = at.saturating_duration_since(*oldest);
                LOGIN_WINDOW
                    .saturating_sub(elapsed)
                    .as_millis()
                    .div_ceil(1000) as u64
            })
            .unwrap_or(LOGIN_WINDOW.as_secs())
            .clamp(1, LOGIN_WINDOW.as_secs())
    }

    /// Returns `Some(retry_after_secs)` when either the per-source or global hard failure cap is
    /// reached within the active sliding window.
    fn check_rate_limit(&mut self, source: &LoginSource, at: Instant) -> Option<u64> {
        self.prune_failures(at);
        let source_wait = self
            .source_failures
            .get(source)
            .filter(|q| q.len() >= LOGIN_SOURCE_LIMIT)
            .map(|q| Self::retry_after_for(q, at));
        let global_wait = (self.global_failures.len() >= LOGIN_GLOBAL_LIMIT)
            .then(|| Self::retry_after_for(&self.global_failures, at));
        match (source_wait, global_wait) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn record_failure(&mut self, source: LoginSource, at: Instant) {
        self.global_failures.push_back(at);
        if !self.source_failures.contains_key(&source)
            && self.source_failures.len() >= MAX_TRACKED_SOURCES
            && let Some(oldest) = self
                .source_failures
                .iter()
                .min_by_key(|(_, queue)| queue.back().copied())
                .map(|(key, _)| key.clone())
        {
            self.source_failures.remove(&oldest);
        }
        self.source_failures
            .entry(source)
            .or_default()
            .push_back(at);
    }
}

fn too_many_login_attempts(retry_after: u64) -> Response {
    let header_value = HeaderValue::from_str(&retry_after.to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("60"));
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, header_value)],
        Json(json!({
            "error": "登录过于频繁，请一分钟后重试",
            "error_category": "rate_limited",
            "occurred_at": crate::error_meta::now_unix_seconds(),
        })),
    )
        .into_response()
}

fn not_logged_in() -> AppError {
    AppError::with_category(StatusCode::UNAUTHORIZED, "请登录管理平台", "not_logged_in")
}
fn session_expired() -> AppError {
    AppError::with_category(
        StatusCode::UNAUTHORIZED,
        "登录已过期，请重新登录",
        "session_expired",
    )
}
fn invalid_access_key() -> AppError {
    AppError::with_category(StatusCode::UNAUTHORIZED, "访问密钥不正确", "auth_failed")
}
fn forbidden() -> AppError {
    AppError::with_category(
        StatusCode::FORBIDDEN,
        "会话校验失败，请刷新重试",
        "auth_failed",
    )
}
fn login_origin_forbidden(config: &Config) -> AppError {
    let message = if config.public_origin.is_some() {
        "访问地址与站点配置不符"
    } else {
        "远程访问请使用加密连接"
    };
    AppError::with_category(StatusCode::FORBIDDEN, message, "auth_failed")
}
fn constant_eq(a: &str, b: &str) -> bool {
    Sha256::digest(a.as_bytes())
        .iter()
        .zip(Sha256::digest(b.as_bytes()))
        .fold(0u8, |d, (x, y)| d | (x ^ y))
        == 0
}
fn secure(config: &Config) -> bool {
    config
        .public_origin
        .as_deref()
        .is_some_and(|v| v.starts_with("https://"))
}
fn cookie_name(config: &Config) -> &'static str {
    if secure(config) {
        "__Host-lp_session"
    } else {
        "lp_local_session"
    }
}
fn has_session_cookie(headers: &HeaderMap, config: &Config) -> bool {
    let target = cookie_name(config);
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for entry in text.split(';') {
            let Some((name, raw_val)) = entry.trim().split_once('=') else {
                continue;
            };
            if name == target && !raw_val.trim().is_empty() {
                return true;
            }
        }
    }
    false
}
fn missing_or_expired_cookie(headers: &HeaderMap, config: &Config) -> AppError {
    if has_session_cookie(headers, config) {
        session_expired()
    } else {
        not_logged_in()
    }
}
fn cookie(headers: &HeaderMap, config: &Config) -> Option<String> {
    let mut found = None;
    for value in headers.get_all(header::COOKIE) {
        for entry in value.to_str().ok()?.split(';') {
            let (name, value) = entry.trim().split_once('=')?;
            if name == cookie_name(config) {
                if found.is_some()
                    || value.len() != 64
                    || !value.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return None;
                }
                found = Some(value.to_owned());
            }
        }
    }
    found
}
fn cookie_header(config: &Config, value: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{}",
        cookie_name(config),
        if secure(config) { "; Secure" } else { "" }
    ))
    .expect("fixed cookie grammar")
}
fn valid_origin(headers: &HeaderMap, config: &Config, required: bool) -> bool {
    if headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) == Some("cross-site") {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return !required;
    };
    if let Some(expected) = &config.public_origin {
        return origin == expected;
    }
    // An unconfigured installation permits browser sessions only on loopback, unless plain HTTP
    // from other hosts was switched on. Either way the request must come from the page itself.
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(url) = reqwest::Url::parse(&format!("http://{host}")) else {
        return false;
    };
    let loopback = url.host_str().is_some_and(|h| {
        h == "localhost"
            || h.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    (loopback || config.allow_http_login) && origin == url.origin().ascii_serialization()
}
impl Sessions {
    /// Configures the trusted reverse proxies allowed to supply `X-Forwarded-For` for rate limiting.
    pub fn set_trusted_proxies(&self, proxies: TrustedProxies) {
        if let Ok(mut guard) = self.trusted_proxies.write() {
            *guard = proxies;
        }
    }

    fn extract_source(&self, extensions: &Extensions, headers: &HeaderMap) -> LoginSource {
        match self.trusted_proxies.read() {
            Ok(trusted) => extract_source(extensions, headers, &trusted),
            Err(_) => extract_source(extensions, headers, &TrustedProxies::default()),
        }
    }

    /// The client address rate limits should count by: the peer, or the address a trusted proxy
    /// forwarded. `None` when the connection carries no peer address.
    pub fn client_ip(&self, extensions: &Extensions, headers: &HeaderMap) -> Option<IpAddr> {
        match self.extract_source(extensions, headers) {
            LoginSource::Ip(ip) => Some(ip),
            LoginSource::Unknown => None,
        }
    }

    /// Advances the rate-limit clock for deterministic tests without sleeping.
    #[doc(hidden)]
    pub fn advance_clock(&self, delta: Duration) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.time_offset += delta;
        }
    }

    fn lookup(&self, id: &str) -> ApiResult<Session> {
        let mut inner = self.inner.lock().map_err(|_| session_expired())?;
        inner.items.retain(|_, session| session.expires_at > now());
        inner
            .items
            .get(Sha256::digest(id.as_bytes()).as_slice())
            .cloned()
            .ok_or_else(session_expired)
    }
    fn revoke(&self, id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.items.remove(Sha256::digest(id.as_bytes()).as_slice());
        }
    }
}
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/session", get(current))
        .route("/auth/logout", post(logout))
        .layer(DefaultBodyLimit::max(2048))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    access_key: String,
}
async fn login(
    State(s): State<AppState>,
    source: ClientSource,
    headers: HeaderMap,
    Json(input): Json<Login>,
) -> ApiResult<Response> {
    if !valid_origin(&headers, &s.config, true) {
        return Err(login_origin_forbidden(&s.config));
    }
    let mut inner = s.sessions.inner.lock().map_err(|_| {
        AppError::with_category(
            StatusCode::INTERNAL_SERVER_ERROR,
            "系统内部错误，请稍后重试",
            "server_internal",
        )
    })?;
    let at = inner.now_instant();
    // Enforce hard per-source and global caps BEFORE comparing the access key so concurrent or
    // repeated guesses cannot probe the secret during the window. Rejected requests do not extend
    // the window, avoiding permanent lockout.
    if let Some(retry_after) = inner.check_rate_limit(&source.0, at) {
        return Ok(too_many_login_attempts(retry_after));
    }
    let valid_key =
        input.access_key.len() <= 256 && constant_eq(&input.access_key, &s.config.token);
    if !valid_key {
        inner.record_failure(source.0, at);
        return Err(invalid_access_key());
    }
    let time = now();
    inner.items.retain(|_, session| session.expires_at > time);
    if let Some(old) = cookie(&headers, &s.config) {
        inner
            .items
            .remove(Sha256::digest(old.as_bytes()).as_slice());
    }
    if inner.items.len() >= 128 {
        return Err(AppError::with_category(
            StatusCode::TOO_MANY_REQUESTS,
            "活跃会话已达上限，请退出其他会话",
            "rate_limited",
        ));
    }
    let id = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let csrf = uuid::Uuid::new_v4().simple().to_string();
    let expires_at = time + TTL;
    inner.items.insert(
        Sha256::digest(id.as_bytes()).to_vec(),
        Session {
            csrf: csrf.clone(),
            expires_at,
        },
    );
    Ok(([(header::SET_COOKIE,cookie_header(&s.config,&id,TTL))], Json(json!({"authenticated":true,"csrf_token":csrf,"expires_at":expires_at,"role":"administrator"}))).into_response())
}
async fn current(
    State(s): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    if !valid_origin(&headers, &s.config, false) {
        return Err(forbidden());
    }
    let id = cookie(&headers, &s.config)
        .ok_or_else(|| missing_or_expired_cookie(&headers, &s.config))?;
    let session = s.sessions.lookup(&id)?;
    Ok(Json(
        json!({"authenticated":true,"csrf_token":session.csrf,"expires_at":session.expires_at,"role":"administrator"}),
    ))
}
async fn logout(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if !valid_origin(&headers, &s.config, true) {
        return Err(forbidden());
    }
    let id = cookie(&headers, &s.config)
        .ok_or_else(|| missing_or_expired_cookie(&headers, &s.config))?;
    let session = s.sessions.lookup(&id)?;
    if !headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| constant_eq(v, &session.csrf))
    {
        return Err(forbidden());
    }
    s.sessions.revoke(&id);
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie_header(&s.config, "", 0))],
    )
        .into_response())
}
pub async fn authenticate(State(s): State<AppState>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if !valid_origin(headers, &s.config, false) {
        return forbidden().into_response();
    }
    if let Some(supplied) = headers.get(header::AUTHORIZATION) {
        let source = s.sessions.extract_source(request.extensions(), headers);
        let Ok(mut inner) = s.sessions.inner.lock() else {
            return AppError::with_category(
                StatusCode::INTERNAL_SERVER_ERROR,
                "系统内部错误，请稍后重试",
                "server_internal",
            )
            .into_response();
        };
        let at = inner.now_instant();
        if let Some(retry_after) = inner.check_rate_limit(&source, at) {
            return too_many_login_attempts(retry_after);
        }
        if !supplied
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|v| v.len() <= 256 && constant_eq(v, &s.config.token))
        {
            inner.record_failure(source, at);
            return invalid_access_key().into_response();
        }
    } else {
        let Some(id) = cookie(headers, &s.config) else {
            return missing_or_expired_cookie(headers, &s.config).into_response();
        };
        let session = match s.sessions.lookup(&id) {
            Ok(session) => session,
            Err(err) => return err.into_response(),
        };
        if request.method() != Method::GET
            && request.method() != Method::HEAD
            && (!valid_origin(headers, &s.config, true)
                || !headers
                    .get("x-csrf-token")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| constant_eq(v, &session.csrf)))
        {
            return forbidden().into_response();
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_sessions_are_revoked_and_never_extended_by_reads() {
        let sessions = Sessions::default();
        let id = "a".repeat(64);
        let key = Sha256::digest(id.as_bytes()).to_vec();
        sessions.inner.lock().unwrap().items.insert(
            key.clone(),
            Session {
                csrf: "test-only-csrf".into(),
                expires_at: now() - 1,
            },
        );
        assert!(sessions.lookup(&id).is_err());
        assert!(sessions.inner.lock().unwrap().items.is_empty());
        let expires = now() + 60;
        sessions.inner.lock().unwrap().items.insert(
            key,
            Session {
                csrf: "test-only-csrf".into(),
                expires_at: expires,
            },
        );
        let Ok(session) = sessions.lookup(&id) else {
            panic!("unexpired session rejected")
        };
        assert_eq!(session.expires_at, expires);
        sessions.revoke(&id);
        assert!(sessions.lookup(&id).is_err());
    }
}
