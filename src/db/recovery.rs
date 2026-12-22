use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;

const CODE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
pub const RECOVERY_CODE_COUNT: usize = 8;

pub fn generate_recovery_code() -> String {
    let mut bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| CODE_ALPHABET[(*b as usize) % CODE_ALPHABET.len()] as char)
        .collect();
    format!(
        "{}-{}-{}",
        chars[0..4].iter().collect::<String>(),
        chars[4..8].iter().collect::<String>(),
        chars[8..12].iter().collect::<String>(),
    )
}

pub fn normalize_recovery_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

pub fn hash_recovery_code(raw: &str) -> String {
    let norm = normalize_recovery_code(raw);
    let mut hasher = Sha256::new();
    hasher.update(norm.as_bytes());
    hex::encode(hasher.finalize())
}

pub async fn regenerate_codes(pool: &PgPool, user_id: Uuid) -> Result<Vec<String>, AppError> {
    let mut plain_codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    for _ in 0..RECOVERY_CODE_COUNT {
        plain_codes.push(generate_recovery_code());
    }

    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

    for code in &plain_codes {
        let code_hash = hash_recovery_code(code);
        sqlx::query(
            r#"
            INSERT INTO recovery_codes (id, user_id, code_hash)
            VALUES ($1, $2, $3)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(code_hash)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(plain_codes)
}

pub async fn count_unused_codes(pool: &PgPool, user_id: Uuid) -> Result<i64, AppError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM recovery_codes WHERE user_id = $1 AND used_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn consume_code_and_reset_password(
    pool: &PgPool,
    user_id: Uuid,
    raw_code: &str,
    new_password_hash: &str,
) -> Result<bool, AppError> {
    let normalized = normalize_recovery_code(raw_code);
    if normalized.len() < 8 || normalized.len() > 24 {
        return Ok(false);
    }
    let code_hash = hash_recovery_code(&normalized);

    let mut tx = pool.begin().await?;
    let consumed: Option<(Uuid,)> = sqlx::query_as(
        r#"
        UPDATE recovery_codes
        SET used_at = now()
        WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL
        RETURNING id
        "#,
    )
    .bind(user_id)
    .bind(&code_hash)
    .fetch_optional(&mut *tx)
    .await?;

    if consumed.is_none() {
        return Ok(false);
    }

    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(user_id)
        .bind(new_password_hash)
        .execute(&mut *tx)
        .await?;

    // Revoke all existing sessions on password recovery
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_hashes_recovery_codes() {
        let code = generate_recovery_code();
        assert_eq!(code.len(), 14);
        assert_eq!(
            hash_recovery_code(&code),
            hash_recovery_code(&code.to_ascii_lowercase().replace('-', " "))
        );
    }
}
