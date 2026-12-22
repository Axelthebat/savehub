use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::middleware::{AuthUser, CurrentUser};
use crate::db::{recovery, settings, users};
use crate::error::AppError;
use crate::moderation;
use crate::state::AppState;
use crate::templates::{
    AdminAuditView, AdminTemplate, AdminUserView, NavState, RecoveryCodesTemplate, format_date,
    format_date_time,
};

#[derive(Deserialize, Default)]
pub struct AdminQuery {
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct SiteSettingsForm {
    pub site_name: String,
    pub site_description: Option<String>,
    pub allow_registration: Option<String>,
    pub allow_comments: Option<String>,
    pub profanity_filter_enabled: Option<String>,
    pub blocked_words: Option<String>,
}

#[derive(Deserialize)]
pub struct RoleForm {
    pub role: String,
}

fn require_admin(user: &CurrentUser) -> Result<(), AppError> {
    if !user.is_admin() {
        return Err(AppError::Forbidden(
            "Acesso restrito a administradores.".to_string(),
        ));
    }
    Ok(())
}

pub async fn admin_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<AdminQuery>,
) -> Result<Response, AppError> {
    require_admin(&user)?;

    let (site, user_rows, audit_rows) = tokio::try_join!(
        settings::get_settings(&state.pool),
        users::list_all_for_admin(&state.pool),
        settings::list_recent_audit_logs(&state.pool, 30),
    )?;

    let status_banner = match query.status.as_deref() {
        Some("settings_saved") => Some("Configurações da instância atualizadas."),
        Some("role_updated") => Some("Permissão do usuário atualizada."),
        Some("user_banned") => Some("Usuário banido e sessões encerradas."),
        Some("user_unbanned") => Some("Banimento removido."),
        _ => None,
    };

    let nav = NavState::from_user(Some(&user), site.allow_registration, "/admin");
    let html = AdminTemplate {
        title: "Painel Admin — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        status_banner,
        site_name: site.site_name,
        site_description: site.site_description,
        site_allow_registration: site.allow_registration,
        site_allow_comments: site.allow_comments,
        site_profanity_filter_enabled: site.profanity_filter_enabled,
        blocked_words_count: moderation::count_blocked_words(&site.blocked_words),
        site_blocked_words: site.blocked_words,
        actor_id: user.id,
        actor_is_master: user.is_master,
        users: user_rows
            .into_iter()
            .map(|u| AdminUserView {
                id: u.id,
                username: u.username,
                email: u.email,
                role: u.role,
                is_master: u.is_master,
                is_banned: u.is_banned,
                created_at_human: format_date(&u.created_at),
                saves_count: u.saves_count,
            })
            .collect(),
        audit_logs: audit_rows
            .into_iter()
            .map(|a| AdminAuditView {
                action: a.action,
                actor: a.actor_username.unwrap_or_else(|| "sistema".to_string()),
                target: a.target,
                details: a.details,
                created_at_human: format_date_time(&a.created_at),
            })
            .collect(),
    }
    .render()?;

    Ok(Html(html).into_response())
}

pub async fn update_site_settings_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Form(form): Form<SiteSettingsForm>,
) -> Result<Response, AppError> {
    require_admin(&user)?;

    let site_name = form.site_name.trim();
    if site_name.is_empty() || site_name.chars().count() > 60 {
        return Err(AppError::BadRequest(
            "O nome da instância deve ter entre 1 e 60 caracteres.".to_string(),
        ));
    }
    let site_description = form.site_description.as_deref().unwrap_or("").trim();
    if site_description.chars().count() > 240 {
        return Err(AppError::BadRequest(
            "A descrição deve ter no máximo 240 caracteres.".to_string(),
        ));
    }
    let allow_registration = form.allow_registration.is_some();
    let allow_comments = form.allow_comments.is_some();
    let profanity_filter_enabled = form.profanity_filter_enabled.is_some();
    let raw_words = form.blocked_words.as_deref().unwrap_or("");
    if raw_words.len() > moderation::MAX_BLOCKED_WORDS_BYTES {
        return Err(AppError::BadRequest(
            "A lista de palavras proibidas excedeu o tamanho máximo permitido.".to_string(),
        ));
    }
    let blocked_words = moderation::normalize_blocked_words_list(raw_words);
    let words_count = moderation::count_blocked_words(&blocked_words);

    settings::update_settings(
        &state.pool,
        &settings::SiteSettingsUpdate {
            site_name,
            site_description,
            allow_registration,
            allow_comments,
            profanity_filter_enabled,
            blocked_words: &blocked_words,
        },
    )
    .await?;

    settings::log_audit(
        &state.pool,
        Some(user.id),
        "admin.settings_updated",
        site_name,
        &format!(
            "registro={allow_registration}, comentarios={allow_comments}, filtro_palavras={profanity_filter_enabled}, termos={words_count}"
        ),
    )
    .await;

    Ok(Redirect::to("/admin?status=settings_saved").into_response())
}

pub async fn update_user_role_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(target_id): Path<Uuid>,
    Form(form): Form<RoleForm>,
) -> Result<Response, AppError> {
    require_admin(&user)?;
    if !user.is_master {
        return Err(AppError::Forbidden(
            "Apenas o Admin Master pode alterar permissões de administradores.".to_string(),
        ));
    }

    let role = match form.role.as_str() {
        "admin" => "admin",
        "user" => "user",
        _ => return Err(AppError::BadRequest("Permissão inválida.".to_string())),
    };

    let Some((target_name, _, is_master, _)) =
        users::find_admin_target(&state.pool, target_id).await?
    else {
        return Err(AppError::NotFound("Usuário não encontrado.".to_string()));
    };
    if is_master {
        return Err(AppError::BadRequest(
            "A conta Admin Master não pode ser rebaixada.".to_string(),
        ));
    }

    users::set_user_role(&state.pool, target_id, role).await?;
    settings::log_audit(
        &state.pool,
        Some(user.id),
        "admin.user_role_changed",
        &target_name,
        &format!("novo_papel={role}"),
    )
    .await;

    Ok(Redirect::to("/admin?status=role_updated").into_response())
}

pub async fn toggle_user_ban_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(target_id): Path<Uuid>,
) -> Result<Response, AppError> {
    require_admin(&user)?;

    let Some((target_name, target_role, is_master, is_banned)) =
        users::find_admin_target(&state.pool, target_id).await?
    else {
        return Err(AppError::NotFound("Usuário não encontrado.".to_string()));
    };

    if is_master {
        return Err(AppError::BadRequest(
            "A conta Admin Master não pode ser banida.".to_string(),
        ));
    }
    if target_id == user.id {
        return Err(AppError::BadRequest(
            "Você não pode banir a própria conta.".to_string(),
        ));
    }
    if target_role == "admin" && !user.is_master {
        return Err(AppError::Forbidden(
            "Apenas o Admin Master pode banir outro administrador.".to_string(),
        ));
    }

    let next_ban = !is_banned;
    users::set_user_banned(&state.pool, target_id, next_ban).await?;
    let action = if next_ban {
        "admin.user_banned"
    } else {
        "admin.user_unbanned"
    };
    settings::log_audit(&state.pool, Some(user.id), action, &target_name, "").await;

    let status = if next_ban {
        "user_banned"
    } else {
        "user_unbanned"
    };
    Ok(Redirect::to(&format!("/admin?status={status}")).into_response())
}

pub async fn admin_reset_recovery_codes_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(target_id): Path<Uuid>,
) -> Result<Response, AppError> {
    require_admin(&user)?;

    let Some((target_name, target_role, is_master, _)) =
        users::find_admin_target(&state.pool, target_id).await?
    else {
        return Err(AppError::NotFound("Usuário não encontrado.".to_string()));
    };
    if (is_master || target_role == "admin") && !user.is_master && target_id != user.id {
        return Err(AppError::Forbidden(
            "Apenas o Admin Master pode gerar códigos para outro administrador.".to_string(),
        ));
    }

    let codes = recovery::regenerate_codes(&state.pool, target_id).await?;
    settings::log_audit(
        &state.pool,
        Some(user.id),
        "admin.recovery_codes_reset",
        &target_name,
        "Novos códigos de recuperação emitidos",
    )
    .await;

    let site = settings::get_settings(&state.pool).await?;
    let nav = NavState::from_user(Some(&user), site.allow_registration, "/admin");
    let subtitle = format!(
        "Envie um destes códigos de uso único para {target_name} redefinir a senha em /forgot-password. Os códigos anteriores foram invalidados."
    );
    let html = RecoveryCodesTemplate {
        title: "Códigos de recuperação emitidos — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        heading: "Novos códigos gerados",
        subtitle: &subtitle,
        codes,
        continue_url: "/admin".to_string(),
        continue_label: "Voltar ao painel Admin",
    }
    .render()?;

    Ok(Html(html).into_response())
}
