use std::error::Error as StdError;
use std::fmt;

use laravel::container::Inject;
use laravel::event::Event;
use laravel::http::middleware::Timeout;
use laravel::http::{Request, StatusCode};
use laravel::queue::Queueable;
use laravel::routing::Router;
use laravel::time::ToSpan;
use serde_json::Value;

use crate::client::CALL_TIMEOUT;
use crate::payment::{STATUS_OPERATION, is_id};
use crate::{Fib, FibError, Payment};

/// How many seconds the callback route may take. The check with FIB can use all of `CALL_TIMEOUT`,
/// and the listeners need time after it.
const CALLBACK_TIMEOUT: i64 = CALL_TIMEOUT + 30;

/// The event that tells an application what FIB says about a payment.
///
/// It's sent after each callback and each [`Fib::sync_payment`], so it can come more than once with
/// the same status, and an older status can come after a newer one.
#[derive(Debug, Clone, PartialEq, Eq, Event, Queueable)]
pub struct PaymentUpdated {
    /// FIB's own answer, never what a callback said. The queue doesn't store personal data, so
    /// `paid_by` is always `None` in a queued listener.
    pub payment: Payment,
}

impl Fib {
    /// Asks FIB for the status of a payment, sends [`PaymentUpdated`] with the answer, and returns it.
    /// Use it when a callback comes late or never.
    ///
    /// # Errors
    ///
    /// Fails with a [`FibError`] when [`check_payment`](Self::check_payment) does, and then sends no
    /// event. When a listener fails, it returns the listener's error.
    pub async fn sync_payment(&self, id: &str) -> laravel::Result<Payment> {
        let payment = self.check_payment(id).await?;
        let event = PaymentUpdated {
            payment: payment.clone(),
        };
        event.dispatch().await?;

        Ok(payment)
    }
}

/// Adds the route that receives FIB's callbacks. It's outside the `web` group, because FIB can't send
/// a CSRF token.
pub(crate) fn routes(route: &mut Router, path: &str) {
    route
        .post(path, receive_callback)
        .middleware(Timeout::after(CALLBACK_TIMEOUT.seconds()));
}

/// Answers FIB's callback. [`FibServiceProvider`](crate::FibServiceProvider) adds its route, so an
/// application only needs this function to link to it, as in `route!(laravel_fib::receive_callback)`.
///
/// Anyone can send a callback, so it takes only the payment's ID from it, and asks FIB for the rest.
///
/// # Errors
///
/// Fails with `400` for a body without a usable ID, `404` when FIB doesn't know the payment, `503`
/// when the check fails in any other way, and `500` when a listener fails.
pub async fn receive_callback(fib: Inject<Fib>, request: Request) -> laravel::Result<StatusCode> {
    let id = request
        .content()
        .and_then(|body| read_id(body))
        .ok_or_else(|| laravel::abort(StatusCode::BAD_REQUEST))?;

    let payment = fib.check_payment(&id).await.map_err(|error| {
        if is_unknown_payment(&error) {
            laravel::abort(StatusCode::NOT_FOUND)
        } else {
            laravel::Error::new(StatusCode::SERVICE_UNAVAILABLE, error)
        }
    })?;

    // A listener's error can carry a status of its own, such as 404 for an order that doesn't exist.
    // That would tell FIB something else...
    PaymentUpdated { payment }
        .dispatch()
        .await
        .map_err(|error| laravel::Error::new(StatusCode::INTERNAL_SERVER_ERROR, ListenerFailed(error)))?;

    Ok(StatusCode::ACCEPTED)
}

/// Reads the ID from a callback's body, or `None` if it isn't JSON or has no valid ID.
fn read_id(body: &[u8]) -> Option<String> {
    let callback: Value = serde_json::from_slice(body).ok()?;

    callback.get("id")?.as_str().filter(|id| is_id(id)).map(str::to_owned)
}

/// Whether FIB answered a status check with `404`. A `404` to the token request says nothing about the
/// payment.
fn is_unknown_payment(error: &FibError) -> bool {
    matches!(error, FibError::Api(error)
        if error.operation() == STATUS_OPERATION && error.status() == StatusCode::NOT_FOUND)
}

/// Gives a listener's error a status of its own, and keeps the error as the cause.
#[derive(Debug)]
struct ListenerFailed(laravel::Error);

impl fmt::Display for ListenerFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a listener of `PaymentUpdated` failed: {}", self.0)
    }
}

impl StdError for ListenerFailed {
    /// The error that the listener returned, without the context added to it, which has no causes of
    /// its own and is in the message already.
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        let mut last = None;
        for error in self.0.chain() {
            last = Some(error);
            if error.source().is_some() {
                break;
            }
        }

        last
    }
}
