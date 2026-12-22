use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub is_banned: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct PublicUserRow {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub role: String,
    pub is_master: bool,
    pub is_banned: bool,
    pub avatar_path: Option<String>,
    pub bio: String,
    pub show_email: bool,
    pub show_join_date: bool,
    pub show_saves: bool,
    pub profile_public: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct AdminUserRow {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub role: String,
    pub is_master: bool,
    pub is_banned: bool,
    pub created_at: DateTime<Utc>,
    pub saves_count: i64,
}

pub async fn create_user(
    pool: &PgPool,
    username: &str,
    email: &str,
    password_hash: &str,
) -> Result<UserRow, AppError> {
    let id = Uuid::new_v4();
    let result = sqlx::query_as::<_, UserRow>(
        r#"
        INSERT INTO users (id, username, email, password_hash, role)
        VALUES ($1, $2, $3, $4, 'user')
        RETURNING id, username, password_hash, is_banned
        "#,
    )
    .bind(id)
    .bind(username)
    .bind(email)
    .bind(password_hash)
    .fetch_one(pool)
    .await;

    match result {
        Ok(user) => Ok(user),
        Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("23505") => {
            let constraint = db_err.constraint().unwrap_or("");
            if constraint.contains("email") {
                Err(AppError::Conflict(
                    "Já existe uma conta cadastrada com este e-mail.".to_string(),
                ))
            } else {
                Err(AppError::Conflict(
                    "Este nome de usuário já está em uso.".to_string(),
                ))
            }
        }
        Err(err) => Err(err.into()),
    }
}

pub async fn find_by_login_identifier(
    pool: &PgPool,
    identifier: &str,
) -> Result<Option<UserRow>, AppError> {
    let user = sqlx::query_as::<_, UserRow>(
        r#"
        SELECT id, username, password_hash, is_banned
        FROM users
        WHERE lower(email) = lower($1) OR lower(username) = lower($1)
        LIMIT 1
        "#,
    )
    .bind(identifier)
    .fetch_optional(pool)
    .await?;

    Ok(user)
}

pub async fn find_password_hash(pool: &PgPool, user_id: Uuid) -> Result<Option<String>, AppError> {
    let hash = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1 LIMIT 1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    Ok(hash)
}

pub async fn find_public_by_username(
    pool: &PgPool,
    username: &str,
) -> Result<Option<PublicUserRow>, AppError> {
    let user = sqlx::query_as::<_, PublicUserRow>(
        r#"
        SELECT
            id, username, email, role, is_master, is_banned,
            avatar_path, bio, show_email, show_join_date, show_saves,
            profile_public, created_at
        FROM users
        WHERE lower(username) = lower($1)
        LIMIT 1
        "#,
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub struct ProfileSettingsUpdate<'a> {
    pub user_id: Uuid,
    pub email: &'a str,
    pub bio: &'a str,
    pub show_email: bool,
    pub show_join_date: bool,
    pub show_saves: bool,
    pub profile_public: bool,
}

pub async fn update_profile_settings(
    pool: &PgPool,
    p: &ProfileSettingsUpdate<'_>,
) -> Result<(), AppError> {
    let result = sqlx::query(
        r#"
        UPDATE users
        SET email = $2,
            bio = $3,
            show_email = $4,
            show_join_date = $5,
            show_saves = $6,
            profile_public = $7
        WHERE id = $1
        "#,
    )
    .bind(p.user_id)
    .bind(p.email)
    .bind(p.bio)
    .bind(p.show_email)
    .bind(p.show_join_date)
    .bind(p.show_saves)
    .bind(p.profile_public)
    .execute(pool)
    .await;

    match result {
        Ok(_) => Ok(()),
        Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("23505") => Err(
            AppError::Conflict("Este e-mail já está em uso por outra conta.".to_string()),
        ),
        Err(err) => Err(err.into()),
    }
}

pub async fn update_avatar(
    pool: &PgPool,
    user_id: Uuid,
    avatar_path: Option<&str>,
) -> Result<Option<String>, AppError> {
    let mut tx = pool.begin().await?;
    let previous: Option<String> =
        sqlx::query_scalar("SELECT avatar_path FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
    sqlx::query("UPDATE users SET avatar_path = $2 WHERE id = $1")
        .bind(user_id)
        .bind(avatar_path)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(previous)
}

pub async fn update_password(
    pool: &PgPool,
    user_id: Uuid,
    new_password_hash: &str,
    keep_session_id: Option<&str>,
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(user_id)
        .bind(new_password_hash)
        .execute(&mut *tx)
        .await?;

    if let Some(sid) = keep_session_id {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id <> $2")
            .bind(user_id)
            .bind(sid)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }

    tx.commit().await?;
    Ok(())
}

pub async fn list_all_for_admin(pool: &PgPool) -> Result<Vec<AdminUserRow>, AppError> {
    let rows = sqlx::query_as::<_, AdminUserRow>(
        r#"
        SELECT
            u.id,
            u.username,
            u.email,
            u.role,
            u.is_master,
            u.is_banned,
            u.created_at,
            COUNT(s.id)::bigint AS saves_count
        FROM users u
        LEFT JOIN saves s ON s.user_id = u.id
        GROUP BY u.id
        ORDER BY u.is_master DESC, u.role ASC, u.created_at ASC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn find_admin_target(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Option<(String, String, bool, bool)>, AppError> {
    let row = sqlx::query_as(
        "SELECT username, role, is_master, is_banned FROM users WHERE id = $1 LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn set_user_role(pool: &PgPool, user_id: Uuid, role: &str) -> Result<(), AppError> {
    sqlx::query("UPDATE users SET role = $2 WHERE id = $1 AND is_master = FALSE")
        .bind(user_id)
        .bind(role)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_user_banned(pool: &PgPool, user_id: Uuid, banned: bool) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE users SET is_banned = $2 WHERE id = $1 AND is_master = FALSE")
        .bind(user_id)
        .bind(banned)
        .execute(&mut *tx)
        .await?;
    if banned {
        sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
