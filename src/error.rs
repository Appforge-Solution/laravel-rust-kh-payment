//! Errors returned by the client.

/// Shorthand for `Result<T, laravel_kh_payment::Error>`.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong. Messages never contain key material.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A local eAPI rule failed (amounts, cart, `orderNo`, lengths, `|`). Nothing was sent.
    #[error("invalid request: {0}")]
    Validation(String),
    /// A missing or invalid account, key or endpoint.
    #[error("invalid configuration: {0}")]
    Config(String),
    /// An answer or return callback failed verification against the gateway public key.
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
    /// A malformed answer, or an answer for a different `payId`.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// The HTTP call did not complete. The outcome is unknown: query the status before retrying a write.
    #[error("transport failure: {0}")]
    Transport(String),
    /// A non-200 gateway answer. These are unsigned by design: diagnostics only.
    #[error("{}", api_message(*.http_status, *.result_code, .result_message.as_deref()))]
    Api {
        /// The HTTP status code.
        http_status: u16,
        /// The eAPI `resultCode`, when the body carried one.
        result_code: Option<i64>,
        /// The eAPI `resultMessage`, when the body carried one.
        result_message: Option<String>,
    },
}

fn api_message(status: u16, code: Option<i64>, message: Option<&str>) -> String {
    let mut text = format!("K&H gateway returned HTTP {status}");
    if let Some(code) = code {
        text.push_str(&format!(" (resultCode {code})"));
    }
    if let Some(message) = message.filter(|m| !m.is_empty()) {
        text.push_str(": ");
        text.push_str(message);
    }
    text
}

pub(crate) fn validation(message: impl Into<String>) -> Error {
    Error::Validation(message.into())
}

pub(crate) fn config(message: impl Into<String>) -> Error {
    Error::Config(message.into())
}

pub(crate) fn invalid_response(message: impl Into<String>) -> Error {
    Error::InvalidResponse(message.into())
}
