use std::net::SocketAddr;
use std::time::Duration;

use askama::Template;
use axum::extract::{ConnectInfo, Form, Multipart, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;

use crate::auth::middleware::AuthUser;
use crate::auth::{extract_session_cookie, hash_password, hash_session_token, verify_password};
use crate::db::{recovery, sessions, settings, users};
use crate::error::AppError;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{NavState, RecoveryCodesTemplate, SettingsTemplate, avatar_url_from_opt};
use crate::uploads::{
    TempFilesGuard, is_safe_storage_filename, remove_file_if_exists, stream_image_file,
};

#[derive(Deserialize, Default)]
pub struct SettingsQuery {
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct ProfileSettingsForm {
    pub email: String,
    pub bio: Option<String>,
    pub show_email: Option<String>,
    pub show_join_date: Option<String>,
    pub show_saves: Option<String>,
    pub profile_public: Option<String>,
}

#[derive(Deserialize)]
pub struct ChangePasswordForm {
    pub current_password: String,
    pub new_password: String,
    pub new_password_confirm: String,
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

pub async fn settings_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<SettingsQuery>,
) -> Result<Response, AppError> {
    let (site, unused_codes, active_sessions) = tokio::try_join!(
        settings::get_settings(&state.pool),
        recovery::count_unused_codes(&state.pool, user.id),
        sessions::count_user_sessions(&state.pool, user.id),
    )?;

    let status_banner = match query.status.as_deref() {
        Some("profile_saved") => Some("Configurações de perfil e privacidade salvas."),
        Some("avatar_updated") => Some("Avatar atualizado."),
        Some("avatar_removed") => Some("Avatar removido."),
        Some("password_changed") => {
            Some("Senha alterada e outras sessões encerradas por segurança.")
        }
        Some("sessions_revoked") => Some("Todas as outras sessões foram encerradas."),
        _ => None,
    };

    let nav = NavState::from_user(Some(&user), site.allow_registration, "/settings");
    let html = SettingsTemplate {
        title: "Configurações da conta — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        status_banner,
        error_message: None,
        username: &user.username,
        user_initials: crate::templates::game_initials(&user.username),
        email: &user.email,
        bio: &user.bio,
        avatar_url: avatar_url_from_opt(user.avatar_path.clone()),
        show_email: user.show_email,
        show_join_date: user.show_join_date,
        show_saves: user.show_saves,
        profile_public: user.profile_public,
        unused_recovery_codes: unused_codes,
        active_sessions,
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn update_profile_settings_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Form(form): Form<ProfileSettingsForm>,
) -> Result<Response, AppError> {
    let email = form.email.trim().to_ascii_lowercase();
    if let Err(msg) = validate_email(&email) {
        return Err(AppError::BadRequest(msg));
    }
    let bio = form.bio.as_deref().unwrap_or("").trim();
    if bio.chars().count() > 1000 {
        return Err(AppError::BadRequest(
            "A biografia deve ter no máximo 1.000 caracteres.".to_string(),
        ));
    }
    let site = settings::get_settings(&state.pool).await?;
    if moderation::contains_blocked_word_text(
        bio,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            "profile.bio",
            "termo bloqueado pelo filtro",
        )
        .await;
        return Err(AppError::BadRequest(moderation::blocked_field_message(
            "Biografia",
        )));
    }

    let params = users::ProfileSettingsUpdate {
        user_id: user.id,
        email: &email,
        bio,
        show_email: form.show_email.is_some(),
        show_join_date: form.show_join_date.is_some(),
        show_saves: form.show_saves.is_some(),
        profile_public: form.profile_public.is_some(),
    };
    users::update_profile_settings(&state.pool, &params).await?;

    Ok(Redirect::to("/settings?status=profile_saved").into_response())
}

pub async fn upload_avatar_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "avatar", 10, Duration::from_secs(60))?;

    let mut guard = TempFilesGuard::new();
    let avatars_dir = state.config.avatars_dir();
    let max_avatar_bytes = state.config.max_image_size_bytes.min(5 * 1024 * 1024);
    let mut uploaded_name: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Upload inválido: {e}")))?
    {
        if field.name() == Some("avatar") && field.file_name().is_some_and(|n| !n.trim().is_empty())
        {
            let img = stream_image_file(field, &avatars_dir, max_avatar_bytes, &mut guard).await?;
            uploaded_name = Some(img.stored_filename);
            break;
        }
    }

    let Some(filename) = uploaded_name else {
        return Err(AppError::BadRequest(
            "Selecione uma imagem .png, .jpg ou .webp para o avatar.".to_string(),
        ));
    };

    let previous = users::update_avatar(&state.pool, user.id, Some(&filename)).await?;
    guard.commit();

    if let Some(old) = previous
        && is_safe_storage_filename(&old)
    {
        remove_file_if_exists(&avatars_dir.join(old)).await;
    }

    Ok(Redirect::to("/settings?status=avatar_updated").into_response())
}

pub async fn delete_avatar_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Response, AppError> {
    let previous = users::update_avatar(&state.pool, user.id, None).await?;
    if let Some(old) = previous
        && is_safe_storage_filename(&old)
    {
        remove_file_if_exists(&state.config.avatars_dir().join(old)).await;
    }
    Ok(Redirect::to("/settings?status=avatar_removed").into_response())
}

pub async fn change_password_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<ChangePasswordForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "change_password", 10, Duration::from_secs(60))?;

    if form.new_password.len() < 8 || form.new_password.len() > 128 {
        return Err(AppError::BadRequest(
            "A nova senha deve ter entre 8 e 128 caracteres.".to_string(),
        ));
    }
    if form.new_password != form.new_password_confirm {
        return Err(AppError::BadRequest(
            "A confirmação da nova senha não confere.".to_string(),
        ));
    }

    let Some(stored_hash) = users::find_password_hash(&state.pool, user.id).await? else {
        return Err(AppError::NotFound("Usuário não encontrado.".to_string()));
    };
    if !verify_password(form.current_password, stored_hash).await {
        return Err(AppError::Unauthorized("Senha atual incorreta.".to_string()));
    }

    let current_sid = extract_session_cookie(&headers).map(|t| hash_session_token(&t));
    let new_hash = hash_password(form.new_password).await?;
    users::update_password(&state.pool, user.id, &new_hash, current_sid.as_deref()).await?;
    settings::log_audit(
        &state.pool,
        Some(user.id),
        "auth.password_changed",
        &user.username,
        "Outras sessões revogadas",
    )
    .await;

    Ok(Redirect::to("/settings?status=password_changed").into_response())
}

pub async fn regenerate_recovery_codes_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "recovery_regen", 5, Duration::from_secs(60))?;

    let codes = recovery::regenerate_codes(&state.pool, user.id).await?;
    settings::log_audit(
        &state.pool,
        Some(user.id),
        "auth.recovery_codes_regenerated",
        &user.username,
        "",
    )
    .await;

    let site = settings::get_settings(&state.pool).await?;
    let nav = NavState::from_user(Some(&user), site.allow_registration, "/settings");
    let html = RecoveryCodesTemplate {
        title: "Novos códigos de recuperação — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        heading: "Novos códigos de recuperação gerados",
        subtitle: "Os códigos anteriores foram invalidados. Guarde estes 8 códigos em local seguro — eles só aparecem agora.",
        codes,
        continue_url: "/settings".to_string(),
        continue_label: "Voltar às configurações",
    }
    .render()?;

    Ok(Html(html).into_response())
}

pub async fn revoke_other_sessions_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(token) = extract_session_cookie(&headers) {
        let current_hash = hash_session_token(&token);
        sessions::delete_other_sessions(&state.pool, user.id, &current_hash).await?;
    }
    Ok(Redirect::to("/settings?status=sessions_revoked").into_response())
}
