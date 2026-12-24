# FIB for Laravel Rust

A package that connects [Laravel Rust](https://laravel.com/rust/docs) applications to the First Iraqi Bank (FIB) API. It's unofficial: FIB didn't make it and doesn't endorse it.

> [!WARNING]
> This package is under construction. It can create, check, cancel and refund payments, but it doesn't receive FIB's callbacks yet, and there's no release.

## Planned

| Version | What it adds |
| --- | --- |
| 0.1 | Receive FIB's callbacks, and tell your application when a payment changes |
| 0.2 | Login with FIB |
| 0.3 | Payouts, marked experimental |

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
| `FIB_ENVIRONMENT` | `stage` | `dev`, `stage` or `production` |
| `FIB_BASE_URL` | none | Replaces the server address. It must use https, except on localhost |
| `FIB_CALLBACK_PATH` | `/fib/callback` | Where your application will receive FIB's callbacks |
| `FIB_CALLBACK_URL` | `APP_URL` and the path | The full public address of that path, such as a tunnel's while you develop |

The package sends the callback address to FIB with each payment. It comes from your settings and never from a request, so a visitor can't redirect FIB's callbacks. The route that receives them isn't built yet, so for now FIB gets a `404` there.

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

The package sends each create, cancel and refund only once, because sending one again could do it twice. If FIB doesn't answer, or fails while it works on the call, nobody knows if it went through. `is_result_unknown()` is then true:

```rust
if let Err(error) = fib.refund_payment(&order.payment_id).await {
    if error.is_result_unknown() {
        // Check the payment's status before you refund it again.
    }

    return Err(error.into());
}
```

After an unknown cancel or refund, check the status before you try again. After an unknown create, you can create a new payment, because the customer never saw the first one.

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

## Go live

1. Get production credentials from FIB. The ones for the stage server are separate.
2. On your server, set `FIB_CLIENT_ID` and `FIB_CLIENT_SECRET` to them, and `FIB_ENVIRONMENT` to `production`. If you set `FIB_BASE_URL` for the stage server, remove it, because it replaces the production address too.
3. Set `APP_URL` to your application's public https address. The address for FIB's callbacks starts with it.
4. Run `fib:check` on the server. It should show `Environment: production` and `Server: https://fib.prod.fib.iq`.

The package doesn't receive FIB's callbacks yet, so for now your application has to check each payment itself.

## How calls to FIB work

- **Token.** The package gets FIB's token when it needs one, keeps it in memory, and replaces it 10 seconds before it ends. If FIB refuses a token, the package gets a new one and sends the call once more.
- **Repeats.** Status checks and requests for a token are tried up to 3 times within 30 seconds when FIB doesn't answer, or answers `429` or 5xx. Every other call is sent once.

The package sends its calls with your application's HTTP client settings, such as a proxy, but it never follows a redirect.

## Errors

Every error is a `FibError`:

| Variant | When | Status in a handler |
| --- | --- | --- |
| `MissingSettings` | A credential isn't set. `variables` names it | 500 |
| `InvalidInput` | The package refused a value, such as an amount of 0, and sent nothing. `field` names it | 422 |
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

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the checks to run and the rules that every change follows. The tests never contact FIB's servers.

## License

This package is open source under the [MIT license](LICENSE.md).
