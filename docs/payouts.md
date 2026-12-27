# Send a payout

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

## Check a payout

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
