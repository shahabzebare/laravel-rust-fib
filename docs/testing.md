# Testing

## Test your application

Fake FIB with Laravel's own HTTP fake, so your tests never contact FIB. Set the `FIB_` variables for the test too, because an application reads your real `.env` in its tests:

```rust
use laravel::http::client;
use laravel::testing::prelude::*;

fn with_fib() -> Application {
    app::testing::configure()
        .with_envs([
            ("FIB_CLIENT_ID", "test"),
            ("FIB_CLIENT_SECRET", "test"),
            ("FIB_ENVIRONMENT", "stage"),
            ("FIB_BASE_URL", ""),
        ])
        .create()
}

#[laravel::test(app = with_fib)]
async fn a_customer_can_pay(app: Application) {
    let http = client::fake()
        .prevent_stray_requests()
        .with(
            "/openid-connect/token",
            json!({ "access_token": "test", "expires_in": 60 }),
        )
        .with(
            "/protected/v1/payments",
            json!({ "paymentId": "payment-1", "readableCode": "S3LE-NZ2S-ZNGF" }),
        )
        .with(
            "/protected/v1/payments/payment-1/status",
            json!({ "status": "PAID", "amount": { "amount": 5000, "currency": "IQD" } }),
        );

    // ...
}
```

`prevent_stray_requests` fails a request that no fake answers, so a test can't reach FIB by accident. Keep `http` until the test ends, because dropping it ends the fake.

With that fake in place, send your application a callback as FIB would, and check what your listener did:

```rust
app.post("/fib/callback")
    .json(json!({ "id": "payment-1", "status": "PAID" }))
    .await
    .assert_status(202);
app.assert_database_has("orders", json!({ "payment_id": "payment-1", "status": "paid" }))
    .await;
```

To check only that the event was sent, call `let events = laravel::event::fake();` first, and `events.assert_dispatched::<PaymentUpdated>()` afterwards. Your listeners don't run while `events` exists.

To test a login, set `FIB_SSO_CLIENT_ID` and `FIB_SSO_CLIENT_SECRET` in the same way, and fake its two calls. `with_cookies_from` keeps the visitor's session from one request to the next:

```rust
let _http = client::fake()
    .prevent_stray_requests()
    .with(
        "/external/v1/sso",
        json!({ "ssoAuthorizationCode": "E123ABC123AB" }),
    )
    .with(
        "/external/v1/sso/*",
        client::sequence()
            .push(404)
            .push(json!({ "name": "Test Person", "iban": "IQ23FIQB004073628710001" })),
    );

let started = app.post("/login/fib").await;
started.assert_ok();
let waiting = app.get("/login/fib/check").with_cookies_from(&started).await;
waiting.assert_status(202);
app.get("/login/fib/check")
    .with_cookies_from(&waiting)
    .await
    .assert_status(204)
    .assert_authenticated();
app.assert_database_has("users", json!({ "iban": "IQ23FIQB004073628710001" }))
    .await;
```

To test a payout, fake its three calls:

```rust
let http = client::fake()
    .prevent_stray_requests()
    .with(
        "/openid-connect/token",
        json!({ "access_token": "test", "expires_in": 60 }),
    )
    .with("/protected/v1/payouts", json!({ "payoutId": "payout-1" }))
    .with("/protected/v1/payouts/payout-1/authorize", 200)
    .with(
        "/protected/v1/payouts/payout-1",
        json!({ "status": "AUTHORIZED", "amount": { "amount": 5000, "currency": "IQD" } }),
    );
```

Test an unknown result too: answer the authorize call with `503` instead of `200`, and check that your application doesn't send it again.

## Develop with a tunnel

FIB can't reach your own computer, so use a tunnel, such as ngrok or Cloudflare Tunnel, that gives it a public address. Put that address and the callback path in `.env`:

```ini
FIB_CALLBACK_URL=https://your-tunnel.example/fib/callback
```

FIB gets the address when you create a payment, so a payment from before the change keeps the old one. Keep `APP_ENV=local` while you use a tunnel: in any other environment, Laravel can refuse the tunnel's host with a `400`. Without a tunnel, use `sync_payment` to get the event.
