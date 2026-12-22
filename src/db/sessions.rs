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
    is_master: bool,
    avatar_path: Option<String>,
    bio: String,
    show_email: bool,
    show_join_date: bool,
    show_saves: bool,
    profile_public: bool,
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
        SELECT
            u.id, u.username, u.email, u.role, u.is_master,
            u.avatar_path, u.bio, u.show_email, u.show_join_date,
            u.show_saves, u.profile_public
        FROM sessions s
        JOIN users u ON u.id = s.user_id
        WHERE s.id = $1 AND s.expires_at > now() AND u.is_banned = FALSE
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
        is_master: r.is_master,
        avatar_path: r.avatar_path,
        bio: r.bio,
        show_email: r.show_email,
        show_join_date: r.show_join_date,
        show_saves: r.show_saves,
        profile_public: r.profile_public,
    }))
}

pub async fn delete_session(pool: &PgPool, session_id_hash: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM sessions WHERE id = $1")
        .bind(session_id_hash)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_other_sessions(
    pool: &PgPool,
    user_id: Uuid,
    current_session_hash: &str,
) -> Result<u64, AppError> {
    let res = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id <> $2")
        .bind(user_id)
        .bind(current_session_hash)
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}

pub async fn count_user_sessions(pool: &PgPool, user_id: Uuid) -> Result<i64, AppError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM sessions WHERE user_id = $1 AND expires_at > now()",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn delete_expired_sessions(pool: &PgPool) -> Result<u64, AppError> {
    let res = sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    Ok(res.rows_affected())
}
