use std::path::Path as StdPath;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use tokio::fs::File;
use tokio_util::io::ReaderStream;

use crate::error::AppError;
use crate::state::AppState;
use crate::uploads::image_content_type;

async fn serve_image_from_dir(dir: &StdPath, filename: &str) -> Result<Response, AppError> {
    let content_type = image_content_type(filename)
        .ok_or_else(|| AppError::NotFound("Imagem não encontrada.".to_string()))?;

    let path = dir.join(filename);
    let file = File::open(&path).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound("Imagem não encontrada.".to_string())
        } else {
            AppError::Io(err)
        }
    })?;
    let meta = file.metadata().await?;

    let stream = ReaderStream::new(file);
    let mut resp = Response::new(Body::from_stream(stream));
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    if let Ok(val) = HeaderValue::from_str(&meta.len().to_string()) {
        headers.insert(header::CONTENT_LENGTH, val);
    }
    Ok(resp)
}

pub async fn serve_image(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Result<Response, AppError> {
    serve_image_from_dir(&state.config.images_dir(), &filename).await
}

pub async fn serve_avatar(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Result<Response, AppError> {
    serve_image_from_dir(&state.config.avatars_dir(), &filename).await
}
