//! Connects [Laravel Rust](https://laravel.com/rust) applications to the First
//! Iraqi Bank (FIB) API. It is an unofficial package, not made or endorsed by
//! FIB.
//!
//! Add [`FibServiceProvider`] to your application's providers, then take
//! `Inject<Fib>` in a handler to create, check, cancel and refund payments.
//! Listen for [`PaymentUpdated`] to find out when FIB changes a payment.
//! [`Fib::start_login`] and [`Fib::check_login`] let visitors log in with FIB.
//! [`FibConfig`] lists the settings.

mod callback;
mod client;
mod config;
mod console;
mod error;
mod login;
mod payment;
mod provider;
mod token;

pub use callback::{PaymentUpdated, receive_callback};
pub use client::Fib;
pub use config::{FibConfig, FibEnvironment};
pub use error::{ApiError, ErrorDetail, FibError};
pub use login::{LoginCheck, Person, StartedLogin};
pub use payment::{CreatedPayment, DecliningReason, NewPayment, Payer, Payment, PaymentCategory, PaymentStatus};
pub use provider::FibServiceProvider;
