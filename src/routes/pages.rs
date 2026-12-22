use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::middleware::{OptionalUser, is_htmx_request};
use crate::config::PLATFORMS;
use crate::db::saves::{self, SaveSearchParams, SortOrder};
use crate::db::{settings, share_links, social, versions};
use crate::error::AppError;
use crate::markdown::{DescriptionFormat, render_sanitized_markdown};
use crate::state::AppState;
use crate::templates::{
    CatalogGridData, CommentView, IndexTemplate, NavState, OgMeta, PageLink, SaveDetailTemplate,
    SaveDetailView, SaveGridPartial, SaveVersionView, ShareLinkView, TagHref, build_catalog_url,
    build_platform_links, build_tag_links, card_from_row, normalize_tags, request_base_url,
    summarize_text,
};

const PAGE_SIZE: i64 = 12;

#[derive(Deserialize, Default)]
pub struct CatalogQuery {
    pub q: Option<String>,
    pub platform: Option<String>,
    pub tag: Option<String>,
    pub sort: Option<String>,
    pub view: Option<String>,
    pub page: Option<i64>,
}

#[derive(Deserialize, Default)]
pub struct DetailQuery {
    pub status: Option<String>,
    pub share: Option<String>,
}

pub async fn catalog_page(
    State(state): State<AppState>,
    OptionalUser(user): OptionalUser,
    headers: HeaderMap,
    Query(query): Query<CatalogQuery>,
) -> Result<Response, AppError> {
    let q = query.q.as_deref().unwrap_or("").trim().to_string();
    let platform = query.platform.as_deref().unwrap_or("").trim().to_string();
    let active_tags = normalize_tags(query.tag.as_deref().unwrap_or(""));
    let has_query = !q.is_empty();
    let sort_enum = SortOrder::from_input(query.sort.as_deref(), has_query);
    let sort_str = sort_enum.as_str().to_string();
    let view_mode = if matches!(query.view.as_deref(), Some("list")) {
        "list".to_string()
    } else {
        "grid".to_string()
    };
    let requested_page = query.page.unwrap_or(1).max(1);

    let search_params = SaveSearchParams {
        query: if has_query { Some(q.as_str()) } else { None },
        platform: if platform.is_empty() {
            None
        } else {
            Some(platform.as_str())
        },
        tags: &active_tags,
        sort: sort_enum,
        page: requested_page,
        page_size: PAGE_SIZE,
    };

    let (mut rows, total_count) = saves::search_saves(&state.pool, &search_params).await?;
    let total_pages = ((total_count + PAGE_SIZE - 1) / PAGE_SIZE).max(1);
    let page = requested_page.min(total_pages);
    if total_count > 0 && rows.is_empty() && requested_page > total_pages {
        let clamped_params = SaveSearchParams {
            page,
            ..search_params
        };
        let (clamped_rows, _) = saves::search_saves(&state.pool, &clamped_params).await?;
        rows = clamped_rows;
    }

    let saves_view = rows.into_iter().map(card_from_row).collect();
    let prev_url = if page > 1 {
        Some(build_catalog_url(
            &q,
            &platform,
            &active_tags,
            &sort_str,
            &view_mode,
            page - 1,
        ))
    } else {
        None
    };
    let next_url = if page < total_pages {
        Some(build_catalog_url(
            &q,
            &platform,
            &active_tags,
            &sort_str,
            &view_mode,
            page + 1,
        ))
    } else {
        None
    };

    let page_start = (page - 2).max(1);
    let page_end = (page + 2).min(total_pages);
    let page_links = (page_start..=page_end)
        .map(|num| PageLink {
            number: num,
            active: num == page,
            url: build_catalog_url(&q, &platform, &active_tags, &sort_str, &view_mode, num),
        })
        .collect();

    let grid_view_url = build_catalog_url(&q, &platform, &active_tags, &sort_str, "grid", 1);
    let list_view_url = build_catalog_url(&q, &platform, &active_tags, &sort_str, "list", 1);
    let clear_url = build_catalog_url("", "", &[], "recent", &view_mode, 1);

    let has_filters = has_query || !platform.is_empty() || !active_tags.is_empty();
    let active_filter_count =
        usize::from(has_query) + usize::from(!platform.is_empty()) + active_tags.len();
    let remove_tag_links = active_tags
        .iter()
        .map(|t| {
            let tags_without_t: Vec<String> =
                active_tags.iter().filter(|x| *x != t).cloned().collect();
            TagHref {
                label: t.clone(),
                url: build_catalog_url(&q, &platform, &tags_without_t, &sort_str, &view_mode, 1),
            }
        })
        .collect();
    let tag_csv = active_tags.join(",");
    let grid = CatalogGridData {
        saves: saves_view,
        total_count,
        total_pages,
        query: q.clone(),
        platform: platform.clone(),
        sort: sort_str.clone(),
        view_mode: view_mode.clone(),
        grid_view_url,
        list_view_url,
        prev_url,
        next_url,
        page_links,
        clear_url,
        has_filters,
        active_filter_count,
        remove_tag_links,
        tag_csv,
    };

    let is_boosted = headers
        .get("hx-boosted")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));

    if is_htmx_request(&headers) && !is_boosted {
        let html = SaveGridPartial { grid }.render()?;
        return Ok(Html(html).into_response());
    }

    let (site, platform_facets, tag_facets, (total_saves_all, total_downloads_all)) = tokio::try_join!(
        settings::get_settings(&state.pool),
        saves::list_platform_counts(&state.pool),
        saves::list_popular_tags(&state.pool, 20),
        saves::total_stats(&state.pool),
    )?;

    let platforms = build_platform_links(
        platform_facets,
        &q,
        &platform,
        &active_tags,
        &sort_str,
        &view_mode,
    );
    let popular_tags = build_tag_links(
        tag_facets,
        &q,
        &platform,
        &active_tags,
        &sort_str,
        &view_mode,
    );

    let page_title = format!("{} — Biblioteca de Saves", site.site_name);
    let nav = NavState::from_user(user.as_ref(), site.allow_registration, "/");
    let html = IndexTemplate {
        title: &page_title,
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        grid,
        platforms,
        all_platform_options: PLATFORMS,
        popular_tags,
        total_saves_all,
        total_downloads_all,
    }
    .render()?;
    Ok(Html(html).into_response())
}

pub async fn save_detail_page(
    State(state): State<AppState>,
    OptionalUser(user): OptionalUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(query): Query<DetailQuery>,
) -> Result<Response, AppError> {
    let detail = saves::find_save_detail(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::NotFound("Save não encontrado.".to_string()))?;

    let (site, images, version_rows, votes, comment_rows) = tokio::try_join!(
        settings::get_settings(&state.pool),
        saves::list_save_images(&state.pool, id),
        versions::list_for_save(&state.pool, id),
        social::get_save_votes(&state.pool, id, user.as_ref().map(|u| u.id)),
        social::list_save_comments(&state.pool, id),
    )?;

    let format = DescriptionFormat::from_input(&detail.description_format);
    let description_html = if format.is_markdown() {
        render_sanitized_markdown(&detail.description)
    } else {
        String::new()
    };

    let can_manage = user
        .as_ref()
        .is_some_and(|u| u.id == detail.user_id || u.is_admin());

    let base_url = request_base_url(
        &headers,
        state.config.cookie_secure,
        state.config.trust_proxy_headers,
    );
    let canonical_url = if base_url.is_empty() {
        format!("/saves/{id}")
    } else {
        format!("{base_url}/saves/{id}")
    };

    let og_image = images.first().map(|img| {
        if base_url.is_empty() {
            format!("/media/images/{}", img.image_path)
        } else {
            format!("{base_url}/media/images/{}", img.image_path)
        }
    });
    let og = OgMeta {
        title: format!(
            "{} — {} ({})",
            detail.game_name, detail.title, detail.platform
        ),
        description: summarize_text(&detail.description, 160),
        url: canonical_url.clone(),
        image: og_image,
    };

    let share_links_view = if can_manage {
        share_links::list_for_save(&state.pool, id)
            .await?
            .into_iter()
            .map(|row| ShareLinkView::from_row(row, &base_url))
            .collect()
    } else {
        Vec::new()
    };

    let highlighted_share_url = query
        .share
        .as_deref()
        .filter(|code| share_links::is_valid_share_code(code))
        .map(|code| {
            if base_url.is_empty() {
                format!("/s/{code}")
            } else {
                format!("{base_url}/s/{code}")
            }
        });
    let share_dialog_open = highlighted_share_url.is_some();

    let status_banner = match query.status.as_deref() {
        Some("created") => Some("Save publicado com sucesso."),
        Some("updated") => Some("Alterações salvas com sucesso."),
        Some("version_created") => Some("Nova versão publicada no histórico."),
        Some("shared") => Some("Link de compartilhamento criado e pronto para copiar."),
        Some("share_revoked") => Some("Link de compartilhamento revogado."),
        _ => None,
    };

    let versions_view: Vec<SaveVersionView> = version_rows
        .into_iter()
        .enumerate()
        .map(|(idx, v)| SaveVersionView::from_row(id, v, idx == 0))
        .collect();

    let comments: Vec<CommentView> = comment_rows
        .into_iter()
        .map(|c| {
            let can_delete = can_manage || user.as_ref().is_some_and(|u| u.id == c.author_id);
            CommentView::from_row(c, can_delete)
        })
        .collect();

    let page_title = format!(
        "{} — {} | {}",
        detail.title, detail.game_name, site.site_name
    );
    let save_view = SaveDetailView::from_row(detail, images, description_html);
    let current_path = format!("/saves/{id}");
    let nav = NavState::from_user(user.as_ref(), site.allow_registration, &current_path);

    let html = SaveDetailTemplate {
        title: &page_title,
        current_user_name: nav.current_user_name,
        current_user_is_admin: nav.current_user_is_admin,
        allow_registration: nav.allow_registration,
        current_path: nav.current_path,
        save: save_view,
        can_manage,
        status_banner,
        og,
        canonical_url,
        share_links: share_links_view,
        highlighted_share_url,
        share_dialog_open,
        versions: versions_view,
        likes: votes.likes,
        dislikes: votes.dislikes,
        user_vote: votes.user_vote,
        can_vote: user.is_some(),
        allow_comments: site.allow_comments,
        comments,
    }
    .render()?;
    Ok(Html(html).into_response())
}
