use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Recent,
    Downloads,
    Relevance,
}

impl SortOrder {
    pub fn from_input(raw: Option<&str>, has_query: bool) -> Self {
        match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "downloads" => Self::Downloads,
            "recent" => Self::Recent,
            "relevance" if has_query => Self::Relevance,
            _ if has_query => Self::Relevance,
            _ => Self::Recent,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Downloads => "downloads",
            Self::Relevance => "relevance",
        }
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct SaveCardRow {
    pub id: Uuid,
    pub title: String,
    pub game_name: String,
    pub platform: String,
    pub tags: Vec<String>,
    pub file_size: i64,
    pub downloads_count: i64,
    pub created_at: DateTime<Utc>,
    pub author_username: String,
    pub cover_image: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct SaveDetailRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub game_name: String,
    pub platform: String,
    pub description: String,
    pub description_format: String,
    pub tags: Vec<String>,
    pub original_filename: String,
    pub file_size: i64,
    pub file_sha256: String,
    pub downloads_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub author_username: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct SaveImageRow {
    pub id: Uuid,
    pub image_path: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct SaveDownloadRow {
    pub file_path: String,
    pub original_filename: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct FacetCount {
    pub value: String,
    pub count: i64,
}

pub struct NewSaveRecord<'a> {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: &'a str,
    pub game_name: &'a str,
    pub platform: &'a str,
    pub description: &'a str,
    pub description_format: &'a str,
    pub tags: &'a [String],
    pub file_path: &'a str,
    pub original_filename: &'a str,
    pub file_size: i64,
    pub file_sha256: &'a str,
    pub image_paths: &'a [String],
}

pub struct UpdateSaveRecord<'a> {
    pub id: Uuid,
    pub title: &'a str,
    pub game_name: &'a str,
    pub platform: &'a str,
    pub description: &'a str,
    pub description_format: &'a str,
    pub tags: &'a [String],
    pub new_file: Option<(&'a str, &'a str, i64, &'a str)>,
    pub remove_image_ids: &'a [Uuid],
    pub add_image_paths: &'a [String],
    pub cover_image_id: Option<Uuid>,
}

pub struct SaveSearchParams<'a> {
    pub query: Option<&'a str>,
    pub platform: Option<&'a str>,
    pub tags: &'a [String],
    pub sort: SortOrder,
    pub page: i64,
    pub page_size: i64,
}

pub struct DeletedSaveAssets {
    pub file_path: String,
    pub image_paths: Vec<String>,
}

pub struct UpdatedSaveCleanup {
    pub old_file_path: Option<String>,
    pub removed_image_paths: Vec<String>,
}

fn push_filters<'a>(
    qb: &mut QueryBuilder<'a, Postgres>,
    query: Option<&'a str>,
    platform: Option<&'a str>,
    tags: &'a [String],
) {
    if let Some(q) = query {
        qb.push(" AND s.search_vector @@ websearch_to_tsquery('simple', ");
        qb.push_bind(q);
        qb.push(")");
    }
    if let Some(p) = platform {
        qb.push(" AND s.platform = ");
        qb.push_bind(p);
    }
    if !tags.is_empty() {
        qb.push(" AND s.tags @> ");
        qb.push_bind(tags);
    }
}

pub async fn search_saves(
    pool: &PgPool,
    params: &SaveSearchParams<'_>,
) -> Result<(Vec<SaveCardRow>, i64), AppError> {
    let mut count_qb: QueryBuilder<'_, Postgres> =
        QueryBuilder::new("SELECT COUNT(*)::bigint FROM saves s WHERE 1=1");
    push_filters(&mut count_qb, params.query, params.platform, params.tags);
    let total: (i64,) = count_qb.build_query_as().fetch_one(pool).await?;

    let mut qb: QueryBuilder<'_, Postgres> = QueryBuilder::new(
        r#"
        SELECT
            s.id,
            s.title,
            s.game_name,
            s.platform,
            s.tags,
            s.file_size,
            s.downloads_count,
            s.created_at,
            u.username AS author_username,
            img.image_path AS cover_image
        FROM saves s
        JOIN users u ON u.id = s.user_id
        LEFT JOIN LATERAL (
            SELECT si.image_path
            FROM save_images si
            WHERE si.save_id = s.id
            ORDER BY si.sort_order ASC, si.id ASC
            LIMIT 1
        ) img ON true
        WHERE 1=1
        "#,
    );
    push_filters(&mut qb, params.query, params.platform, params.tags);

    match (params.sort, params.query) {
        (SortOrder::Relevance, Some(q)) => {
            qb.push(" ORDER BY ts_rank_cd(s.search_vector, websearch_to_tsquery('simple', ");
            qb.push_bind(q);
            qb.push(")) DESC, s.created_at DESC");
        }
        (SortOrder::Downloads, _) => {
            qb.push(" ORDER BY s.downloads_count DESC, s.created_at DESC");
        }
        _ => {
            qb.push(" ORDER BY s.created_at DESC");
        }
    }

    let offset = (params.page.max(1) - 1) * params.page_size;
    qb.push(" LIMIT ");
    qb.push_bind(params.page_size);
    qb.push(" OFFSET ");
    qb.push_bind(offset);

    let rows: Vec<SaveCardRow> = qb.build_query_as().fetch_all(pool).await?;
    Ok((rows, total.0))
}

pub async fn list_saves_by_user(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<SaveCardRow>, AppError> {
    let rows = sqlx::query_as::<_, SaveCardRow>(
        r#"
        SELECT
            s.id,
            s.title,
            s.game_name,
            s.platform,
            s.tags,
            s.file_size,
            s.downloads_count,
            s.created_at,
            u.username AS author_username,
            img.image_path AS cover_image
        FROM saves s
        JOIN users u ON u.id = s.user_id
        LEFT JOIN LATERAL (
            SELECT si.image_path
            FROM save_images si
            WHERE si.save_id = s.id
            ORDER BY si.sort_order ASC, si.id ASC
            LIMIT 1
        ) img ON true
        WHERE s.user_id = $1
        ORDER BY s.created_at DESC
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    Ok(rows)
}

pub async fn list_platform_counts(pool: &PgPool) -> Result<Vec<FacetCount>, AppError> {
    let rows = sqlx::query_as::<_, FacetCount>(
        r#"
        SELECT platform AS value, COUNT(*)::bigint AS count
        FROM saves
        GROUP BY platform
        ORDER BY count DESC, value ASC
        "#,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_popular_tags(pool: &PgPool, limit: i64) -> Result<Vec<FacetCount>, AppError> {
    let rows = sqlx::query_as::<_, FacetCount>(
        r#"
        SELECT tag AS value, COUNT(*)::bigint AS count
        FROM saves, unnest(tags) AS tag
        GROUP BY tag
        ORDER BY count DESC, value ASC
        LIMIT $1
        "#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_distinct_games(pool: &PgPool, limit: i64) -> Result<Vec<FacetCount>, AppError> {
    let rows = sqlx::query_as::<_, FacetCount>(
        r#"
        SELECT game_name AS value, COUNT(*)::bigint AS count
        FROM saves
        GROUP BY game_name
        ORDER BY count DESC, game_name ASC
        LIMIT $1
        "#,
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn total_stats(pool: &PgPool) -> Result<(i64, i64), AppError> {
    let row: (i64, i64) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint, COALESCE(SUM(downloads_count), 0)::bigint
        FROM saves
        "#,
    )
    .fetch_one(pool)
    .await?;
    Ok(row)
}

pub async fn find_save_detail(pool: &PgPool, id: Uuid) -> Result<Option<SaveDetailRow>, AppError> {
    let row = sqlx::query_as::<_, SaveDetailRow>(
        r#"
        SELECT
            s.id,
            s.user_id,
            s.title,
            s.game_name,
            s.platform,
            s.description,
            s.description_format,
            s.tags,
            s.original_filename,
            s.file_size,
            s.file_sha256,
            s.downloads_count,
            s.created_at,
            s.updated_at,
            u.username AS author_username
        FROM saves s
        JOIN users u ON u.id = s.user_id
        WHERE s.id = $1
        LIMIT 1
        "#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn list_save_images(pool: &PgPool, save_id: Uuid) -> Result<Vec<SaveImageRow>, AppError> {
    let rows = sqlx::query_as::<_, SaveImageRow>(
        r#"
        SELECT id, image_path
        FROM save_images
        WHERE save_id = $1
        ORDER BY sort_order ASC, id ASC
        "#,
    )
    .bind(save_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn create_save(pool: &PgPool, rec: &NewSaveRecord<'_>) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;

    sqlx::query(
        r#"
        INSERT INTO saves (
            id, user_id, title, game_name, platform, description, description_format,
            tags, file_path, original_filename, file_size, file_sha256
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        "#,
    )
    .bind(rec.id)
    .bind(rec.user_id)
    .bind(rec.title)
    .bind(rec.game_name)
    .bind(rec.platform)
    .bind(rec.description)
    .bind(rec.description_format)
    .bind(rec.tags)
    .bind(rec.file_path)
    .bind(rec.original_filename)
    .bind(rec.file_size)
    .bind(rec.file_sha256)
    .execute(&mut *tx)
    .await?;

    for (idx, image_path) in rec.image_paths.iter().enumerate() {
        sqlx::query(
            r#"
            INSERT INTO save_images (id, save_id, image_path, sort_order)
            VALUES ($1, $2, $3, $4)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(rec.id)
        .bind(image_path)
        .bind(idx as i32)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

pub async fn update_save(
    pool: &PgPool,
    rec: &UpdateSaveRecord<'_>,
) -> Result<UpdatedSaveCleanup, AppError> {
    let mut tx = pool.begin().await?;

    let old_file_path: Option<String> =
        if let Some((file_path, orig_name, file_size, sha256)) = rec.new_file {
            let prev: (String,) =
                sqlx::query_as("SELECT file_path FROM saves WHERE id = $1 FOR UPDATE")
                    .bind(rec.id)
                    .fetch_one(&mut *tx)
                    .await?;

            sqlx::query(
                r#"
            UPDATE saves
            SET title = $2,
                game_name = $3,
                platform = $4,
                description = $5,
                description_format = $6,
                tags = $7,
                file_path = $8,
                original_filename = $9,
                file_size = $10,
                file_sha256 = $11,
                updated_at = now()
            WHERE id = $1
            "#,
            )
            .bind(rec.id)
            .bind(rec.title)
            .bind(rec.game_name)
            .bind(rec.platform)
            .bind(rec.description)
            .bind(rec.description_format)
            .bind(rec.tags)
            .bind(file_path)
            .bind(orig_name)
            .bind(file_size)
            .bind(sha256)
            .execute(&mut *tx)
            .await?;

            Some(prev.0)
        } else {
            sqlx::query(
                r#"
            UPDATE saves
            SET title = $2,
                game_name = $3,
                platform = $4,
                description = $5,
                description_format = $6,
                tags = $7,
                updated_at = now()
            WHERE id = $1
            "#,
            )
            .bind(rec.id)
            .bind(rec.title)
            .bind(rec.game_name)
            .bind(rec.platform)
            .bind(rec.description)
            .bind(rec.description_format)
            .bind(rec.tags)
            .execute(&mut *tx)
            .await?;

            None
        };

    let mut removed_image_paths = Vec::new();
    if !rec.remove_image_ids.is_empty() {
        let rows: Vec<(String,)> = sqlx::query_as(
            r#"
            DELETE FROM save_images
            WHERE save_id = $1 AND id = ANY($2)
            RETURNING image_path
            "#,
        )
        .bind(rec.id)
        .bind(rec.remove_image_ids)
        .fetch_all(&mut *tx)
        .await?;
        removed_image_paths = rows.into_iter().map(|r| r.0).collect();
    }

    if !rec.add_image_paths.is_empty() {
        let max_order: (i32,) = sqlx::query_as(
            "SELECT COALESCE(MAX(sort_order), -1)::int FROM save_images WHERE save_id = $1",
        )
        .bind(rec.id)
        .fetch_one(&mut *tx)
        .await?;

        for (offset, image_path) in rec.add_image_paths.iter().enumerate() {
            sqlx::query(
                r#"
                INSERT INTO save_images (id, save_id, image_path, sort_order)
                VALUES ($1, $2, $3, $4)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(rec.id)
            .bind(image_path)
            .bind(max_order.0 + 1 + offset as i32)
            .execute(&mut *tx)
            .await?;
        }
    }

    if let Some(cover_id) = rec.cover_image_id {
        let remaining_ids: Vec<(Uuid,)> = sqlx::query_as(
            r#"
            SELECT id
            FROM save_images
            WHERE save_id = $1
            ORDER BY (id = $2) DESC, sort_order ASC, id ASC
            "#,
        )
        .bind(rec.id)
        .bind(cover_id)
        .fetch_all(&mut *tx)
        .await?;

        for (idx, (img_id,)) in remaining_ids.into_iter().enumerate() {
            sqlx::query("UPDATE save_images SET sort_order = $2 WHERE id = $1 AND save_id = $3")
                .bind(img_id)
                .bind(idx as i32)
                .bind(rec.id)
                .execute(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;
    Ok(UpdatedSaveCleanup {
        old_file_path,
        removed_image_paths,
    })
}

pub async fn delete_save(pool: &PgPool, id: Uuid) -> Result<Option<DeletedSaveAssets>, AppError> {
    let mut tx = pool.begin().await?;

    let image_rows: Vec<(String,)> =
        sqlx::query_as("SELECT image_path FROM save_images WHERE save_id = $1")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;

    let deleted: Option<(String,)> =
        sqlx::query_as("DELETE FROM saves WHERE id = $1 RETURNING file_path")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;

    tx.commit().await?;

    Ok(deleted.map(|(file_path,)| DeletedSaveAssets {
        file_path,
        image_paths: image_rows.into_iter().map(|r| r.0).collect(),
    }))
}

pub async fn find_save_for_download(
    pool: &PgPool,
    id: Uuid,
) -> Result<Option<SaveDownloadRow>, AppError> {
    let row = sqlx::query_as::<_, SaveDownloadRow>(
        r#"
        SELECT file_path, original_filename
        FROM saves
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn increment_downloads(pool: &PgPool, id: Uuid) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE saves
        SET downloads_count = downloads_count + 1
        WHERE id = $1
        "#,
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}
