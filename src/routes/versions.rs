use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::extract::multipart::MultipartRejection;
use axum::extract::{ConnectInfo, Multipart, Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Redirect, Response};
use tokio::fs::File;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::auth::middleware::{AuthUser, CurrentUser};
use crate::db::{saves, settings, versions};
use crate::error::AppError;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::uploads::{
    TempFilesGuard, UploadedSaveFile, content_disposition_attachment, is_safe_storage_filename,
    stream_save_file,
};

fn can_manage(user: &CurrentUser, owner_id: Uuid) -> bool {
    user.id == owner_id || user.is_admin()
}

pub async fn create_version_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(save_id): Path<Uuid>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    multipart_res: Result<Multipart, MultipartRejection>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "upload_version", 10, Duration::from_secs(60))?;

    let save = saves::find_save_detail(&state.pool, save_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage(&user, save.user_id) {
        return Err(AppError::Forbidden(
            "Apenas o autor ou um admin pode publicar novas versões.".to_string(),
        ));
    }

    let mut multipart = multipart_res
        .map_err(|e| AppError::BadRequest(format!("Upload multipart inválido: {e}")))?;

    let mut version_label = String::new();
    let mut changelog = String::new();
    let mut uploaded_save: Option<UploadedSaveFile> = None;
    let mut guard = TempFilesGuard::new();
    let saves_dir = state.config.saves_dir();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Erro no formulário de versão: {e}")))?
    {
        match field.name().unwrap_or("") {
            "version_label" => {
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(e.to_string()))?;
                version_label = String::from_utf8_lossy(&bytes)
                    .trim()
                    .chars()
                    .take(48)
                    .collect();
            }
            "changelog" => {
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| AppError::BadRequest(e.to_string()))?;
                changelog = String::from_utf8_lossy(&bytes)
                    .trim()
                    .chars()
                    .take(1000)
                    .collect();
            }
            "save_file" if field.file_name().is_some_and(|n| !n.trim().is_empty()) => {
                let saved = stream_save_file(
                    field,
                    &saves_dir,
                    state.config.max_save_size_bytes,
                    &mut guard,
                )
                .await?;
                uploaded_save = Some(saved);
            }
            _ => {}
        }
    }

    let Some(file) = uploaded_save else {
        return Err(AppError::BadRequest(
            "Envie o arquivo da nova versão do save.".to_string(),
        ));
    };

    if changelog.is_empty() {
        changelog = "Atualização do save".to_string();
    }

    let site = settings::get_settings(&state.pool).await?;
    if moderation::contains_blocked_word_text(
        &version_label,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            "save.version_label",
            "termo bloqueado pelo filtro",
        )
        .await;
        return Err(AppError::BadRequest(moderation::blocked_field_message(
            "Rótulo da versão",
        )));
    }
    if moderation::contains_blocked_word_text(
        &changelog,
        site.profanity_filter_enabled,
        &site.blocked_words,
    ) {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            "save.changelog",
            "termo bloqueado pelo filtro",
        )
        .await;
        return Err(AppError::BadRequest(moderation::blocked_field_message(
            "Notas da versão",
        )));
    }

    let rec = versions::NewVersionRecord {
        save_id,
        author_id: user.id,
        version_label: &version_label,
        changelog: &changelog,
        file_path: &file.stored_filename,
        original_filename: &file.original_filename,
        file_size: file.size_bytes,
        file_sha256: &file.sha256_hex,
    };

    let vnum = versions::create_new_version(&state.pool, &rec).await?;
    guard.commit();

    settings::log_audit(
        &state.pool,
        Some(user.id),
        "save.version_created",
        &save.title,
        &format!("v{vnum}: {changelog}"),
    )
    .await;

    Ok(Redirect::to(&format!("/saves/{save_id}?status=version_created#versions")).into_response())
}

pub async fn download_version(
    State(state): State<AppState>,
    Path((save_id, version_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, AppError> {
    let row = versions::find_for_download(&state.pool, save_id, version_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Versão não encontrada.".to_string()))?;

    if !is_safe_storage_filename(&row.file_path) {
        return Err(AppError::Internal(
            "unsafe version file_path stored in db".to_string(),
        ));
    }

    let disk_path = state.config.saves_dir().join(&row.file_path);
    let file = File::open(&disk_path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound("Arquivo desta versão não encontrado no disco.".to_string())
        } else {
            AppError::Io(err)
        }
    })?;
    let meta = file.metadata().await?;

    versions::increment_version_download(&state.pool, row.save_id, version_id).await?;

    let stream = ReaderStream::new(file);
    let disposition = content_disposition_attachment(&row.original_filename);
    let mut resp = Response::new(Body::from_stream(stream));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(val) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, val);
    }
    if let Ok(val) = HeaderValue::from_str(&meta.len().to_string()) {
        headers.insert(header::CONTENT_LENGTH, val);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(resp)
}
