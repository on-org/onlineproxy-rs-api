//! Errors of the SDK.

use std::collections::BTreeMap;

use serde_json::Value;

/// Result of every SDK call.
pub type Result<T> = std::result::Result<T, Error>;

/// Every error the SDK returns.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The API answered with an error: a non-2xx status with a JSON body, or a 2xx body that is only
    /// `{"error": "..."}` (billing errors of `sale/order`, `sale/batchOrder`, `check-balance`).
    #[error(transparent)]
    Api(#[from] ApiError),

    /// Network failure, request timeout, or a body that is not JSON where JSON was expected.
    #[error("{message}")]
    Transport {
        /// What went wrong.
        message: String,
        /// HTTP status; `None` when no response arrived (network error, timeout).
        status: Option<u16>,
        /// Start of the response body (up to 500 chars), empty when none.
        body: String,
    },

    /// The JSON does not have the expected shape.
    #[error("invalid response: {0}")]
    Decode(String),

    /// The client could not be built (bad base URL, TLS backend failed to start).
    #[error("invalid configuration: {0}")]
    Config(String),
}

impl Error {
    /// The API error when this is [`Error::Api`].
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Self::Api(e) => Some(e),
            _ => None,
        }
    }

    /// HTTP status of an [`Error::Api`] or [`Error::Transport`] (when a response arrived).
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Api(e) => Some(e.status),
            Self::Transport { status, .. } => *status,
            _ => None,
        }
    }

    /// Kind of an [`Error::Api`].
    pub fn kind(&self) -> Option<ApiErrorKind> {
        self.api().map(|e| e.kind)
    }

    #[cfg(any(feature = "async", feature = "blocking"))]
    pub(crate) fn transport(message: impl Into<String>, status: Option<u16>, body: &[u8]) -> Self {
        Self::Transport {
            message: message.into(),
            status,
            body: String::from_utf8_lossy(body)
                .chars()
                .take(BODY_EXCERPT)
                .collect(),
        }
    }
}

#[cfg(any(feature = "async", feature = "blocking"))]
const BODY_EXCERPT: usize = 500;

/// What an [`ApiError`] means, by HTTP status. Branch on it (or on `status`), never on `message`: it is
/// localized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ApiErrorKind {
    /// 401 or 403: missing or wrong token, API access disabled, IP not allowed, or someone else's resource.
    Auth,
    /// 456: the account is banned.
    Banned,
    /// 404: the id in the path does not exist.
    NotFound,
    /// 422: validation failed; see [`ApiError::errors`].
    Validation,
    /// 429: rate limit or a per-proxy cooldown; see [`ApiError::retry_after`].
    RateLimit,
    /// Anything else: 400 business refusals, 500, the billing quirk (HTTP 200 `{"error"}`).
    Other,
}

impl ApiErrorKind {
    /// The kind of an error answer with this HTTP status.
    pub fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => Self::Auth,
            456 => Self::Banned,
            404 => Self::NotFound,
            422 => Self::Validation,
            429 => Self::RateLimit,
            _ => Self::Other,
        }
    }
}

/// An error answer of the API.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message} (HTTP {status})")]
pub struct ApiError {
    /// What the status means.
    pub kind: ApiErrorKind,
    /// HTTP status (`200` for the billing quirk).
    pub status: u16,
    /// The server's `message` (the `error` of the billing quirk), else the HTTP reason.
    pub message: String,
    /// Field path (dot notation, e.g. `filters.type`) → messages; empty unless the server sent `errors`.
    pub errors: BTreeMap<String, Vec<String>>,
    /// The parsed response body.
    pub body: Value,
    /// Seconds from the `Retry-After` header of a 429; `None` when the server sent none (e.g. the
    /// subscription limit) or for other statuses.
    pub retry_after: Option<u64>,
}

impl ApiError {
    /// `true` for [`ApiErrorKind::Auth`].
    pub fn is_auth(&self) -> bool {
        self.kind == ApiErrorKind::Auth
    }

    /// `true` for [`ApiErrorKind::NotFound`].
    pub fn is_not_found(&self) -> bool {
        self.kind == ApiErrorKind::NotFound
    }

    /// `true` for [`ApiErrorKind::Validation`].
    pub fn is_validation(&self) -> bool {
        self.kind == ApiErrorKind::Validation
    }

    /// `true` for [`ApiErrorKind::RateLimit`].
    pub fn is_rate_limit(&self) -> bool {
        self.kind == ApiErrorKind::RateLimit
    }
}

/// Reason phrase used as the message when an error body has no `message`.
#[cfg(any(feature = "async", feature = "blocking"))]
pub(crate) fn reason(status: u16) -> String {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        456 => "Banned",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => return format!("HTTP {status}"),
    }
    .to_string()
}
