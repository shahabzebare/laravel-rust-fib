# FIB for Laravel Rust

A package that connects [Laravel Rust](https://laravel.com/rust/docs) applications to the First Iraqi Bank (FIB) API. It's unofficial: FIB didn't make it and doesn't endorse it.

> [!WARNING]
> This package is under construction. An application can install it, but it can't take payments yet, and there's no release.

## Planned

| Version | What it adds |
| --- | --- |
| 0.1 | Create, check, cancel and refund payments, receive FIB's callbacks, and check your credentials with `fib:check` |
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

Handlers can now take the client as `Inject<Fib>`:

```rust
use laravel::prelude::*;
use laravel_fib::Fib;

pub async fn show(_fib: Inject<Fib>) -> &'static str {
    "The package is installed."
}
```

The client has no methods yet. They come with version 0.1.

## Versions

| This package | Laravel Rust |
| --- | --- |
| Unreleased | 0.5 |

Laravel Rust is still a beta, so expect breaking changes until its first stable version. Cargo treats 0.5 and 0.6 as different crates, so each new minor version of Laravel Rust needs a new release of this package.

## Develop

```shell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests never contact FIB's servers.

## License

This package is open source under the [MIT license](LICENSE.md).
