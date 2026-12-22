use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),

    #[error("{0}")]
    Unauthorized(String),

    #[error("{0}")]
    Forbidden(String),

    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    Conflict(String),

    #[error("{0}")]
    PayloadTooLarge(String),

    #[error("{0}")]
    TooManyRequests(String),

    #[error("Erro no banco de dados")]
    Database(#[from] sqlx::Error),

    #[error("Erro de E/S")]
    Io(#[from] std::io::Error),

    #[error("Erro ao renderizar template")]
    Template(#[from] askama::Error),

    #[error("Erro interno")]
    Internal(String),
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorTemplate<'a> {
    title: &'a str,
    status_code: u16,
    heading: &'a str,
    message: &'a str,
    current_user_name: Option<&'a str>,
    current_user_is_admin: bool,
    allow_registration: bool,
    current_path: &'a str,
}

impl AppError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Database(_) | Self::Io(_) | Self::Template(_) | Self::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    pub fn heading(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "Requisição inválida",
            Self::Unauthorized(_) => "Autenticação necessária",
            Self::Forbidden(_) => "Acesso negado",
            Self::NotFound(_) => "Não encontrado",
            Self::Conflict(_) => "Conflito",
            Self::PayloadTooLarge(_) => "Arquivo muito grande",
            Self::TooManyRequests(_) => "Muitas tentativas",
            Self::Database(_) | Self::Io(_) | Self::Template(_) | Self::Internal(_) => {
                "Erro interno do servidor"
            }
        }
    }

    pub fn public_message(&self) -> String {
        match self {
            Self::BadRequest(msg)
            | Self::Unauthorized(msg)
            | Self::Forbidden(msg)
            | Self::NotFound(msg)
            | Self::Conflict(msg)
            | Self::PayloadTooLarge(msg)
            | Self::TooManyRequests(msg) => msg.clone(),
            Self::Database(_) | Self::Io(_) | Self::Template(_) | Self::Internal(_) => {
                "Ocorreu um erro inesperado ao processar sua solicitação.".to_string()
            }
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        match &self {
            Self::Database(err) => tracing::error!(error = %err, "database error"),
            Self::Io(err) => tracing::error!(error = %err, "io error"),
            Self::Template(err) => tracing::error!(error = %err, "template render error"),
            Self::Internal(err) => tracing::error!(error = %err, "internal error"),
            _ => {}
        }

        let message = self.public_message();
        let heading = self.heading();
        let rendered = ErrorTemplate {
            title: heading,
            status_code: status.as_u16(),
            heading,
            message: &message,
            current_user_name: None,
            current_user_is_admin: false,
            allow_registration: false,
            current_path: "",
        }
        .render();

        match rendered {
            Ok(html) => (status, Html(html)).into_response(),
            Err(_) => (status, message).into_response(),
        }
    }
}
