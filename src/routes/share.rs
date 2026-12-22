use askama::Template;
use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::middleware::{AuthUser, CurrentUser};
use crate::db::{saves, share_links};
use crate::error::AppError;
use crate::state::AppState;
use crate::templates::NavState;

#[derive(Deserialize)]
pub struct CreateShareForm {
    pub expiry: Option<String>,
}

#[derive(Template)]
#[template(path = "error.html")]
struct ShareGoneTemplate<'a> {
    title: &'a str,
    status_code: u16,
    heading: &'a str,
    message: &'a str,
    current_user_name: Option<&'a str>,
    current_user_is_admin: bool,
    allow_registration: bool,
    current_path: &'a str,
}

fn can_manage(user: &CurrentUser, owner_id: Uuid) -> bool {
    user.id == owner_id || user.is_admin()
}

pub async fn create_share_link_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<Uuid>,
    Form(form): Form<CreateShareForm>,
) -> Result<Response, AppError> {
    let save = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage(&user, save.user_id) {
        return Err(AppError::Forbidden(
            "Apenas o autor ou um admin pode gerar links curtos para este save.".to_string(),
        ));
    }

    let expiry = share_links::ShareExpiry::from_input(form.expiry.as_deref().unwrap_or("never"));
    let created = share_links::create_share_link(&state.pool, id, user.id, expiry).await?;

    Ok(Redirect::to(&format!("/saves/{id}?status=shared&share={}", created.code)).into_response())
}

pub async fn revoke_share_link_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((id, link_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, AppError> {
    let save = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage(&user, save.user_id) {
        return Err(AppError::Forbidden(
            "Apenas o autor ou um admin pode revogar links deste save.".to_string(),
        ));
    }

    share_links::delete_for_save(&state.pool, id, link_id).await?;
    Ok(Redirect::to(&format!("/saves/{id}?status=share_revoked")).into_response())
}

pub async fn resolve_share_link(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Response, AppError> {
    if !share_links::is_valid_share_code(&code) {
        return render_gone(&state);
    }

    let Some(save_id) = share_links::consume_active_link(&state.pool, &code).await? else {
        return render_gone(&state);
    };

    Ok(Redirect::to(&format!("/saves/{save_id}")).into_response())
}

pub async fn resolve_share_download(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Response, AppError> {
    if !share_links::is_valid_share_code(&code) {
        return render_gone(&state);
    }

    let Some(save_id) = share_links::consume_active_link(&state.pool, &code).await? else {
        return render_gone(&state);
    };

    Ok(Redirect::to(&format!("/saves/{save_id}/download")).into_response())
}

fn render_gone(state: &AppState) -> Result<Response, AppError> {
    let nav = NavState::from_user(None, state.config.allow_registration, "");
    let html = ShareGoneTemplate {
        title: "Link expirado — SaveHub",
        status_code: 410,
        heading: "Link indisponível",
        message: "Este link de compartilhamento expirou, foi revogado ou não existe.",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
    }
    .render()?;
    Ok((StatusCode::GONE, Html(html)).into_response())
}
