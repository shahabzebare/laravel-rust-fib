# Changelog

This file lists every notable change to this package. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added for 0.3

- Payouts, marked experimental because FIB hasn't confirmed the calls: `create_payout`, `authorize_payout` and `check_payout`. Amounts are a `laravel::numeric::Decimal`, the IBAN is checked before anything is sent, and creating and authorizing are sent only once.

### Added for 0.2

- Login with FIB: `start_login` and `check_login`, with their own `FIB_SSO_CLIENT_ID` and `FIB_SSO_CLIENT_SECRET`. The login's code stays in the visitor's session, and a `Person` hides the details in debug output and can't be turned into JSON.

### Added for 0.1

- A package that a Laravel Rust application can install with `FibServiceProvider` and reach with `Inject<Fib>`.
- Settings from the environment or from `with_config`, checked when the application starts.
- FIB's token, kept in memory, shared between calls and renewed before it ends.
- The package's own errors, which keep credentials and personal data out of logs.
- The `fib:check` command, which shows the FIB server and checks the credentials.
- Payments: `create_payment`, `check_payment`, `cancel_payment` and `refund_payment`. Only status checks are repeated, and `FibError::is_result_unknown` says when FIB may have acted on a call that failed.
- The callback route, which checks each callback with FIB and sends the `PaymentUpdated` event with FIB's answer.
- `sync_payment`, which checks a payment and sends the same event, for when a callback comes late or never.
- Laravel Rust 0.6 and 0.7 work as well as 0.5.
- `Fib` has a debug output, which shows only its name.
- Guides in the `docs` folder, a shorter README, and a security policy.
- The `installing-laravel-rust-fib` skill, which a coding agent follows to install the package in an application.
