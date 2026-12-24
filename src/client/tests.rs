use std::io::{Read, Write};
use std::net::TcpListener;

use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{HttpFake, Request, failed_connection, fake, response, sequence};
use laravel::testing::prelude::*;

use super::*;
use crate::FibServiceProvider;

const TOKEN_URL: &str = "https://fib-stage.fib.iq/auth/realms/fib-online-shop/protocol/openid-connect/token";
const SECRET: &str = "s3cret-value";

/// Stands in for the calls that only read.
fn read() -> Call<'static> {
    Call {
        operation: "read",
        kind: Kind::Read,
        method: Method::GET,
        path: "/protected/v1/payments/1/status",
        parameters: &[],
    }
}

/// Stands in for the calls that change something.
fn write() -> Call<'static> {
    Call {
        operation: "write",
        kind: Kind::Write,
        method: Method::POST,
        path: "/protected/v1/payments",
        parameters: &[],
    }
}

pub async fn read_status(fib: Inject<Fib>) -> laravel::Result<String> {
    let call = Call {
        path: "/protected/v1/payments/{id}/status",
        parameters: &[("id", "a/b")],
        ..read()
    };
    let response = fib.send(call, None::<()>).await?;

    Ok(response.text().into_owned())
}

pub async fn send_write(fib: Inject<Fib>) -> laravel::Result<String> {
    let response = fib.send(write(), Some(json!({ "a": 1 }))).await?;

    Ok(response.text().into_owned())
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
                route.get("/read", read_status);
                route.get("/write", send_write);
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

async fn failure(app: &Application, call: Call<'_>) -> FibError {
    let fib = app.resolve::<Fib>().await;

    fib.send(call, None::<()>)
        .await
        .map(drop)
        .expect_err("the call should fail")
}

fn status(error: &FibError) -> u16 {
    match error {
        FibError::Api(error) => error.status().as_u16(),
        error => panic!("FIB should have answered, but: {error}"),
    }
}

#[laravel::test(app = create)]
async fn a_token_is_requested_as_a_form_and_shared_by_every_call(app: Application) {
    let http = fib().with("/protected/*", "ok");

    app.get("/api/read").await.assert_ok().assert_see("ok");
    app.get("/api/write").await.assert_ok();

    assert_eq!(sent_to(&http, "/token"), 1);
    http.assert_sent(|request| {
        request.url() == TOKEN_URL
            && request.method() == Method::POST
            && request.body()
                == format!("grant_type=client_credentials&client_id=shop&client_secret={SECRET}").as_bytes()
    });
    http.assert_sent(|request| {
        request.url() == "https://fib-stage.fib.iq/protected/v1/payments/a%2Fb/status"
            && request.has_header("authorization", "Bearer token-1")
    });
}

#[laravel::test(app = create)]
async fn a_token_is_renewed_ten_seconds_before_it_ends(app: Application) {
    let http = fib().with("/protected/*", "ok");
    app.freeze_time();

    app.get("/api/read").await.assert_ok();
    app.travel(49.seconds());
    app.get("/api/read").await.assert_ok();
    assert_eq!(sent_to(&http, "/token"), 1);

    app.travel(1.second());
    app.get("/api/read").await.assert_ok();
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

    app.get("/api/write").await.assert_ok();

    assert_eq!(sent_to(&http, "/token"), 2);
    assert_eq!(sent_to(&http, "/protected/"), 2);
}

#[laravel::test(app = create)]
async fn a_call_goes_out_only_once_more_after_a_refused_token(app: Application) {
    let http = fib().with("/protected/*", 401);

    assert_eq!(status(&failure(&app, write()).await), 401);
    assert_eq!(sent_to(&http, "/protected/"), 2);
}

#[laravel::test(app = create)]
async fn a_read_is_tried_three_times_when_fib_is_unavailable(app: Application) {
    for answer in [503, 500, 429] {
        let http = fib().with("/protected/*", answer);

        assert_eq!(status(&failure(&app, read()).await), answer);
        assert_eq!(sent_to(&http, "/protected/"), 3);
    }

    let http = fib().with("/protected/*", failed_connection());

    assert!(matches!(
        failure(&app, read()).await,
        FibError::NoAnswer {
            result_unknown: false,
            ..
        }
    ));
    assert_eq!(sent_to(&http, "/protected/"), 3);
}

#[laravel::test(app = create)]
async fn a_read_is_tried_once_when_fib_refuses_it(app: Application) {
    let http = fib().with("/protected/*", 404);

    assert_eq!(status(&failure(&app, read()).await), 404);
    assert_eq!(sent_to(&http, "/protected/"), 1);
}

#[laravel::test(app = create)]
async fn a_write_goes_out_once_also_when_fib_fails_or_does_not_answer(app: Application) {
    let http = fib().with("/protected/*", 500);

    let error = failure(&app, write()).await;
    assert_eq!(status(&error), 500);
    assert!(error.is_result_unknown());
    assert_eq!(sent_to(&http, "/protected/"), 1);
    drop(http);

    let http = fib().with("/protected/*", failed_connection());

    let error = failure(&app, write()).await;
    assert!(error.is_result_unknown());
    assert_eq!(
        error.to_string(),
        "no answer to the write request: the connection failed, so the result is unknown"
    );
    assert_eq!(sent_to(&http, "/protected/"), 1);
}

#[laravel::test(app = with_retries)]
async fn a_write_goes_out_once_when_the_application_retries_every_request(app: Application) {
    let http = fib().with("/protected/*", 503);

    assert_eq!(status(&failure(&app, write()).await), 503);
    assert_eq!(sent_to(&http, "/protected/"), 1);
}

#[laravel::test(app = create)]
async fn the_tries_before_a_refused_token_count(app: Application) {
    let http = fib().with("/protected/*", sequence().push(503).push(401).when_empty(503));

    assert_eq!(status(&failure(&app, read()).await), 503);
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

    let error = failure(&app, write()).await;
    assert!(matches!(error, FibError::NoAnswer { operation: "token", .. }));
    assert!(!error.is_result_unknown());
    assert_eq!(sent_to(&http, "/protected/"), 0);
}

#[laravel::test(app = create)]
async fn an_unreadable_token_and_an_unexpected_call_are_errors(app: Application) {
    let http = fake().prevent_stray_requests().with(TOKEN_URL, "<html>");
    assert!(matches!(failure(&app, read()).await, FibError::InvalidAnswer { .. }));
    drop(http);

    let _http = fib();
    assert!(matches!(failure(&app, read()).await, FibError::NotSent { .. }));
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

    let error = failure(&app, write()).await;
    let shown = format!(
        "{error} {error:?} {:?} {:?}",
        laravel::Error::from(error.clone()),
        error
    );

    assert_eq!(
        error.to_string(),
        "FIB answered the write request with status 406 (LIMIT, trace ID abc-123)"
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
