use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::middleware::{OptionalUser, is_htmx_request};
use crate::config::PLATFORMS;
use crate::db::saves::{self, SaveSearchParams, SortOrder};
use crate::db::share_links;
use crate::error::AppError;
use crate::markdown::{DescriptionFormat, render_sanitized_markdown};
use crate::state::AppState;
use crate::templates::{
    CatalogGridData, IndexTemplate, NavState, OgMeta, PageLink, SaveDetailTemplate, SaveDetailView,
    SaveGridPartial, ShareLinkView, build_catalog_url, build_platform_links, build_tag_links,
    card_from_row, normalize_tags, request_base_url, summarize_text,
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

    let (rows, total_count) = saves::search_saves(&state.pool, &search_params).await?;
    let total_pages = ((total_count + PAGE_SIZE - 1) / PAGE_SIZE).max(1);
    let page = requested_page.min(total_pages);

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
    let grid = CatalogGridData {
        saves: saves_view,
        total_count,
        total_pages,
        query: q.clone(),
        platform: platform.clone(),
        active_tags: active_tags.clone(),
        sort: sort_str.clone(),
        view_mode: view_mode.clone(),
        grid_view_url,
        list_view_url,
        prev_url,
        next_url,
        page_links,
        clear_url,
        has_filters,
    };

    let is_boosted = headers
        .get("hx-boosted")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));

    if is_htmx_request(&headers) && !is_boosted {
        let html = SaveGridPartial { grid }.render()?;
        return Ok(Html(html).into_response());
    }

    let (platform_facets, tag_facets, (total_saves_all, total_downloads_all)) = tokio::try_join!(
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

    let nav = NavState::from_user(user.as_ref(), state.config.allow_registration, "/");
    let html = IndexTemplate {
        title: "SaveHub — Biblioteca de Saves",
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
    let images = saves::list_save_images(&state.pool, id).await?;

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
        Some("shared") => Some("Link de compartilhamento criado e pronto para copiar."),
        Some("share_revoked") => Some("Link de compartilhamento revogado."),
        _ => None,
    };

    let page_title = format!("{} — {} | SaveHub", detail.title, detail.game_name);
    let save_view = SaveDetailView::from_row(detail, images, description_html);
    let current_path = format!("/saves/{id}");
    let nav = NavState::from_user(
        user.as_ref(),
        state.config.allow_registration,
        &current_path,
    );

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
    }
    .render()?;
    Ok(Html(html).into_response())
}
