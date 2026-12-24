use std::sync::atomic::{AtomicU64, Ordering};

use laravel::time::{SignedDuration, Timestamp};
use tokio::sync::Mutex;

use crate::FibError;

/// How long before its end a token is renewed.
const MARGIN: SignedDuration = SignedDuration::from_secs(10);
/// The most seconds that a token is kept, whatever FIB says.
const MAX_LIFETIME: i64 = 24 * 60 * 60;

/// An access token. It has no `Debug`, so it can't end up in a log.
#[derive(Clone)]
pub(crate) struct Token {
    value: String,
    renew_at: Timestamp,
}

impl Token {
    /// A token that FIB was asked for at `asked_at` and that lasts `seconds`, or `None` if the value
    /// can't be sent in a header.
    pub(crate) fn new(value: String, asked_at: Timestamp, seconds: i64) -> Option<Self> {
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
        }
        let lifetime = SignedDuration::from_secs(seconds.clamp(0, MAX_LIFETIME)) - MARGIN;

        Some(Self {
            value,
            renew_at: asked_at.checked_add(lifetime).unwrap_or(asked_at),
        })
    }

    pub(crate) fn value(&self) -> &str {
        &self.value
    }
}

/// The token that every call shares, kept in memory only.
#[derive(Default)]
pub(crate) struct TokenStore {
    latest: Mutex<Option<Result<Token, FibError>>>,
    fetches: AtomicU64,
}

impl TokenStore {
    /// Returns the shared token, or fetches a new one if there is none, it's about to end, or FIB
    /// just refused it. Only one call fetches at a time. The calls that wait for it share its
    /// result, also when it fails, so they don't each try a server that doesn't answer.
    pub(crate) async fn get(
        &self,
        refused: Option<&Token>,
        now: impl Fn() -> Timestamp,
        fetch: impl AsyncFnOnce() -> Result<Token, FibError>,
    ) -> Result<Token, FibError> {
        let seen = self.fetches.load(Ordering::Acquire);
        let mut latest = self.latest.lock().await;

        match &*latest {
            Some(Ok(token)) if token.renew_at > now() && refused.is_none_or(|old| old.value != token.value) => {
                return Ok(token.clone());
            }
            Some(Err(error)) if self.fetches.load(Ordering::Acquire) != seen => return Err(error.clone()),
            _ => {}
        }

        let fetched = fetch().await;
        *latest = Some(fetched.clone());
        self.fetches.fetch_add(1, Ordering::Release);

        fetched
    }
}

#[cfg(test)]
mod tests {
    use laravel::stream::{self, StreamExt};
    use laravel::task;

    use super::*;

    fn time(second: i64) -> Timestamp {
        Timestamp::from_second(second).expect("the time should be valid")
    }

    fn token() -> Token {
        Token::new("one".into(), time(0), 60).expect("the token should be valid")
    }

    fn no_answer() -> FibError {
        FibError::NoAnswer {
            operation: "token",
            reason: "it timed out",
            result_unknown: false,
        }
    }

    /// Makes 20 calls at once, and returns how often they fetched.
    async fn twenty_calls(store: &TokenStore, answer: Result<Token, FibError>) -> u64 {
        let fetched = AtomicU64::new(0);
        let calls = (0..20).map(async |_| {
            let result = store
                .get(
                    None,
                    || time(0),
                    async || {
                        fetched.fetch_add(1, Ordering::Relaxed);
                        // Lets the other calls start before the answer arrives...
                        tokio::task::yield_now().await;

                        answer.clone()
                    },
                )
                .await;

            assert_eq!(result.is_ok(), answer.is_ok());
        });

        stream::iter(calls).buffer_unordered(20).collect::<Vec<()>>().await;

        fetched.into_inner()
    }

    #[laravel::test]
    async fn calls_at_once_share_one_fetch() {
        let store = TokenStore::default();

        assert_eq!(twenty_calls(&store, Ok(token())).await, 1);
    }

    #[laravel::test]
    async fn calls_at_once_share_one_failure_and_the_next_call_tries_again() {
        let store = TokenStore::default();

        assert_eq!(twenty_calls(&store, Err(no_answer())).await, 1);
        assert_eq!(twenty_calls(&store, Err(no_answer())).await, 1);
    }

    #[laravel::test]
    async fn calls_refused_at_once_share_the_new_token() {
        let store = TokenStore::default();
        let old = store
            .get(None, || time(0), async || Ok(token()))
            .await
            .expect("it should work");
        let new = Token::new("two".into(), time(0), 60).expect("the token should be valid");

        for _ in 0..2 {
            let shared = store.get(Some(&old), || time(0), async || Ok(new.clone())).await;
            assert!(shared.is_ok_and(|shared| shared.value() == "two"));
        }
        assert_eq!(store.fetches.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_token_that_cannot_be_sent_is_refused_and_an_absurd_lifetime_is_cut() {
        for value in ["", "a b", "a\nb", "ü"] {
            assert!(Token::new(value.into(), time(0), 60).is_none());
        }
        let long = Token::new("one".into(), time(0), i64::MAX).expect("the token should be valid");
        assert_eq!(long.renew_at, time(MAX_LIFETIME - 10));
    }

    #[laravel::test]
    async fn a_cancelled_fetch_does_not_block_the_next_one() {
        let store = TokenStore::default();
        let waiting = store.get(None, || time(0), async || std::future::pending().await);

        assert!(
            task::timeout(std::time::Duration::from_millis(1), waiting)
                .await
                .is_err()
        );
        assert_eq!(twenty_calls(&store, Ok(token())).await, 1);
    }
}
