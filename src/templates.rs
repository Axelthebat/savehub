use askama::Template;
use chrono::{DateTime, Utc};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use uuid::Uuid;

use crate::auth::middleware::CurrentUser;
use crate::db::saves::{FacetCount, SaveCardRow, SaveDetailRow, SaveImageRow};
use crate::markdown::DescriptionFormat;

pub struct SaveCardView {
    pub id: Uuid,
    pub title: String,
    pub game_name: String,
    pub platform: String,
    pub tags: Vec<String>,
    pub file_size_human: String,
    pub downloads_count: i64,
    pub created_at_human: String,
    pub author_username: String,
    pub cover_url: Option<String>,
}

fn cover_url_from_opt(image_path: Option<String>) -> Option<String> {
    image_path.map(|name| format!("/media/images/{name}"))
}

pub fn card_from_row(r: SaveCardRow) -> SaveCardView {
    SaveCardView {
        id: r.id,
        title: r.title,
        game_name: r.game_name,
        platform: r.platform,
        tags: r.tags,
        file_size_human: format_bytes(r.file_size),
        downloads_count: r.downloads_count,
        created_at_human: format_date(&r.created_at),
        author_username: r.author_username,
        cover_url: cover_url_from_opt(r.cover_image),
    }
}

pub struct SaveImageView {
    pub id: Uuid,
    pub url: String,
}

impl From<SaveImageRow> for SaveImageView {
    fn from(r: SaveImageRow) -> Self {
        Self {
            id: r.id,
            url: format!("/media/images/{}", r.image_path),
        }
    }
}

pub struct TagHref {
    pub label: String,
    pub url: String,
}

pub struct SaveDetailView {
    pub id: Uuid,
    pub title: String,
    pub game_name: String,
    pub platform: String,
    pub platform_url: String,
    pub description_raw: String,
    pub description_html: String,
    pub is_markdown: bool,
    pub tags: Vec<TagHref>,
    pub original_filename: String,
    pub file_size_human: String,
    pub file_sha256: String,
    pub downloads_count: i64,
    pub created_at_human: String,
    pub updated_at_human: String,
    pub is_updated: bool,
    pub author_username: String,
    pub images: Vec<SaveImageView>,
}

impl SaveDetailView {
    pub fn from_row(r: SaveDetailRow, images: Vec<SaveImageRow>, description_html: String) -> Self {
        let is_markdown = DescriptionFormat::from_input(&r.description_format).is_markdown();
        let is_updated = (r.updated_at - r.created_at).num_seconds() > 2;
        let platform_url = build_catalog_url("", &r.platform, &[], "recent", 1);
        let tags = r
            .tags
            .into_iter()
            .map(|t| {
                let single = [t.clone()];
                let url = build_catalog_url("", "", &single, "recent", 1);
                TagHref { label: t, url }
            })
            .collect();
        Self {
            id: r.id,
            title: r.title,
            game_name: r.game_name,
            platform: r.platform,
            platform_url,
            description_raw: r.description,
            description_html,
            is_markdown,
            tags,
            original_filename: r.original_filename,
            file_size_human: format_bytes(r.file_size),
            file_sha256: r.file_sha256,
            downloads_count: r.downloads_count,
            created_at_human: format_date_time(&r.created_at),
            updated_at_human: format_date_time(&r.updated_at),
            is_updated,
            author_username: r.author_username,
            images: images.into_iter().map(SaveImageView::from).collect(),
        }
    }
}

pub struct NavState<'a> {
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
}

impl<'a> NavState<'a> {
    pub fn from_user(
        user: Option<&'a CurrentUser>,
        allow_registration: bool,
        current_path: &'a str,
    ) -> Self {
        Self {
            current_user_name: user.map(|u| u.username.as_str()),
            current_user_is_admin: user.is_some_and(CurrentUser::is_admin),
            allow_registration,
            current_path,
        }
    }
}

pub struct TagLink {
    pub value: String,
    pub count: i64,
    pub active: bool,
    pub toggle_url: String,
}

pub struct PlatformLink {
    pub value: String,
    pub count: i64,
    pub active: bool,
    pub url: String,
}

pub struct PageLink {
    pub number: i64,
    pub active: bool,
    pub url: String,
}

pub struct CatalogGridData {
    pub saves: Vec<SaveCardView>,
    pub total_count: i64,
    pub total_pages: i64,
    pub query: String,
    pub platform: String,
    pub active_tags: Vec<String>,
    pub sort: String,
    pub prev_url: Option<String>,
    pub next_url: Option<String>,
    pub page_links: Vec<PageLink>,
    pub clear_url: String,
    pub has_filters: bool,
}

#[derive(Template)]
#[template(path = "partials/save_grid.html")]
pub struct SaveGridPartial {
    pub grid: CatalogGridData,
}

#[derive(Template)]
#[template(path = "index.html")]
pub struct IndexTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub grid: CatalogGridData,
    pub platforms: Vec<PlatformLink>,
    pub all_platform_options: &'a [&'a str],
    pub popular_tags: Vec<TagLink>,
    pub total_saves_all: i64,
    pub total_downloads_all: i64,
}

#[derive(Template)]
#[template(path = "save_detail.html")]
pub struct SaveDetailTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub save: SaveDetailView,
    pub can_manage: bool,
    pub status_banner: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "save_form.html")]
pub struct SaveFormTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub is_edit: bool,
    pub action_url: String,
    pub cancel_url: String,
    pub error_message: Option<String>,
    pub save_title: String,
    pub game_name: String,
    pub platform: String,
    pub tags_csv: String,
    pub description: String,
    pub description_format: String,
    pub platform_options: &'a [&'a str],
    pub existing_filename: Option<String>,
    pub existing_images: Vec<SaveImageView>,
    pub max_save_mb: u64,
    pub max_image_mb: u64,
    pub max_images_per_save: usize,
}

#[derive(Template)]
#[template(path = "auth_login.html")]
pub struct LoginTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub error_message: Option<String>,
    pub identifier: String,
    pub next: String,
}

#[derive(Template)]
#[template(path = "auth_register.html")]
pub struct RegisterTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub error_message: Option<String>,
    pub username: String,
    pub email: String,
}

#[derive(Template)]
#[template(path = "profile.html")]
pub struct ProfileTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub username: &'a str,
    pub email: &'a str,
    pub role: &'a str,
    pub member_since: String,
    pub saves: Vec<SaveCardView>,
    pub total_downloads: i64,
}

pub fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_date(dt: &DateTime<Utc>) -> String {
    dt.format("%d/%m/%Y").to_string()
}

pub fn format_date_time(dt: &DateTime<Utc>) -> String {
    dt.format("%d/%m/%Y %H:%M UTC").to_string()
}

pub fn normalize_tags(raw: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for piece in raw.split(',') {
        let normalized = piece
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if normalized.is_empty() {
            continue;
        }
        let truncated: String = normalized.chars().take(32).collect();
        if !tags.contains(&truncated) {
            tags.push(truncated);
        }
        if tags.len() >= 10 {
            break;
        }
    }
    tags
}

pub fn build_catalog_url(
    q: &str,
    platform: &str,
    tags: &[String],
    sort: &str,
    page: i64,
) -> String {
    let mut params = Vec::new();
    if !q.is_empty() {
        params.push(format!("q={}", utf8_percent_encode(q, NON_ALPHANUMERIC)));
    }
    if !platform.is_empty() {
        params.push(format!(
            "platform={}",
            utf8_percent_encode(platform, NON_ALPHANUMERIC)
        ));
    }
    if !tags.is_empty() {
        let joined = tags.join(",");
        params.push(format!(
            "tag={}",
            utf8_percent_encode(&joined, NON_ALPHANUMERIC)
        ));
    }
    if !sort.is_empty() && sort != "recent" && !(sort == "relevance" && !q.is_empty()) {
        params.push(format!(
            "sort={}",
            utf8_percent_encode(sort, NON_ALPHANUMERIC)
        ));
    }
    if page > 1 {
        params.push(format!("page={page}"));
    }

    if params.is_empty() {
        "/".to_string()
    } else {
        format!("/?{}", params.join("&"))
    }
}

pub fn build_platform_links(
    facets: Vec<FacetCount>,
    q: &str,
    active_platform: &str,
    active_tags: &[String],
    sort: &str,
) -> Vec<PlatformLink> {
    facets
        .into_iter()
        .map(|f| {
            let active = f.value == active_platform;
            let next_platform = if active { "" } else { f.value.as_str() };
            let url = build_catalog_url(q, next_platform, active_tags, sort, 1);
            PlatformLink {
                value: f.value,
                count: f.count,
                active,
                url,
            }
        })
        .collect()
}

pub fn build_tag_links(
    facets: Vec<FacetCount>,
    q: &str,
    active_platform: &str,
    active_tags: &[String],
    sort: &str,
) -> Vec<TagLink> {
    facets
        .into_iter()
        .map(|f| {
            let active = active_tags.iter().any(|t| t == &f.value);
            let mut next_tags = active_tags.to_vec();
            if active {
                next_tags.retain(|t| t != &f.value);
            } else {
                next_tags.push(f.value.clone());
            }
            let toggle_url = build_catalog_url(q, active_platform, &next_tags, sort, 1);
            TagLink {
                value: f.value,
                count: f.count,
                active,
                toggle_url,
            }
        })
        .collect()
}
