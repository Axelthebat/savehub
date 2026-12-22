use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

const BASE62_ALPHABET: &[u8] = b"23456789abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareExpiry {
    Never,
    Days7,
    Days30,
}

impl ShareExpiry {
    pub fn from_input(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "7d" | "7" => Self::Days7,
            "30d" | "30" => Self::Days30,
            _ => Self::Never,
        }
    }

    pub fn expires_at(self) -> Option<DateTime<Utc>> {
        match self {
            Self::Never => None,
            Self::Days7 => Some(Utc::now() + Duration::days(7)),
            Self::Days30 => Some(Utc::now() + Duration::days(30)),
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct ShareLinkRow {
    pub id: Uuid,
    pub code: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub clicks_count: i64,
}

pub fn generate_share_code() -> String {
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes
        .iter()
        .map(|b| BASE62_ALPHABET[(*b as usize) % BASE62_ALPHABET.len()] as char)
        .collect()
}

pub fn is_valid_share_code(code: &str) -> bool {
    (6..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub async fn create_share_link(
    pool: &PgPool,
    save_id: Uuid,
    created_by: Uuid,
    expiry: ShareExpiry,
) -> Result<ShareLinkRow, AppError> {
    let expires_at = expiry.expires_at();

    for _ in 0..5 {
        let id = Uuid::new_v4();
        let code = generate_share_code();
        let result = sqlx::query_as::<_, ShareLinkRow>(
            r#"
            INSERT INTO share_links (id, code, save_id, created_by, expires_at)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, code, expires_at, clicks_count
            "#,
        )
        .bind(id)
        .bind(&code)
        .bind(save_id)
        .bind(created_by)
        .bind(expires_at)
        .fetch_one(pool)
        .await;

        match result {
            Ok(row) => return Ok(row),
            Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("23505") => {
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    }

    Err(AppError::Internal(
        "Não foi possível gerar um código curto único.".to_string(),
    ))
}

pub async fn list_for_save(pool: &PgPool, save_id: Uuid) -> Result<Vec<ShareLinkRow>, AppError> {
    let rows = sqlx::query_as::<_, ShareLinkRow>(
        r#"
        SELECT id, code, expires_at, clicks_count
        FROM share_links
        WHERE save_id = $1
        ORDER BY created_at DESC
        LIMIT 25
        "#,
    )
    .bind(save_id)
    .fetch_all(pool)
    .await?;

    Ok(rows)
}

pub async fn consume_active_link(pool: &PgPool, code: &str) -> Result<Option<Uuid>, AppError> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        r#"
        UPDATE share_links
        SET clicks_count = clicks_count + 1
        WHERE code = $1
          AND (expires_at IS NULL OR expires_at > now())
        RETURNING save_id
        "#,
    )
    .bind(code)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(save_id,)| save_id))
}

pub async fn delete_for_save(
    pool: &PgPool,
    save_id: Uuid,
    link_id: Uuid,
) -> Result<bool, AppError> {
    let res = sqlx::query(
        r#"
        DELETE FROM share_links
        WHERE id = $1 AND save_id = $2
        "#,
    )
    .bind(link_id)
    .bind(save_id)
    .execute(pool)
    .await?;

    Ok(res.rows_affected() > 0)
}

pub async fn delete_expired_links(pool: &PgPool) -> Result<u64, AppError> {
    let res =
        sqlx::query("DELETE FROM share_links WHERE expires_at IS NOT NULL AND expires_at <= now()")
            .execute(pool)
            .await?;
    Ok(res.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_share_codes() {
        let code = generate_share_code();
        assert_eq!(code.len(), 8);
        assert!(is_valid_share_code(&code));
        assert!(!is_valid_share_code("../abc"));
        assert!(!is_valid_share_code("ab"));
    }

    #[test]
    fn parses_expiry_options() {
        assert_eq!(ShareExpiry::from_input("7d"), ShareExpiry::Days7);
        assert_eq!(ShareExpiry::from_input("30d"), ShareExpiry::Days30);
        assert_eq!(ShareExpiry::from_input("never"), ShareExpiry::Never);
        assert!(ShareExpiry::Never.expires_at().is_none());
        assert!(ShareExpiry::Days7.expires_at().is_some());
    }
}
