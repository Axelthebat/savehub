use std::net::SocketAddr;
use std::time::Duration;

use askama::Template;
use axum::body::Body;
use axum::extract::multipart::MultipartRejection;
use axum::extract::{ConnectInfo, Multipart, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use tokio::fs::File;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::auth::middleware::{AuthUser, CurrentUser};
use crate::config::{CONSOLE_PLATFORMS, PC_PLATFORMS, PLATFORMS, SUGGESTED_TAGS, SUGGESTED_TITLES};
use crate::db::saves::{self, NewSaveRecord, UpdateSaveRecord};
use crate::db::{settings, versions};
use crate::error::AppError;
use crate::markdown::DescriptionFormat;
use crate::moderation;
use crate::state::{AppState, extract_client_ip};
use crate::templates::{
    NavState, SaveFormTemplate, SaveImageView, image_views_from_rows, merge_suggested_tags,
    normalize_tags,
};
use crate::uploads::{
    TempFilesGuard, UploadedSaveFile, content_disposition_attachment, is_safe_storage_filename,
    remove_file_if_exists, stream_image_file, stream_save_file,
};

fn can_manage_save(user: &CurrentUser, owner_id: Uuid) -> bool {
    user.id == owner_id || user.is_admin()
}

fn validate_metadata(
    title: &str,
    game_name: &str,
    platform: &str,
    description: &str,
) -> Result<(), String> {
    if title.is_empty() || title.chars().count() > 140 {
        return Err("O título deve ter entre 1 e 140 caracteres.".to_string());
    }
    if game_name.is_empty() || game_name.chars().count() > 120 {
        return Err("O nome do jogo deve ter entre 1 e 120 caracteres.".to_string());
    }
    if !PLATFORMS.contains(&platform) {
        return Err("Selecione uma plataforma válida.".to_string());
    }
    if description.is_empty() || description.chars().count() > 20_000 {
        return Err("A descrição deve ter entre 1 e 20.000 caracteres.".to_string());
    }
    Ok(())
}

fn check_save_moderation(
    site: &settings::SiteSettings,
    title: &str,
    game_name: &str,
    tags_csv: &str,
    description: &str,
) -> Result<(), (&'static str, String)> {
    let fields = [
        ("save.title", "Título", title),
        ("save.game_name", "Nome do jogo", game_name),
        ("save.tags", "Tags", tags_csv),
        ("save.description", "Descrição", description),
    ];
    for (audit_target, label, value) in fields {
        if moderation::contains_blocked_word_text(
            value,
            site.profanity_filter_enabled,
            &site.blocked_words,
        ) {
            return Err((audit_target, moderation::blocked_field_message(label)));
        }
    }
    Ok(())
}

async fn load_form_suggestions(state: &AppState) -> Result<(Vec<String>, Vec<String>), AppError> {
    let (games, popular_tags) = tokio::try_join!(
        saves::list_distinct_games(&state.pool, 50),
        saves::list_popular_tags(&state.pool, 20),
    )?;
    let game_names = games.into_iter().map(|g| g.value).collect();
    let tags = merge_suggested_tags(SUGGESTED_TAGS, popular_tags);
    Ok((game_names, tags))
}

async fn read_text_field(
    field: axum::extract::multipart::Field<'_>,
    max_len: usize,
) -> Result<String, AppError> {
    let bytes = field
        .bytes()
        .await
        .map_err(|e| AppError::BadRequest(format!("Erro ao ler campo do formulário: {e}")))?;
    if bytes.len() > max_len {
        return Err(AppError::BadRequest(
            "Um dos campos de texto excedeu o tamanho máximo permitido.".to_string(),
        ));
    }
    let text = String::from_utf8(bytes.to_vec())
        .map_err(|_| AppError::BadRequest("Codificação UTF-8 inválida.".to_string()))?;
    Ok(text.trim().to_string())
}

pub async fn new_save_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Response, AppError> {
    let (site, (game_suggestions, suggested_tags)) = tokio::try_join!(
        settings::get_settings(&state.pool),
        load_form_suggestions(&state),
    )?;
    let nav = NavState::from_user(Some(&user), site.allow_registration, "/saves/new");
    let html = SaveFormTemplate {
        title: "Publicar save — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        is_edit: false,
        action_url: "/saves/new".to_string(),
        cancel_url: "/".to_string(),
        error_message: None,
        save_title: String::new(),
        game_name: String::new(),
        platform: "Steam".to_string(),
        tags_csv: String::new(),
        description: String::new(),
        description_format: "markdown".to_string(),
        pc_platforms: PC_PLATFORMS,
        console_platforms: CONSOLE_PLATFORMS,
        suggested_titles: SUGGESTED_TITLES,
        suggested_tags,
        game_suggestions,
        existing_filename: None,
        existing_images: Vec::new(),
        max_save_mb: state.config.max_save_size_bytes / (1024 * 1024),
        max_image_mb: state.config.max_image_size_bytes / (1024 * 1024),
        max_images_per_save: state.config.max_images_per_save,
    }
    .render()?;
    Ok(Html(html).into_response())
}

#[allow(clippy::too_many_arguments)]
async fn render_save_form_error(
    state: &AppState,
    user: &CurrentUser,
    is_edit: bool,
    action_url: String,
    cancel_url: String,
    status: StatusCode,
    error_message: String,
    save_title: String,
    game_name: String,
    platform: String,
    tags_csv: String,
    description: String,
    description_format: String,
    existing_filename: Option<String>,
    existing_images: Vec<SaveImageView>,
) -> Result<Response, AppError> {
    let (game_suggestions, suggested_tags) =
        load_form_suggestions(state).await.unwrap_or_else(|_| {
            (
                Vec::new(),
                SUGGESTED_TAGS.iter().map(|s| (*s).to_string()).collect(),
            )
        });
    let current_path = cancel_url.clone();
    let allow_registration = settings::get_settings(&state.pool)
        .await
        .map(|s| s.allow_registration)
        .unwrap_or(state.config.allow_registration);
    let nav = NavState::from_user(Some(user), allow_registration, &current_path);
    let html = SaveFormTemplate {
        title: if is_edit {
            "Editar save — SaveHub"
        } else {
            "Publicar save — SaveHub"
        },
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        is_edit,
        action_url,
        cancel_url,
        error_message: Some(error_message),
        save_title,
        game_name,
        platform,
        tags_csv,
        description,
        description_format,
        pc_platforms: PC_PLATFORMS,
        console_platforms: CONSOLE_PLATFORMS,
        suggested_titles: SUGGESTED_TITLES,
        suggested_tags,
        game_suggestions,
        existing_filename,
        existing_images,
        max_save_mb: state.config.max_save_size_bytes / (1024 * 1024),
        max_image_mb: state.config.max_image_size_bytes / (1024 * 1024),
        max_images_per_save: state.config.max_images_per_save,
    }
    .render()?;
    Ok((status, Html(html)).into_response())
}

pub async fn create_save_submit(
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
        .check(client_ip, "upload_save", 10, Duration::from_secs(60))?;

    let mut save_title = String::new();
    let mut game_name = String::new();
    let mut platform = String::new();
    let mut tags_csv = String::new();
    let mut description = String::new();
    let mut description_format = DescriptionFormat::Markdown;
    let mut cover_index: usize = 0;
    let mut uploaded_save: Option<UploadedSaveFile> = None;
    let mut uploaded_images: Vec<String> = Vec::new();
    let mut field_count: usize = 0;

    let mut guard = TempFilesGuard::new();
    let saves_dir = state.config.saves_dir();
    let images_dir = state.config.images_dir();

    let parse_result: Result<(), AppError> = async {
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::BadRequest(format!("Upload multipart inválido: {e}")))?
        {
            field_count += 1;
            if field_count > state.config.max_images_per_save + 24 {
                return Err(AppError::BadRequest(
                    "Muitos campos no formulário de envio.".to_string(),
                ));
            }
            let name = field.name().unwrap_or("").to_string();
            match name.as_str() {
                "title" => save_title = read_text_field(field, 1024).await?,
                "game_name" => game_name = read_text_field(field, 1024).await?,
                "platform" => platform = read_text_field(field, 256).await?,
                "tags" => tags_csv = read_text_field(field, 1024).await?,
                "description" => description = read_text_field(field, 100_000).await?,
                "description_format" => {
                    let raw = read_text_field(field, 64).await?;
                    description_format = DescriptionFormat::from_input(&raw);
                }
                "cover_index" => {
                    let raw = read_text_field(field, 16).await?;
                    if let Ok(idx) = raw.parse::<usize>() {
                        cover_index = idx;
                    }
                }
                "save_file" => {
                    let has_name = field.file_name().is_some_and(|n| !n.trim().is_empty());
                    if !has_name {
                        continue;
                    }
                    if uploaded_save.is_some() {
                        return Err(AppError::BadRequest(
                            "Envie apenas um arquivo de save por publicação.".to_string(),
                        ));
                    }
                    let saved = stream_save_file(
                        field,
                        &saves_dir,
                        state.config.max_save_size_bytes,
                        &mut guard,
                    )
                    .await?;
                    uploaded_save = Some(saved);
                }
                "images" => {
                    let has_name = field.file_name().is_some_and(|n| !n.trim().is_empty());
                    if !has_name {
                        continue;
                    }
                    if uploaded_images.len() >= state.config.max_images_per_save {
                        return Err(AppError::BadRequest(format!(
                            "Limite máximo de {} imagens por save.",
                            state.config.max_images_per_save
                        )));
                    }
                    let img = stream_image_file(
                        field,
                        &images_dir,
                        state.config.max_image_size_bytes,
                        &mut guard,
                    )
                    .await?;
                    uploaded_images.push(img.stored_filename);
                }
                _ => {}
            }
        }
        Ok(())
    }
    .await;

    if let Err(err) = parse_result {
        let status = err.status();
        let msg = err.public_message();
        return render_save_form_error(
            &state,
            &user,
            false,
            "/saves/new".to_string(),
            "/".to_string(),
            status,
            msg,
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            None,
            Vec::new(),
        )
        .await;
    }

    if let Err(msg) = validate_metadata(&save_title, &game_name, &platform, &description) {
        return render_save_form_error(
            &state,
            &user,
            false,
            "/saves/new".to_string(),
            "/".to_string(),
            StatusCode::BAD_REQUEST,
            msg,
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            None,
            Vec::new(),
        )
        .await;
    }

    let site = settings::get_settings(&state.pool).await?;
    if let Err((target, msg)) =
        check_save_moderation(&site, &save_title, &game_name, &tags_csv, &description)
    {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            target,
            "termo bloqueado pelo filtro",
        )
        .await;
        return render_save_form_error(
            &state,
            &user,
            false,
            "/saves/new".to_string(),
            "/".to_string(),
            StatusCode::BAD_REQUEST,
            msg,
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            None,
            Vec::new(),
        )
        .await;
    }

    let Some(save_file) = uploaded_save else {
        return render_save_form_error(
            &state,
            &user,
            false,
            "/saves/new".to_string(),
            "/".to_string(),
            StatusCode::BAD_REQUEST,
            "Selecione o arquivo do save para publicar.".to_string(),
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            None,
            Vec::new(),
        )
        .await;
    };

    if cover_index > 0 && cover_index < uploaded_images.len() {
        let chosen = uploaded_images.remove(cover_index);
        uploaded_images.insert(0, chosen);
    }

    let tags = normalize_tags(&tags_csv);
    let save_id = Uuid::new_v4();
    let rec = NewSaveRecord {
        id: save_id,
        user_id: user.id,
        title: &save_title,
        game_name: &game_name,
        platform: &platform,
        description: &description,
        description_format: description_format.as_str(),
        tags: &tags,
        file_path: &save_file.stored_filename,
        original_filename: &save_file.original_filename,
        file_size: save_file.size_bytes,
        file_sha256: &save_file.sha256_hex,
        image_paths: &uploaded_images,
    };

    saves::create_save(&state.pool, &rec).await?;
    guard.commit();

    Ok(Redirect::to(&format!("/saves/{save_id}?status=created")).into_response())
}

pub async fn edit_save_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    let detail = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage_save(&user, detail.user_id) {
        return Err(AppError::Forbidden(
            "Você não tem permissão para editar este save.".to_string(),
        ));
    }

    let (site, images, (game_suggestions, suggested_tags)) = tokio::try_join!(
        settings::get_settings(&state.pool),
        saves::list_save_images(&state.pool, id),
        load_form_suggestions(&state),
    )?;
    let action_url = format!("/saves/{id}/edit");
    let cancel_url = format!("/saves/{id}");
    let current_path = action_url.clone();
    let nav = NavState::from_user(Some(&user), site.allow_registration, &current_path);
    let html = SaveFormTemplate {
        title: "Editar save — SaveHub",
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        is_edit: true,
        action_url,
        cancel_url,
        error_message: None,
        save_title: detail.title,
        game_name: detail.game_name,
        platform: detail.platform,
        tags_csv: detail.tags.join(", "),
        description: detail.description,
        description_format: detail.description_format,
        pc_platforms: PC_PLATFORMS,
        console_platforms: CONSOLE_PLATFORMS,
        suggested_titles: SUGGESTED_TITLES,
        suggested_tags,
        game_suggestions,
        existing_filename: Some(detail.original_filename),
        existing_images: image_views_from_rows(images),
        max_save_mb: state.config.max_save_size_bytes / (1024 * 1024),
        max_image_mb: state.config.max_image_size_bytes / (1024 * 1024),
        max_images_per_save: state.config.max_images_per_save,
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn edit_save_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    peer: Option<axum::extract::Extension<ConnectInfo<SocketAddr>>>,
    multipart_result: Result<Multipart, MultipartRejection>,
) -> Result<Response, AppError> {
    let client_ip = extract_client_ip(
        &headers,
        peer.map(|p| p.0.0),
        state.config.trust_proxy_headers,
    );
    state
        .rate_limiter
        .check(client_ip, "edit_save", 20, Duration::from_secs(60))?;

    let existing = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage_save(&user, existing.user_id) {
        return Err(AppError::Forbidden(
            "Você não tem permissão para editar este save.".to_string(),
        ));
    }

    let mut multipart = multipart_result
        .map_err(|e| AppError::BadRequest(format!("Upload multipart inválido: {e}")))?;

    let existing_images = saves::list_save_images(&state.pool, id).await?;
    let existing_ids: Vec<Uuid> = existing_images.iter().map(|i| i.id).collect();
    let existing_image_views = image_views_from_rows(existing_images.clone());
    let action_url = format!("/saves/{id}/edit");
    let cancel_url = format!("/saves/{id}");

    let mut save_title = existing.title.clone();
    let mut game_name = existing.game_name.clone();
    let mut platform = existing.platform.clone();
    let mut tags_csv = existing.tags.join(", ");
    let mut description = existing.description.clone();
    let mut description_format = DescriptionFormat::from_input(&existing.description_format);
    let mut new_save_file: Option<UploadedSaveFile> = None;
    let mut add_images: Vec<String> = Vec::new();
    let mut remove_image_ids: Vec<Uuid> = Vec::new();
    let mut cover_image_id: Option<Uuid> = None;
    let mut field_count: usize = 0;

    let mut guard = TempFilesGuard::new();
    let saves_dir = state.config.saves_dir();
    let images_dir = state.config.images_dir();

    let parse_result: Result<(), AppError> = async {
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::BadRequest(format!("Upload multipart inválido: {e}")))?
        {
            field_count += 1;
            if field_count > state.config.max_images_per_save * 2 + 24 {
                return Err(AppError::BadRequest(
                    "Muitos campos no formulário de edição.".to_string(),
                ));
            }
            let name = field.name().unwrap_or("").to_string();
            match name.as_str() {
                "title" => save_title = read_text_field(field, 1024).await?,
                "game_name" => game_name = read_text_field(field, 1024).await?,
                "platform" => platform = read_text_field(field, 256).await?,
                "tags" => tags_csv = read_text_field(field, 1024).await?,
                "description" => description = read_text_field(field, 100_000).await?,
                "description_format" => {
                    let raw = read_text_field(field, 64).await?;
                    description_format = DescriptionFormat::from_input(&raw);
                }
                "cover_image_id" => {
                    let raw = read_text_field(field, 128).await?;
                    if !raw.is_empty() {
                        let img_id = Uuid::parse_str(&raw).map_err(|_| {
                            AppError::BadRequest("Identificador de capa inválido.".to_string())
                        })?;
                        if existing_ids.contains(&img_id) {
                            cover_image_id = Some(img_id);
                        }
                    }
                }
                "remove_images" => {
                    let raw = read_text_field(field, 128).await?;
                    if !raw.is_empty() {
                        let img_id = Uuid::parse_str(&raw).map_err(|_| {
                            AppError::BadRequest("Identificador de imagem inválido.".to_string())
                        })?;
                        if existing_ids.contains(&img_id) && !remove_image_ids.contains(&img_id) {
                            remove_image_ids.push(img_id);
                        }
                    }
                }
                "save_file" => {
                    let has_name = field.file_name().is_some_and(|n| !n.trim().is_empty());
                    if !has_name {
                        continue;
                    }
                    if new_save_file.is_some() {
                        return Err(AppError::BadRequest(
                            "Envie apenas um arquivo de save.".to_string(),
                        ));
                    }
                    let saved = stream_save_file(
                        field,
                        &saves_dir,
                        state.config.max_save_size_bytes,
                        &mut guard,
                    )
                    .await?;
                    new_save_file = Some(saved);
                }
                "images" => {
                    let has_name = field.file_name().is_some_and(|n| !n.trim().is_empty());
                    if !has_name {
                        continue;
                    }
                    if add_images.len() >= state.config.max_images_per_save {
                        return Err(AppError::BadRequest(format!(
                            "Limite máximo de {} novas imagens por envio.",
                            state.config.max_images_per_save
                        )));
                    }
                    let img = stream_image_file(
                        field,
                        &images_dir,
                        state.config.max_image_size_bytes,
                        &mut guard,
                    )
                    .await?;
                    add_images.push(img.stored_filename);
                }
                _ => {}
            }
        }
        Ok(())
    }
    .await;

    if let Err(err) = parse_result {
        return render_save_form_error(
            &state,
            &user,
            true,
            action_url,
            cancel_url,
            err.status(),
            err.public_message(),
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            Some(existing.original_filename),
            existing_image_views,
        )
        .await;
    }

    if let Err(msg) = validate_metadata(&save_title, &game_name, &platform, &description) {
        return render_save_form_error(
            &state,
            &user,
            true,
            action_url,
            cancel_url,
            StatusCode::BAD_REQUEST,
            msg,
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            Some(existing.original_filename),
            existing_image_views,
        )
        .await;
    }

    let site = settings::get_settings(&state.pool).await?;
    if let Err((target, msg)) =
        check_save_moderation(&site, &save_title, &game_name, &tags_csv, &description)
    {
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "moderation.blocked",
            target,
            "termo bloqueado pelo filtro",
        )
        .await;
        return render_save_form_error(
            &state,
            &user,
            true,
            action_url,
            cancel_url,
            StatusCode::BAD_REQUEST,
            msg,
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            Some(existing.original_filename),
            existing_image_views,
        )
        .await;
    }

    let kept_images = existing_images.len().saturating_sub(remove_image_ids.len());
    if kept_images + add_images.len() > state.config.max_images_per_save {
        return render_save_form_error(
            &state,
            &user,
            true,
            action_url,
            cancel_url,
            StatusCode::BAD_REQUEST,
            format!(
                "O total de imagens não pode passar de {} (remova algumas existentes para adicionar novas).",
                state.config.max_images_per_save
            ),
            save_title,
            game_name,
            platform,
            tags_csv,
            description,
            description_format.as_str().to_string(),
            Some(existing.original_filename),
            existing_image_views,
        )
        .await;
    }

    // Ignore cover selection if that image is also being removed
    if let Some(cid) = cover_image_id
        && remove_image_ids.contains(&cid)
    {
        cover_image_id = None;
    }

    let tags = normalize_tags(&tags_csv);
    let rec = UpdateSaveRecord {
        id,
        title: &save_title,
        game_name: &game_name,
        platform: &platform,
        description: &description,
        description_format: description_format.as_str(),
        tags: &tags,
        remove_image_ids: &remove_image_ids,
        add_image_paths: &add_images,
        cover_image_id,
    };

    let cleanup = saves::update_save(&state.pool, &rec).await?;

    // Preserve commit-style history when replacing the file through edit
    if let Some(f) = new_save_file {
        let vrec = versions::NewVersionRecord {
            save_id: id,
            author_id: user.id,
            version_label: "",
            changelog: "Arquivo atualizado via edição",
            file_path: &f.stored_filename,
            original_filename: &f.original_filename,
            file_size: f.size_bytes,
            file_sha256: &f.sha256_hex,
        };
        let vnum = versions::create_new_version(&state.pool, &vrec).await?;
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "save.version_created",
            &save_title,
            &format!("v{vnum} (via edição)"),
        )
        .await;
    }

    guard.commit();

    for old_img in cleanup.removed_image_paths {
        if is_safe_storage_filename(&old_img) {
            remove_file_if_exists(&images_dir.join(old_img)).await;
        }
    }

    Ok(Redirect::to(&format!("/saves/{id}?status=updated")).into_response())
}

pub async fn delete_save_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    let existing = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !can_manage_save(&user, existing.user_id) {
        return Err(AppError::Forbidden(
            "Você não tem permissão para excluir este save.".to_string(),
        ));
    }

    if let Some(assets) = saves::delete_save(&state.pool, id).await? {
        for file_path in assets.file_paths {
            if is_safe_storage_filename(&file_path) {
                remove_file_if_exists(&state.config.saves_dir().join(file_path)).await;
            }
        }
        for img in assets.image_paths {
            if is_safe_storage_filename(&img) {
                remove_file_if_exists(&state.config.images_dir().join(img)).await;
            }
        }
        settings::log_audit(
            &state.pool,
            Some(user.id),
            "save.deleted",
            &existing.title,
            &existing.game_name,
        )
        .await;
    }

    Ok(Redirect::to("/").into_response())
}

pub async fn download_save(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    let row = saves::find_save_for_download(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    if !is_safe_storage_filename(&row.file_path) {
        return Err(AppError::Internal(format!(
            "unsafe file_path stored in db for save {id}"
        )));
    }

    let disk_path = state.config.saves_dir().join(&row.file_path);
    let file = File::open(&disk_path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound("O arquivo deste save não foi encontrado no disco.".to_string())
        } else {
            AppError::Io(err)
        }
    })?;
    let meta = file.metadata().await?;

    versions::increment_latest_download(&state.pool, id).await?;

    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);
    let disposition = content_disposition_attachment(&row.original_filename);

    let mut resp = Response::new(body);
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
