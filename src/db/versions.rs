use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, FromRow)]
pub struct SaveVersionRow {
    pub id: Uuid,
    pub version_number: i32,
    pub version_label: String,
    pub changelog: String,
    pub file_size: i64,
    pub file_sha256: String,
    pub downloads_count: i64,
    pub created_at: DateTime<Utc>,
    pub author_username: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct VersionDownloadRow {
    pub save_id: Uuid,
    pub file_path: String,
    pub original_filename: String,
}

pub struct NewVersionRecord<'a> {
    pub save_id: Uuid,
    pub author_id: Uuid,
    pub version_label: &'a str,
    pub changelog: &'a str,
    pub file_path: &'a str,
    pub original_filename: &'a str,
    pub file_size: i64,
    pub file_sha256: &'a str,
}

pub async fn list_for_save(pool: &PgPool, save_id: Uuid) -> Result<Vec<SaveVersionRow>, AppError> {
    let rows = sqlx::query_as::<_, SaveVersionRow>(
        r#"
        SELECT
            v.id,
            v.version_number,
            v.version_label,
            v.changelog,
            v.file_size,
            v.file_sha256,
            v.downloads_count,
            v.created_at,
            u.username AS author_username
        FROM save_versions v
        JOIN users u ON u.id = v.author_id
        WHERE v.save_id = $1
        ORDER BY v.version_number DESC
        "#,
    )
    .bind(save_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_new_version(
    pool: &PgPool,
    rec: &NewVersionRecord<'_>,
) -> Result<i32, AppError> {
    let mut tx = pool.begin().await?;

    // Lock parent save row to prevent racing version_number allocation
    let _: (Uuid,) = sqlx::query_as("SELECT id FROM saves WHERE id = $1 FOR UPDATE")
        .bind(rec.save_id)
        .fetch_one(&mut *tx)
        .await?;

    let next_num: (i32,) = sqlx::query_as(
        "SELECT COALESCE(MAX(version_number), 0)::int + 1 FROM save_versions WHERE save_id = $1",
    )
    .bind(rec.save_id)
    .fetch_one(&mut *tx)
    .await?;

    let label = if rec.version_label.trim().is_empty() {
        format!("v{}.0", next_num.0)
    } else {
        rec.version_label.trim().to_string()
    };

    sqlx::query(
        r#"
        INSERT INTO save_versions (
            id, save_id, author_id, version_number, version_label, changelog,
            file_path, original_filename, file_size, file_sha256
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(rec.save_id)
    .bind(rec.author_id)
    .bind(next_num.0)
    .bind(&label)
    .bind(rec.changelog)
    .bind(rec.file_path)
    .bind(rec.original_filename)
    .bind(rec.file_size)
    .bind(rec.file_sha256)
    .execute(&mut *tx)
    .await?;

    // Keep saves pointing at the latest version metadata/file
    sqlx::query(
        r#"
        UPDATE saves
        SET file_path = $2,
            original_filename = $3,
            file_size = $4,
            file_sha256 = $5,
            updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(rec.save_id)
    .bind(rec.file_path)
    .bind(rec.original_filename)
    .bind(rec.file_size)
    .bind(rec.file_sha256)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(next_num.0)
}

pub async fn find_for_download(
    pool: &PgPool,
    save_id: Uuid,
    version_id: Uuid,
) -> Result<Option<VersionDownloadRow>, AppError> {
    let row = sqlx::query_as::<_, VersionDownloadRow>(
        r#"
        SELECT save_id, file_path, original_filename
        FROM save_versions
        WHERE id = $1 AND save_id = $2
        LIMIT 1
        "#,
    )
    .bind(version_id)
    .bind(save_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn increment_version_download(
    pool: &PgPool,
    save_id: Uuid,
    version_id: Uuid,
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE save_versions SET downloads_count = downloads_count + 1 WHERE id = $1 AND save_id = $2",
    )
    .bind(version_id)
    .bind(save_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE saves SET downloads_count = downloads_count + 1 WHERE id = $1")
        .bind(save_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn increment_latest_download(pool: &PgPool, save_id: Uuid) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE saves SET downloads_count = downloads_count + 1 WHERE id = $1")
        .bind(save_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        r#"
        UPDATE save_versions
        SET downloads_count = downloads_count + 1
        WHERE id = (
            SELECT id FROM save_versions WHERE save_id = $1 ORDER BY version_number DESC LIMIT 1
        )
        "#,
    )
    .bind(save_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
