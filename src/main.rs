mod auth;
mod config;
mod db;
mod error;
mod markdown;
mod moderation;
mod routes;
mod state;
mod templates;
mod uploads;

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use sqlx::postgres::PgPoolOptions;
use tokio::fs;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::auth::middleware::{csrf_origin_middleware, security_headers_middleware};
use crate::config::Config;
use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let static_dir = state.config.static_dir.clone();

    let upload_routes = Router::new()
        .route(
            "/saves/new",
            get(routes::saves::new_save_page).post(routes::saves::create_save_submit),
        )
        .route(
            "/saves/{id}/edit",
            get(routes::saves::edit_save_page).post(routes::saves::edit_save_submit),
        )
        .route(
            "/saves/{id}/versions",
            post(routes::versions::create_version_submit),
        )
        .route(
            "/settings/avatar",
            post(routes::settings::upload_avatar_submit),
        )
        .layer(DefaultBodyLimit::disable());

    Router::new()
        .route("/health", get(routes::health::health_check))
        .route(
            "/setup",
            get(routes::setup::setup_page).post(routes::setup::setup_submit),
        )
        .route("/", get(routes::pages::catalog_page))
        .route("/saves/{id}", get(routes::pages::save_detail_page))
        .route("/saves/{id}/download", get(routes::saves::download_save))
        .route(
            "/saves/{id}/versions/{version_id}/download",
            get(routes::versions::download_version),
        )
        .route(
            "/saves/{id}/delete",
            post(routes::saves::delete_save_submit),
        )
        .route("/saves/{id}/vote", post(routes::social::vote_save_submit))
        .route(
            "/saves/{id}/comments",
            post(routes::social::comment_save_submit),
        )
        .route(
            "/saves/{id}/comments/{comment_id}/delete",
            post(routes::social::delete_save_comment_submit),
        )
        .route(
            "/saves/{id}/share",
            post(routes::share::create_share_link_submit),
        )
        .route(
            "/saves/{id}/share/{link_id}/delete",
            post(routes::share::revoke_share_link_submit),
        )
        .route("/s/{code}", get(routes::share::resolve_share_link))
        .route(
            "/s/{code}/download",
            get(routes::share::resolve_share_download),
        )
        .route("/media/images/{filename}", get(routes::media::serve_image))
        .route(
            "/media/avatars/{filename}",
            get(routes::media::serve_avatar),
        )
        .route(
            "/login",
            get(routes::auth::login_page).post(routes::auth::login_submit),
        )
        .route(
            "/register",
            get(routes::auth::register_page).post(routes::auth::register_submit),
        )
        .route(
            "/forgot-password",
            get(routes::auth::forgot_password_page).post(routes::auth::forgot_password_submit),
        )
        .route("/logout", post(routes::auth::logout))
        .route("/profile", get(routes::auth::profile_redirect))
        .route("/u/{username}", get(routes::social::public_profile_page))
        .route(
            "/u/{username}/vote",
            post(routes::social::vote_profile_submit),
        )
        .route(
            "/u/{username}/comments",
            post(routes::social::comment_profile_submit),
        )
        .route(
            "/u/{username}/comments/{comment_id}/delete",
            post(routes::social::delete_profile_comment_submit),
        )
        .route("/settings", get(routes::settings::settings_page))
        .route(
            "/settings/profile",
            post(routes::settings::update_profile_settings_submit),
        )
        .route(
            "/settings/avatar/delete",
            post(routes::settings::delete_avatar_submit),
        )
        .route(
            "/settings/password",
            post(routes::settings::change_password_submit),
        )
        .route(
            "/settings/recovery-codes",
            post(routes::settings::regenerate_recovery_codes_submit),
        )
        .route(
            "/settings/sessions/revoke-others",
            post(routes::settings::revoke_other_sessions_submit),
        )
        .route("/admin", get(routes::admin::admin_page))
        .route(
            "/admin/settings",
            post(routes::admin::update_site_settings_submit),
        )
        .route(
            "/admin/users/{id}/role",
            post(routes::admin::update_user_role_submit),
        )
        .route(
            "/admin/users/{id}/ban",
            post(routes::admin::toggle_user_ban_submit),
        )
        .route(
            "/admin/users/{id}/recovery-codes",
            post(routes::admin::admin_reset_recovery_codes_submit),
        )
        .merge(upload_routes)
        .nest_service("/static", ServeDir::new(static_dir))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            routes::setup::setup_redirect_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ))
        .layer(middleware::from_fn(static_cache_headers_middleware))
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(
            CompressionLayer::new()
                .compress_when(DefaultPredicate::new().and(NotForContentType::new("font/woff2"))),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn static_cache_headers_middleware(req: Request, next: Next) -> Response {
    let is_static = req.uri().path().starts_with("/static/");
    let mut resp = next.run(req).await;
    if is_static && (resp.status().is_success() || resp.status() == StatusCode::NOT_MODIFIED) {
        let headers = resp.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        let has_accept_encoding_vary = headers
            .get_all(header::VARY)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|s| {
                s.split(',')
                    .any(|part| part.trim().eq_ignore_ascii_case("accept-encoding"))
            });
        if !has_accept_encoding_vary {
            headers.append(
                header::VARY,
                header::HeaderValue::from_static("Accept-Encoding"),
            );
        }
    }
    resp
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("savehub=info,tower_http=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let config = Config::from_env().map_err(|e| format!("configuration error: {e}"))?;

    fs::create_dir_all(config.saves_dir()).await?;
    fs::create_dir_all(config.images_dir()).await?;
    fs::create_dir_all(config.avatars_dir()).await?;

    let pool = connect_with_retry(&config.database_url).await?;
    sqlx::migrate!().run(&pool).await?;
    let setup_done = db::settings::is_setup_completed(&pool).await?;
    tracing::info!(setup_completed = setup_done, "database migrations applied");

    let bind_addr = config.bind_addr;
    let state = AppState::new(pool.clone(), config, setup_done);

    let cleanup_pool = pool.clone();
    let cleanup_handle = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            match db::sessions::delete_expired_sessions(&cleanup_pool).await {
                Ok(count) if count > 0 => {
                    tracing::info!(removed = count, "purged expired sessions");
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to purge expired sessions");
                }
            }
            match db::share_links::delete_expired_links(&cleanup_pool).await {
                Ok(count) if count > 0 => {
                    tracing::info!(removed = count, "purged expired share links");
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to purge expired share links");
                }
            }
        }
    });

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    tracing::info!(%bind_addr, "SaveHub server listening");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    cleanup_handle.abort();
    pool.close().await;
    tracing::info!("SaveHub server stopped cleanly");
    Ok(())
}

async fn connect_with_retry(database_url: &str) -> Result<sqlx::PgPool, sqlx::Error> {
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        match PgPoolOptions::new()
            .max_connections(15)
            .acquire_timeout(Duration::from_secs(5))
            .connect(database_url)
            .await
        {
            Ok(pool) => return Ok(pool),
            Err(err) if attempts < 10 => {
                tracing::warn!(
                    attempt = attempts,
                    error = %err,
                    "database not ready yet, retrying in 1s"
                );
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(err) => return Err(err),
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
