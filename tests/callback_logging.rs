//! What a callback leaves in the log and on the error page. This test has a file of its own, because
//! tests that run next to it without a log can turn off the framework's messages.

use std::io;
use std::sync::{Arc, Mutex};

use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, FakeHandler, HttpFake};
use laravel::testing::prelude::*;
use laravel_fib::{FibServiceProvider, PaymentUpdated};
use serde_json::Value;

const PATH: &str = "/fib/callback";
const ID: &str = "4d6f7625-60f7-48e3-82e3-b4592a4eb993";

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("FIB_CLIENT_ID", "shop"), ("FIB_CLIENT_SECRET", "s3cret-value")])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
}

/// A FIB that gives every status check the same answer.
fn fib(answer: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .prevent_stray_requests()
        .with(
            "/openid-connect/token",
            json!({ "access_token": "the-token", "expires_in": 60 }),
        )
        .with("/protected/v1/payments*", answer)
}

/// The body that FIB sends.
fn callback(status: &str) -> Value {
    json!({ "id": ID, "status": status })
}

fn paid_by_ahmed() -> Value {
    json!({
        "status": "PAID",
        "amount": { "amount": 5000, "currency": "IQD" },
        "paidAt": "2026-12-23T12:05:00Z",
        "paidBy": { "name": "Ahmed Hassan", "iban": "IQ23FIQB004073628710001" },
    })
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
async fn a_callback_logs_no_secrets_or_customer_data() {
    let paid = paid_by_ahmed();

    for (name, answer) in [
        ("paid", FakeHandler::from(paid.clone())),
        ("failed", client::response().status(500).json(&paid).into()),
        ("unreadable", format!("{paid}}}").into()),
    ] {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        let _logging = tracing::subscriber::set_default(subscriber);

        let app = configure()
            .with_env("APP_DEBUG", "true")
            .with_events(|events, _| {
                events.listen(async |event: Event<PaymentUpdated>| {
                    tracing::info!(event = ?*event, "Payment updated");

                    laravel::Result::<()>::Err(laravel::Error::msg(format!("can't handle {:?}", *event)))
                });
            })
            .create();
        app.scope(async || {
            let _http = fib(answer);

            let response = app.post(PATH).json(callback("PAID")).await;
            let logged = String::from_utf8_lossy(&log.0.lock().expect("no writer panicked")).into_owned();

            assert!(response.status().is_server_error(), "{name}");
            assert!(logged.contains("ERROR"), "{name}: {logged}");
            for private in ["Ahmed", "IQ23", "s3cret-value", "the-token"] {
                assert!(!logged.contains(private), "{name}: {logged}");
                response.assert_dont_see(private);
            }
        })
        .await;
    }
}
