# Changelog

This file lists every notable change to this package. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- A package that a Laravel Rust application can install with `FibServiceProvider` and reach with `Inject<Fib>`.
- Settings from the environment or from `with_config`, checked when the application starts.
- FIB's token, kept in memory, shared between calls and renewed before it ends.
- The package's own errors, which keep credentials and personal data out of logs.
- The `fib:check` command, which shows the FIB server and checks the credentials.
- Payments: `create_payment`, `check_payment`, `cancel_payment` and `refund_payment`. Only status checks are repeated, and `FibError::is_result_unknown` says when FIB may have acted on a call that failed.
- The `installing-laravel-rust-fib` skill, which a coding agent follows to install the package in an application.
