use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use laravel::http::client::reqwest::{redirect, retry};
use laravel::http::client::{self, Backoff, Client, PendingRequest, Response};
use laravel::http::{Method, StatusCode};
use laravel::task;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

use crate::payment::{invalid, is_id};
use crate::token::{Token, TokenStore};
use crate::{FibConfig, FibError};

const TOKEN_PATH: &str = "/auth/realms/fib-online-shop/protocol/openid-connect/token";
/// How often a call that's safe to repeat is sent.
const MAX_TRIES: u32 = 3;
/// How many seconds one of those tries waits for its answer.
const TRY_TIMEOUT: i64 = 10;
/// How many seconds a call may take, with all its tries.
pub(crate) const CALL_TIMEOUT: i64 = 30;

/// The FIB client. [`FibServiceProvider`](crate::FibServiceProvider) registers it, and handlers
/// take it as `Inject<Fib>`.
///
/// Its debug output is only its name, because it holds the credentials and the token.
pub struct Fib {
    config: FibConfig,
    callback_url: String,
    /// Sends the calls that are safe to repeat.
    reads: Client,
    /// Sends the calls that change something at FIB, once each.
    writes: Client,
    tokens: TokenStore,
}

impl fmt::Debug for Fib {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fib").finish_non_exhaustive()
    }
}

/// Whether a call may be sent again when it fails.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The call changes nothing at FIB: a status check, or a request for a token or a login's details.
    Read,
    /// The call changes something: a create, cancel, refund or authorize, or the start of a login.
    Write,
}

/// One call to FIB.
pub(crate) struct Call<'a> {
    /// Names the call in errors.
    pub operation: &'static str,
    pub kind: Kind,
    pub method: Method,
    /// May hold `{name}` placeholders, which `parameters` fill in.
    pub path: &'a str,
    pub parameters: &'a [(&'a str, &'a str)],
}

impl Fib {
    pub(crate) fn new(config: FibConfig, app_url: &str, http: &Client) -> Self {
        // Following a redirect could repeat a call, or send the credentials to another server...
        let reads = http
            .clone()
            .configure_transport(|transport| transport.redirect(redirect::Policy::none()).retry(retry::never()));

        Self {
            callback_url: config.callback_address(app_url),
            config,
            // The application's own hooks may add retries, so this one runs after them...
            writes: reads.clone().before_sending(|request| request.retry(1, 0.seconds())),
            reads,
            tokens: TokenStore::default(),
        }
    }

    /// Where FIB sends its callbacks.
    pub(crate) fn callback_url(&self) -> &str {
        &self.callback_url
    }

    /// Asks FIB for a new token, to find out whether the credentials work. A token in memory says
    /// nothing about the credentials now.
    pub(crate) async fn check_credentials(&self) -> Result<(), FibError> {
        self.fetch_token().await.map(drop)
    }

    /// Sends a call with a token and returns FIB's 2xx answer. When FIB refuses the token, it gets a
    /// new one and sends the call once more. That's safe for every call, because FIB didn't act on
    /// the first one.
    pub(crate) async fn send(&self, call: Call<'_>, body: Option<impl Serialize>) -> Result<Response, FibError> {
        let mut request = self.request(&call);
        if let Some(body) = body {
            request = request.json(body);
        }

        if call.kind == Kind::Write {
            return self.send_with_token(request, &call).await;
        }

        // The time for getting a token counts too...
        let sending = self.send_with_token(request, &call);
        task::timeout(CALL_TIMEOUT.seconds(), sending)
            .await
            .unwrap_or(Err(FibError::NoAnswer {
                operation: call.operation,
                reason: "it timed out",
                result_unknown: false,
            }))
    }

    /// Sends a call without a body, whose parameters are IDs. It checks them before they go into the
    /// address. `name` is what they are, for the error.
    pub(crate) async fn send_with_id(&self, name: &'static str, call: Call<'_>) -> Result<Response, FibError> {
        if !call.parameters.iter().all(|(_, id)| is_id(id)) {
            return Err(invalid(name, "must be 1 to 128 letters, digits, `-` or `_`"));
        }

        self.send(call, None::<()>).await
    }

    /// Sends a call of Login with FIB and returns FIB's 2xx answer. These calls have credentials of
    /// their own and no token.
    pub(crate) async fn send_for_login(&self, call: Call<'_>) -> Result<Response, FibError> {
        let (id, secret) = self.config.login_credentials()?;
        // The address can hold the login's code, which gives access to the customer's details...
        let request = self.request(&call).basic_auth(id, secret).redact_url();

        transmit(request, &call, MAX_TRIES).await.0
    }

    async fn send_with_token(&self, request: PendingRequest, call: &Call<'_>) -> Result<Response, FibError> {
        let token = self.token(None).await?;
        let (outcome, tries) = transmit(request.clone().token(token.value()), call, MAX_TRIES).await;
        match outcome {
            Err(FibError::Api(error)) if error.status() == StatusCode::UNAUTHORIZED => {}
            outcome => return outcome,
        }

        let token = self.token(Some(&token)).await?;
        let left = MAX_TRIES.saturating_sub(tries).max(1);

        transmit(request.token(token.value()), call, left).await.0
    }

    async fn token(&self, refused: Option<&Token>) -> Result<Token, FibError> {
        self.tokens
            .get(
                refused,
                || laravel::now().timestamp(),
                async || self.fetch_token().await,
            )
            .await
    }

    async fn fetch_token(&self) -> Result<Token, FibError> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: String,
            expires_in: i64,
        }

        let call = Call {
            operation: "token",
            kind: Kind::Read,
            method: Method::POST,
            path: TOKEN_PATH,
            parameters: &[],
        };
        let (id, secret) = self.config.credentials()?;
        let request = self.request(&call).form([
            ("grant_type", "client_credentials"),
            ("client_id", id),
            ("client_secret", secret),
        ]);

        // The lifetime counts from before the request, so a slow answer can't make a token look
        // younger than it is...
        let asked_at = laravel::now().timestamp();
        let response = transmit(request, &call, MAX_TRIES).await.0?;

        response
            .json::<Answer>()
            .ok()
            .and_then(|answer| Token::new(answer.access_token, asked_at, answer.expires_in))
            .ok_or_else(|| FibError::invalid_answer(&response, call.operation, call.kind))
    }

    fn request(&self, call: &Call<'_>) -> PendingRequest {
        let client = match call.kind {
            Kind::Read => &self.reads,
            Kind::Write => &self.writes,
        };

        client
            .base_url(self.config.server())
            .request(call.method.clone(), call.path)
            .url_parameters(call.parameters)
            .accept_json()
            .ensure_successful()
            .total_timeout(CALL_TIMEOUT.seconds())
    }
}

/// Sends a request, up to `limit` times for a read and once for a write. It also returns how often it
/// sent the request, where the last two tries of three both count as two.
async fn transmit(request: PendingRequest, call: &Call<'_>, limit: u32) -> (Result<Response, FibError>, u32) {
    let tries = Arc::new(AtomicU32::new(1));
    let request = match call.kind {
        Kind::Write => request.timeout(CALL_TIMEOUT.seconds()),
        Kind::Read => {
            let tries = Arc::clone(&tries);

            request
                .timeout(TRY_TIMEOUT.seconds())
                .retry(limit, Backoff::exponential(250.milliseconds()))
                .retry_when(move |error, attempt| {
                    tries.store(attempt, Ordering::Relaxed);

                    is_temporary(error)
                })
        }
    };
    let outcome = request
        .await
        .map_err(|error| FibError::from_client(&error, call.operation, call.kind));

    (outcome, tries.load(Ordering::Relaxed))
}

/// Whether a read may succeed when it's sent again: no answer came, or FIB answered `429` or 5xx.
fn is_temporary(error: &client::Error) -> bool {
    match error {
        client::Error::Connection(_) => true,
        client::Error::Status(response) => {
            response.status() == StatusCode::TOO_MANY_REQUESTS || response.server_error()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
