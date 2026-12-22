use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, Default)]
pub struct VoteSummary {
    pub likes: i64,
    pub dislikes: i64,
    pub user_vote: i16,
}

#[derive(Debug, Clone, FromRow)]
pub struct CommentRow {
    pub id: Uuid,
    pub author_id: Uuid,
    pub author_username: String,
    pub author_avatar_path: Option<String>,
    pub author_role: String,
    pub author_is_master: bool,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

pub async fn get_save_votes(
    pool: &PgPool,
    save_id: Uuid,
    current_user_id: Option<Uuid>,
) -> Result<VoteSummary, AppError> {
    let counts: (i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE value = 1)::bigint,
            COUNT(*) FILTER (WHERE value = -1)::bigint
        FROM save_votes
        WHERE save_id = $1
        "#,
    )
    .bind(save_id)
    .fetch_one(pool)
    .await?;

    let user_vote = if let Some(uid) = current_user_id {
        sqlx::query_scalar::<_, i16>(
            "SELECT value FROM save_votes WHERE save_id = $1 AND user_id = $2",
        )
        .bind(save_id)
        .bind(uid)
        .fetch_optional(pool)
        .await?
        .unwrap_or(0)
    } else {
        0
    };

    Ok(VoteSummary {
        likes: counts.0,
        dislikes: counts.1,
        user_vote,
    })
}

pub async fn toggle_save_vote(
    pool: &PgPool,
    save_id: Uuid,
    user_id: Uuid,
    value: i16,
) -> Result<(), AppError> {
    let existing: Option<i16> =
        sqlx::query_scalar("SELECT value FROM save_votes WHERE save_id = $1 AND user_id = $2")
            .bind(save_id)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;

    if existing == Some(value) {
        sqlx::query("DELETE FROM save_votes WHERE save_id = $1 AND user_id = $2")
            .bind(save_id)
            .bind(user_id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query(
            r#"
            INSERT INTO save_votes (save_id, user_id, value)
            VALUES ($1, $2, $3)
            ON CONFLICT (save_id, user_id)
            DO UPDATE SET value = EXCLUDED.value, created_at = now()
            "#,
        )
        .bind(save_id)
        .bind(user_id)
        .bind(value)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn get_profile_votes(
    pool: &PgPool,
    target_user_id: Uuid,
    current_user_id: Option<Uuid>,
) -> Result<VoteSummary, AppError> {
    let counts: (i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE value = 1)::bigint,
            COUNT(*) FILTER (WHERE value = -1)::bigint
        FROM profile_votes
        WHERE target_user_id = $1
        "#,
    )
    .bind(target_user_id)
    .fetch_one(pool)
    .await?;

    let user_vote = if let Some(uid) = current_user_id {
        sqlx::query_scalar::<_, i16>(
            "SELECT value FROM profile_votes WHERE target_user_id = $1 AND voter_id = $2",
        )
        .bind(target_user_id)
        .bind(uid)
        .fetch_optional(pool)
        .await?
        .unwrap_or(0)
    } else {
        0
    };

    Ok(VoteSummary {
        likes: counts.0,
        dislikes: counts.1,
        user_vote,
    })
}

pub async fn toggle_profile_vote(
    pool: &PgPool,
    target_user_id: Uuid,
    voter_id: Uuid,
    value: i16,
) -> Result<(), AppError> {
    if target_user_id == voter_id {
        return Err(AppError::BadRequest(
            "Você não pode votar no próprio perfil.".to_string(),
        ));
    }

    let existing: Option<i16> = sqlx::query_scalar(
        "SELECT value FROM profile_votes WHERE target_user_id = $1 AND voter_id = $2",
    )
    .bind(target_user_id)
    .bind(voter_id)
    .fetch_optional(pool)
    .await?;

    if existing == Some(value) {
        sqlx::query("DELETE FROM profile_votes WHERE target_user_id = $1 AND voter_id = $2")
            .bind(target_user_id)
            .bind(voter_id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query(
            r#"
            INSERT INTO profile_votes (target_user_id, voter_id, value)
            VALUES ($1, $2, $3)
            ON CONFLICT (target_user_id, voter_id)
            DO UPDATE SET value = EXCLUDED.value, created_at = now()
            "#,
        )
        .bind(target_user_id)
        .bind(voter_id)
        .bind(value)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn list_save_comments(pool: &PgPool, save_id: Uuid) -> Result<Vec<CommentRow>, AppError> {
    let rows = sqlx::query_as::<_, CommentRow>(
        r#"
        SELECT
            c.id,
            u.id AS author_id,
            u.username AS author_username,
            u.avatar_path AS author_avatar_path,
            u.role AS author_role,
            u.is_master AS author_is_master,
            c.body,
            c.created_at
        FROM save_comments c
        JOIN users u ON u.id = c.user_id
        WHERE c.save_id = $1
        ORDER BY c.created_at DESC
        LIMIT 100
        "#,
    )
    .bind(save_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_save_comment(
    pool: &PgPool,
    save_id: Uuid,
    user_id: Uuid,
    body: &str,
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        INSERT INTO save_comments (id, save_id, user_id, body)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(save_id)
    .bind(user_id)
    .bind(body)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_save_comment_owner(
    pool: &PgPool,
    save_id: Uuid,
    comment_id: Uuid,
) -> Result<Option<Uuid>, AppError> {
    let owner = sqlx::query_scalar(
        "SELECT user_id FROM save_comments WHERE id = $1 AND save_id = $2 LIMIT 1",
    )
    .bind(comment_id)
    .bind(save_id)
    .fetch_optional(pool)
    .await?;
    Ok(owner)
}

pub async fn delete_save_comment(
    pool: &PgPool,
    save_id: Uuid,
    comment_id: Uuid,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM save_comments WHERE id = $1 AND save_id = $2")
        .bind(comment_id)
        .bind(save_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list_profile_comments(
    pool: &PgPool,
    profile_user_id: Uuid,
) -> Result<Vec<CommentRow>, AppError> {
    let rows = sqlx::query_as::<_, CommentRow>(
        r#"
        SELECT
            c.id,
            u.id AS author_id,
            u.username AS author_username,
            u.avatar_path AS author_avatar_path,
            u.role AS author_role,
            u.is_master AS author_is_master,
            c.body,
            c.created_at
        FROM profile_comments c
        JOIN users u ON u.id = c.author_id
        WHERE c.profile_user_id = $1
        ORDER BY c.created_at DESC
        LIMIT 100
        "#,
    )
    .bind(profile_user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_profile_comment(
    pool: &PgPool,
    profile_user_id: Uuid,
    author_id: Uuid,
    body: &str,
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        INSERT INTO profile_comments (id, profile_user_id, author_id, body)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(Uuid::new_v4())
    .bind(profile_user_id)
    .bind(author_id)
    .bind(body)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_profile_comment_owner(
    pool: &PgPool,
    profile_user_id: Uuid,
    comment_id: Uuid,
) -> Result<Option<Uuid>, AppError> {
    let owner = sqlx::query_scalar(
        "SELECT author_id FROM profile_comments WHERE id = $1 AND profile_user_id = $2 LIMIT 1",
    )
    .bind(comment_id)
    .bind(profile_user_id)
    .fetch_optional(pool)
    .await?;
    Ok(owner)
}

pub async fn delete_profile_comment(
    pool: &PgPool,
    profile_user_id: Uuid,
    comment_id: Uuid,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM profile_comments WHERE id = $1 AND profile_user_id = $2")
        .bind(comment_id)
        .bind(profile_user_id)
        .execute(pool)
        .await?;
    Ok(())
}
