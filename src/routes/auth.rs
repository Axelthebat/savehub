use std::net::SocketAddr;
use std::time::Duration;

use askama::Template;
use axum::extract::{ConnectInfo, Form, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::auth::middleware::{AuthUser, OptionalUser, safe_next_path};
use crate::auth::{
    build_clear_session_cookie, build_session_cookie, dummy_verify_password,
    extract_session_cookie, generate_session_token, hash_password, hash_session_token,
    verify_password,
};
use crate::db::{saves, sessions, users};
use crate::error::AppError;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{
    LoginTemplate, NavState, ProfileTemplate, RegisterTemplate, card_from_row, format_date,
};

#[derive(Deserialize)]
pub struct LoginQuery {
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginForm {
    pub identifier: String,
    pub password: String,
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct RegisterForm {
    pub username: String,
    pub email: String,
    pub password: String,
    pub password_confirm: String,
}

fn validate_username(username: &str) -> Result<(), String> {
    let len = username.len();
    if !(3..=32).contains(&len) {
        return Err("O nome de usuário deve ter entre 3 e 32 caracteres.".to_string());
    }
    if !username
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("O usuário só pode conter letras, números, '-' e '_'.".to_string());
    }
    Ok(())
}

fn validate_email(email: &str) -> Result<(), String> {
    if email.len() > 254 || email.contains(char::is_whitespace) {
        return Err("Informe um e-mail válido.".to_string());
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err("Informe um e-mail válido.".to_string());
    };
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || domain.contains('@') {
        return Err("Informe um e-mail válido.".to_string());
    }
    Ok(())
}

pub async fn login_page(
    State(state): State<AppState>,
    OptionalUser(user): OptionalUser,
    Query(query): Query<LoginQuery>,
) -> Result<Response, AppError> {
    if user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    let next = safe_next_path(query.next.as_deref());
    let nav = NavState::from_user(None, state.config.allow_registration, "/login");
    let html = LoginTemplate {
        title: "Entrar — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: None,
        identifier: String::new(),
        next,
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn login_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<LoginForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "login", 10, Duration::from_secs(60))?;

    let identifier = form.identifier.trim().to_string();
    let next = safe_next_path(form.next.as_deref());

    if identifier.is_empty() || form.password.is_empty() || form.password.len() > 128 {
        return render_login_error(
            &state,
            StatusCode::BAD_REQUEST,
            "Preencha usuário/e-mail e senha.",
            identifier,
            next,
        );
    }

    let user_opt = users::find_by_login_identifier(&state.pool, &identifier).await?;
    let Some(user) = user_opt else {
        dummy_verify_password(form.password).await;
        return render_login_error(
            &state,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou senha inválidos.",
            identifier,
            next,
        );
    };

    if !verify_password(form.password, user.password_hash).await {
        return render_login_error(
            &state,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou senha inválidos.",
            identifier,
            next,
        );
    }

    let token = generate_session_token();
    let session_hash = hash_session_token(&token);
    sessions::create_session(
        &state.pool,
        &session_hash,
        user.id,
        state.config.session_ttl_days,
    )
    .await?;

    let max_age_secs = state.config.session_ttl_days * 86_400;
    let cookie = build_session_cookie(&token, max_age_secs, state.config.cookie_secure);

    let mut resp = Redirect::to(&next).into_response();
    resp.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(resp)
}

fn render_login_error(
    state: &AppState,
    status: StatusCode,
    msg: &str,
    identifier: String,
    next: String,
) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, state.config.allow_registration, "/login");
    let html = LoginTemplate {
        title: "Entrar — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: Some(msg.to_string()),
        identifier,
        next,
    }
    .render()?;
    Ok((status, Html(html)).into_response())
}

pub async fn register_page(
    State(state): State<AppState>,
    OptionalUser(user): OptionalUser,
) -> Result<Response, AppError> {
    if !state.config.allow_registration {
        return Err(AppError::Forbidden(
            "O cadastro público está desativado nesta instância.".to_string(),
        ));
    }
    if user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    let nav = NavState::from_user(None, state.config.allow_registration, "/register");
    let html = RegisterTemplate {
        title: "Criar conta — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: None,
        username: String::new(),
        email: String::new(),
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn register_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<RegisterForm>,
) -> Result<Response, AppError> {
    if !state.config.allow_registration {
        return Err(AppError::Forbidden(
            "O cadastro público está desativado nesta instância.".to_string(),
        ));
    }

    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "register", 5, Duration::from_secs(60))?;

    let username = form.username.trim().to_string();
    let email = form.email.trim().to_ascii_lowercase();

    if let Err(msg) = validate_username(&username) {
        return render_register_error(&state, StatusCode::BAD_REQUEST, &msg, username, email);
    }
    if let Err(msg) = validate_email(&email) {
        return render_register_error(&state, StatusCode::BAD_REQUEST, &msg, username, email);
    }
    if form.password.len() < 8 {
        return render_register_error(
            &state,
            StatusCode::BAD_REQUEST,
            "A senha deve ter pelo menos 8 caracteres.",
            username,
            email,
        );
    }
    if form.password.len() > 128 {
        return render_register_error(
            &state,
            StatusCode::BAD_REQUEST,
            "A senha deve ter no máximo 128 caracteres.",
            username,
            email,
        );
    }
    if form.password != form.password_confirm {
        return render_register_error(
            &state,
            StatusCode::BAD_REQUEST,
            "As senhas não conferem.",
            username,
            email,
        );
    }

    let password_hash = hash_password(form.password).await?;
    let user = match users::create_user(&state.pool, &username, &email, &password_hash).await {
        Ok(u) => u,
        Err(AppError::Conflict(msg)) => {
            return render_register_error(&state, StatusCode::CONFLICT, &msg, username, email);
        }
        Err(err) => return Err(err),
    };

    let token = generate_session_token();
    let session_hash = hash_session_token(&token);
    sessions::create_session(
        &state.pool,
        &session_hash,
        user.id,
        state.config.session_ttl_days,
    )
    .await?;

    let max_age_secs = state.config.session_ttl_days * 86_400;
    let cookie = build_session_cookie(&token, max_age_secs, state.config.cookie_secure);

    let mut resp = Redirect::to("/").into_response();
    resp.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(resp)
}

fn render_register_error(
    state: &AppState,
    status: StatusCode,
    msg: &str,
    username: String,
    email: String,
) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, state.config.allow_registration, "/register");
    let html = RegisterTemplate {
        title: "Criar conta — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: Some(msg.to_string()),
        username,
        email,
    }
    .render()?;
    Ok((status, Html(html)).into_response())
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(token) = extract_session_cookie(&headers) {
        let session_hash = hash_session_token(&token);
        sessions::delete_session(&state.pool, &session_hash).await?;
    }
    let clear = build_clear_session_cookie(state.config.cookie_secure);
    let mut resp = Redirect::to("/").into_response();
    resp.headers_mut().append(header::SET_COOKIE, clear);
    Ok(resp)
}

pub async fn profile_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Response, AppError> {
    let user_saves = saves::list_saves_by_user(&state.pool, user.id).await?;
    let total_downloads: i64 = user_saves.iter().map(|s| s.downloads_count).sum();
    let views = user_saves.into_iter().map(card_from_row).collect();
    let nav = NavState::from_user(Some(&user), state.config.allow_registration, "/profile");
    let html = ProfileTemplate {
        title: "Meu perfil — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        username: &user.username,
        email: &user.email,
        role: &user.role,
        member_since: format_date(&user.created_at),
        saves: views,
        total_downloads,
    }
    .render()?;
    Ok(Html(html).into_response())
}
