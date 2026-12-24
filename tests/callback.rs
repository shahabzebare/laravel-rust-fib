//! FIB's callbacks, `sync_payment` and the `PaymentUpdated` event, as an application uses them.

use std::io;
use std::sync::{Arc, Mutex};

use laravel::container::Inject;
use laravel::errors::Status;
use laravel::event::{self, Event, listener};
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::http::client::{self, FakeHandler, HttpFake};
use laravel::testing::prelude::*;
use laravel_fib::{Fib, FibError, FibServiceProvider, Payment, PaymentStatus, PaymentUpdated};
use serde_json::Value;

const PAYMENTS: &str = "https://fib-stage.fib.iq/protected/v1/payments";
const PATH: &str = "/fib/callback";
const ID: &str = "4d6f7625-60f7-48e3-82e3-b4592a4eb993";

async fn sync(fib: Inject<Fib>) -> laravel::Result<Json<Payment>> {
    Ok(Json(fib.sync_payment(ID).await?))
}

async fn callback_address() -> laravel::Result<String> {
    route!(laravel_fib::receive_callback)
}

fn without_credentials() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_URL", "https://shop.example")
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/sync", sync);
                route.get("/callback-address", callback_address);
            });
        })
}

fn configure() -> ApplicationBuilder {
    without_credentials().with_envs([("FIB_CLIENT_ID", "shop"), ("FIB_CLIENT_SECRET", "s3cret-value")])
}

fn create() -> Application {
    configure().create()
}

/// An application with a listener that always fails.
fn failing_with(error: impl Fn() -> laravel::Error + Send + Sync + 'static) -> Application {
    let error = Arc::new(error);

    configure()
        // The debug page shows every error...
        .with_env("APP_DEBUG", "false")
        .with_events(move |events, _| {
            let error = Arc::clone(&error);
            events.listen(move |_: Event<PaymentUpdated>| {
                let error = error();
                async move { laravel::Result::<()>::Err(error) }
            });
        })
        .create()
}

/// A FIB that gives every status check the same answer.
fn fib(answer: impl Into<FakeHandler>) -> HttpFake {
    fib_with_token(json!({ "access_token": "the-token", "expires_in": 60 }), answer)
}

fn fib_with_token(token: impl Into<FakeHandler>, answer: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .prevent_stray_requests()
        .with("/openid-connect/token", token)
        .with("/protected/v1/payments*", answer)
}

fn confirmed(status: &str) -> Value {
    json!({ "status": status, "amount": { "amount": 5000, "currency": "IQD" } })
}

/// The body that FIB sends.
fn callback(status: &str) -> Value {
    json!({ "id": ID, "status": status })
}

/// How many status checks were sent.
fn checks(http: &HttpFake) -> usize {
    http.sent()
        .iter()
        .filter(|request| !request.url().ends_with("/token"))
        .count()
}

#[laravel::test(app = create)]
async fn a_callback_sends_fibs_status_and_not_its_own(app: Application) {
    for (claimed, answer, status) in [
        ("PAID", "UNPAID", PaymentStatus::Unpaid),
        ("UNPAID", "PAID", PaymentStatus::Paid),
        ("PAID", "PAID", PaymentStatus::Paid),
        ("PAID", "SOMETHING_NEW", PaymentStatus::Other("SOMETHING_NEW".into())),
    ] {
        let http = fib(confirmed(answer));
        let events = event::fake();

        let response = app.post(PATH).json(callback(claimed)).await;

        response.assert_status(202);
        assert_eq!(response.text(), "");
        events.assert_dispatched_times::<PaymentUpdated>(1);
        events.assert_dispatched_where::<PaymentUpdated>(|event| {
            event.payment.id == ID && event.payment.status == status && event.payment.amount == 5000
        });
        let sent = http.sent();
        let check = sent.last().expect("the status should be checked");
        assert_eq!(checks(&http), 1);
        assert_eq!(check.method(), Method::GET);
        assert_eq!(check.url(), format!("{PAYMENTS}/{ID}/status"));
    }
}

#[laravel::test(app = create)]
async fn a_callback_needs_only_an_id(app: Application) {
    let _http = fib(confirmed("PAID"));

    for body in [
        format!(r#"{{"id":"{ID}"}}"#),
        format!(r#"{{"id":"{ID}","status":{{"odd":[1]}},"somethingNew":true}}"#),
    ] {
        for content_type in ["application/json", "text/plain", ""] {
            let events = event::fake();

            app.post(PATH)
                .header("content-type", content_type)
                .body(body.clone())
                .await
                .assert_status(202);
            events.assert_dispatched_times::<PaymentUpdated>(1);
        }
    }
}

#[laravel::test(app = create)]
async fn a_callback_without_a_usable_id_never_reaches_fib(app: Application) {
    let http = fib(confirmed("PAID"));
    let events = event::fake();
    let too_long = format!(r#"{{"id":"{}"}}"#, "a".repeat(129));
    let cut_off = format!(r#"{{"id":"{ID}""#);
    let as_form = format!("id={ID}");
    let as_text = format!(r#""{ID}""#);
    let as_list = format!(r#"["{ID}"]"#);
    let other_name = format!(r#"{{"ID":"{ID}"}}"#);

    for body in [
        "",
        "<html>",
        "null",
        "[]",
        "{}",
        r#"{"id":""}"#,
        r#"{"id":null}"#,
        r#"{"id":7}"#,
        r#"{"id":"../x"}"#,
        r#"{"id":"a/b"}"#,
        r#"{"id":"a?b"}"#,
        r#"{"id":"%2e%2e"}"#,
        r#"{"id":"ڕ"}"#,
        &too_long,
        &cut_off,
        &as_form,
        &as_text,
        &as_list,
        &other_name,
    ] {
        for content_type in ["application/json", "application/x-www-form-urlencoded"] {
            let response = app
                .post(PATH)
                .header("content-type", content_type)
                .body(body.to_owned())
                .await;

            assert_eq!(response.status(), 400, "{content_type}: {body}");
            response.assert_nothing_reported();
        }
    }
    http.assert_nothing_sent();
    events.assert_nothing_dispatched();
}

#[laravel::test(app = create)]
async fn a_callback_for_a_payment_that_fib_does_not_know_is_not_found(app: Application) {
    let http = fib(404);
    let events = event::fake();

    app.post(PATH)
        .json(callback("PAID"))
        .await
        .assert_status(404)
        .assert_nothing_reported();
    assert_eq!(checks(&http), 1);
    events.assert_nothing_dispatched();
}

#[laravel::test]
async fn a_callback_that_cannot_be_checked_is_unavailable() {
    let token = || FakeHandler::from(json!({ "access_token": "the-token", "expires_in": 60 }));

    for (name, token, answer, count) in [
        ("FIB is down", token(), FakeHandler::from(503), 3),
        ("FIB doesn't answer", token(), client::failed_connection(), 3),
        ("FIB refuses the call", token(), 403.into(), 1),
        ("FIB refuses the token", token(), 401.into(), 2),
        ("an answer that can't be read", token(), "<html>".into(), 1),
        // This 404 comes from a wrong server address, not from the payment...
        ("no token server", 404.into(), confirmed("PAID").into(), 0),
    ] {
        let app = create();
        app.scope(async || {
            let http = fib_with_token(token, answer);
            let events = event::fake();

            let response = app.post(PATH).json(callback("PAID")).await;

            assert_eq!(response.status(), 503, "{name}");
            response.assert_reported::<FibError>();
            assert_eq!(checks(&http), count, "{name}");
            events.assert_nothing_dispatched();
        })
        .await;
    }
}

#[laravel::test]
async fn a_callback_without_credentials_names_them_in_the_report() {
    let app = without_credentials().create();
    app.scope(async || {
        let http = fib(confirmed("PAID"));

        app.post(PATH)
            .json(callback("PAID"))
            .await
            .assert_status(503)
            .assert_reported::<FibError>()
            .assert_error_where::<FibError>(|error| error.to_string().contains("FIB_CLIENT_ID and FIB_CLIENT_SECRET"));
        http.assert_nothing_sent();
    })
    .await;
}

#[derive(Debug, thiserror::Error, Status)]
#[error("no such order")]
#[status(404)]
struct NoSuchOrder;

#[laravel::test]
async fn a_failing_listener_always_answers_500() {
    let failures: [fn() -> laravel::Error; 4] = [
        || NoSuchOrder.into(),
        || laravel::Error::from(NoSuchOrder).context("the order can't be paid"),
        || laravel::Error::new(503, NoSuchOrder),
        || laravel::Error::new(409, NoSuchOrder).with_header("retry-after", "60"),
    ];
    for failure in failures {
        let app = failing_with(failure);
        app.scope(async || {
            let _http = fib(confirmed("PAID"));

            app.post(PATH)
                .json(callback("PAID"))
                .await
                .assert_status(500)
                .assert_reported::<NoSuchOrder>()
                .assert_dont_see("no such order");
        })
        .await;
    }

    // An abort's message is meant for visitors, but FIB isn't one...
    let app = failing_with(|| laravel::abort_with(404, "no such order"));
    app.scope(async || {
        let _http = fib(confirmed("PAID"));

        app.post(PATH)
            .json(callback("PAID"))
            .await
            .assert_status(500)
            .assert_dont_see("no such order");
    })
    .await;
}

#[laravel::test(app = create)]
async fn a_sync_sends_the_same_event_as_a_callback(app: Application) {
    for status in ["UNPAID", "PAID", "SOMETHING_NEW"] {
        let _http = fib(confirmed(status));
        let events = event::fake();

        app.get("/api/sync")
            .await
            .assert_ok()
            .assert_json_path("status", status);
        app.post(PATH).json(callback("DECLINED")).await.assert_status(202);

        let sent = events.dispatched::<PaymentUpdated>();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].payment, sent[1].payment);
        assert_eq!(sent[0].payment.status.as_str(), status);
    }
}

#[laravel::test(app = create)]
async fn a_sync_returns_what_went_wrong_with_the_check(app: Application) {
    let http = fib(404);
    let events = event::fake();
    let fib = app.resolve::<Fib>().await;

    let error = fib.sync_payment("../x").await.expect_err("the ID should be refused");
    assert!(matches!(error.downcast_ref(), Some(FibError::InvalidInput { .. })));
    http.assert_nothing_sent();

    let error = fib.sync_payment(ID).await.expect_err("the payment should be unknown");
    assert!(matches!(error.downcast_ref(), Some(FibError::Api(_))));
    events.assert_nothing_dispatched();
}

#[laravel::test]
async fn a_sync_returns_the_listeners_error() {
    let app = failing_with(|| NoSuchOrder.into());
    app.scope(async || {
        let _http = fib(confirmed("PAID"));
        let fib = app.resolve::<Fib>().await;

        let error = fib.sync_payment(ID).await.expect_err("the listener should fail");
        assert!(error.is::<NoSuchOrder>() && error.status() == 404);
    })
    .await;
}

#[laravel::test]
async fn the_callback_path_can_be_changed() {
    let app = configure().with_env("FIB_CALLBACK_PATH", "/hooks/fib").create();
    app.scope(async || {
        let _http = fib(confirmed("PAID"));

        app.get("/api/callback-address").await.assert_see("/hooks/fib");
        app.post("/hooks/fib").json(callback("PAID")).await.assert_status(202);
        app.post(PATH).json(callback("PAID")).await.assert_status(404);
    })
    .await;
}

fn paid_by_ahmed() -> Value {
    json!({
        "status": "PAID",
        "amount": { "amount": 5000, "currency": "IQD" },
        "paidAt": "2026-12-23T12:05:00Z",
        "paidBy": { "name": "Ahmed Hassan", "iban": "IQ23FIQB004073628710001" },
    })
}

/// The events that a listener received.
#[derive(Default)]
struct Received(Mutex<Vec<PaymentUpdated>>);

#[listener(queued)]
async fn keep_from_queue(event: Event<PaymentUpdated>, received: Inject<Received>) {
    received
        .0
        .lock()
        .expect("no listener panicked")
        .push(PaymentUpdated::clone(&event));
}

#[laravel::test]
async fn a_queued_listener_gets_the_payment_without_the_payer() {
    let app = configure()
        .with_services(|app| {
            app.instance(Received::default());
        })
        .with_events(|events, _| {
            events.discover(env!("CARGO_CRATE_NAME"));
        })
        .create();
    app.scope(async || {
        let _http = fib(paid_by_ahmed());

        let mut payment = app
            .resolve::<Fib>()
            .await
            .sync_payment(ID)
            .await
            .expect("the sync should work");
        assert!(payment.paid_by.take().is_some());

        let received = app.resolve::<Received>().await;
        assert_eq!(
            *received.0.lock().expect("no listener panicked"),
            [PaymentUpdated { payment }]
        );
    })
    .await;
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
