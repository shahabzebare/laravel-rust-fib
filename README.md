# FIB for Laravel Rust

[![Tests](https://img.shields.io/github/actions/workflow/status/shahabzebare/laravel-rust-fib/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/shahabzebare/laravel-rust-fib/actions/workflows/tests.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square)](LICENSE.md)

A package that connects [Laravel Rust](https://laravel.com/rust/docs) applications to the First Iraqi Bank (FIB) API. It's unofficial: FIB didn't make it and doesn't endorse it.

> [!WARNING]
> This package has no release yet, and it hasn't been tried with a real payment, login or payout on FIB's stage server.

Create a payment and show the customer how to pay:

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

When FIB says that the payment changed, the package asks FIB for the status itself and sends your application the `PaymentUpdated` event. It can also cancel and refund payments, let visitors log in with FIB, and send payouts.

## Installation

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

Put the credentials you got from FIB in `.env`:

```ini
FIB_CLIENT_ID=your-client-id
FIB_CLIENT_SECRET=your-client-secret
```

Then check them:

```shell
laravel fib:check
```

[Installation and setup](docs/installation-and-setup.md) lists every setting, and shows how to update the package.

### With a coding agent

The package comes with an [Agent Skill](https://agentskills.io) that installs it, adds the settings and checks the result. Paste this prompt into your coding agent, in your application's directory:

```text
Download https://raw.githubusercontent.com/shahabzebare/laravel-rust-fib/main/.agents/skills/installing-laravel-rust-fib/SKILL.md into .agents/skills/installing-laravel-rust-fib/SKILL.md, list `installing-laravel-rust-fib` under the Skills section of AGENTS.md if it isn't already there, and then follow that skill to install laravel-rust-fib in this application.
```

The agent leaves the credentials empty. Fill them in yourself in `.env`, and never paste them into a chat.

## Documentation

- [Installation and setup](docs/installation-and-setup.md): the settings, `fib:check`, updates and the supported versions
- [Payments](docs/payments.md): take, check, cancel and refund a payment, and handle `PaymentUpdated`
- [Log in with FIB](docs/login.md)
- [Send a payout](docs/payouts.md) (experimental)
- [Testing](docs/testing.md): fake FIB in your tests, and receive callbacks on your own computer
- [Errors and repeated calls](docs/errors.md)
- [Go live](docs/going-live.md)
- [What FIB hasn't confirmed](docs/unconfirmed.md)

## Testing

```shell
cargo test
```

The tests never contact FIB's servers.

## Changelog

[CHANGELOG.md](CHANGELOG.md) lists what changed in each version.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the checks to run and the rules that every change follows.

## Security vulnerabilities

[SECURITY.md](SECURITY.md) says how to report one.

## Credits

- [Shahab Zebari](https://github.com/shahabzebare)
- [All contributors](https://github.com/shahabzebare/laravel-rust-fib/graphs/contributors)

## License

This package is open source under the [MIT license](LICENSE.md).
