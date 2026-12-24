# FIB for Laravel Rust

A package that connects [Laravel Rust](https://laravel.com/rust/docs) applications to the First Iraqi Bank (FIB) API. It's unofficial: FIB didn't make it and doesn't endorse it.

> [!WARNING]
> This package has no release yet, and it hasn't been tried with a real payment, login or payout on FIB's stage server.

## Install

You need Rust 1.99 or newer and a Laravel Rust application. The package isn't on crates.io yet, so add it from GitHub:

```shell
cargo add laravel-fib --git https://github.com/shahabzebare/laravel-rust-fib
```

Then add its service provider to the `Application::configure()` chain in `src/app.rs`:

```rust
.with_providers(|providers| {
    providers.add(laravel_fib::FibServiceProvider);
})
```

If your application already calls `with_providers`, add only the middle line to it.

### With a coding agent

The package comes with an [Agent Skill](https://agentskills.io) that installs it, adds the settings and checks the result. Paste this prompt into your coding agent, in your application's directory:

```text
Download https://raw.githubusercontent.com/shahabzebare/laravel-rust-fib/main/.agents/skills/installing-laravel-rust-fib/SKILL.md into .agents/skills/installing-laravel-rust-fib/SKILL.md, list `installing-laravel-rust-fib` under the Skills section of AGENTS.md if it isn't already there, and then follow that skill to install laravel-rust-fib in this application.
```

The agent leaves the credentials empty. Fill them in yourself in `.env`, and never paste them into a chat.

### Update

`Cargo.lock` keeps the commit you installed. To move to the newest one:

```shell
cargo update -p laravel-fib
```

## Settings

Put the credentials you got from FIB in `.env`:

```ini
FIB_CLIENT_ID=your-client-id
FIB_CLIENT_SECRET=your-client-secret
```

These are all the settings:

| Variable | Default | Meaning |
| --- | --- | --- |
| `FIB_CLIENT_ID`, `FIB_CLIENT_SECRET` | none | Your payment credentials from FIB |
| `FIB_SSO_CLIENT_ID`, `FIB_SSO_CLIENT_SECRET` | none | Your separate credentials for [Log in with FIB](#log-in-with-fib), if you use it |
| `FIB_ENVIRONMENT` | `stage` | `dev`, `stage` or `production` |
| `FIB_BASE_URL` | none | Replaces the server address. It must use https, except on localhost |
| `FIB_CALLBACK_PATH` | `/fib/callback` | Where your application receives FIB's callbacks |
| `FIB_CALLBACK_URL` | `APP_URL` and the path | The full public address of that path, such as a tunnel's while you develop |

The package sends the callback address to FIB with each payment. It comes from your settings and never from a request, so a visitor can't redirect FIB's callbacks.

Your application starts without credentials, and the first call to FIB then returns an error that names the missing variable. A wrong value, such as an unknown environment, stops the application at startup.

FIB gives two addresses for its stage server. The package uses the one in FIB's own SDK, `https://fib-stage.fib.iq`. If it doesn't work for you, try the one in FIB's docs:

```ini
FIB_BASE_URL=https://fib.stage.fib.iq
```

To change a setting in code, use `with_config` in `src/app.rs`. It runs after the package has read the environment:

```rust
use laravel_fib::{FibConfig, FibEnvironment};

.with_config(|config, _| {
    config.section_mut::<FibConfig>().environment = FibEnvironment::Production;
})
```

## Check your credentials

```shell
laravel fib:check
```

The command shows which FIB server your application uses, and asks FIB for a token to find out if the credentials work. It never shows the credentials. When the check fails, it says why and exits with status 1.

## Take a payment

Create the payment, save its ID with the order, and show the customer how to pay:

```rust
use laravel::prelude::*;
use laravel::time::ToSpan;
use laravel::view::View;
use laravel_fib::{Fib, NewPayment};

pub async fn store(fib: Inject<Fib>) -> laravel::Result<View> {
    let payment = fib
        .create_payment(
            NewPayment::new(5000)
                .description("Order #1042")
                .expires_in(15.minutes()),
        )
        .await?;

    // Save `payment.id` with the order here.

    Ok(view("pay", data! { payment }))
}
```

```html
<!-- resources/views/pay.html -->

<img src="{{ payment.qr_code }}" alt="Scan this code with the FIB app">
<p>Or type this code into the FIB app: {{ payment.readable_code }}</p>
<a href="{{ payment.personal_app_link }}">Open the FIB app</a>
```

`qr_code` is an image as a data URL. `business_app_link` and `corporate_app_link` open FIB's other two apps, and `valid_until` is when the payment expires. Everything except `id` is an `Option`, because FIB could leave it out.

`NewPayment::new` takes the amount in whole Iraqi dinars, as an integer. The rest is optional:

| Method | Meaning |
| --- | --- |
| `description` | What the customer sees in the FIB app, up to 50 characters. A longer text is an error |
| `redirect_uri` | Where the customer goes after paying |
| `expires_in` | How long the payment can be paid |
| `refundable_for` | How long the payment can be refunded |
| `extra_data` | Adds one of your own keys and values. Call it once for each |
| `category` | The kind of payment, such as `PaymentCategory::Ecommerce`. FIB doesn't document it |

FIB has limits of its own, such as for the shortest `expires_in`. The package doesn't guess them: FIB refuses the payment, and you get its answer as `FibError::Api`.

## Handle `PaymentUpdated`

FIB calls your application when a payment changes. The service provider adds the route for that, `POST /fib/callback`. FIB doesn't sign its callbacks, so anyone could send a fake one. That's why the package takes only the payment's ID from a callback, asks FIB for the status, and then sends the `PaymentUpdated` event with FIB's answer.

Listen for the event to mark the order as paid:

```rust
// src/listeners/mark_order_paid.rs
use laravel::event::{Event, listener};
use laravel::model::update;
use laravel_fib::{PaymentStatus, PaymentUpdated};

use crate::models::Order;

#[listener]
pub async fn mark_order_paid(event: Event<PaymentUpdated>) -> laravel::Result<()> {
    let payment = &event.payment;
    if payment.status != PaymentStatus::Paid {
        return Ok(());
    }

    let order = Order::query()
        .filter(Order::payment_id.eq(&payment.id))
        .first_or_fail()
        .await?;
    if payment.amount != order.total {
        return Err(laravel::Error::msg(format!(
            "order {} costs {} IQD, but its payment is for {} IQD",
            order.id, order.total, payment.amount
        )));
    }

    // Only one event can change the order from pending to paid.
    let pending = Order::query()
        .filter(Order::id.eq(order.id))
        .filter(Order::status.eq("pending"));
    let changed = update!(pending { status: "paid" }).await?;
    if changed == 0 {
        return Ok(());
    }

    // Send the receipt, prepare the delivery, and so on.

    Ok(())
}
```

Laravel finds the listener by itself, as long as `src/lib.rs` declares the `listeners` module and that declares this file. `laravel event:list` shows it.

> [!IMPORTANT]
> The event can come more than once for the same payment, also with the same status, and two can come at the same time. In your listener, find the order by the payment ID you saved, check the amount, and do nothing if the order already has that status. An older status can arrive after a newer one, so don't move a paid order back to pending when an event says `PaymentStatus::Unpaid`.

`event.payment` holds the same fields as the answer of `check_payment`, described in the next section.

The route answers FIB with one of these:

| Status | When |
| --- | --- |
| `202` | FIB confirmed the status, and every listener succeeded |
| `400` | The body isn't JSON or has no valid payment ID |
| `404` | FIB doesn't know the payment |
| `503` | The check with FIB failed in any other way, or the whole callback took more than 60 seconds |
| `500` | A listener returned an error, whatever status that error has |

FIB can send the callback again after any answer but `202`. Laravel reports the error behind a `503` or a `500`, so you find it in your log. Move slow work, such as sending an email, to a [queued listener](https://laravel.com/rust/docs/events#queued-listeners), so FIB gets its answer quickly. The queue doesn't store the payer's name and IBAN, so `paid_by` is always `None` there.

## Check a payment

```rust
use laravel_fib::PaymentStatus;

let payment = fib.check_payment(&order.payment_id).await?;

if payment.status == PaymentStatus::Paid && payment.amount == order.total {
    // Mark the order as paid.
}
```

| Status | Meaning |
| --- | --- |
| `Unpaid` | The customer hasn't paid yet |
| `Paid` | The customer paid |
| `Declined` | The payment failed, expired or was canceled. `declining_reason` says which |
| `RefundRequested` | FIB accepted a refund and is working on it |
| `Refunded` | The money went back |
| `Other` | A status that this package doesn't know. It holds FIB's text |

FIB could add a status, so mark an order as paid only for `PaymentStatus::Paid`. `as_str()` gives the status as FIB spells it.

`paid_by` holds the payer's name and IBAN once someone has paid. Because that's personal data, debug output hides them, and turning the payment into JSON or passing it to a view leaves them out. Read `name` and `iban` from `paid_by` when you need them.

## Cancel and refund

You can cancel a payment until someone pays it, and refund it afterwards:

```rust
fib.cancel_payment(&order.payment_id).await?;

fib.refund_payment(&order.payment_id).await?;
```

A refund always returns the full amount. Success means that FIB accepted the request, not that the money is back: the status becomes `RefundRequested` first, and `Refunded` later.

## When the result is unknown

The package sends each create, cancel, refund and authorize call only once, because sending one again could do it twice. If FIB doesn't answer, or fails while it works on the call, nobody knows if it went through. `is_result_unknown()` is then true:

```rust
if let Err(error) = fib.refund_payment(&order.payment_id).await {
    if error.is_result_unknown() {
        // Check the payment's status before you refund it again.
    }

    return Err(error.into());
}
```

After an unknown cancel or refund, check the status before you try again. After an unknown create, you can create a new payment, because the customer never saw the first one.

Take the most care with [payouts](#send-a-payout):

- **After an unknown authorize,** the money may be on its way. Ask `check_payout` for the status, and don't authorize again if it's `PayoutStatus::Authorized`. If it's still `PayoutStatus::Created`, FIB may not be done yet, so wait and check again before you decide.
- **After an unknown create,** FIB may hold a payout whose ID you never got. As far as known, it sends no money, because nobody authorizes it. You can create a new one, and authorize only the ID you saved.

## When a callback doesn't come

A callback can come late or never. `sync_payment` asks FIB for the status and sends the same `PaymentUpdated` event as a callback, so your listener does the rest:

```rust
let payment = fib.sync_payment(&order.payment_id).await?;
```

It returns the payment too, or the error of the check or of the listener that failed. Call it from the page where the customer waits, or from a [scheduled task](https://laravel.com/rust/docs/scheduling) that goes through the unpaid orders:

```rust
// src/console/mod.rs
use laravel::container::Inject;
use laravel::schedule::{self, Schedule};
use laravel_fib::Fib;

use crate::models::Order;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule
        .call(sync_pending_orders)
        .name("sync-pending-orders")
        .every_minute()
        .without_overlapping();
}

pub async fn sync_pending_orders(fib: Inject<Fib>) -> laravel::Result<()> {
    let orders = Order::query().filter(Order::status.eq("pending")).get().await?;
    for order in orders {
        if let Err(error) = fib.sync_payment(&order.payment_id).await {
            laravel::report(error);
        }
    }

    Ok(())
}
```

Stop asking once the payment is paid or declined. If you only want to know the status, without an event, use `check_payment`.

Inside a database transaction, Laravel runs the listeners after the commit. `sync_payment` then can't return a listener's error, so call it outside one.

## Log in with FIB

Your visitors can log in with their FIB app instead of a password. You show a QR code or a link, they confirm in the app, and you get their details from FIB.

FIB gives you separate credentials for this. Put them in `.env`:

```ini
FIB_SSO_CLIENT_ID=your-login-client-id
FIB_SSO_CLIENT_SECRET=your-login-client-secret
```

`start_login` starts a login and returns what to show. `check_login` returns the person who confirmed it:

```rust
// src/http/handlers/fib_login.rs
use laravel::auth::Auth;
use laravel::model::create;
use laravel::prelude::*;
use laravel::view::View;
use laravel_fib::{Fib, LoginCheck};

use crate::models::User;

pub async fn store(fib: Inject<Fib>, session: Session) -> laravel::Result<View> {
    let login = fib.start_login(&session).await?;

    Ok(view("fib-login", data! { login }))
}

pub async fn check(fib: Inject<Fib>, session: Session, auth: Auth<User>) -> laravel::Result<StatusCode> {
    let person = match fib.check_login(&session).await? {
        LoginCheck::Confirmed(person) => person,
        LoginCheck::NotConfirmed => return Ok(StatusCode::ACCEPTED),
        LoginCheck::NoLogin => return Ok(StatusCode::GONE),
    };

    let name = person.name.unwrap_or_default();
    let user = User::first_or_create(User::iban.eq(&person.iban), create!(User { name, .. })).await?;
    auth.login(&user).await?;

    Ok(StatusCode::NO_CONTENT)
}
```

```rust
// src/routes/web.rs
route.post("/login/fib", fib_login::store);
route.get("/login/fib/check", fib_login::check);
```

The page asks your application every few seconds if the visitor has confirmed:

```html
<!-- resources/views/fib-login.html -->

<img src="{{ login.qr_code }}" alt="Scan this code with the FIB app">
<a href="{{ login.personal_app_link }}">Open the FIB app</a>

<script>
async function check() {
    const status = await fetch('/login/fib/check').then((response) => response.status, () => 0)

    if (status === 204) {
        location = '/dashboard'
    } else if (status === 410) {
        location = '/login'
    } else {
        setTimeout(check, 3000)
    }
}

setTimeout(check, 3000)
</script>
```

| Answer of `check_login` | Meaning |
| --- | --- |
| `LoginCheck::Confirmed` | The person confirmed, and it holds their details. You get them once, and the login then leaves the session |
| `LoginCheck::NotConfirmed` | Not confirmed yet, so ask again in a few seconds |
| `LoginCheck::NoLogin` | Nothing to wait for: the visitor's session has no login, it already gave its details, or it expired. Start a new one |
| An error | The call failed, as described in [Errors](#errors) |

Whoever has a login's code can get the person's details from FIB. That's why the package keeps the code in the visitor's session, never returns it, and never reads it from a request. Both methods take the visitor's `Session`, which every route in `src/routes/web.rs` has. Choose a [session driver](https://laravel.com/rust/docs/session#configuration) that stores sessions on your server, such as `database`, and not `cookie`. A session holds one login at a time, so a new one replaces the one before it.

`Person` has the `name`, `iban`, `date_of_birth`, `phone_number` and `gender`. All of them are text, as FIB sent it, and all but the `iban` are an `Option`, because FIB could leave them out. FIB sends no ID for a customer, so the example finds the user by IBAN. Its `users` table needs an `iban` column with a unique index, and must allow a user without an email address or a password. Because all of this is personal data, debug output hides it, and a `Person` can't be turned into JSON.

The call that starts a login is sent only once. When `is_result_unknown()` is true for its error, starting a new one is safe. `fib:check` doesn't try these credentials, because the only way to do that is to start a real login.

> [!NOTE]
> This is the login in FIB's own Node SDK. FIB's website describes a different one, based on OpenID Connect, which this package doesn't support.

## Send a payout

> [!WARNING]
> Payouts are experimental. FIB has no public docs for them, and its own SDK doesn't have them. The calls come from unofficial packages and haven't been tried with FIB, so they can change or fail. Ask FIB if your business has access to payouts, and test them on the stage server before you send real money.

A payout sends money from your FIB account to an IBAN. It takes two steps: `create_payout` prepares it, and `authorize_payout` sends the money. They use the same credentials as payments. Save the payout's ID between the two:

```rust
// src/http/handlers/payouts.rs
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel_fib::{Currency, Fib, NewPayout};

use crate::models::Payout;

pub async fn store(fib: Inject<Fib>) -> laravel::Result<StatusCode> {
    let payout = fib
        .create_payout(
            NewPayout::new(5000, Currency::Iqd, "IQ23FIQB004073628710001")
                .description("Refund for order 1042"),
        )
        .await?;

    create!(Payout {
        payout_id: payout.id,
        status: "created",
    })
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

pub async fn authorize(fib: Inject<Fib>, Params(id): Params<String>) -> laravel::Result<StatusCode> {
    // Only one request can change the payout from created to authorizing.
    let created = Payout::query()
        .filter(Payout::payout_id.eq(&id))
        .filter(Payout::status.eq("created"));
    let changed = update!(created { status: "authorizing" }).await?;
    if changed == 0 {
        return Ok(StatusCode::CONFLICT);
    }

    fib.authorize_payout(&id).await?;

    Ok(StatusCode::NO_CONTENT)
}
```

Let only people you trust reach these routes, for example with [authorization](https://laravel.com/rust/docs/authorization).

> [!IMPORTANT]
> `authorize_payout` moves real money, and FIB has no known call to undo it. Nobody knows what FIB does with a second authorization of the same payout, so make sure that your application sends only one, as the example does.

`NewPayout::new` takes the three required values, and `description` is optional:

| Value | Meaning |
| --- | --- |
| The amount | An integer or a [`laravel::numeric::Decimal`](https://laravel.com/rust/docs/database#decimals) above zero. Parse a decimal from text, such as `"12.50".parse()?`. A float doesn't compile |
| The currency | `Currency::Iqd`, `Currency::Usd` or `Currency::Eur`. There's no default |
| The IBAN | The account that receives the money. The package checks its form and its check digits, so a typing mistake is an error before anything is sent. It can't know whose account it is |
| `description` | What the payout is for |

### Check a payout

FIB isn't known to send callbacks for payouts, so ask for the status:

```rust
use laravel_fib::PayoutStatus;

let payout = fib.check_payout(&id).await?;

if payout.status == PayoutStatus::Authorized {
    // FIB accepted the authorization.
}
```

| Status | Meaning |
| --- | --- |
| `Created` | Nobody has authorized the payout, or FIB hasn't handled the authorization yet |
| `Authorized` | The payout is authorized. `authorized_at` says when |
| `Failed` | The payout failed. `failed_at` says when, and `failure_reason` can say why |
| `Other` | A status that this package doesn't know. It holds FIB's text |

Never take an `Other` for a payout that succeeded.

Everything except `id` and `status` is an `Option`, and is `None` when FIB's answer has no value that can be read. Turning a payout into JSON or passing it to a view leaves out the `iban` and the `failure_reason`, because they can hold personal data. Debug output hides those two and the `description`.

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

## Go live

1. Get production credentials from FIB. The ones for the stage server are separate.
2. On your server, set `FIB_CLIENT_ID` and `FIB_CLIENT_SECRET` to them, `FIB_SSO_CLIENT_ID` and `FIB_SSO_CLIENT_SECRET` to the ones for the login if you use it, and `FIB_ENVIRONMENT` to `production`. Remove `FIB_BASE_URL` and `FIB_CALLBACK_URL` if you set them while developing, because they replace the production addresses too.
3. Set `APP_URL` to your application's public https address. The address for FIB's callbacks starts with it. In production, Laravel answers `400` to a request for any other host, except a subdomain of this one. If `FIB_CALLBACK_URL` has another host, [trust that host](https://laravel.com/rust/docs/middleware#trusting-hosts) too.
4. If you send payouts, ask FIB if your production credentials allow them.
5. Run `fib:check` on the server. It should show `Environment: production` and `Server: https://fib.prod.fib.iq`.

## How calls to FIB work

- **Token.** The package gets FIB's token when it needs one, keeps it in memory, and replaces it 10 seconds before it ends. If FIB refuses a token, the package gets a new one and sends the call once more.
- **Login.** The two login calls use their own credentials and no token. The package keeps the login's code out of debug logs and traces.
- **Repeats.** Status checks of payments and payouts, and requests for a token or a login's details, are tried up to 3 times within 30 seconds when FIB doesn't answer, or answers `429` or 5xx. Every other call is sent once.

The package sends its calls with your application's HTTP client settings, such as a proxy, but it never follows a redirect.

## Errors

Every error is a `FibError`:

| Variant | When | Status in a handler |
| --- | --- | --- |
| `MissingSettings` | A credential isn't set. `variables` names it | 500 |
| `InvalidInput` | The package refused a value, such as an amount of 0 or a mistyped IBAN, and sent nothing. `field` names it | 422 |
| `Api` | FIB answered with a failure. It holds the `status()`, FIB's `trace_id()` and the `details()` | 502 |
| `NoAnswer` | No answer came. `reason` says why | 503 |
| `InvalidAnswer` | FIB reported success, but the answer can't be read | 502 |
| `NotSent` | The call is invalid or, in a test, no fake answers it | 500 |

The messages of these errors never hold your credentials, a token or the text of FIB's answer, so they're safe to log. `details()` holds FIB's own text, which could name a customer, so don't log it. Give FIB's support the `trace_id()` when you ask about a request.

## Versions

| This package | Laravel Rust |
| --- | --- |
| Unreleased | 0.5 |

Laravel Rust is still a beta, so expect breaking changes until its first stable version. Cargo treats 0.5 and 0.6 as different crates, so each new minor version of Laravel Rust needs a new release of this package.

## What FIB hasn't confirmed

FIB's public docs leave some things open. The package relies on these, and they could change:

- **The stage address.** FIB's SDK and FIB's docs give different ones, as [Settings](#settings) explains.
- **The dev address.** It's only in FIB's SDK.
- **The shape of an error.** The trace ID and the list of details come from unofficial packages. If FIB sends something else, those fields stay empty and the status is still right.
- **Limits.** FIB doesn't publish its limits for the amount, `expires_in`, `refundable_for` and `extra_data`.
- **Refunds and categories.** FIB's own SDK has the refund call, but its public docs don't. The categories come only from unofficial packages.
- **Amounts.** FIB's docs send the amount as text and its SDK sends a number. The package sends a number, and reads both.
- **Callbacks.** FIB's docs don't say which answer it expects or how often it tries again. Unofficial packages say that it expects `202` and tries up to 5 times.
- **Login.** The calls come from FIB's Node SDK. Its public docs don't have them.
- **A login that isn't confirmed.** FIB doesn't say what it answers while the visitor hasn't confirmed, refuses or runs out of time. The package follows an unofficial one and takes `404`, `202` and an empty answer as "not confirmed yet", and also an answer without any details. A refused login therefore looks like one that still waits, until its time is over. If FIB sends no end time that can be read, `check_login` never says that the login expired.
- **The person's details.** FIB doesn't say how it writes the date of birth, the phone number or the gender, or whether a customer's IBAN can change. An answer with details but no IBAN is a `FibError::InvalidAnswer`, because it could match the wrong user.
- **`redirection_url`.** `start_login` returns it when FIB sends it, but FIB doesn't say what it's for.
- **Payouts.** Everything about them comes from three unofficial packages that agree on the calls: the addresses, the fields, the statuses and the currencies. FIB hasn't said how a business gets access.
- **A payout's amount.** The package sends it as a number, such as `5000` or `12.5`, as the unofficial packages do. FIB could want text instead. It reads both.
- **A payout's dates.** One unofficial package shows them as text and another as Unix seconds, so the package reads both.
- **What `AUTHORIZED` means.** FIB doesn't say if the money has arrived by then, if an authorized payout can still fail, or what happens to a payout that's authorized twice or never.
- **A payout's limits.** FIB doesn't publish any for the amount or the description, so the package passes on what FIB refuses.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the checks to run and the rules that every change follows. The tests never contact FIB's servers.

## License

This package is open source under the [MIT license](LICENSE.md).
