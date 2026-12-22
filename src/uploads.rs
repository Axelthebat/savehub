use std::path::{Path, PathBuf};

use axum::extract::multipart::Field;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use sha2::{Digest, Sha256};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::error::AppError;

const ALLOWED_COMPOUND_EXTS: &[&str] = &["tar.gz", "tar.xz", "tar.zst", "tar.bz2"];

const ALLOWED_SAVE_EXTS: &[&str] = &[
    "zip", "7z", "rar", "tar", "gz", "tgz", "xz", "zst", "bz2", "sav", "save", "bin", "dat", "sl2",
    "bak", "gci", "psv", "mcr", "mcd", "srm", "ess", "fos", "sv", "bks", "savegame", "dsv", "xml",
    "json", "psu", "cbs", "max", "sps", "xps", "sfo", "pfd", "vmp", "raw",
];

// RFC 5987 attr-char encoding set
const RFC5987_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'%')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b',')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

#[derive(Debug)]
pub struct UploadedSaveFile {
    pub stored_filename: String,
    pub original_filename: String,
    pub size_bytes: i64,
    pub sha256_hex: String,
}

#[derive(Debug)]
pub struct UploadedImageFile {
    pub stored_filename: String,
}

pub struct TempFilesGuard {
    paths: Vec<PathBuf>,
    committed: bool,
}

impl TempFilesGuard {
    pub fn new() -> Self {
        Self {
            paths: Vec::new(),
            committed: false,
        }
    }

    pub fn track(&mut self, path: PathBuf) {
        self.paths.push(path);
    }

    pub fn replace(&mut self, old: &Path, new_path: PathBuf) {
        self.paths.retain(|p| p != old);
        self.paths.push(new_path);
    }

    pub fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for TempFilesGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for path in &self.paths {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub async fn remove_file_if_exists(path: &Path) {
    match fs::remove_file(path).await {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => tracing::warn!(path = %path.display(), error = %err, "failed to remove file"),
    }
}

pub fn sanitize_original_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("save.bin");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "save.bin".to_string()
    } else if trimmed.chars().count() > 180 {
        trimmed.chars().take(180).collect()
    } else {
        trimmed.to_string()
    }
}

pub fn extract_save_extension(filename: &str) -> Result<String, AppError> {
    let lower = filename.to_ascii_lowercase();
    for compound in ALLOWED_COMPOUND_EXTS {
        if let Some(stem) = lower.strip_suffix(compound)
            && stem.ends_with('.')
            && stem.len() > 1
        {
            return Ok((*compound).to_string());
        }
    }

    if let Some((stem, ext)) = lower.rsplit_once('.')
        && !stem.is_empty()
        && ALLOWED_SAVE_EXTS.contains(&ext)
    {
        return Ok(ext.to_string());
    }

    Err(AppError::BadRequest(
        "Formato de arquivo não permitido. Envie .zip, .7z, .rar, .tar.gz, .sav, .sl2, .srm, .dat, .bin ou formato de save suportado.".to_string(),
    ))
}

fn sniff_image_extension(header: &[u8]) -> Option<&'static str> {
    if header.len() >= 8 && header[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("png");
    }
    if header.len() >= 3 && header[..3] == [0xFF, 0xD8, 0xFF] {
        return Some("jpg");
    }
    if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

fn declared_image_extension(filename: &str) -> Option<&'static str> {
    let (_, ext) = filename.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "webp" => Some("webp"),
        _ => None,
    }
}

pub async fn stream_save_file(
    mut field: Field<'_>,
    saves_dir: &Path,
    max_bytes: u64,
    guard: &mut TempFilesGuard,
) -> Result<UploadedSaveFile, AppError> {
    let raw_name = field
        .file_name()
        .map(ToOwned::to_owned)
        .ok_or_else(|| AppError::BadRequest("Nome do arquivo do save ausente.".to_string()))?;
    let original_filename = sanitize_original_filename(&raw_name);
    let ext = extract_save_extension(&original_filename)?;

    let file_id = Uuid::new_v4();
    let temp_path = saves_dir.join(format!("{file_id}.tmp"));
    let final_filename = format!("{file_id}.{ext}");
    let final_path = saves_dir.join(&final_filename);

    let mut file = File::create(&temp_path).await?;
    guard.track(temp_path.clone());

    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;

    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| AppError::BadRequest(format!("Erro ao receber arquivo do save: {e}")))?
    {
        total_bytes = total_bytes
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| AppError::PayloadTooLarge("Tamanho de arquivo inválido.".to_string()))?;
        if total_bytes > max_bytes {
            let max_mb = max_bytes / (1024 * 1024);
            return Err(AppError::PayloadTooLarge(format!(
                "O arquivo do save excede o limite de {max_mb} MB."
            )));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }

    if total_bytes == 0 {
        return Err(AppError::BadRequest(
            "O arquivo do save está vazio.".to_string(),
        ));
    }

    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    fs::rename(&temp_path, &final_path).await?;
    guard.replace(&temp_path, final_path);

    let sha256_hex = hex::encode(hasher.finalize());
    Ok(UploadedSaveFile {
        stored_filename: final_filename,
        original_filename,
        size_bytes: i64::try_from(total_bytes).map_err(|_| {
            AppError::PayloadTooLarge("Arquivo excede o limite suportado.".to_string())
        })?,
        sha256_hex,
    })
}

pub async fn stream_image_file(
    mut field: Field<'_>,
    images_dir: &Path,
    max_bytes: u64,
    guard: &mut TempFilesGuard,
) -> Result<UploadedImageFile, AppError> {
    let raw_name = field.file_name().map(ToOwned::to_owned).unwrap_or_default();
    let declared_ext = declared_image_extension(&raw_name).ok_or_else(|| {
        AppError::BadRequest(
            "Formato de imagem não permitido. Use apenas .png, .jpg ou .webp.".to_string(),
        )
    })?;

    let file_id = Uuid::new_v4();
    let temp_path = images_dir.join(format!("{file_id}.img.tmp"));
    let mut file = File::create(&temp_path).await?;
    guard.track(temp_path.clone());

    let mut header_buf = Vec::with_capacity(16);
    let mut total_bytes: u64 = 0;

    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|e| AppError::BadRequest(format!("Erro ao receber imagem: {e}")))?
    {
        total_bytes = total_bytes
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| AppError::PayloadTooLarge("Tamanho de imagem inválido.".to_string()))?;
        if total_bytes > max_bytes {
            let max_mb = max_bytes / (1024 * 1024);
            return Err(AppError::PayloadTooLarge(format!(
                "Uma das imagens excede o limite de {max_mb} MB."
            )));
        }
        if header_buf.len() < 12 {
            let needed = 12 - header_buf.len();
            let take = needed.min(chunk.len());
            header_buf.extend_from_slice(&chunk[..take]);
        }
        file.write_all(&chunk).await?;
    }

    if total_bytes == 0 {
        return Err(AppError::BadRequest(
            "Uma das imagens enviadas está vazia.".to_string(),
        ));
    }

    let sniffed_ext = sniff_image_extension(&header_buf).ok_or_else(|| {
        AppError::BadRequest(
            "Arquivo de imagem inválido ou corrompido. Envie PNG, JPEG ou WebP válidos."
                .to_string(),
        )
    })?;

    if sniffed_ext != declared_ext {
        return Err(AppError::BadRequest(
            "A extensão da imagem não corresponde ao conteúdo real do arquivo.".to_string(),
        ));
    }

    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    let final_filename = format!("{file_id}.{sniffed_ext}");
    let final_path = images_dir.join(&final_filename);
    fs::rename(&temp_path, &final_path).await?;
    guard.replace(&temp_path, final_path);

    Ok(UploadedImageFile {
        stored_filename: final_filename,
    })
}

pub fn is_safe_storage_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

pub fn image_content_type(name: &str) -> Option<&'static str> {
    if !is_safe_storage_filename(name) {
        return None;
    }
    let (stem, ext) = name.rsplit_once('.')?;
    Uuid::parse_str(stem).ok()?;
    match ext {
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub fn content_disposition_attachment(original_filename: &str) -> String {
    let clean = sanitize_original_filename(original_filename);
    let ascii_fallback: String = clean
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = utf8_percent_encode(&clean, RFC5987_ENCODE_SET);
    format!("attachment; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_save_extensions() {
        assert_eq!(extract_save_extension("elden.sl2").unwrap(), "sl2");
        assert_eq!(extract_save_extension("backup.TAR.GZ").unwrap(), "tar.gz");
        assert_eq!(extract_save_extension("slot1.zip").unwrap(), "zip");
        assert!(extract_save_extension("malware.exe").is_err());
        assert!(extract_save_extension("noext").is_err());
        assert!(extract_save_extension(".zip").is_err());
    }

    #[test]
    fn sniffs_image_magic_bytes() {
        assert_eq!(
            sniff_image_extension(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
            Some("png")
        );
        assert_eq!(
            sniff_image_extension(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("jpg")
        );
        assert_eq!(sniff_image_extension(b"RIFF1234WEBPVP8 "), Some("webp"));
        assert_eq!(sniff_image_extension(b"<svg onload=alert(1)>"), None);
    }

    #[test]
    fn blocks_path_traversal_in_media_names() {
        let valid = format!("{}.png", Uuid::new_v4());
        assert_eq!(image_content_type(&valid), Some("image/png"));
        assert_eq!(image_content_type("../secret.png"), None);
        assert_eq!(image_content_type("not-a-uuid.png"), None);
        assert_eq!(image_content_type(&format!("{}.svg", Uuid::new_v4())), None);
    }

    #[test]
    fn sanitizes_content_disposition_header() {
        let header = content_disposition_attachment("../../Elden \"Ring\"\r\n.zip");
        assert!(!header.contains('\r'));
        assert!(!header.contains('\n'));
        assert!(header.starts_with("attachment; filename=\""));
    }
}
