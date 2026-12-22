use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub password_hash: String,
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
        RETURNING id, password_hash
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
        SELECT id, password_hash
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
