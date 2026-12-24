//! Creating, checking, canceling and refunding payments, as an application does it.

use laravel::container::Inject;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::http::client::{self, FakeHandler, HttpFake, Request, response};
use laravel::testing::prelude::*;
use laravel::time::{ExactDuration, Timestamp, ToSpan};
use laravel_fib::{
    CreatedPayment, DecliningReason, Fib, FibError, FibServiceProvider, NewPayment, Payment, PaymentCategory,
    PaymentStatus,
};
use serde_json::Value;

const PAYMENTS: &str = "https://fib-stage.fib.iq/protected/v1/payments";
const ID: &str = "4d6f7625-60f7-48e3-82e3-b4592a4eb993";
const NAME: &str = "Ahmed Hassan";
const IBAN: &str = "IQ23FIQB004073628710001";

async fn pay(fib: Inject<Fib>) -> laravel::Result<String> {
    let payment = fib.create_payment(NewPayment::new(5000)).await?;

    Ok(format!("{} from {}", payment.id, laravel::url::to("/")))
}

async fn show(fib: Inject<Fib>) -> laravel::Result<Json<Payment>> {
    Ok(Json(fib.check_payment(ID).await?))
}

async fn cancel(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.cancel_payment(ID).await?;

    Ok("canceled")
}

async fn refund(fib: Inject<Fib>) -> laravel::Result<&'static str> {
    fib.refund_payment(ID).await?;

    Ok("refunded")
}

async fn pay_nothing(fib: Inject<Fib>) -> laravel::Result<String> {
    let payment = fib.create_payment(NewPayment::new(0)).await?;

    Ok(payment.id)
}

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_URL", "https://shop.example/"),
            ("FIB_CLIENT_ID", "shop"),
            ("FIB_CLIENT_SECRET", "s3cret-value"),
        ])
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/pay", pay);
                route.get("/show", show);
                route.get("/cancel", cancel);
                route.get("/refund", refund);
                route.get("/pay-nothing", pay_nothing);
            });
        })
}

fn create() -> Application {
    configure().create()
}

fn with_tunnel() -> Application {
    configure()
        .with_env("FIB_CALLBACK_URL", "https://tunnel.example/hook")
        .create()
}

fn with_other_path() -> Application {
    configure().with_env("FIB_CALLBACK_PATH", "/bank/fib").create()
}

/// A FIB that gives every payment call the same answer.
fn fib(answer: impl Into<FakeHandler>) -> HttpFake {
    client::fake()
        .prevent_stray_requests()
        .with(
            "/openid-connect/token",
            json!({ "access_token": "the-token", "expires_in": 60 }),
        )
        .with("/protected/v1/payments*", answer)
}

fn created() -> Value {
    json!({ "paymentId": ID })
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

fn time(text: &str) -> Option<Timestamp> {
    Some(text.parse().expect("the time should be valid"))
}

async fn create_with(app: &Application, payment: NewPayment) -> Result<CreatedPayment, FibError> {
    app.resolve::<Fib>().await.create_payment(payment).await
}

async fn check_with(app: &Application, answer: impl Into<FakeHandler>) -> Result<Payment, FibError> {
    let _http = fib(answer);

    app.resolve::<Fib>().await.check_payment(ID).await
}

/// What a create sends.
async fn sent_by(app: &Application, payment: NewPayment) -> Value {
    let http = fib(created());
    create_with(app, payment).await.expect("the create should work");

    only_call(&http).data()
}

#[laravel::test(app = create)]
async fn a_create_sends_exactly_the_fields_with_a_value(app: Application) {
    let http = fib(response().status(202).json(created()));
    create_with(&app, NewPayment::new(5000).description("").redirect_uri(""))
        .await
        .expect("the create should work");

    let call = only_call(&http);
    assert_eq!((call.method(), call.url()), (&Method::POST, PAYMENTS));
    assert_eq!(
        String::from_utf8_lossy(call.body()),
        r#"{"monetaryValue":{"amount":5000,"currency":"IQD"},"statusCallbackUrl":"https://shop.example/fib/callback"}"#
    );
    drop(http);

    let payment = NewPayment::new(i64::MAX)
        .description("Order #1042")
        .redirect_uri("https://shop.example/orders/1042")
        .expires_in(15.minutes())
        .refundable_for(7.days())
        .extra_data("order_id", "1042")
        .extra_data("branch", "Erbil")
        .category(PaymentCategory::Ecommerce);

    assert_eq!(
        sent_by(&app, payment).await,
        json!({
            "monetaryValue": { "amount": i64::MAX, "currency": "IQD" },
            "statusCallbackUrl": "https://shop.example/fib/callback",
            "description": "Order #1042",
            "redirectUri": "https://shop.example/orders/1042",
            "expiresIn": "PT15M",
            "refundableFor": "PT168H",
            "extraData": [{ "key": "order_id", "value": "1042" }, { "key": "branch", "value": "Erbil" }],
            "category": "ECOMMERCE",
        })
    );
}

#[laravel::test(app = create)]
async fn durations_are_sent_as_iso_8601(app: Application) {
    for (seconds, written) in [(1, "PT1S"), (90, "PT1M30S"), (3601, "PT1H1S"), (48 * 3600, "PT48H")] {
        let payment = NewPayment::new(1)
            .expires_in(seconds.seconds())
            .refundable_for(seconds.seconds());
        let sent = sent_by(&app, payment).await;

        assert_eq!(
            (&sent["expiresIn"], &sent["refundableFor"]),
            (&json!(written), &json!(written))
        );
    }
}

#[laravel::test(app = create)]
async fn a_create_returns_what_the_customer_needs(app: Application) {
    let _http = fib(response().status(202).json(json!({
        "paymentId": ID,
        "readableCode": "S3LE-NZ2S-ZNGF",
        "qrCode": "data:image/png;base64,AAAA",
        "validUntil": "2026-12-23T12:15:00.000Z",
        "personalAppLink": "https://personal.example",
        "businessAppLink": "https://business.example",
        "corporateAppLink": "https://corporate.example",
        "somethingNew": true,
    })));

    let payment = create_with(&app, NewPayment::new(5000))
        .await
        .expect("the create should work");

    assert_eq!(payment.id, ID);
    assert_eq!(payment.readable_code.as_deref(), Some("S3LE-NZ2S-ZNGF"));
    assert_eq!(payment.qr_code.as_deref(), Some("data:image/png;base64,AAAA"));
    assert_eq!(payment.personal_app_link.as_deref(), Some("https://personal.example"));
    assert_eq!(payment.business_app_link.as_deref(), Some("https://business.example"));
    assert_eq!(payment.corporate_app_link.as_deref(), Some("https://corporate.example"));
    assert_eq!(payment.valid_until, time("2026-12-23T12:15:00Z"));
}

#[laravel::test(app = create)]
async fn a_created_payment_without_a_usable_id_has_an_unknown_result(app: Application) {
    for body in [
        "",
        "<html>secret-body</html>",
        "{}",
        "[]",
        r#"{"paymentId":7}"#,
        r#"{"paymentId":"../secret-body"}"#,
    ] {
        let http = fib(body);
        let error = create_with(&app, NewPayment::new(5000))
            .await
            .expect_err("the create should fail");

        assert!(matches!(error, FibError::InvalidAnswer { .. }) && error.is_result_unknown());
        assert!(!format!("{error} {error:?}").contains("secret-body"));
        only_call(&http);
    }
}

#[laravel::test(app = create)]
async fn an_invalid_payment_never_leaves_the_application(app: Application) {
    let http = fib(created());

    for (payment, name) in [
        (NewPayment::new(0), "amount"),
        (NewPayment::new(-1), "amount"),
        (NewPayment::new(1).description("ڕ".repeat(51)), "description"),
        (NewPayment::new(1).expires_in(0.seconds()), "expires_in duration"),
        (NewPayment::new(1).expires_in(-(1.minute())), "expires_in duration"),
        (
            NewPayment::new(1).refundable_for(1500.milliseconds()),
            "refundable_for duration",
        ),
    ] {
        let error = create_with(&app, payment).await.expect_err("the create should fail");

        assert!(!error.is_result_unknown());
        assert!(matches!(error, FibError::InvalidInput { field, .. } if field == name));
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn fifty_kurdish_characters_are_accepted(app: Application) {
    let description = "ڕێگە ".repeat(10);
    let sent = sent_by(&app, NewPayment::new(1).description(&description)).await;

    assert_eq!(sent["description"], description);
}

#[laravel::test(app = create)]
async fn the_callback_address_ignores_the_visitors_host(app: Application) {
    let http = fib(created());

    app.get("https://evil.example/api/pay")
        .await
        .assert_ok()
        .assert_see("from https://evil.example");

    assert_eq!(
        only_call(&http).data()["statusCallbackUrl"],
        "https://shop.example/fib/callback"
    );
}

#[laravel::test(app = with_tunnel)]
async fn the_callback_address_can_be_a_tunnel(app: Application) {
    let sent = sent_by(&app, NewPayment::new(1)).await;

    assert_eq!(sent["statusCallbackUrl"], "https://tunnel.example/hook");
}

#[laravel::test(app = with_other_path)]
async fn the_callback_path_can_be_changed(app: Application) {
    let sent = sent_by(&app, NewPayment::new(1)).await;

    assert_eq!(sent["statusCallbackUrl"], "https://shop.example/bank/fib");
}

#[laravel::test(app = create)]
async fn a_check_reads_an_unpaid_and_a_declined_payment(app: Application) {
    let http = fib(json!({
        "status": "UNPAID",
        "amount": { "amount": 5000, "currency": "IQD" },
        "paidAt": null,
        "declinedAt": null,
        "decliningReason": null,
        "paidBy": null,
        "validUntil": "2026-12-23T12:15:00Z",
    }));
    let payment = app
        .resolve::<Fib>()
        .await
        .check_payment(ID)
        .await
        .expect("the check should work");

    assert_eq!((payment.id.as_str(), payment.amount), (ID, 5000));
    assert_eq!(payment.status, PaymentStatus::Unpaid);
    assert_eq!(payment.valid_until, time("2026-12-23T12:15:00Z"));
    assert!(payment.paid_at.is_none() && payment.declined_at.is_none());
    assert!(payment.declining_reason.is_none() && payment.paid_by.is_none());
    let call = only_call(&http);
    assert_eq!(call.method(), Method::GET);
    assert_eq!(call.url(), format!("{PAYMENTS}/{ID}/status"));
    drop(http);

    let declined = json!({
        "status": "DECLINED",
        "amount": { "amount": 5000, "currency": "IQD" },
        "declinedAt": "2026-12-23T12:15:00Z",
        "decliningReason": "PAYMENT_EXPIRATION",
    });
    let payment = check_with(&app, declined).await.expect("the check should work");

    assert_eq!(payment.status, PaymentStatus::Declined);
    assert_eq!(payment.declined_at, time("2026-12-23T12:15:00Z"));
    assert_eq!(payment.declining_reason, Some(DecliningReason::Expiration));
}

#[laravel::test(app = create)]
async fn a_check_reads_who_paid_and_an_amount_in_text(app: Application) {
    for (amount, iban) in [
        (json!(5000), "iban"),
        (json!("5000.00"), "IBAN"),
        (json!(5000.0), "iban"),
    ] {
        let paid = json!({
            "status": "PAID",
            "amount": { "amount": amount, "currency": "IQD" },
            "paidAt": "2026-12-23T12:05:00.000Z",
            "paidBy": { "name": NAME, iban: IBAN },
        });
        let payment = check_with(&app, paid).await.expect("the check should work");
        let payer = payment.paid_by.expect("somebody paid");

        assert_eq!((payment.status, payment.amount), (PaymentStatus::Paid, 5000));
        assert_eq!(payment.paid_at, time("2026-12-23T12:05:00Z"));
        assert_eq!((payer.name.as_deref(), payer.iban.as_deref()), (Some(NAME), Some(IBAN)));
    }
}

#[laravel::test(app = create)]
async fn every_known_status_is_read(app: Application) {
    for (text, status) in [
        ("UNPAID", PaymentStatus::Unpaid),
        ("PAID", PaymentStatus::Paid),
        ("DECLINED", PaymentStatus::Declined),
        ("REFUND_REQUESTED", PaymentStatus::RefundRequested),
        ("REFUNDED", PaymentStatus::Refunded),
    ] {
        let answer = json!({ "status": text, "amount": { "amount": 1, "currency": "IQD" } });
        let payment = check_with(&app, answer).await.expect("the check should work");

        assert_eq!(payment.status, status);
        assert_eq!(json!(payment.status), text);
        assert_eq!(payment.status.to_string(), text);
    }
}

#[laravel::test(app = create)]
async fn odd_fields_do_not_spoil_an_answer_or_count_as_paid(app: Application) {
    let odd = json!({
        "status": "paid?",
        "amount": { "amount": 5000, "currency": "IQD" },
        "paidAt": "yesterday",
        "declinedAt": 1766491500,
        "decliningReason": {},
        "validUntil": [],
        "paidBy": "someone",
    });
    let payment = check_with(&app, odd).await.expect("the check should work");

    assert_eq!(payment.status, PaymentStatus::Other("paid?".into()));
    assert_ne!(payment.status, PaymentStatus::Paid);
    assert_eq!(json!(payment.status), "paid?");
    assert!(payment.paid_at.is_none() && payment.declined_at.is_none() && payment.valid_until.is_none());
    assert!(payment.declining_reason.is_none() && payment.paid_by.is_none());
}

#[laravel::test(app = create)]
async fn an_answer_without_a_status_or_an_amount_in_dinars_is_an_error(app: Application) {
    for body in [
        "",
        "<html>",
        "{}",
        "null",
        r#"{"amount":{"amount":5000,"currency":"IQD"}}"#,
        r#"{"status":7,"amount":{"amount":5000,"currency":"IQD"}}"#,
        r#"{"status":"","amount":{"amount":5000,"currency":"IQD"}}"#,
        r#"{"status":"PAID"}"#,
        r#"{"status":"PAID","amount":null}"#,
        r#"{"status":"PAID","amount":{"currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":5000}}"#,
        r#"{"status":"PAID","amount":{"amount":5000,"currency":"USD"}}"#,
        r#"{"status":"PAID","amount":{"amount":5000.5,"currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":-5000,"currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":"+5000","currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":"5000.","currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":"many","currency":"IQD"}}"#,
        r#"{"status":"PAID","amount":{"amount":99999999999999999999,"currency":"IQD"}}"#,
    ] {
        let error = check_with(&app, body).await.expect_err("the check should fail");

        assert!(matches!(error, FibError::InvalidAnswer { .. }), "{body}: {error}");
        assert!(!error.is_result_unknown());
    }
}

#[laravel::test(app = create)]
async fn a_cancel_and_a_refund_send_no_body(app: Application) {
    for (name, status) in [("cancel", 204), ("refund", 202)] {
        let http = fib(status);

        app.get(format!("/api/{name}")).await.assert_ok();

        let call = only_call(&http);
        assert_eq!(call.method(), Method::POST);
        assert_eq!(call.url(), format!("{PAYMENTS}/{ID}/{name}"));
        assert!(call.body().is_empty());
    }
}

#[laravel::test(app = create)]
async fn an_invalid_id_never_leaves_the_application(app: Application) {
    let http = fib(200);
    let fib = app.resolve::<Fib>().await;
    let too_long = "a".repeat(129);

    for id in ["", "../x", "a/b", "a b", "a\n", "a?b", "%2e%2e", "ڕ", &too_long] {
        for result in [
            fib.check_payment(id).await.map(drop),
            fib.cancel_payment(id).await,
            fib.refund_payment(id).await,
        ] {
            assert!(
                matches!(
                    result,
                    Err(FibError::InvalidInput {
                        field: "payment ID",
                        ..
                    })
                ),
                "{id}"
            );
        }
    }
    http.assert_nothing_sent();

    fib.cancel_payment(&"aZ_-".repeat(32))
        .await
        .expect("an ID of 128 characters should be accepted");
}

#[laravel::test(app = create)]
async fn the_payer_is_never_printed_or_sent_to_a_browser(app: Application) {
    let paid = json!({
        "status": "PAID",
        "amount": { "amount": 5000, "currency": "IQD" },
        "paidBy": { "name": NAME, "iban": IBAN },
    });
    let payment = check_with(&app, paid.clone()).await.expect("the check should work");
    let shown = format!("{payment:?} {payment:#?} {:?} {}", payment.paid_by, json!(payment));

    assert!(shown.contains("[hidden]"));
    assert!(!shown.contains("Ahmed") && !shown.contains("IQ23"), "{shown}");

    let _http = fib(paid);
    app.get("/api/show")
        .await
        .assert_ok()
        .assert_see(r#""status":"PAID""#)
        .assert_dont_see("Ahmed")
        .assert_dont_see("IQ23");
}

#[laravel::test(app = create)]
async fn a_refused_value_answers_a_handler_with_422(app: Application) {
    app.get("/api/pay-nothing").await.assert_status(422);
}

#[test]
fn a_duration_can_come_from_the_standard_library() {
    let _ = NewPayment::new(1).expires_in(ExactDuration::from(std::time::Duration::from_secs(60)));
}
