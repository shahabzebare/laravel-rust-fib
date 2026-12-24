//! Creating, authorizing and checking payouts, as an application does it.

use laravel::container::Inject;
use laravel::http::Method;
use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_fib::{CreatedPayout, Currency, Fib, FibError, FibServiceProvider, NewPayout, Payout, PayoutStatus};
use serde_json::Value;

const PAYOUTS: &str = "https://fib-stage.fib.iq/protected/v1/payouts";
const ID: &str = "7c0e8f1a-2f0b-4b43-9a55-0d6f3f1f9a11";
const IBAN: &str = "IQ23FIQB004073628710001";
const REASON: &str = "Ahmed Hassan closed the account";

async fn create_payout(fib: Inject<Fib>) -> laravel::Result<Json<CreatedPayout>> {
    Ok(Json(
        fib.create_payout(NewPayout::new(5000, Currency::Iqd, IBAN)).await?,
    ))
}

async fn authorize(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.authorize_payout(ID).await?;

    Ok("authorized")
}

async fn show(fib: Inject<Fib>) -> laravel::Result<Json<Payout>> {
    Ok(Json(fib.check_payout(ID).await?))
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("FIB_CLIENT_ID", "shop"), ("FIB_CLIENT_SECRET", "s3cret-value")])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/create", create_payout);
                route.get("/authorize", authorize);
                route.get("/show", show);
            });
        })
        .create()
}

/// A FIB that gives every payout call the same answer.
fn fib(answer: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .prevent_stray_requests()
        .with(
            "/openid-connect/token",
            json!({ "access_token": "the-token", "expires_in": 60 }),
        )
        .with("/protected/v1/payouts*", answer)
}

fn created() -> Value {
    json!({ "payoutId": ID })
}

/// The one request that wasn't for a token.
fn only_call(http: &HttpFake) -> Request {
    let mut calls: Vec<Request> = http
        .sent()
        .into_iter()
        .filter(|request| !request.url().ends_with("/token"))
        .collect();
    assert_eq!(calls.len(), 1);

    calls.remove(0)
}

fn decimal(text: &str) -> Decimal {
    text.parse().expect("the decimal should be valid")
}

async fn create_with(app: &Application, payout: NewPayout) -> Result<CreatedPayout, FibError> {
    app.resolve::<Fib>().await.create_payout(payout).await
}

async fn check_with(app: &Application, answer: impl Into<FakeHandler>) -> Result<Payout, FibError> {
    let _http = fib(answer);

    app.resolve::<Fib>().await.check_payout(ID).await
}

#[laravel::test(app = create)]
async fn a_create_sends_exactly_the_fields_with_a_value(app: Application) {
    for (payout, amount, description) in [
        (
            NewPayout::new(5000, Currency::Iqd, IBAN).description("Refund for order 1042"),
            r#"{"amount":5000,"currency":"IQD"}"#,
            r#","description":"Refund for order 1042""#,
        ),
        (
            NewPayout::new(decimal("12.50"), Currency::Usd, IBAN),
            r#"{"amount":12.5,"currency":"USD"}"#,
            "",
        ),
        // A database column adds zeros...
        (
            NewPayout::new(decimal("5000.00"), Currency::Iqd, IBAN).description(""),
            r#"{"amount":5000,"currency":"IQD"}"#,
            "",
        ),
        // A float would lose digits of this one...
        (
            NewPayout::new(decimal("90071992547409931.01"), Currency::Eur, IBAN),
            r#"{"amount":90071992547409931.01,"currency":"EUR"}"#,
            "",
        ),
        (
            NewPayout::new(decimal("1.5e3"), Currency::Iqd, IBAN),
            r#"{"amount":1500,"currency":"IQD"}"#,
            "",
        ),
        (
            NewPayout::new(decimal("0.0000001"), Currency::Other("GBP".into()), IBAN),
            r#"{"amount":0.0000001,"currency":"GBP"}"#,
            "",
        ),
        (
            NewPayout::new(1, Currency::Iqd, "IQ23 FIQB 0040 7362 8710 001"),
            r#"{"amount":1,"currency":"IQD"}"#,
            "",
        ),
    ] {
        let http = fib(created());
        let payout = create_with(&app, payout).await.expect("the create should work");

        assert_eq!(payout.id, ID);
        let call = only_call(&http);
        assert_eq!((call.method(), call.url()), (&Method::POST, PAYOUTS));
        assert_eq!(
            String::from_utf8_lossy(call.body()),
            format!(r#"{{"amount":{amount},"targetAccountIban":"{IBAN}"{description}}}"#)
        );
    }
}

#[laravel::test(app = create)]
async fn an_invalid_payout_never_leaves_the_application(app: Application) {
    let http = fib(created());
    let iban = |iban: &str| NewPayout::new(5000, Currency::Iqd, iban);

    for (payout, name) in [
        (NewPayout::new(0, Currency::Iqd, IBAN), "amount"),
        (NewPayout::new(decimal("0.00"), Currency::Iqd, IBAN), "amount"),
        (NewPayout::new(decimal("-0.01"), Currency::Iqd, IBAN), "amount"),
        (NewPayout::new(1, Currency::Other(String::new()), IBAN), "currency"),
        (iban(""), "IBAN"),
        (iban("IQ"), "IBAN"),
        // A wrong digit, two swapped digits and a missing one...
        (iban("IQ23FIQB004073628710002"), "IBAN"),
        (iban("IQ23FIQB004073628170001"), "IBAN"),
        (iban("IQ23FIQB00407362871000"), "IBAN"),
        (iban("iq23fiqb004073628710001"), "IBAN"),
        (iban("IQ23FIQB00407362871000१"), "IBAN"),
        (iban("ڕێگە ڕێگە ڕێگە"), "IBAN"),
        (iban("IQ23FIQB004073628710001\n"), "IBAN"),
        // The check digits are right, but it's too long for Iraq...
        (iban("IQ96FIQB0040736287100012"), "IBAN"),
    ] {
        let error = create_with(&app, payout).await.expect_err("the create should fail");

        assert!(!error.is_result_unknown());
        assert!(!format!("{error} {error:?}").contains("FIQB"));
        assert!(
            matches!(error, FibError::InvalidInput { field, .. } if field == name),
            "{name}: {error}"
        );
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn ibans_from_other_countries_are_accepted(app: Application) {
    // These are the examples of the IBAN registry...
    for iban in [
        "GB29NWBK60161331926819",
        "DE89370400440532013000",
        "NO9386011117947",
        "MT84MALT011000012345MTLCAST001S",
    ] {
        let _http = fib(created());

        create_with(&app, NewPayout::new(1, Currency::Eur, iban))
            .await
            .expect("the IBAN should be accepted");
    }
}

#[laravel::test(app = create)]
async fn a_created_payout_without_a_usable_id_has_an_unknown_result(app: Application) {
    for body in [
        "",
        "<html>secret-body</html>",
        "{}",
        "[]",
        r#"{"payoutId":7}"#,
        r#"{"payoutId":"../secret-body"}"#,
    ] {
        let http = fib(body);
        let error = create_with(&app, NewPayout::new(5000, Currency::Iqd, IBAN))
            .await
            .expect_err("the create should fail");

        assert!(matches!(error, FibError::InvalidAnswer { .. }) && error.is_result_unknown());
        assert!(!format!("{error} {error:?}").contains("secret-body"));
        only_call(&http);
    }
}

#[laravel::test(app = create)]
async fn a_handler_creates_and_authorizes_a_payout(app: Application) {
    let http = fib(created());
    app.get("/api/create").await.assert_ok().assert_see(ID);
    drop(http);

    let http = fib(200);
    app.get("/api/authorize").await.assert_ok();

    let call = only_call(&http);
    assert_eq!(call.method(), Method::POST);
    assert_eq!(call.url(), format!("{PAYOUTS}/{ID}/authorize"));
    assert!(call.body().is_empty());
}

#[laravel::test(app = create)]
async fn a_check_reads_fibs_answer(app: Application) {
    let http = fib(json!({
        "payoutId": ID,
        "status": "CREATED",
        "amount": { "amount": 5000, "currency": "IQD" },
        "targetAccountIban": IBAN,
        "description": "Refund for order 1042",
        "authorizedAt": null,
        "failedAt": null,
    }));
    let payout = app
        .resolve::<Fib>()
        .await
        .check_payout(ID)
        .await
        .expect("the check should work");

    assert_eq!((payout.id.as_str(), payout.status), (ID, PayoutStatus::Created));
    assert_eq!(
        (payout.amount, payout.currency),
        (Some(decimal("5000")), Some(Currency::Iqd))
    );
    assert_eq!(payout.iban.as_deref(), Some(IBAN));
    assert_eq!(payout.description.as_deref(), Some("Refund for order 1042"));
    assert!(payout.authorized_at.is_none() && payout.failed_at.is_none() && payout.failure_reason.is_none());
    let call = only_call(&http);
    assert_eq!(call.method(), Method::GET);
    assert_eq!(call.url(), format!("{PAYOUTS}/{ID}"));
    drop(http);

    let failed = json!({ "status": "FAILED", "failedAt": "2026-12-23T12:05:00.000Z", "failureReason": REASON });
    let payout = check_with(&app, failed).await.expect("the check should work");

    assert_eq!(payout.status, PayoutStatus::Failed);
    assert_eq!(payout.failed_at, Timestamp::from_second(1_798_027_500).ok());
    assert_eq!(payout.failure_reason.as_deref(), Some(REASON));
}

#[laravel::test(app = create)]
async fn amounts_are_read_as_numbers_and_as_text_without_losing_digits(app: Application) {
    for (json, amount, currency) in [
        (
            r#"{"amount":"12.50","currency":"USD"}"#,
            Some("12.5"),
            Some(Currency::Usd),
        ),
        (
            r#"{"amount":90071992547409931.01,"currency":"EUR"}"#,
            Some("90071992547409931.01"),
            Some(Currency::Eur),
        ),
        (r#"{"amount":"many","currency":7}"#, None, None),
        (r#"{"amount":{},"currency":""}"#, None, None),
        (r#"{"currency":"GBP"}"#, None, Some(Currency::Other("GBP".into()))),
        ("5000", None, None),
        ("null", None, None),
    ] {
        let payout = check_with(&app, format!(r#"{{"status":"AUTHORIZED","amount":{json}}}"#))
            .await
            .expect("the check should work");

        assert_eq!(payout.status, PayoutStatus::Authorized);
        assert_eq!(
            (payout.amount, payout.currency),
            (amount.map(decimal), currency),
            "{json}"
        );
    }
}

#[laravel::test(app = create)]
async fn dates_are_read_as_text_and_as_unix_seconds(app: Application) {
    let date = Timestamp::from_second(1_798_027_500).ok();

    for (json, expected) in [
        (r#""2026-12-23T12:05:00Z""#, date),
        ("1798027500", date),
        ("1798027500.123456789", date),
        // Milliseconds, and values that are no date...
        ("1798027500000", None),
        ("0", None),
        ("-5", None),
        ("1.7e9", None),
        (r#""yesterday""#, None),
        ("{}", None),
        ("null", None),
    ] {
        let payout = check_with(&app, format!(r#"{{"status":"AUTHORIZED","authorizedAt":{json}}}"#))
            .await
            .expect("the check should work");

        assert_eq!(payout.authorized_at, expected, "{json}");
    }
}

#[laravel::test(app = create)]
async fn every_known_status_is_read_and_an_unknown_one_is_not_authorized(app: Application) {
    for (text, status) in [
        ("CREATED", PayoutStatus::Created),
        ("AUTHORIZED", PayoutStatus::Authorized),
        ("FAILED", PayoutStatus::Failed),
        ("authorized?", PayoutStatus::Other("authorized?".into())),
    ] {
        let odd = json!({ "status": text, "targetAccountIban": {}, "description": [], "failureReason": 4 });
        let payout = check_with(&app, odd).await.expect("the check should work");

        assert_eq!(payout.status, status);
        assert_eq!(payout.status == PayoutStatus::Authorized, text == "AUTHORIZED");
        assert_eq!(
            (json!(payout.status), payout.status.to_string()),
            (json!(text), text.into())
        );
        assert!(payout.iban.is_none() && payout.description.is_none() && payout.failure_reason.is_none());
    }
}

#[laravel::test(app = create)]
async fn an_answer_without_a_status_is_an_error(app: Application) {
    for body in [
        "",
        "<html>",
        "{}",
        "null",
        r#"{"status":7}"#,
        r#"{"status":""}"#,
        r#"{"amount":{"amount":5000,"currency":"IQD"}}"#,
    ] {
        let error = check_with(&app, body).await.expect_err("the check should fail");

        assert!(matches!(error, FibError::InvalidAnswer { .. }), "{body}: {error}");
        assert!(!error.is_result_unknown());
    }
}

#[laravel::test(app = create)]
async fn an_invalid_id_never_leaves_the_application(app: Application) {
    let http = fib(200);
    let fib = app.resolve::<Fib>().await;
    let too_long = "a".repeat(129);

    for id in ["", "../x", "a/b", "a\n", "%2e%2e", "ڕ", &too_long] {
        for result in [fib.check_payout(id).await.map(drop), fib.authorize_payout(id).await] {
            assert!(
                matches!(result, Err(FibError::InvalidInput { field: "payout ID", .. })),
                "{id}"
            );
        }
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn the_receiver_is_never_printed_or_sent_to_a_browser(app: Application) {
    let failed = json!({
        "status": "FAILED",
        "amount": { "amount": 5000, "currency": "IQD" },
        "targetAccountIban": IBAN,
        "failureReason": REASON,
    });
    let payout = check_with(&app, failed.clone()).await.expect("the check should work");
    let new = NewPayout::new(5000, Currency::Iqd, IBAN).description(REASON);
    let shown = format!("{payout:?} {payout:#?} {} {new:?} {new:#?}", json!(payout));

    assert!(shown.contains("5000"));
    assert!(!shown.contains("Ahmed") && !shown.contains("IQ23"), "{shown}");

    let _http = fib(failed);
    app.get("/api/show")
        .await
        .assert_ok()
        .assert_see(r#""status":"FAILED""#)
        .assert_see(r#""amount":"5000""#)
        .assert_dont_see("Ahmed")
        .assert_dont_see("IQ23");
}
