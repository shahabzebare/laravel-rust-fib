---
name: installing-laravel-rust-fib
description: Installs, configures, checks or updates laravel-rust-fib, the unofficial First Iraqi Bank (FIB) package, in a Laravel Rust application. Use when the developer wants to add FIB or FIB payments to a Laravel Rust application, when `fib:check` fails, or when laravel-rust-fib needs an update.
---

# Installing laravel-rust-fib

`laravel-rust-fib` connects a Laravel Rust application to the First Iraqi Bank (FIB) API. It's unofficial. Work through the steps in order, from the application's root directory.

## Rules

- **Never ask for the FIB credentials.** Don't ask the developer to paste a client ID or secret in the chat, and don't write one into a file, a command or a test. The developer types them into `.env`. If they paste one anyway, don't repeat it, and suggest that they ask FIB for a new secret.
- **Don't print `.env`.** Check whether a variable exists with the commands below, which never show a value.
- **Use only what the installed version has.** Its README and `docs` folder describe that. Don't guess a method, a setting or a FIB endpoint.
- **Stay on the stage server.** Set `FIB_ENVIRONMENT=production` only when the developer asks for it.

## 1. Check the application

```shell
rustc --version
cargo tree --depth 1 | grep laravel
grep -n "laravel-fib\|laravel_fib" Cargo.toml src/app.rs
```

- Rust must be 1.99 or newer.
- `laravel-rust` must be 0.5 or newer. If it isn't listed, this isn't a Laravel Rust application, so stop and tell the developer. The package doesn't work with Laravel for PHP.
- If `laravel-rust` is older than 0.5, stop and ask the developer first. The package wouldn't fit the application. The `upgrading-laravel-rust` skill upgrades the framework.
- If the last command finds the package in both files, it's already installed. Go to step 4.

## 2. Add the package

```shell
cargo add laravel-fib --git https://github.com/shahabzebare/laravel-rust-fib
```

The package isn't on crates.io yet, so `cargo add laravel-fib` without `--git` fails. The crate is `laravel-fib`, and code imports it as `laravel_fib`.

Check that the application still has one version of the framework:

```shell
cargo tree -i laravel-rust --depth 1
```

If this says that `laravel-rust` is ambiguous, Cargo picked a newer framework for the package than the application uses. Run the `cargo update` command below with the two versions that the message lists, the newer one first:

```shell
cargo update -p laravel-rust@NEWER --precise APPLICATIONS
```

## 3. Register it

In `src/app.rs`, add the service provider to the `Application::configure()` chain. Keep everything that's already there:

```rust
.with_providers(|providers| {
    providers.add(laravel_fib::FibServiceProvider);
})
```

If the chain already calls `with_providers`, add only the middle line to that call.

## 4. Add the settings

Add empty entries for the credentials to `.env` and `.env.example`. This keeps values that are already there:

```shell
for file in .env .env.example; do
  [ -f "$file" ] || continue
  [ -z "$(tail -c 1 "$file")" ] || echo >> "$file"
  for name in FIB_CLIENT_ID FIB_CLIENT_SECRET; do
    grep -q "^$name=" "$file" || echo "$name=" >> "$file"
  done
done
```

Then make sure that Git ignores `.env`. This must print `.env`:

```shell
git check-ignore .env
```

Those two are the only settings that payments need. The others have defaults, and the package's `docs/installation-and-setup.md` lists them. Add one only when the developer needs it.

If the developer wants visitors to log in with FIB, add empty entries for `FIB_SSO_CLIENT_ID` and `FIB_SSO_CLIENT_SECRET` in the same way. FIB gives separate credentials for that, and the developer types them in too. `fib:check` doesn't check them.

## 5. Check the installation

Run the package's own check. The first build takes a few minutes:

```shell
cargo run -- fib:check
```

This is safe to run: it only asks FIB for a token, and never shows the credentials. If the developer has the `laravel` CLI, `laravel fib:check` does the same.

| Output | Meaning | What to do |
| --- | --- | --- |
| `FIB accepted the credentials.` | Everything works | Go to step 6 |
| `set FIB_CLIENT_ID and FIB_CLIENT_SECRET to call FIB` | The package is installed, and the credentials that the message names are empty | This is the expected result of a new installation. Go to step 6 |
| `FIB refused the credentials.` | The credentials are wrong, or belong to another FIB server | Ask the developer to check them in `.env`, and to tell you which server FIB gave them for. Don't ask for the values |
| `no answer to the token request` | FIB can't be reached from here | Check the network. On the stage server, the developer can try FIB's other address, `FIB_BASE_URL=https://fib.stage.fib.iq` |
| `the environment is invalid`, or `booting ... FibServiceProvider failed` | A setting has a wrong value, so the application doesn't start | Correct the setting that the message names |
| The command `fib:check` doesn't exist | The package isn't registered | Go back to step 3 |

Then run the application's own checks:

```shell
cargo fmt --check
cargo clippy --all-targets
cargo test
```

## 6. Report to the developer

Tell the developer:

1. Which files you changed, and which version of the package you installed.
2. What `fib:check` said.
3. If the credentials are empty: to fill in `FIB_CLIENT_ID` and `FIB_CLIENT_SECRET` in `.env` themselves, with the credentials FIB gave them for the stage server, and then to run `fib:check` again.

Don't call the setup finished until `fib:check` says that FIB accepted the credentials.

## Using the package

Before you write code that uses the package, read the README and the page of the `docs` folder that covers your task, from the installed version. This prints its directory:

```shell
cargo metadata --format-version 1 | node -e 'const m = JSON.parse(require("fs").readFileSync(0)); console.log(require("path").dirname(m.packages.find(p => p.name === "laravel-fib").manifest_path))'
```

If they don't describe a feature, the installed version doesn't have it. Tell the developer that, and don't call FIB's API directly to fill the gap.

## Updating

```shell
cargo update -p laravel-fib
cargo tree -i laravel-rust --depth 1
```

If the second command says that `laravel-rust` is ambiguous, the new version of the package needs another version of the framework. Undo the update and ask the developer first.

Read the package's `CHANGELOG.md` for changes that affect the application, and then repeat step 5.
