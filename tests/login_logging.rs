//! What a login leaves in the log and on the error page. This test has a file of its own, because
//! tests that run next to it without a log can turn off the HTTP client's messages.

use std::io;
use std::sync::{Arc, Mutex};

use laravel::container::Inject;
use laravel::http::client::{self, FakeHandler, response};
use laravel::session::Session;
use laravel::testing::prelude::*;
use laravel_fib::{Fib, FibServiceProvider};
use serde_json::Value;

async fn start(fib: Inject<Fib>, session: Session) -> laravel::Result<&'static str> {
    fib.start_login(&session).await?;

    Ok("ok")
}

/// Logs and answers what an application could by accident.
async fn check(fib: Inject<Fib>, session: Session) -> laravel::Result<String> {
    let checked = fib.check_login(&session).await?;
    tracing::info!(?checked, "Checked");

    Ok(format!("{checked:?} {checked:#?}"))
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "true"),
            ("FIB_SSO_CLIENT_ID", CLIENT_ID),
            ("FIB_SSO_CLIENT_SECRET", SECRET),
        ])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/start", start);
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
async fn a_login_shows_no_secrets_or_customer_data() {
    let started = json!({ "ssoAuthorizationCode": CODE });
    let failed = || FakeHandler::from(response().status(500).json(details()));
    let unreadable = || FakeHandler::from(format!("{}}}", details()));
    let no_answer = client::failed_connection;

    for (name, start, answer) in [
        ("confirmed", started.into(), details().into()),
        ("failed", failed(), failed()),
        ("unreadable", unreadable(), unreadable()),
        ("no answer", no_answer(), no_answer()),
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
                .with("/external/v1/sso", start)
                .with("/external/v1/sso/*", answer);

            let responses = [
                app.get("/start").await,
                app.get("/check")
                    .with_session(json!({ "fib_login": { "code": CODE, "valid_until": null } }))
                    .await,
            ];
            let logged = String::from_utf8_lossy(&log.0.lock().expect("no writer panicked")).into_owned();

            // Without FIB's address in the log, this test would prove nothing...
            assert!(logged.contains("https://fib-stage.fib.iq"), "{name}: {logged}");
            for private in PRIVATE {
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
        "name": "Ahmed Hassan",
        "iban": "IQ23FIQB004073628710001",
        "dateOfBirth": "1990-04-01",
        "phoneNumber": "+9647500000000",
        "gender": "MALE",
    })
}

// The error page shows the lines around the code that failed, so these stay away from the handlers.
const CLIENT_ID: &str = "sso-shop";
const SECRET: &str = "sso-s3cret-value";
const CODE: &str = "E123ABC123AB";
const PRIVATE: [&str; 9] = [
    CLIENT_ID,
    SECRET,
    CODE,
    // The credentials, as HTTP Basic sends them...
    "c3NvLXNob3A6c3NvLXMzY3JldC12YWx1ZQ==",
    "Ahmed Hassan",
    "IQ23FIQB004073628710001",
    "1990-04-01",
    "+9647500000000",
    "MALE",
];
