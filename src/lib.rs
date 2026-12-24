//! Connects [Laravel Rust](https://laravel.com/rust) applications to the First
//! Iraqi Bank (FIB) API. It is an unofficial package, not made or endorsed by
//! FIB.
//!
//! Add [`FibServiceProvider`] to your application's providers, then take
//! `Inject<Fib>` in a handler.

mod provider;

pub use provider::FibServiceProvider;

/// The FIB client. [`FibServiceProvider`] registers it, and handlers take it as
/// `Inject<Fib>`.
#[non_exhaustive]
pub struct Fib {}
