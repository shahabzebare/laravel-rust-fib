# FIB for Laravel Rust

A package that connects [Laravel Rust](https://laravel.com/rust/docs) applications to the First Iraqi Bank (FIB) API. It's unofficial: FIB didn't make it and doesn't endorse it.

> [!WARNING]
> This package is under construction. It connects to FIB and checks your credentials, but it can't take payments yet, and there's no release.

## Planned

| Version | What it adds |
| --- | --- |
| 0.1 | Create, check, cancel and refund payments, and receive FIB's callbacks |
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

The two callback settings are read and checked, but nothing uses them until the package can take payments.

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

## Test your application

Your tests can run against a fake FIB, so they need no credentials and never leave your machine. Give the application made-up credentials, because it reads your `.env` in tests too, and answer FIB's token request:

```rust
use laravel::http::client;
use laravel::testing::prelude::*;

fn create() -> Application {
    app::testing::configure()
        .with_envs([
            ("FIB_CLIENT_ID", "test-client"),
            ("FIB_CLIENT_SECRET", "test-secret"),
            ("FIB_ENVIRONMENT", "stage"),
            ("FIB_BASE_URL", ""),
        ])
        .create()
}

#[laravel::test(app = create)]
async fn fib_accepts_the_credentials(app: Application) {
    let fake = client::fake().prevent_stray_requests().with(
        "/openid-connect/token",
        json!({ "access_token": "test-token", "expires_in": 60 }),
    );

    app.command("fib:check").await.assert_successful();

    fake.assert_sent_count(1);
}
```

`prevent_stray_requests` fails a request that no fake answers, so a test can't reach FIB by accident.

## Go live

1. Get production credentials from FIB. The ones for the stage server are separate.
2. On your server, set `FIB_CLIENT_ID` and `FIB_CLIENT_SECRET` to them, and `FIB_ENVIRONMENT` to `production`. If you set `FIB_BASE_URL` for the stage server, remove it, because it replaces the production address too.
3. Set `APP_URL` to your application's public https address. The address for FIB's callbacks starts with it.
4. Run `fib:check` on the server. It should show `Environment: production` and `Server: https://fib.prod.fib.iq`.

The package can't take payments yet, so there's nothing to put live today.

## How calls to FIB work

- **Token.** The package gets FIB's token when it needs one, keeps it in memory, and replaces it 10 seconds before it ends. If FIB refuses a token, the package gets a new one and sends the call once more.
- **Repeats.** Requests for a token are tried up to 3 times when FIB doesn't answer, or answers `429` or 5xx.

The package sends its calls with your application's HTTP client settings, such as a proxy, but it never follows a redirect.

## Errors

Every error is a `FibError`:

| Variant | When | Status in a handler |
| --- | --- | --- |
| `MissingSettings` | A credential isn't set. `variables` names it | 500 |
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

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the checks to run and the rules that every change follows. The tests never contact FIB's servers.

## License

This package is open source under the [MIT license](LICENSE.md).
