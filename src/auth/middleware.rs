use axum::extract::{FromRequestParts, Request, State};
use axum::http::header;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use uuid::Uuid;

use crate::auth::{extract_session_cookie, hash_session_token};
use crate::db::sessions;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub role: String,
    pub is_master: bool,
    pub avatar_path: Option<String>,
    pub bio: String,
    pub show_email: bool,
    pub show_join_date: bool,
    pub show_saves: bool,
    pub profile_public: bool,
}

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.role == "admin" || self.is_master
    }
}

pub struct OptionalUser(pub Option<CurrentUser>);

impl FromRequestParts<AppState> for OptionalUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(token) = extract_session_cookie(&parts.headers) else {
            return Ok(Self(None));
        };
        let session_id = hash_session_token(&token);
        let user = sessions::find_user_by_session(&state.pool, &session_id).await?;
        Ok(Self(user))
    }
}

pub struct AuthUser(pub CurrentUser);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        match OptionalUser::from_request_parts(parts, state).await {
            Ok(OptionalUser(Some(user))) => Ok(Self(user)),
            Ok(OptionalUser(None)) => {
                if is_htmx_request(&parts.headers) {
                    let mut resp = StatusCode::UNAUTHORIZED.into_response();
                    resp.headers_mut().insert(
                        header::HeaderName::from_static("hx-redirect"),
                        header::HeaderValue::from_static("/login"),
                    );
                    Err(resp)
                } else {
                    let target = parts
                        .uri
                        .path_and_query()
                        .map(|pq| pq.as_str())
                        .unwrap_or("/");
                    let encoded = utf8_percent_encode(target, NON_ALPHANUMERIC);
                    Err(Redirect::to(&format!("/login?next={encoded}")).into_response())
                }
            }
            Err(err) => Err(err.into_response()),
        }
    }
}

pub fn is_htmx_request(headers: &HeaderMap) -> bool {
    headers
        .get("hx-request")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

pub fn safe_next_path(raw: Option<&str>) -> String {
    let Some(path) = raw.map(str::trim) else {
        return "/".to_string();
    };
    if path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.contains('\r')
        && !path.contains('\n')
    {
        path.to_string()
    } else {
        "/".to_string()
    }
}

fn extract_host_from_url(raw: &str) -> Option<&str> {
    let after_scheme = raw.split_once("://").map(|(_, rest)| rest)?;
    let authority = after_scheme.split('/').next()?;
    if authority.is_empty() {
        None
    } else {
        Some(authority)
    }
}

pub fn same_origin_check(headers: &HeaderMap, trust_proxy_headers: bool) -> bool {
    let expected_host = if trust_proxy_headers {
        headers
            .get("x-forwarded-host")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .or_else(|| {
                headers
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
            })
    } else {
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
    };

    let Some(expected) = expected_host else {
        return true;
    };

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin == "null" {
            return false;
        }
        return extract_host_from_url(origin)
            .is_some_and(|host| host.eq_ignore_ascii_case(expected));
    }

    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) {
        return extract_host_from_url(referer)
            .is_some_and(|host| host.eq_ignore_ascii_case(expected));
    }

    // Non-browser clients (curl/health tools) omit both Origin and Referer.
    true
}

pub async fn csrf_origin_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method();
    if matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) && !same_origin_check(req.headers(), state.config.trust_proxy_headers)
    {
        return AppError::Forbidden("Origem da requisição inválida (CSRF bloqueado).".to_string())
            .into_response();
    }
    next.run(req).await
}

pub async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        header::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data:; style-src 'self'; font-src 'self'; script-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'self'",
        ),
    );
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        header::HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-opener-policy"),
        header::HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        header::HeaderValue::from_static("same-origin"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csrf_checks_origin_and_referer() {
        let mut ok_headers = HeaderMap::new();
        ok_headers.insert(header::HOST, "saves.example.com".parse().unwrap());
        ok_headers.insert(header::ORIGIN, "https://saves.example.com".parse().unwrap());
        assert!(same_origin_check(&ok_headers, false));

        let mut evil_headers = HeaderMap::new();
        evil_headers.insert(header::HOST, "saves.example.com".parse().unwrap());
        evil_headers.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!same_origin_check(&evil_headers, false));

        let mut null_origin = HeaderMap::new();
        null_origin.insert(header::HOST, "saves.example.com".parse().unwrap());
        null_origin.insert(header::ORIGIN, "null".parse().unwrap());
        assert!(!same_origin_check(&null_origin, false));
    }

    #[test]
    fn safe_next_blocks_open_redirects() {
        assert_eq!(safe_next_path(Some("/saves/new")), "/saves/new");
        assert_eq!(safe_next_path(Some("https://evil.test")), "/");
        assert_eq!(safe_next_path(Some("//evil.test")), "/");
        assert_eq!(safe_next_path(None), "/");
    }
}
