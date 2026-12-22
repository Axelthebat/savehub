use std::net::SocketAddr;
use std::time::Duration;

use askama::Template;
use axum::extract::{ConnectInfo, Form, Path, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::middleware::{AuthUser, OptionalUser};
use crate::db::{saves, settings, social, users};
use crate::error::AppError;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{
    CommentView, NavState, PublicProfileTemplate, avatar_url_from_opt, card_from_row, format_date,
    game_initials,
};

#[derive(Deserialize)]
pub struct VoteForm {
    pub value: i16,
}

#[derive(Deserialize)]
pub struct CommentForm {
    pub body: String,
}

fn parse_vote_value(raw: i16) -> Result<i16, AppError> {
    if raw == 1 || raw == -1 {
        Ok(raw)
    } else {
        Err(AppError::BadRequest("Voto inválido.".to_string()))
    }
}

fn validate_comment_body(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest(
            "Escreva um comentário antes de enviar.".to_string(),
        ));
    }
    if trimmed.chars().count() > 2000 {
        return Err(AppError::BadRequest(
            "O comentário deve ter no máximo 2.000 caracteres.".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub async fn vote_save_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(save_id): Path<Uuid>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<VoteForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "vote", 60, Duration::from_secs(60))?;

    let val = parse_vote_value(form.value)?;
    let exists = saves::find_save_detail(&state.pool, save_id).await?;
    if exists.is_none() {
        return Err(AppError::NotFound("Save não encontrado.".to_string()));
    }

    social::toggle_save_vote(&state.pool, save_id, user.id, val).await?;
    Ok(Redirect::to(&format!("/saves/{save_id}#votes")).into_response())
}

pub async fn comment_save_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(save_id): Path<Uuid>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<CommentForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "comment", 15, Duration::from_secs(60))?;

    let site = settings::get_settings(&state.pool).await?;
    if !site.allow_comments && !user.is_admin() {
        return Err(AppError::Forbidden(
            "Comentários estão desativados pelo administrador.".to_string(),
        ));
    }

    let body = validate_comment_body(&form.body)?;
    if moderation::contains_blocked_word_text(
        &body,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            "save.comment",
            "termo bloqueado pelo filtro",
        )
        .await;
        return Err(AppError::BadRequest(moderation::blocked_field_message(
            "Comentário",
        )));
    }
    if saves::find_save_detail(&state.pool, save_id)
        .await?
        .is_none()
    {
        return Err(AppError::NotFound("Save não encontrado.".to_string()));
    }

    social::create_save_comment(&state.pool, save_id, user.id, &body).await?;
    Ok(Redirect::to(&format!("/saves/{save_id}#comments")).into_response())
}

pub async fn delete_save_comment_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((save_id, comment_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, AppError> {
    let save = saves::find_save_detail(&state.pool, save_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    let Some(comment_author) =
        social::find_save_comment_owner(&state.pool, save_id, comment_id).await?
    else {
        return Err(AppError::NotFound("Comentário não encontrado.".to_string()));
    };

    if comment_author != user.id && save.user_id != user.id && !user.is_admin() {
        return Err(AppError::Forbidden(
            "Você não tem permissão para excluir este comentário.".to_string(),
        ));
    }

    social::delete_save_comment(&state.pool, save_id, comment_id).await?;
    Ok(Redirect::to(&format!("/saves/{save_id}#comments")).into_response())
}

pub async fn public_profile_page(
    State(state): State<AppState>,
    OptionalUser(viewer): OptionalUser,
    Path(username): Path<String>,
) -> Result<Response, AppError> {
    let target = users::find_public_by_username(&state.pool, &username)
        .await?
        .ok_or_else(|| AppError::NotFound("Usuário não encontrado.".to_string()))?;

    let is_owner = viewer.as_ref().is_some_and(|v| v.id == target.id);
    let viewer_is_admin = viewer.as_ref().is_some_and(|v| v.is_admin());

    let site = settings::get_settings(&state.pool).await?;
    let current_path = format!("/u/{}", target.username);
    let nav = NavState::from_user(viewer.as_ref(), site.allow_registration, &current_path);

    let can_view_full = target.profile_public || is_owner || viewer_is_admin;
    let visible_email = if (target.show_email || is_owner || viewer_is_admin) && can_view_full {
        Some(target.email.clone())
    } else {
        None
    };
    let visible_join_date =
        if (target.show_join_date || is_owner || viewer_is_admin) && can_view_full {
            Some(format_date(&target.created_at))
        } else {
            None
        };

    let saves_view = if can_view_full && (target.show_saves || is_owner || viewer_is_admin) {
        saves::list_saves_by_user(&state.pool, target.id)
            .await?
            .into_iter()
            .map(card_from_row)
            .collect()
    } else {
        Vec::new()
    };
    let total_downloads: i64 = saves_view.iter().map(|s| s.downloads_count).sum();

    let votes =
        social::get_profile_votes(&state.pool, target.id, viewer.as_ref().map(|v| v.id)).await?;
    let comment_rows = if can_view_full {
        social::list_profile_comments(&state.pool, target.id).await?
    } else {
        Vec::new()
    };
    let comments: Vec<CommentView> = comment_rows
        .into_iter()
        .map(|c| {
            let can_delete =
                is_owner || viewer_is_admin || viewer.as_ref().is_some_and(|v| v.id == c.author_id);
            CommentView::from_row(c, can_delete)
        })
        .collect();

    let initials = game_initials(&target.username);
    let page_title = format!("{} — SaveHub", target.username);
    let html = PublicProfileTemplate {
        title: &page_title,
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        profile_username: &target.username,
        profile_initials: initials,
        avatar_url: avatar_url_from_opt(target.avatar_path),
        role: &target.role,
        is_master: target.is_master,
        is_banned: target.is_banned,
        is_owner,
        is_private_hidden: !can_view_full,
        is_private_owner_notice: is_owner && !target.profile_public,
        bio: if can_view_full {
            target.bio
        } else {
            String::new()
        },
        visible_email,
        visible_join_date,
        saves: saves_view,
        show_saves_section: can_view_full && (target.show_saves || is_owner || viewer_is_admin),
        total_downloads,
        likes: votes.likes,
        dislikes: votes.dislikes,
        user_vote: votes.user_vote,
        can_vote: viewer.is_some() && !is_owner,
        allow_comments: site.allow_comments && can_view_full,
        comments,
    }
    .render()?;

    Ok(Html(html).into_response())
}

pub async fn vote_profile_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(username): Path<String>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<VoteForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "vote", 60, Duration::from_secs(60))?;

    let val = parse_vote_value(form.value)?;
    let target = users::find_public_by_username(&state.pool, &username)
        .await?
        .ok_or_else(|| AppError::NotFound("Usuário não encontrado.".to_string()))?;

    social::toggle_profile_vote(&state.pool, target.id, user.id, val).await?;
    Ok(Redirect::to(&format!("/u/{}#votes", target.username)).into_response())
}

pub async fn comment_profile_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(username): Path<String>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<CommentForm>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "comment", 15, Duration::from_secs(60))?;

    let site = settings::get_settings(&state.pool).await?;
    if !site.allow_comments && !user.is_admin() {
        return Err(AppError::Forbidden(
            "Comentários estão desativados pelo administrador.".to_string(),
        ));
    }

    let target = users::find_public_by_username(&state.pool, &username)
        .await?
        .ok_or_else(|| AppError::NotFound("Usuário não encontrado.".to_string()))?;
    if !target.profile_public && target.id != user.id && !user.is_admin() {
        return Err(AppError::Forbidden("Este perfil é privado.".to_string()));
    }

    let body = validate_comment_body(&form.body)?;
    if moderation::contains_blocked_word_text(
        &body,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            "profile.comment",
            "termo bloqueado pelo filtro",
        )
        .await;
        return Err(AppError::BadRequest(moderation::blocked_field_message(
            "Comentário",
        )));
    }
    social::create_profile_comment(&state.pool, target.id, user.id, &body).await?;
    Ok(Redirect::to(&format!("/u/{}#comments", target.username)).into_response())
}

pub async fn delete_profile_comment_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((username, comment_id)): Path<(String, Uuid)>,
) -> Result<Response, AppError> {
    let target = users::find_public_by_username(&state.pool, &username)
        .await?
        .ok_or_else(|| AppError::NotFound("Usuário não encontrado.".to_string()))?;

    let Some(comment_author) =
        social::find_profile_comment_owner(&state.pool, target.id, comment_id).await?
    else {
        return Err(AppError::NotFound("Comentário não encontrado.".to_string()));
    };

    if comment_author != user.id && target.id != user.id && !user.is_admin() {
        return Err(AppError::Forbidden(
            "Você não tem permissão para excluir este comentário.".to_string(),
        ));
    }

    social::delete_profile_comment(&state.pool, target.id, comment_id).await?;
    Ok(Redirect::to(&format!("/u/{}#comments", target.username)).into_response())
}
