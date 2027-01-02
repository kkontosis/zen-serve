//! API errors: `{code, message}` as CBOR with an HTTP status (api.md §1).

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use zen_proto::{CBOR, ErrorBody, to_cbor};

/// An API error.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Error code.
    pub code: &'static str,
    /// Message.
    pub message: String,
    /// `retained`: the topic's `trimmed_to` (api.md §7.3).
    pub trimmed_to: Option<Vec<u8>>,
}

impl ApiError {
    /// Build an error.
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            code,
            message: message.into(),
            trimmed_to: None,
        }
    }
}

/// `retained` (410): a read after an offset below the topic's `trimmed_to`.
pub fn retained(trimmed_to: &[u8; 12]) -> ApiError {
    ApiError {
        trimmed_to: Some(trimmed_to.to_vec()),
        ..ApiError::new(
            StatusCode::GONE,
            "retained",
            "retention removed events after this offset",
        )
    }
}

/// API result.
pub type ApiResult<T> = Result<T, ApiError>;

macro_rules! ctor {
    ($name:ident, $status:ident, $code:literal) => {
        #[doc = concat!("`", $code, "`")]
        pub fn $name(message: impl Into<String>) -> ApiError {
            ApiError::new(StatusCode::$status, $code, message)
        }
    };
}

ctor!(bad_request, BAD_REQUEST, "bad_request");
ctor!(unauthorized, UNAUTHORIZED, "unauthorized");
ctor!(forbidden, FORBIDDEN, "forbidden");
ctor!(method_disabled, FORBIDDEN, "method_disabled");
ctor!(not_found, NOT_FOUND, "not_found");
ctor!(conflict, CONFLICT, "conflict");
ctor!(too_old, CONFLICT, "too_old");
ctor!(commit_unknown, CONFLICT, "commit_unknown");
ctor!(clock_skew, CONFLICT, "clock_skew");
ctor!(stale_op, CONFLICT, "stale_op");
ctor!(resync, CONFLICT, "resync");
ctor!(version_mismatch, CONFLICT, "version_mismatch");
ctor!(group_exists, CONFLICT, "group_exists");
ctor!(commit_id_reused, CONFLICT, "commit_id_reused");
ctor!(name_taken, CONFLICT, "name_taken");
ctor!(cursor_moved, PRECONDITION_FAILED, "cursor_moved");
ctor!(not_leader, PRECONDITION_FAILED, "not_leader");
ctor!(claim_lost, PRECONDITION_FAILED, "claim_lost");
ctor!(conn_closed, PRECONDITION_FAILED, "conn_closed");
ctor!(upload_gone, PRECONDITION_FAILED, "upload_gone");
ctor!(too_large, PAYLOAD_TOO_LARGE, "too_large");
ctor!(quota, TOO_MANY_REQUESTS, "quota");
ctor!(window, TOO_MANY_REQUESTS, "window");
ctor!(not_implemented, NOT_IMPLEMENTED, "not_implemented");
ctor!(internal, INTERNAL_SERVER_ERROR, "internal");

impl From<zen_store::Error> for ApiError {
    fn from(e: zen_store::Error) -> Self {
        match e {
            zen_store::Error::Conflict => conflict("transaction conflict"),
            zen_store::Error::TooOld => too_old("read version too old"),
            zen_store::Error::CommitUnknown => {
                commit_unknown("the commit may or may not have been applied")
            }
            // Not an error of the storage: the server is stopping.
            zen_store::Error::Shutdown => {
                tracing::debug!("storage shutting down");
                internal("storage shutting down")
            }
            other => {
                tracing::error!(error = %other, "storage error");
                internal("storage error")
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = to_cbor(&ErrorBody {
            code: self.code.into(),
            message: self.message,
            trimmed_to: self.trimmed_to,
        });
        (self.status, [(header::CONTENT_TYPE, CBOR)], body).into_response()
    }
}
