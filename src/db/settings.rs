use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, FromRow)]
pub struct SiteSettings {
    pub site_name: String,
    pub site_description: String,
    pub allow_registration: bool,
    pub allow_comments: bool,
    pub profanity_filter_enabled: bool,
    pub blocked_words: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct AuditLogRow {
    pub action: String,
    pub target: String,
    pub details: String,
    pub created_at: DateTime<Utc>,
    pub actor_username: Option<String>,
}

pub async fn get_settings(pool: &PgPool) -> Result<SiteSettings, AppError> {
    let row = sqlx::query_as::<_, SiteSettings>(
        r#"
        SELECT site_name, site_description, allow_registration, allow_comments,
               profanity_filter_enabled, blocked_words
        FROM site_settings
        WHERE id = 1
        "#,
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn is_setup_completed(pool: &PgPool) -> Result<bool, AppError> {
    let done: bool = sqlx::query_scalar("SELECT setup_completed FROM site_settings WHERE id = 1")
        .fetch_one(pool)
        .await?;
    Ok(done)
}

pub struct SetupParams<'a> {
    pub site_name: &'a str,
    pub site_description: &'a str,
    pub allow_registration: bool,
    pub allow_comments: bool,
    pub username: &'a str,
    pub email: &'a str,
    pub password_hash: &'a str,
}

pub async fn complete_setup(pool: &PgPool, p: &SetupParams<'_>) -> Result<Option<Uuid>, AppError> {
    let mut tx = pool.begin().await?;

    // Serialize concurrent setup attempts
    let row: (bool,) =
        sqlx::query_as("SELECT setup_completed FROM site_settings WHERE id = 1 FOR UPDATE")
            .fetch_one(&mut *tx)
            .await?;

    if row.0 {
        return Ok(None);
    }

    let user_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO users (id, username, email, password_hash, role, is_master)
        VALUES ($1, $2, $3, $4, 'admin', TRUE)
        "#,
    )
    .bind(user_id)
    .bind(p.username)
    .bind(p.email)
    .bind(p.password_hash)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        UPDATE site_settings
        SET site_name = $1,
            site_description = $2,
            allow_registration = $3,
            allow_comments = $4,
            setup_completed = TRUE,
            updated_at = now()
        WHERE id = 1
        "#,
    )
    .bind(p.site_name)
    .bind(p.site_description)
    .bind(p.allow_registration)
    .bind(p.allow_comments)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO audit_logs (id, actor_user_id, action, target, details)
        VALUES ($1, $2, 'setup.completed', $3, 'Admin master e onboarding configurados')
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(p.username)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some(user_id))
}

pub struct SiteSettingsUpdate<'a> {
    pub site_name: &'a str,
    pub site_description: &'a str,
    pub allow_registration: bool,
    pub allow_comments: bool,
    pub profanity_filter_enabled: bool,
    pub blocked_words: &'a str,
}

pub async fn update_settings(pool: &PgPool, p: &SiteSettingsUpdate<'_>) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE site_settings
        SET site_name = $1,
            site_description = $2,
            allow_registration = $3,
            allow_comments = $4,
            profanity_filter_enabled = $5,
            blocked_words = $6,
            updated_at = now()
        WHERE id = 1
        "#,
    )
    .bind(p.site_name)
    .bind(p.site_description)
    .bind(p.allow_registration)
    .bind(p.allow_comments)
    .bind(p.profanity_filter_enabled)
    .bind(p.blocked_words)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn log_audit(
    pool: &PgPool,
    actor_user_id: Option<Uuid>,
    action: &str,
    target: &str,
    details: &str,
) {
    if let Err(err) = sqlx::query(
        r#"
        INSERT INTO audit_logs (id, actor_user_id, action, target, details)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(actor_user_id)
    .bind(action)
    .bind(target)
    .bind(details)
    .execute(pool)
    .await
    {
        tracing::warn!(error = %err, action, "failed to write audit log");
    }
}

pub async fn list_recent_audit_logs(
    pool: &PgPool,
    limit: i64,
) -> Result<Vec<AuditLogRow>, AppError> {
    let rows = sqlx::query_as::<_, AuditLogRow>(
        r#"
        SELECT a.action, a.target, a.details, a.created_at, u.username AS actor_username
        FROM audit_logs a
        LEFT JOIN users u ON u.id = a.actor_user_id
        ORDER BY a.created_at DESC
        LIMIT $1
        "#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
