use std::error::Error as _;
use std::{fmt, io};

use laravel::errors::Status;
use laravel::http::StatusCode;
use laravel::http::client::{self, ConnectionError, Response};
use serde::Deserialize;

use crate::client::Kind;

/// Why a call to FIB failed.
///
/// The messages and the debug output never hold the credentials, a token or the text of FIB's answer,
/// so they're safe to log.
#[derive(Debug, Clone, thiserror::Error, Status)]
#[non_exhaustive]
pub enum FibError {
    /// The call needs credentials that the application doesn't have.
    #[error("set {} to call FIB", variables.join(" and "))]
    #[status(500)]
    #[non_exhaustive]
    MissingSettings {
        /// The environment variables without a value.
        variables: Vec<&'static str>,
    },
    /// The package refused a value and sent nothing to FIB.
    #[error("the {field} {problem}")]
    #[status(422)]
    #[non_exhaustive]
    InvalidInput {
        /// Names the value, such as `amount`.
        field: &'static str,
        /// What's wrong. It never quotes the value.
        problem: String,
    },
    /// FIB answered with a failure.
    #[error(transparent)]
    #[status(502)]
    Api(ApiError),
    /// No answer came from FIB.
    #[error("no answer to the {operation} request: {reason}{}", unknown_note(*result_unknown))]
    #[status(503)]
    #[non_exhaustive]
    NoAnswer {
        /// The call that failed, such as `create payment`.
        operation: &'static str,
        /// Why no answer came, such as `it timed out`.
        reason: &'static str,
        /// Whether FIB may have done what the call asked.
        result_unknown: bool,
    },
    /// FIB reported success with an answer that the package can't read.
    #[error("FIB answered the {operation} request with status {} and a body that can't be read{}", status.as_u16(), unknown_note(*result_unknown))]
    #[status(502)]
    #[non_exhaustive]
    InvalidAnswer {
        /// The call that failed, such as `create payment`.
        operation: &'static str,
        /// The status of FIB's answer.
        status: StatusCode,
        /// Whether FIB may have done what the call asked.
        result_unknown: bool,
    },
    /// The HTTP client didn't send the call. In a test, this mostly means that no fake answers it.
    #[error("the {operation} request wasn't sent, because it's invalid or, in a test, no fake answers it")]
    #[status(500)]
    #[non_exhaustive]
    NotSent {
        /// The call that failed, such as `create payment`.
        operation: &'static str,
    },
}

impl FibError {
    /// Whether FIB may or may not have done what the call asked, because it didn't answer or failed
    /// halfway. After a cancel, a refund or the authorization of a payout, check the status before you
    /// send it again. After a create or the start of a login, a new one is safe: the customer never saw
    /// the first payment or login, and a payout sends no money until you authorize it.
    #[must_use]
    pub fn is_result_unknown(&self) -> bool {
        match self {
            Self::Api(error) => error.result_unknown,
            Self::NoAnswer { result_unknown, .. } | Self::InvalidAnswer { result_unknown, .. } => *result_unknown,
            _ => false,
        }
    }

    pub(crate) fn invalid_answer(response: &Response, operation: &'static str, kind: Kind) -> Self {
        Self::InvalidAnswer {
            operation,
            status: response.status(),
            result_unknown: kind == Kind::Write,
        }
    }

    /// Turns an error of the HTTP client into one of the package's own. The client's errors quote the
    /// start of FIB's answer, so they're never kept as the cause.
    pub(crate) fn from_client(error: &client::Error, operation: &'static str, kind: Kind) -> Self {
        match error {
            client::Error::Connection(error) => Self::NoAnswer {
                operation,
                reason: reason(error),
                result_unknown: kind == Kind::Write,
            },
            client::Error::Status(response) => Self::Api(ApiError::new(response, operation, kind)),
            _ => Self::NotSent { operation },
        }
    }
}

/// Why no answer came. The client's own text can quote what the server sent.
fn reason(error: &ConnectionError) -> &'static str {
    if error.is_timeout() {
        return "it timed out";
    }

    let mut cause = error.source();
    while let Some(error) = cause {
        let kind = error.downcast_ref::<io::Error>().map(io::Error::kind);
        if kind == Some(io::ErrorKind::ConnectionRefused) {
            return "the server refused the connection";
        }
        if error.to_string().starts_with("dns error") {
            return "the server's address wasn't found";
        }
        cause = error.source();
    }

    "the connection failed"
}

fn unknown_note(result_unknown: bool) -> &'static str {
    if result_unknown {
        ", so the result is unknown"
    } else {
        ""
    }
}

/// FIB's answer to a call that failed.
#[derive(Clone)]
pub struct ApiError {
    operation: &'static str,
    status: StatusCode,
    trace_id: Option<String>,
    details: Vec<ErrorDetail>,
    result_unknown: bool,
}

/// One problem in FIB's answer. Its debug output leaves out the texts.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ErrorDetail {
    /// FIB's error code.
    pub code: Option<String>,
    /// A short text.
    pub title: Option<String>,
    /// A longer text.
    pub detail: Option<String>,
}

impl ApiError {
    fn new(response: &Response, operation: &'static str, kind: Kind) -> Self {
        // FIB's payment calls and its token call describe errors differently, and a body that isn't
        // JSON describes nothing...
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Body {
            #[serde(rename = "traceId")]
            trace_id: Option<String>,
            errors: Vec<ErrorDetail>,
            error: Option<String>,
            error_description: Option<String>,
        }

        let body: Body = response.json().unwrap_or_default();
        let mut details = body.errors;
        if body.error.is_some() {
            details.push(ErrorDetail {
                code: body.error,
                title: None,
                detail: body.error_description,
            });
        }

        Self {
            operation,
            status: response.status(),
            trace_id: body.trace_id,
            details,
            // A server that fails may have done the work first...
            result_unknown: kind == Kind::Write && response.server_error(),
        }
    }

    /// The call that failed, such as `create payment`.
    #[must_use]
    pub fn operation(&self) -> &'static str {
        self.operation
    }

    /// The status of FIB's answer.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// FIB's ID for the request, if it sent one. FIB's support can use it to find the request.
    #[must_use]
    pub fn trace_id(&self) -> Option<&str> {
        self.trace_id.as_deref()
    }

    /// The problems that FIB listed, if any. Their text comes from FIB and could name a customer, so
    /// don't log it.
    #[must_use]
    pub fn details(&self) -> &[ErrorDetail] {
        &self.details
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut notes: Vec<String> = self
            .details
            .iter()
            .filter_map(|detail| plain(detail.code.as_deref()))
            .map(str::to_owned)
            .collect();
        notes.extend(plain(self.trace_id()).map(|id| format!("trace ID {id}")));

        write!(
            f,
            "FIB answered the {} request with status {}",
            self.operation,
            self.status.as_u16()
        )?;
        if !notes.is_empty() {
            write!(f, " ({})", notes.join(", "))?;
        }

        f.write_str(unknown_note(self.result_unknown))
    }
}

impl std::error::Error for ApiError {}

impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApiError({self})")
    }
}

impl fmt::Debug for ErrorDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ErrorDetail")
            .field("code", &plain(self.code.as_deref()))
            .finish_non_exhaustive()
    }
}

/// The value if it looks like a code or an ID, which is safe to put in a message.
fn plain(value: Option<&str>) -> Option<&str> {
    value.filter(|value| {
        (1..=128).contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    })
}
