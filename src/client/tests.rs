use std::io::{Read, Write};
use std::net::TcpListener;

use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{HttpFake, Request, failed_connection, fake, response, sequence};
use laravel::testing::prelude::*;
use serde_json::Value;

use super::*;
use crate::{Currency, FibServiceProvider, NewPayment, NewPayout};

const TOKEN_URL: &str = "https://fib-stage.fib.iq/auth/realms/fib-online-shop/protocol/openid-connect/token";
const SECRET: &str = "s3cret-value";

const PAYMENT: &str = "payment-1";
const PAYOUT: &str = "payout-1";

pub async fn check(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.check_payment(PAYMENT).await?;

    Ok("ok")
}

pub async fn refund(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.refund_payment(PAYMENT).await?;

    Ok("ok")
}

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("FIB_CLIENT_ID", "shop"), ("FIB_CLIENT_SECRET", SECRET)])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/check", check);
                route.get("/refund", refund);
            });
        })
}

fn create() -> Application {
    configure().create()
}

/// An application whose own HTTP client retries every request.
fn with_retries() -> Application {
    configure()
        .with_services(|app| {
            app.instance(Client::new().before_sending(|request| request.retry(5, 0.seconds())));
        })
        .create()
}

/// A FIB that gives out `token-1`, `token-2` and so on, each for 60 seconds.
fn fib() -> HttpFake {
    let count = std::sync::atomic::AtomicU64::new(1);

    fake().prevent_stray_requests().with(TOKEN_URL, move |_: &Request| {
        let number = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        json!({ "access_token": format!("token-{number}"), "expires_in": 60 })
    })
}

fn sent_to(http: &HttpFake, part: &str) -> usize {
    http.sent()
        .iter()
        .filter(|request| request.url().contains(part))
        .count()
}

fn unpaid() -> Value {
    json!({ "status": "UNPAID", "amount": { "amount": 5000, "currency": "IQD" } })
}

/// How a call that only reads fails.
async fn failed_read(app: &Application) -> FibError {
    app.resolve::<Fib>()
        .await
        .check_payment(PAYMENT)
        .await
        .expect_err("the check should fail")
}

/// How a call that changes something fails.
async fn failed_write(app: &Application) -> FibError {
    app.resolve::<Fib>()
        .await
        .refund_payment(PAYMENT)
        .await
        .expect_err("the refund should fail")
}

/// How every call that changes something fails.
async fn failed_writes(app: &Application) -> [FibError; 5] {
    let fib = app.resolve::<Fib>().await;

    [
        fib.create_payment(NewPayment::new(5000))
            .await
            .expect_err("the create should fail"),
        fib.cancel_payment(PAYMENT).await.expect_err("the cancel should fail"),
        failed_write(app).await,
        fib.create_payout(NewPayout::new(5000, Currency::Iqd, "IQ23FIQB004073628710001"))
            .await
            .expect_err("the create should fail"),
        fib.authorize_payout(PAYOUT)
            .await
            .expect_err("the authorization should fail"),
    ]
}

fn status(error: &FibError) -> u16 {
    match error {
        FibError::Api(error) => error.status().as_u16(),
        error => panic!("FIB should have answered, but: {error}"),
    }
}

#[laravel::test(app = create)]
async fn a_token_is_requested_as_a_form_and_shared_by_every_call(app: Application) {
    let http = fib().with("/protected/*", unpaid());

    app.get("/api/check").await.assert_ok().assert_see("ok");
    app.get("/api/refund").await.assert_ok();

    assert_eq!(sent_to(&http, "/token"), 1);
    http.assert_sent(|request| {
        request.url() == TOKEN_URL
            && request.method() == Method::POST
            && request.body()
                == format!("grant_type=client_credentials&client_id=shop&client_secret={SECRET}").as_bytes()
    });
    http.assert_sent(|request| {
        request.url() == "https://fib-stage.fib.iq/protected/v1/payments/payment-1/status"
            && request.has_header("authorization", "Bearer token-1")
    });
}

#[laravel::test(app = create)]
async fn a_token_is_renewed_ten_seconds_before_it_ends(app: Application) {
    let http = fib().with("/protected/*", unpaid());
    app.freeze_time();

    app.get("/api/check").await.assert_ok();
    app.travel(49.seconds());
    app.get("/api/check").await.assert_ok();
    assert_eq!(sent_to(&http, "/token"), 1);

    app.travel(1.second());
    app.get("/api/check").await.assert_ok();
    assert_eq!(sent_to(&http, "/token"), 2);
}

#[laravel::test(app = create)]
async fn a_refused_token_is_replaced_and_the_call_goes_out_once_more(app: Application) {
    let http = fib().with("/protected/*", |request: &Request| {
        if request.has_header("authorization", "Bearer token-1") {
            401
        } else {
            200
        }
    });

    app.get("/api/refund").await.assert_ok();

    assert_eq!(sent_to(&http, "/token"), 2);
    assert_eq!(sent_to(&http, "/protected/"), 2);
}

#[laravel::test(app = create)]
async fn a_call_goes_out_only_once_more_after_a_refused_token(app: Application) {
    let http = fib().with("/protected/*", 401);

    assert_eq!(status(&failed_write(&app).await), 401);
    assert_eq!(sent_to(&http, "/protected/"), 2);
}

#[laravel::test(app = create)]
async fn a_read_is_tried_three_times_when_fib_is_unavailable(app: Application) {
    for answer in [503, 500, 429] {
        let http = fib().with("/protected/*", answer);

        assert_eq!(status(&failed_read(&app).await), answer);
        assert_eq!(sent_to(&http, "/protected/"), 3);
    }

    let http = fib().with("/protected/*", failed_connection());

    assert!(matches!(
        failed_read(&app).await,
        FibError::NoAnswer {
            result_unknown: false,
            ..
        }
    ));
    assert_eq!(sent_to(&http, "/protected/"), 3);
}

#[laravel::test(app = create)]
async fn a_payout_check_is_tried_three_times(app: Application) {
    let http = fib().with("/protected/*", 503);
    let error = app.resolve::<Fib>().await.check_payout(PAYOUT).await;

    assert_eq!(status(&error.expect_err("the check should fail")), 503);
    assert_eq!(sent_to(&http, "/protected/"), 3);
}

#[laravel::test(app = create)]
async fn a_read_is_tried_once_when_fib_refuses_it(app: Application) {
    let http = fib().with("/protected/*", 404);

    assert_eq!(status(&failed_read(&app).await), 404);
    assert_eq!(sent_to(&http, "/protected/"), 1);
}

#[laravel::test(app = create)]
async fn a_write_goes_out_once_also_when_fib_fails_or_does_not_answer(app: Application) {
    let http = fib().with("/protected/*", 500);

    for error in failed_writes(&app).await {
        assert_eq!(status(&error), 500);
        assert!(error.is_result_unknown());
    }
    assert_eq!(sent_to(&http, "/protected/"), 5);
    drop(http);

    let http = fib().with("/protected/*", failed_connection());
    let errors = failed_writes(&app).await;

    assert!(errors.iter().all(FibError::is_result_unknown));
    assert_eq!(
        errors[0].to_string(),
        "no answer to the create payment request: the connection failed, so the result is unknown"
    );
    assert_eq!(sent_to(&http, "/protected/"), 5);
}

#[laravel::test(app = with_retries)]
async fn a_write_goes_out_once_when_the_application_retries_every_request(app: Application) {
    let http = fib().with("/protected/*", 503);

    for error in failed_writes(&app).await {
        assert_eq!(status(&error), 503);
    }
    assert_eq!(sent_to(&http, "/protected/"), 5);
}

#[laravel::test(app = create)]
async fn the_tries_before_a_refused_token_count(app: Application) {
    let http = fib().with("/protected/*", sequence().push(503).push(401).when_empty(503));

    assert_eq!(status(&failed_read(&app).await), 503);
    assert_eq!(sent_to(&http, "/protected/"), 3);
}

#[laravel::test(app = create)]
async fn a_token_request_is_tried_three_times(app: Application) {
    let http = fake().prevent_stray_requests().with(
        TOKEN_URL,
        sequence()
            .push(failed_connection())
            .push(503)
            .push(json!({ "access_token": "token", "expires_in": 60 })),
    );

    app.resolve::<Fib>()
        .await
        .check_credentials()
        .await
        .expect("the third try should work");
    http.assert_sent_count(3);
}

#[laravel::test(app = create)]
async fn a_write_that_never_left_because_of_the_token_has_a_known_result(app: Application) {
    let http = fake().prevent_stray_requests().with(TOKEN_URL, failed_connection());

    let error = failed_write(&app).await;
    assert!(matches!(error, FibError::NoAnswer { operation: "token", .. }));
    assert!(!error.is_result_unknown());
    assert_eq!(sent_to(&http, "/protected/"), 0);
}

#[laravel::test(app = create)]
async fn an_unreadable_token_and_an_unexpected_call_are_errors(app: Application) {
    let http = fake().prevent_stray_requests().with(TOKEN_URL, "<html>");
    assert!(matches!(failed_read(&app).await, FibError::InvalidAnswer { .. }));
    drop(http);

    let _http = fib();
    assert!(matches!(failed_read(&app).await, FibError::NotSent { .. }));
}

#[laravel::test(app = create)]
async fn a_refusal_shows_codes_but_no_personal_data(app: Application) {
    let _http = fib().with(
        "/protected/*",
        response().status(406).json(json!({
            "traceId": "abc-123",
            "errors": [
                { "code": "LIMIT", "title": "Sara Ahmed", "detail": "IQ23FIQB004073628710001" },
                { "code": "Sara Ahmed" },
            ],
        })),
    );

    let error = failed_write(&app).await;
    let shown = format!(
        "{error} {error:?} {:?} {:?}",
        laravel::Error::from(error.clone()),
        error
    );

    assert_eq!(
        error.to_string(),
        "FIB answered the refund payment request with status 406 (LIMIT, trace ID abc-123)"
    );
    for hidden in ["Sara", "IQ23", SECRET, "token-1"] {
        assert!(!shown.contains(hidden), "`{hidden}` is in: {shown}");
    }

    let FibError::Api(answer) = error else {
        panic!("the error should hold FIB's answer");
    };
    assert_eq!(answer.trace_id(), Some("abc-123"));
    assert_eq!(answer.details()[0].title.as_deref(), Some("Sara Ahmed"));
}

#[laravel::test]
async fn a_redirect_is_not_followed() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port should be free");
    let address = format!(
        "http://{}",
        listener.local_addr().expect("the listener should have an address")
    );
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("the call should arrive");
        let _ = stream.read(&mut [0; 4096]);
        stream
            .write_all(b"HTTP/1.1 307 Temporary Redirect\r\nlocation: /elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .expect("the answer should be sent");
        drop(stream);

        listener
            .set_nonblocking(true)
            .expect("the listener should stop waiting");
        listener
    });
    let app = configure().with_env("FIB_BASE_URL", &address).create();
    app.boot().await.expect("the application should boot");

    app.command("fib:check")
        .await
        .assert_failed()
        .assert_error_output_contains("status 307");

    let listener = server.join().expect("the server should finish");
    assert!(listener.accept().is_err(), "the credentials went to the other address");
}
