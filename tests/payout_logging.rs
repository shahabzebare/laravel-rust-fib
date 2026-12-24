//! What a payout leaves in the log and on the error page. This test has a file of its own, because
//! tests that run next to it without a log can turn off the HTTP client's messages.

use std::io;
use std::sync::{Arc, Mutex};

use laravel::container::Inject;
use laravel::http::client::{self, FakeHandler, response};
use laravel::testing::prelude::*;
use laravel_fib::{Currency, Fib, FibServiceProvider, NewPayout};
use serde_json::Value;

/// Logs what an application could by accident.
async fn create_payout(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    let payout = NewPayout::new(5000, Currency::Iqd, IBAN).description(DESCRIPTION);
    tracing::info!(?payout, "Creating");
    fib.create_payout(payout).await?;

    Ok("ok")
}

async fn authorize(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.authorize_payout("payout-1").await?;

    Ok("ok")
}

/// Logs and answers what an application could by accident.
async fn check(fib: Inject<Fib>) -> laravel::Result<String> {
    let payout = fib.check_payout("payout-1").await?;
    tracing::info!(?payout, "Checked");

    Ok(format!("{payout:?} {payout:#?}"))
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "true"),
            ("FIB_CLIENT_ID", "shop"),
            ("FIB_CLIENT_SECRET", SECRET),
        ])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/create", create_payout);
                route.get("/authorize", authorize);
                route.get("/check", check);
            });
        })
        .create()
}

/// Keeps what the application logs.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("no writer panicked").extend(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[laravel::test]
async fn a_payout_shows_no_secrets_or_customer_data() {
    for (name, answer) in [
        ("answered", FakeHandler::from(details())),
        ("failed", response().status(500).json(details()).into()),
        ("unreadable", format!("{}}}", details()).into()),
        ("no answer", client::failed_connection()),
    ] {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        let _logging = tracing::subscriber::set_default(subscriber);

        let app = create();
        app.scope(async || {
            let _http = client::fake()
                .prevent_stray_requests()
                .with(
                    "/openid-connect/token",
                    json!({ "access_token": TOKEN, "expires_in": 60 }),
                )
                .with("/protected/v1/payouts*", answer);

            let responses = [
                app.get("/api/create").await,
                app.get("/api/authorize").await,
                app.get("/api/check").await,
            ];
            let logged = String::from_utf8_lossy(&log.0.lock().expect("no writer panicked")).into_owned();

            // Without FIB's address in the log, this test would prove nothing...
            assert!(
                logged.contains("https://fib-stage.fib.iq/protected/v1/payouts"),
                "{name}: {logged}"
            );
            for private in [SECRET, TOKEN, IBAN, DESCRIPTION, REASON] {
                assert!(!logged.contains(private), "{name} logs {private}: {logged}");
                for response in &responses {
                    response.assert_dont_see(private);
                }
            }
        })
        .await;
    }
}

fn details() -> Value {
    json!({
        "payoutId": "payout-1",
        "status": "FAILED",
        "amount": { "amount": 5000, "currency": "IQD" },
        "targetAccountIban": IBAN,
        "description": DESCRIPTION,
        "failureReason": REASON,
    })
}

// The error page shows the lines around the code that failed, so these stay away from the handlers.
const SECRET: &str = "s3cret-value";
const TOKEN: &str = "the-token";
const IBAN: &str = "IQ23FIQB004073628710001";
const DESCRIPTION: &str = "Refund for Sara Ahmed";
const REASON: &str = "Ahmed Hassan closed the account";
