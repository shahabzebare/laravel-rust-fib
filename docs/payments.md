# Payments

How to take a payment, find out when it changes, and cancel or refund it.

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

Take the most care with [payouts](payouts.md):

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
