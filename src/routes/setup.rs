use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use askama::Template;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::auth::{
    build_session_cookie, generate_session_token, hash_password, hash_session_token,
};
use crate::db::{recovery, sessions, settings};
use crate::error::AppError;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{NavState, RecoveryCodesTemplate, SetupTemplate};

#[derive(Deserialize)]
pub struct SetupForm {
    pub site_name: String,
    pub site_description: Option<String>,
    pub allow_registration: Option<String>,
    pub allow_comments: Option<String>,
    pub username: String,
    pub email: String,
    pub password: String,
    pub password_confirm: String,
}

pub async fn setup_redirect_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if state.setup_completed.load(Ordering::Acquire) {
        return next.run(req).await;
    }
    let path = req.uri().path();
    if path == "/setup" || path == "/health" || path.starts_with("/static/") {
        return next.run(req).await;
    }
    Redirect::to("/setup").into_response()
}

fn validate_username(username: &str) -> Result<(), String> {
    let len = username.len();
    if !(3..=32).contains(&len) {
        return Err("O usuário deve ter entre 3 e 32 caracteres.".to_string());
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

pub async fn setup_page(State(state): State<AppState>) -> Result<Response, AppError> {
    if settings::is_setup_completed(&state.pool).await? {
        state.setup_completed.store(true, Ordering::Release);
        return Ok(Redirect::to("/").into_response());
    }
    let html = SetupTemplate {
        title: "Configuração inicial — SaveHub",
        current_user_name: None,
        current_user_is_admin: false,
        allow_registration: false,
        current_path: "/setup",
        error_message: None,
        site_name: "SaveHub".to_string(),
        site_description: "Arquivo self-hosted de saves de jogos.".to_string(),
        username: String::new(),
        email: String::new(),
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn setup_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    axum::extract::Form(form): axum::extract::Form<SetupForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "setup", 5, Duration::from_secs(60))?;

    if settings::is_setup_completed(&state.pool).await? {
        state.setup_completed.store(true, Ordering::Release);
        return Err(AppError::NotFound(
            "A configuração inicial já foi concluída.".to_string(),
        ));
    }

    let site_name = form.site_name.trim().to_string();
    let site_description = form
        .site_description
        .as_deref()
        .unwrap_or("Arquivo self-hosted de saves de jogos.")
        .trim()
        .to_string();
    let username = form.username.trim().to_string();
    let email = form.email.trim().to_ascii_lowercase();
    let allow_registration = form.allow_registration.is_some();
    let allow_comments = form.allow_comments.is_some();

    let current_site = settings::get_settings(&state.pool).await?;

    let err_msg = if site_name.is_empty() || site_name.chars().count() > 60 {
        Some("O nome da instância deve ter entre 1 e 60 caracteres.".to_string())
    } else if site_description.chars().count() > 240 {
        Some("A descrição deve ter no máximo 240 caracteres.".to_string())
    } else if let Err(msg) = validate_username(&username) {
        Some(msg)
    } else if moderation::contains_blocked_word_identifier(
        &username,
        current_site.profanity_filter_enabled,
        &current_site.blocked_words,
    ) {
        Some(moderation::blocked_field_message("Usuário"))
    } else if moderation::contains_blocked_word_text(
        &site_name,
        current_site.profanity_filter_enabled,
        &current_site.blocked_words,
    ) {
        Some(moderation::blocked_field_message("Nome da instância"))
    } else if moderation::contains_blocked_word_text(
        &site_description,
        current_site.profanity_filter_enabled,
        &current_site.blocked_words,
    ) {
        Some(moderation::blocked_field_message("Descrição"))
    } else if let Err(msg) = validate_email(&email) {
        Some(msg)
    } else if form.password.len() < 10 {
        Some("A senha do Admin Master deve ter pelo menos 10 caracteres.".to_string())
    } else if form.password.len() > 128 {
        Some("A senha deve ter no máximo 128 caracteres.".to_string())
    } else if form.password != form.password_confirm {
        Some("As senhas não conferem.".to_string())
    } else {
        None
    };

    if let Some(msg) = err_msg {
        let html = SetupTemplate {
            title: "Configuração inicial — SaveHub",
            current_user_name: None,
            current_user_is_admin: false,
            allow_registration: false,
            current_path: "/setup",
            error_message: Some(msg),
            site_name,
            site_description,
            username,
            email,
        }
        .render()?;
        return Ok((StatusCode::BAD_REQUEST, Html(html)).into_response());
    }

    let password_hash = hash_password(form.password).await?;
    let params = settings::SetupParams {
        site_name: &site_name,
        site_description: &site_description,
        allow_registration,
        allow_comments,
        username: &username,
        email: &email,
        password_hash: &password_hash,
    };
    let Some(master_id) = settings::complete_setup(&state.pool, &params).await? else {
        state.setup_completed.store(true, Ordering::Release);
        return Err(AppError::Conflict(
            "A configuração inicial já foi concluída por outra requisição.".to_string(),
        ));
    };

    state.setup_completed.store(true, Ordering::Release);
    let codes = recovery::regenerate_codes(&state.pool, master_id).await?;

    let token = generate_session_token();
    let session_hash = hash_session_token(&token);
    sessions::create_session(
        &state.pool,
        &session_hash,
        master_id,
        state.config.session_ttl_days,
    )
    .await?;

    let max_age_secs = state.config.session_ttl_days * 86_400;
    let cookie = build_session_cookie(&token, max_age_secs, state.config.cookie_secure);

    let nav = NavState {
        current_user_name: Some(&username),
        current_user_is_admin: true,
        allow_registration,
        current_path: "/setup",
    };
    let html = RecoveryCodesTemplate {
        title: "Códigos de recuperação — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        heading: "Configuração concluída — salve seus códigos de recuperação",
        subtitle: "Sua conta Admin Master está pronta. Guarde estes 8 códigos em um local seguro — cada código pode ser usado uma única vez caso você esqueça a senha.",
        codes,
        continue_url: "/admin".to_string(),
        continue_label: "Ir para o painel Admin",
    }
    .render()?;

    let mut resp = Html(html).into_response();
    resp.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(resp)
}
