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
use crate::db::{recovery, sessions, settings, users};
use crate::error::AppError;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{
    ForgotPasswordTemplate, LoginTemplate, NavState, RecoveryCodesTemplate, RegisterTemplate,
};

#[derive(Deserialize)]
pub struct LoginQuery {
    pub next: Option<String>,
    pub status: Option<String>,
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
    pub website: Option<String>, // honeypot
}

#[derive(Deserialize)]
pub struct ForgotPasswordForm {
    pub identifier: String,
    pub recovery_code: String,
    pub new_password: String,
    pub new_password_confirm: String,
    pub website: Option<String>, // honeypot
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
    let site = settings::get_settings(&state.pool).await?;
    let next = safe_next_path(query.next.as_deref());
    let status_banner = match query.status.as_deref() {
        Some("recovered") => Some("Senha redefinida com sucesso. Faça login com a nova senha."),
        _ => None,
    };
    let nav = NavState::from_user(None, site.allow_registration, "/login");
    let html = LoginTemplate {
        title: "Entrar — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        status_banner,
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

    let site = settings::get_settings(&state.pool).await?;
    let identifier = form.identifier.trim().to_string();
    let next = safe_next_path(form.next.as_deref());

    if identifier.is_empty() || form.password.is_empty() || form.password.len() > 128 {
        return render_login_error(
            site.allow_registration,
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
            site.allow_registration,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou senha inválidos.",
            identifier,
            next,
        );
    };

    if !verify_password(form.password, user.password_hash).await {
        return render_login_error(
            site.allow_registration,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou senha inválidos.",
            identifier,
            next,
        );
    }

    if user.is_banned {
        return render_login_error(
            site.allow_registration,
            StatusCode::FORBIDDEN,
            "Esta conta está suspensa por um administrador.",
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
    allow_registration: bool,
    status: StatusCode,
    msg: &str,
    identifier: String,
    next: String,
) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, allow_registration, "/login");
    let html = LoginTemplate {
        title: "Entrar — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        status_banner: None,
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
    let site = settings::get_settings(&state.pool).await?;
    if !site.allow_registration {
        return Err(AppError::Forbidden(
            "O cadastro público está desativado nesta instância.".to_string(),
        ));
    }
    if user.is_some() {
        return Ok(Redirect::to("/").into_response());
    }
    let nav = NavState::from_user(None, site.allow_registration, "/register");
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
    let site = settings::get_settings(&state.pool).await?;
    if !site.allow_registration {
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

    // Honeypot anti-bot
    if form
        .website
        .as_deref()
        .is_some_and(|w| !w.trim().is_empty())
    {
        return Err(AppError::BadRequest("Requisição inválida.".to_string()));
    }

    let username = form.username.trim().to_string();
    let email = form.email.trim().to_ascii_lowercase();

    if let Err(msg) = validate_username(&username) {
        return render_register_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            &msg,
            username,
            email,
        );
    }
    if moderation::contains_blocked_word_identifier(
        &username,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            None,
            "moderation.blocked",
            "register.username",
            "termo bloqueado pelo filtro",
        )
        .await;
        return render_register_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            &moderation::blocked_field_message("Usuário"),
            username,
            email,
        );
    }
    if let Err(msg) = validate_email(&email) {
        return render_register_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            &msg,
            username,
            email,
        );
    }
    if form.password.len() < 8 {
        return render_register_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            "A senha deve ter pelo menos 8 caracteres.",
            username,
            email,
        );
    }
    if form.password.len() > 128 {
        return render_register_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            "A senha deve ter no máximo 128 caracteres.",
            username,
            email,
        );
    }
    if form.password != form.password_confirm {
        return render_register_error(
            site.allow_registration,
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
            return render_register_error(
                site.allow_registration,
                StatusCode::CONFLICT,
                &msg,
                username,
                email,
            );
        }
        Err(err) => return Err(err),
    };

    let codes = recovery::regenerate_codes(&state.pool, user.id).await?;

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

    let nav = NavState {
        current_user_name: Some(&user.username),
        current_user_is_admin: false,
        allow_registration: site.allow_registration,
        current_path: "/register",
    };
    let html = RecoveryCodesTemplate {
        title: "Salve seus códigos de recuperação — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        heading: "Conta criada — guarde seus códigos de recuperação",
        subtitle: "Cada código abaixo permite redefinir sua senha uma única vez se você esquecer o acesso. Eles não serão exibidos novamente.",
        codes,
        continue_url: "/".to_string(),
        continue_label: "Ir para o catálogo",
    }
    .render()?;

    let mut resp = Html(html).into_response();
    resp.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(resp)
}

fn render_register_error(
    allow_registration: bool,
    status: StatusCode,
    msg: &str,
    username: String,
    email: String,
) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, allow_registration, "/register");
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

pub async fn forgot_password_page(State(state): State<AppState>) -> Result<Response, AppError> {
    let site = settings::get_settings(&state.pool).await?;
    let nav = NavState::from_user(None, site.allow_registration, "/forgot-password");
    let html = ForgotPasswordTemplate {
        title: "Recuperar conta — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: None,
        identifier: String::new(),
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn forgot_password_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<ForgotPasswordForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "forgot_password", 5, Duration::from_secs(60))?;

    if form
        .website
        .as_deref()
        .is_some_and(|w| !w.trim().is_empty())
    {
        return Err(AppError::BadRequest("Requisição inválida.".to_string()));
    }

    let site = settings::get_settings(&state.pool).await?;
    let identifier = form.identifier.trim().to_string();

    if form.new_password.len() < 8 || form.new_password.len() > 128 {
        return render_forgot_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            "A nova senha deve ter entre 8 e 128 caracteres.",
            identifier,
        );
    }
    if form.new_password != form.new_password_confirm {
        return render_forgot_error(
            site.allow_registration,
            StatusCode::BAD_REQUEST,
            "As senhas não conferem.",
            identifier,
        );
    }

    let Some(user) = users::find_by_login_identifier(&state.pool, &identifier).await? else {
        dummy_verify_password(form.new_password).await;
        return render_forgot_error(
            site.allow_registration,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou código de recuperação inválido.",
            identifier,
        );
    };

    let new_hash = hash_password(form.new_password).await?;
    let ok = recovery::consume_code_and_reset_password(
        &state.pool,
        user.id,
        &form.recovery_code,
        &new_hash,
    )
    .await?;

    if !ok {
        return render_forgot_error(
            site.allow_registration,
            StatusCode::UNAUTHORIZED,
            "Usuário/e-mail ou código de recuperação inválido.",
            identifier,
        );
    }

    settings::log_audit(
        &state.pool,
        Some(user.id),
        "auth.password_recovered",
        &user.username,
        "Senha redefinida via código de recuperação; sessões encerradas",
    )
    .await;

    Ok(Redirect::to("/login?status=recovered").into_response())
}

fn render_forgot_error(
    allow_registration: bool,
    status: StatusCode,
    msg: &str,
    identifier: String,
) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, allow_registration, "/forgot-password");
    let html = ForgotPasswordTemplate {
        title: "Recuperar conta — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        error_message: Some(msg.to_string()),
        identifier,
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

pub async fn profile_redirect(AuthUser(user): AuthUser) -> Redirect {
    Redirect::to(&format!("/u/{}", user.username))
}
