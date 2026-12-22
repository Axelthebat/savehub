use chrono::{DateTime, Duration, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::middleware::CurrentUser;
use crate::error::AppError;

#[derive(FromRow)]
struct SessionUserRow {
    id: Uuid,
    username: String,
    email: String,
    role: String,
    created_at: DateTime<Utc>,
}

pub async fn create_session(
    pool: &PgPool,
    session_id_hash: &str,
    user_id: Uuid,
    ttl_days: i64,
) -> Result<DateTime<Utc>, AppError> {
    let expires_at = Utc::now() + Duration::days(ttl_days);
    sqlx::query(
        r#"
        INSERT INTO sessions (id, user_id, expires_at)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(session_id_hash)
    .bind(user_id)
    .bind(expires_at)
    .execute(pool)
    .await?;

    Ok(expires_at)
}

pub async fn find_user_by_session(
    pool: &PgPool,
    session_id_hash: &str,
) -> Result<Option<CurrentUser>, AppError> {
    let row = sqlx::query_as::<_, SessionUserRow>(
        r#"
        SELECT u.id, u.username, u.email, u.role, u.created_at
        FROM sessions s
        JOIN users u ON u.id = s.user_id
        WHERE s.id = $1 AND s.expires_at > now()
        LIMIT 1
        "#,
    )
    .bind(session_id_hash)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| CurrentUser {
        id: r.id,
        username: r.username,
        email: r.email,
        role: r.role,
        created_at: r.created_at,
    }))
}

pub async fn delete_session(pool: &PgPool, session_id_hash: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM sessions WHERE id = $1")
        .bind(session_id_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_expired_sessions(pool: &PgPool) -> Result<u64, AppError> {
    let res = sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
