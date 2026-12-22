use askama::Template;
use axum::http::HeaderMap;
use axum::http::header;
use chrono::{DateTime, Utc};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use uuid::Uuid;

use crate::auth::middleware::CurrentUser;
use crate::db::saves::{FacetCount, SaveCardRow, SaveDetailRow, SaveImageRow};
use crate::db::share_links::ShareLinkRow;
use crate::db::social::CommentRow;
use crate::db::versions::SaveVersionRow;
use crate::markdown::DescriptionFormat;

pub const ASSET_HASH: &str = env!("SAVEHUB_ASSET_HASH");

pub struct SaveCardView {
    pub id: Uuid,
    pub title: String,
    pub game_name: String,
    pub game_initials: String,
    pub cover_theme: usize,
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

pub fn avatar_url_from_opt(avatar_path: Option<String>) -> Option<String> {
    avatar_path.map(|name| format!("/media/avatars/{name}"))
}

pub struct SaveVersionView {
    pub version_label: String,
    pub version_number: i32,
    pub changelog: String,
    pub file_size_human: String,
    pub sha_short: String,
    pub downloads_count: i64,
    pub created_at_human: String,
    pub author_username: String,
    pub download_url: String,
    pub is_latest: bool,
}

impl SaveVersionView {
    pub fn from_row(save_id: Uuid, v: SaveVersionRow, is_latest: bool) -> Self {
        let sha_short: String = v.file_sha256.chars().take(10).collect();
        Self {
            version_label: v.version_label,
            version_number: v.version_number,
            changelog: v.changelog,
            file_size_human: format_bytes(v.file_size),
            sha_short,
            downloads_count: v.downloads_count,
            created_at_human: format_date_time(&v.created_at),
            author_username: v.author_username,
            download_url: format!("/saves/{save_id}/versions/{}/download", v.id),
            is_latest,
        }
    }
}

pub struct CommentView {
    pub id: Uuid,
    pub author_username: String,
    pub author_initials: String,
    pub author_avatar_url: Option<String>,
    pub author_is_admin: bool,
    pub author_is_master: bool,
    pub body: String,
    pub created_at_human: String,
    pub can_delete: bool,
}

impl CommentView {
    pub fn from_row(r: CommentRow, can_delete: bool) -> Self {
        let initials = game_initials(&r.author_username);
        Self {
            id: r.id,
            author_username: r.author_username,
            author_initials: initials,
            author_avatar_url: avatar_url_from_opt(r.author_avatar_path),
            author_is_admin: r.author_role == "admin",
            author_is_master: r.author_is_master,
            body: r.body,
            created_at_human: format_date_time(&r.created_at),
            can_delete,
        }
    }
}

pub struct AdminUserView {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub role: String,
    pub is_master: bool,
    pub is_banned: bool,
    pub created_at_human: String,
    pub saves_count: i64,
}

pub struct AdminAuditView {
    pub action: String,
    pub actor: String,
    pub target: String,
    pub details: String,
    pub created_at_human: String,
}

pub fn cover_theme_index(game_name: &str) -> usize {
    let mut hash: u64 = 14695981039346656037;
    for byte in game_name.to_ascii_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    (hash % 6) as usize
}

pub fn game_initials(game_name: &str) -> String {
    let initials: String = game_name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .filter(|word| {
            let lower = word.to_ascii_lowercase();
            !matches!(
                lower.as_str(),
                "of" | "the" | "and" | "de" | "da" | "do" | "in" | "a" | "o"
            )
        })
        .take(3)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect();

    if initials.is_empty() {
        game_name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .flat_map(char::to_uppercase)
            .collect()
    } else {
        initials
    }
}

pub fn card_from_row(r: SaveCardRow) -> SaveCardView {
    let initials = game_initials(&r.game_name);
    let theme = cover_theme_index(&r.game_name);
    SaveCardView {
        id: r.id,
        title: r.title,
        game_name: r.game_name,
        game_initials: initials,
        cover_theme: theme,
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
    pub is_cover: bool,
}

pub fn image_views_from_rows(rows: Vec<SaveImageRow>) -> Vec<SaveImageView> {
    rows.into_iter()
        .enumerate()
        .map(|(idx, r)| SaveImageView {
            id: r.id,
            url: format!("/media/images/{}", r.image_path),
            is_cover: idx == 0,
        })
        .collect()
}

pub struct TagHref {
    pub label: String,
    pub url: String,
}

pub struct ShareLinkView {
    pub id: Uuid,
    pub short_url: String,
    pub expiry_label: String,
    pub is_expired: bool,
    pub clicks_count: i64,
}

impl ShareLinkView {
    pub fn from_row(r: ShareLinkRow, base_url: &str) -> Self {
        let now = Utc::now();
        let is_expired = r.expires_at.is_some_and(|exp| exp <= now);
        let expiry_label = match r.expires_at {
            None => "Nunca expira".to_string(),
            Some(exp) if is_expired => format!("Expirado em {}", format_date(&exp)),
            Some(exp) => format!("Expira em {}", format_date(&exp)),
        };
        let short_url = if base_url.is_empty() {
            format!("/s/{}", r.code)
        } else {
            format!("{base_url}/s/{}", r.code)
        };
        Self {
            id: r.id,
            short_url,
            expiry_label,
            is_expired,
            clicks_count: r.clicks_count,
        }
    }
}

pub struct SaveDetailView {
    pub id: Uuid,
    pub title: String,
    pub game_name: String,
    pub game_initials: String,
    pub cover_theme: usize,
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
        let platform_url = build_catalog_url("", &r.platform, &[], "recent", "grid", 1);
        let initials = game_initials(&r.game_name);
        let theme = cover_theme_index(&r.game_name);
        let tags = r
            .tags
            .into_iter()
            .map(|t| {
                let single = [t.clone()];
                let url = build_catalog_url("", "", &single, "recent", "grid", 1);
                TagHref { label: t, url }
            })
            .collect();
        Self {
            id: r.id,
            title: r.title,
            game_name: r.game_name,
            game_initials: initials,
            cover_theme: theme,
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
            images: image_views_from_rows(images),
        }
    }
}

pub struct OgMeta {
    pub title: String,
    pub description: String,
    pub url: String,
    pub image: Option<String>,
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
    pub sort: String,
    pub view_mode: String,
    pub grid_view_url: String,
    pub list_view_url: String,
    pub prev_url: Option<String>,
    pub next_url: Option<String>,
    pub page_links: Vec<PageLink>,
    pub clear_url: String,
    pub has_filters: bool,
    pub active_filter_count: usize,
    pub remove_tag_links: Vec<TagHref>,
    pub tag_csv: String,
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
    pub og: OgMeta,
    pub canonical_url: String,
    pub share_links: Vec<ShareLinkView>,
    pub highlighted_share_url: Option<String>,
    pub share_dialog_open: bool,
    pub versions: Vec<SaveVersionView>,
    pub likes: i64,
    pub dislikes: i64,
    pub user_vote: i16,
    pub can_vote: bool,
    pub allow_comments: bool,
    pub comments: Vec<CommentView>,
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
    pub pc_platforms: &'a [&'a str],
    pub console_platforms: &'a [&'a str],
    pub suggested_titles: &'a [&'a str],
    pub suggested_tags: Vec<String>,
    pub game_suggestions: Vec<String>,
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
    pub status_banner: Option<&'a str>,
    pub error_message: Option<String>,
    pub identifier: String,
    pub next: String,
}

#[derive(Template)]
#[template(path = "auth_forgot.html")]
pub struct ForgotPasswordTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub error_message: Option<String>,
    pub identifier: String,
}

#[derive(Template)]
#[template(path = "setup.html")]
pub struct SetupTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub error_message: Option<String>,
    pub site_name: String,
    pub site_description: String,
    pub username: String,
    pub email: String,
}

#[derive(Template)]
#[template(path = "recovery_codes.html")]
pub struct RecoveryCodesTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub heading: &'a str,
    pub subtitle: &'a str,
    pub codes: Vec<String>,
    pub continue_url: String,
    pub continue_label: &'a str,
}

#[derive(Template)]
#[template(path = "settings.html")]
pub struct SettingsTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub status_banner: Option<&'a str>,
    pub error_message: Option<String>,
    pub username: &'a str,
    pub user_initials: String,
    pub email: &'a str,
    pub bio: &'a str,
    pub avatar_url: Option<String>,
    pub show_email: bool,
    pub show_join_date: bool,
    pub show_saves: bool,
    pub profile_public: bool,
    pub unused_recovery_codes: i64,
    pub active_sessions: i64,
}

#[derive(Template)]
#[template(path = "public_profile.html")]
pub struct PublicProfileTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub profile_username: &'a str,
    pub profile_initials: String,
    pub avatar_url: Option<String>,
    pub role: &'a str,
    pub is_master: bool,
    pub is_banned: bool,
    pub is_owner: bool,
    pub is_private_hidden: bool,
    pub is_private_owner_notice: bool,
    pub bio: String,
    pub visible_email: Option<String>,
    pub visible_join_date: Option<String>,
    pub saves: Vec<SaveCardView>,
    pub show_saves_section: bool,
    pub total_downloads: i64,
    pub likes: i64,
    pub dislikes: i64,
    pub user_vote: i16,
    pub can_vote: bool,
    pub allow_comments: bool,
    pub comments: Vec<CommentView>,
}

#[derive(Template)]
#[template(path = "admin.html")]
pub struct AdminTemplate<'a> {
    pub title: &'a str,
    pub current_user_name: Option<&'a str>,
    pub current_user_is_admin: bool,
    pub allow_registration: bool,
    pub current_path: &'a str,
    pub status_banner: Option<&'a str>,
    pub site_name: String,
    pub site_description: String,
    pub site_allow_registration: bool,
    pub site_allow_comments: bool,
    pub site_profanity_filter_enabled: bool,
    pub site_blocked_words: String,
    pub blocked_words_count: usize,
    pub actor_id: Uuid,
    pub actor_is_master: bool,
    pub users: Vec<AdminUserView>,
    pub audit_logs: Vec<AdminAuditView>,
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

pub fn summarize_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches('#')
                .trim_start_matches('-')
                .trim_start_matches('*')
                .trim()
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let collapsed = cleaned.replace("**", "").replace("__", "").replace('`', "");
    let mut out = String::new();
    for (count, ch) in collapsed.chars().enumerate() {
        if count >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub fn request_base_url(
    headers: &HeaderMap,
    cookie_secure: bool,
    trust_proxy_headers: bool,
) -> String {
    let host_raw = if trust_proxy_headers {
        headers
            .get("x-forwarded-host")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .or_else(|| {
                headers
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
            })
    } else {
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
    };

    let Some(host) = host_raw.filter(|h| {
        !h.is_empty()
            && h.len() <= 255
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
    }) else {
        return String::new();
    };

    let proto = if trust_proxy_headers {
        match headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("https") => "https",
            Some("http") => "http",
            _ if cookie_secure => "https",
            _ => "http",
        }
    } else if cookie_secure {
        "https"
    } else {
        "http"
    };

    format!("{proto}://{host}")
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
    view: &str,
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
    if view == "list" {
        params.push("view=list".to_string());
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
    view: &str,
) -> Vec<PlatformLink> {
    facets
        .into_iter()
        .map(|f| {
            let active = f.value == active_platform;
            let next_platform = if active { "" } else { f.value.as_str() };
            let url = build_catalog_url(q, next_platform, active_tags, sort, view, 1);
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
    view: &str,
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
            let toggle_url = build_catalog_url(q, active_platform, &next_tags, sort, view, 1);
            TagLink {
                value: f.value,
                count: f.count,
                active,
                toggle_url,
            }
        })
        .collect()
}

pub fn merge_suggested_tags(defaults: &[&str], popular: Vec<FacetCount>) -> Vec<String> {
    let mut out = Vec::new();
    for tag in defaults {
        let lower = tag.to_ascii_lowercase();
        if !out.contains(&lower) {
            out.push(lower);
        }
    }
    for facet in popular {
        let lower = facet.value.to_ascii_lowercase();
        if !out.contains(&lower) {
            out.push(lower);
        }
        if out.len() >= 24 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_initials_and_stable_theme() {
        assert_eq!(game_initials("Elden Ring"), "ER");
        assert_eq!(game_initials("Shadow of the Colossus"), "SC");
        assert_eq!(game_initials("The Legend of Zelda: Tears"), "LZT");
        assert_eq!(
            cover_theme_index("Elden Ring"),
            cover_theme_index("elden ring")
        );
        assert!(cover_theme_index("Cyberpunk 2077") < 6);
    }

    #[test]
    fn validates_request_base_url() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "10.66.66.3:3099".parse().unwrap());
        assert_eq!(
            request_base_url(&headers, false, false),
            "http://10.66.66.3:3099"
        );
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        headers.insert("x-forwarded-host", "saves.example.com".parse().unwrap());
        assert_eq!(
            request_base_url(&headers, false, true),
            "https://saves.example.com"
        );
    }

    #[test]
    fn summarizes_markdown_for_og() {
        let summary = summarize_text("# Titulo\n\n**100%** com `ER0000.sl2`", 60);
        assert_eq!(summary, "Titulo 100% com ER0000.sl2");
    }
}
