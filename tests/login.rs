//! Login with FIB, as an application uses it.

use laravel::container::Inject;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, Client, FakeHandler, HttpFake, response, sequence};
use laravel::http::{IntoResponse, Method, Response, StatusCode};
use laravel::session::Session;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel_fib::{Fib, FibError, FibServiceProvider, LoginCheck, Person, StartedLogin};
use serde_json::Value;

const START: &str = "https://fib-stage.fib.iq/external/v1/sso";
const CODE: &str = "E123ABC123AB";
const SESSION_KEY: &str = "fib_login";
const SSO_SECRET: &str = "sso-s3cret-value";
/// `sso-shop` and the secret, as HTTP Basic sends them.
const BASIC: &str = "Basic c3NvLXNob3A6c3NvLXMzY3JldC12YWx1ZQ==";
/// Everything in `details`.
const PERSONAL: [&str; 5] = [
    "Ahmed Hassan",
    "IQ23FIQB004073628710001",
    "1990-04-01",
    "+9647500000000",
    "MALE",
];

async fn start(fib: Inject<Fib>, session: Session) -> laravel::Result<Json<StartedLogin>> {
    Ok(Json(fib.start_login(&session).await?))
}

/// Shows every detail, so that tests can read them.
async fn check(fib: Inject<Fib>, session: Session) -> laravel::Result<Response> {
    Ok(match fib.check_login(&session).await? {
        LoginCheck::Confirmed(person) => Json(shown(&person)).into_response(),
        LoginCheck::NotConfirmed => StatusCode::ACCEPTED.into_response(),
        LoginCheck::NoLogin => StatusCode::GONE.into_response(),
    })
}

fn shown(person: &Person) -> Value {
    json!([
        person.name,
        person.iban,
        person.date_of_birth,
        person.phone_number,
        person.gender
    ])
}

fn without_credentials() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/start", start);
                route.get("/check", check);
            });
        })
}

/// An application with only the login credentials.
fn configure() -> ApplicationBuilder {
    without_credentials().with_envs([("FIB_SSO_CLIENT_ID", "sso-shop"), ("FIB_SSO_CLIENT_SECRET", SSO_SECRET)])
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

/// A FIB with an answer for each of the two login calls. A request for a token fails the test.
fn fib(start: impl Into<FakeHandler>, details: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .prevent_stray_requests()
        .with("/external/v1/sso", start)
        .with("/external/v1/sso/*", details)
}

fn started() -> Value {
    json!({
        "ssoAuthorizationCode": CODE,
        "qrCode": "data:image/png;base64,AAAA",
        "validUntil": "2026-12-23T12:15:00.000Z",
        "redirectionUrl": null,
        "personalAppLink": "https://personal.example",
        "businessAppLink": "https://business.example",
        "corporateAppLink": "https://corporate.example",
        "somethingNew": true,
    })
}

fn details() -> Value {
    json!({
        "name": PERSONAL[0],
        "iban": PERSONAL[1],
        "dateOfBirth": PERSONAL[2],
        "phoneNumber": PERSONAL[3],
        "gender": PERSONAL[4],
    })
}

/// A session with a login that waits for the customer.
fn waiting(valid_until: Option<&str>) -> Value {
    json!({ SESSION_KEY: { "code": CODE, "valid_until": valid_until } })
}

fn time(text: &str) -> Timestamp {
    text.parse().expect("the time should be valid")
}

#[laravel::test(app = create)]
async fn starting_a_login_keeps_its_code_in_the_session(app: Application) {
    let http = fib(started(), 500);

    let response = app.get("/start").await;

    response
        .assert_ok()
        .assert_session_has("fib_login.code", CODE)
        .assert_dont_see(CODE);
    assert_eq!(
        response.json(),
        json!({
            "qr_code": "data:image/png;base64,AAAA",
            "personal_app_link": "https://personal.example",
            "business_app_link": "https://business.example",
            "corporate_app_link": "https://corporate.example",
            "redirection_url": null,
            "valid_until": "2026-12-23T12:15:00Z",
        })
    );
    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].method(), sent[0].url()), (&Method::POST, START));
    assert!(sent[0].body().is_empty() && sent[0].has_header("authorization", BASIC));
}

#[laravel::test(app = create)]
async fn a_new_login_replaces_the_one_that_waited(app: Application) {
    let _http = fib(json!({ "ssoAuthorizationCode": "NEW-1", "validUntil": "soon" }), 500);

    app.get("/start")
        .with_session(waiting(Some("2026-12-23T12:15:00Z")))
        .await
        .assert_ok()
        .assert_session_has(SESSION_KEY, json!({ "code": "NEW-1", "valid_until": null }));
}

#[laravel::test(app = create)]
async fn a_started_login_without_a_usable_code_has_an_unknown_result(app: Application) {
    for body in [
        "",
        "<html>secret-body</html>",
        "{}",
        "[]",
        r#"{"ssoAuthorizationCode":7}"#,
        r#"{"ssoAuthorizationCode":"../secret-body"}"#,
    ] {
        let http = fib(body, 500);

        app.get("/start")
            .await
            .assert_status(502)
            .assert_session_missing(SESSION_KEY)
            .assert_error_where::<FibError>(|error| {
                matches!(error, FibError::InvalidAnswer { .. })
                    && error.is_result_unknown()
                    && !format!("{error} {error:?}").contains("secret-body")
            });
        http.assert_sent_count(1);
    }
}

type MakeAnswer = fn() -> FakeHandler;

#[laravel::test]
async fn a_login_starts_once_and_its_details_may_be_asked_again() {
    let answers: [(&str, MakeAnswer, bool, bool); 6] = [
        ("no answer", || client::failed_connection(), true, true),
        ("500", || 500.into(), true, true),
        ("503", || 503.into(), true, true),
        ("429", || 429.into(), true, false),
        ("401", || 401.into(), false, false),
        ("403", || 403.into(), false, false),
    ];
    // An application's own retries never repeat the start. They may repeat a read more often...
    for (app, most_reads) in [(create(), 3), (with_retries(), 5)] {
        app.scope(async || {
            for (name, answer, repeated, unknown) in answers {
                let http = fib(answer(), answer());
                let response = app.get("/start").await;
                assert!(response.status().is_server_error(), "{name}");
                response.assert_error_where::<FibError>(|error| error.is_result_unknown() == unknown);
                assert_eq!(http.sent().len(), 1, "{name}");
                drop(http);

                let http = fib(answer(), answer());
                let response = app.get("/check").with_session(waiting(None)).await;
                assert!(response.status().is_server_error(), "{name}");
                response
                    .assert_session_present(SESSION_KEY)
                    .assert_error_where::<FibError>(|error| !error.is_result_unknown());
                let reads = if repeated { most_reads } else { 1 };
                assert_eq!(http.sent().len(), reads, "{name}");
            }
        })
        .await;
    }
}

#[laravel::test(app = create)]
async fn a_login_goes_from_started_to_confirmed_and_gives_the_details_once(app: Application) {
    let http = fib(started(), sequence().push(404).push(details()));
    app.travel_to(time("2026-12-23T12:00:00Z"));

    let first = app.get("/start").await;
    let second = app.get("/check").with_cookies_from(&first).await;
    second.assert_status(202).assert_session_present(SESSION_KEY);
    let third = app.get("/check").with_cookies_from(&second).await;
    third.assert_ok().assert_session_missing(SESSION_KEY);
    assert_eq!(third.json(), json!(PERSONAL));
    app.get("/check").with_cookies_from(&third).await.assert_status(410);

    let sent = http.sent();
    assert_eq!(sent.len(), 3);
    let details = format!("{START}/{CODE}/details");
    assert_eq!((sent[2].method(), sent[2].url()), (&Method::GET, details.as_str()));
    assert!(sent[2].has_header("authorization", BASIC));
}

#[laravel::test(app = create)]
async fn odd_details_do_not_spoil_the_rest(app: Application) {
    let iban = PERSONAL[1];

    for (answer, person) in [
        (
            json!({ "iban": iban, "Gender": "FEMALE" }),
            json!([null, iban, null, null, "FEMALE"]),
        ),
        (
            json!({ "iban": iban, "gender": "MALE", "Gender": "FEMALE" }),
            json!([null, iban, null, null, "MALE"]),
        ),
        (
            json!({ "name": "", "iban": iban, "dateOfBirth": 639000000, "phoneNumber": null, "gender": {}, "new": [] }),
            json!([null, iban, null, null, null]),
        ),
        (
            json!({ "iban": iban, "dateOfBirth": "someday" }),
            json!([null, iban, "someday", null, null]),
        ),
    ] {
        let _http = fib(500, answer);
        let response = app.get("/check").with_session(waiting(None)).await;

        response.assert_ok();
        assert_eq!(response.json(), person);
    }
}

#[laravel::test]
async fn a_login_that_is_not_confirmed_stays_in_the_session() {
    let app = create();
    app.scope(async || {
        for (name, answer) in [
            ("404", FakeHandler::from(404)),
            (
                "404 with errors",
                response().status(404).json(json!({ "errors": [] })).into(),
            ),
            ("202", 202.into()),
            ("202 with a body", response().status(202).json(details()).into()),
            ("204", 204.into()),
            ("empty", 200.into()),
            ("null", "null".into()),
            ("no fields", "{}".into()),
            ("null fields", json!({ "name": null, "iban": null }).into()),
        ] {
            let http = fib(500, answer);
            let response = app.get("/check").with_session(waiting(None)).await;

            assert_eq!(response.status(), 202, "{name}");
            response.assert_session_present(SESSION_KEY);
            http.assert_sent_count(1);
        }
    })
    .await;
}

#[laravel::test(app = create)]
async fn details_without_an_iban_or_that_cannot_be_read_are_an_error(app: Application) {
    for body in [
        "<html>Ahmed Hassan</html>",
        "[]",
        r#"{"name":"Ahmed Hassan""#,
        r#"{"name":"Ahmed Hassan"}"#,
        r#"{"name":"Ahmed Hassan","iban":""}"#,
        r#"{"name":"Ahmed Hassan","iban":7}"#,
        r#"{"name":"Ahmed Hassan","IBAN":"IQ23FIQB004073628710001"}"#,
    ] {
        let _http = fib(500, body);

        app.get("/check")
            .with_session(waiting(None))
            .await
            .assert_status(502)
            .assert_session_present(SESSION_KEY)
            .assert_error_where::<FibError>(|error| {
                matches!(error, FibError::InvalidAnswer { .. })
                    && !error.is_result_unknown()
                    && !format!("{error} {error:?}").contains("Ahmed")
            });
    }
}

#[laravel::test]
async fn a_login_expires_only_after_fib_was_asked() {
    let app = create();
    app.scope(async || {
        for (name, now, answer, status) in [
            ("just before", "2026-12-23T12:14:59Z", FakeHandler::from(404), 202),
            ("at the end", "2026-12-23T12:15:00Z", 404.into(), 410),
            ("confirmed late", "2026-12-23T12:15:01Z", details().into(), 200),
        ] {
            let http = fib(500, answer);
            app.travel_to(time(now));
            let response = app
                .get("/check")
                .with_session(waiting(Some("2026-12-23T12:15:00Z")))
                .await;

            assert_eq!(response.status(), status, "{name}");
            if status == 202 {
                response.assert_session_present(SESSION_KEY);
            } else {
                response.assert_session_missing(SESSION_KEY);
            }
            http.assert_sent_count(1);
        }
    })
    .await;
}

#[laravel::test(app = create)]
async fn the_code_never_comes_from_the_browser(app: Application) {
    let http = fib(started(), details());

    for path in [
        "/check".to_owned(),
        format!("/check?code={CODE}"),
        format!("/check?fib_login={CODE}&fib_login.code={CODE}&fib_login[code]={CODE}"),
    ] {
        app.get(path).cookie(SESSION_KEY, CODE).await.assert_status(410);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn a_code_that_is_not_an_id_never_leaves_the_application(app: Application) {
    let http = fib(started(), details());

    for login in [json!({ "code": "../x", "valid_until": null }), json!({}), json!(CODE)] {
        app.get("/check")
            .with_session(json!({ SESSION_KEY: login }))
            .await
            .assert_status(410);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn the_first_login_names_its_own_missing_variables() {
    for (id, secret, missing) in [
        ("", "", "FIB_SSO_CLIENT_ID and FIB_SSO_CLIENT_SECRET"),
        ("sso-shop", "", "FIB_SSO_CLIENT_SECRET"),
        ("", SSO_SECRET, "FIB_SSO_CLIENT_ID"),
    ] {
        // The payment credentials must not stand in for the login's...
        let app = without_credentials()
            .with_envs([
                ("FIB_CLIENT_ID", "shop"),
                ("FIB_CLIENT_SECRET", "s3cret-value"),
                ("FIB_SSO_CLIENT_ID", id),
                ("FIB_SSO_CLIENT_SECRET", secret),
            ])
            .create();
        app.scope(async || {
            let http = fib(started(), details());

            for path in ["/start", "/check"] {
                app.get(path)
                    .with_session(waiting(None))
                    .await
                    .assert_status(500)
                    .assert_error_where::<FibError>(|error| error.to_string() == format!("set {missing} to call FIB"));
            }
            http.assert_nothing_sent();
        })
        .await;
    }
}
