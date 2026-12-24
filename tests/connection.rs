//! The settings and the `fib:check` command, as an application uses them.

use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, HttpFake};
use laravel::testing::prelude::*;
use laravel_fib::{FibConfig, FibEnvironment, FibServiceProvider};

const SECRET: &str = "s3cret-value";

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
}

fn with_credentials() -> ApplicationBuilder {
    configure().with_envs([("FIB_CLIENT_ID", "shop"), ("FIB_CLIENT_SECRET", SECRET)])
}

fn create() -> Application {
    with_credentials().create()
}

fn without_credentials() -> Application {
    configure().create()
}

fn working_fib() -> HttpFake {
    client::fake().prevent_stray_requests().with(
        "/openid-connect/token",
        json!({ "access_token": "the-token", "expires_in": 60 }),
    )
}

async fn boot_error(name: &str, value: &str) -> String {
    let app = with_credentials().with_env(name, value);

    // An invalid variable stops `create`, and an invalid address stops `boot`...
    match app.try_create() {
        Ok(app) => app
            .boot()
            .await
            .expect_err("the application shouldn't start")
            .to_string(),
        Err(error) => error.to_string(),
    }
}

#[laravel::test(app = create)]
async fn the_check_shows_the_server_and_that_the_credentials_work(app: Application) {
    let http = working_fib();

    let result = app.command("fib:check").await;

    result
        .assert_successful()
        .assert_output_contains("Environment: stage")
        .assert_output_contains("Server: https://fib-stage.fib.iq")
        .assert_error_output_contains("FIB accepted the credentials.");
    for hidden in [SECRET, "the-token"] {
        result.assert_output_missing(hidden).assert_error_output_missing(hidden);
    }

    app.command("fib:check").await.assert_successful();
    http.assert_sent_count(2);
}

#[laravel::test(app = create)]
async fn the_check_fails_when_fib_refuses_the_credentials(app: Application) {
    for (status, error) in [(401, "invalid_client"), (400, "unauthorized_client")] {
        let _http = client::fake().with(
            "*",
            client::response()
                .status(status)
                .json(json!({ "error": error, "error_description": SECRET })),
        );

        app.command("fib:check")
            .await
            .assert_exit_code(1)
            .assert_error_output_contains(&format!("status {status} ({error})"))
            .assert_error_output_contains("FIB refused the credentials")
            .assert_error_output_missing(SECRET);
    }
}

#[laravel::test(app = create)]
async fn the_check_does_not_blame_the_credentials_when_fib_is_down(app: Application) {
    let _http = client::fake().with("*", client::failed_connection());

    app.command("fib:check")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("no answer to the token request")
        .assert_error_output_missing("refused the credentials");
}

#[laravel::test(app = without_credentials)]
async fn the_application_starts_without_credentials_and_the_check_names_the_missing_variable(app: Application) {
    app.boot().await.expect("the application should boot");
    let http = working_fib();

    app.command("fib:check")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("set FIB_CLIENT_ID and FIB_CLIENT_SECRET to call FIB");
    http.assert_nothing_sent();
}

#[laravel::test]
async fn each_environment_has_its_server() {
    for (name, environment, server) in [
        ("dev", FibEnvironment::Dev, "https://fib-dev.fib.iq"),
        ("stage", FibEnvironment::Stage, "https://fib-stage.fib.iq"),
        ("production", FibEnvironment::Production, "https://fib.prod.fib.iq"),
    ] {
        let app = configure().with_env("FIB_ENVIRONMENT", name).create();
        let config = app.config().section::<FibConfig>();

        assert_eq!(config.environment, environment);
        assert_eq!(config.server(), server);
    }
}

#[laravel::test]
async fn the_server_address_can_be_replaced() {
    for address in [
        "https://fib.stage.fib.iq/",
        "http://localhost:8080",
        "http://127.0.0.1:8080",
        "http://[::1]:8080",
    ] {
        let app = configure().with_env("FIB_BASE_URL", address).create();
        app.boot().await.expect("the address should be accepted");

        assert_eq!(
            app.config().section::<FibConfig>().server(),
            address.trim_end_matches('/')
        );
    }
}

#[laravel::test]
async fn a_wrong_setting_stops_the_application_and_names_the_variable() {
    let error = boot_error("FIB_ENVIRONMENT", "prod").await;
    assert!(
        error.contains("FIB_ENVIRONMENT") && error.contains("production"),
        "{error}"
    );

    for address in [
        "fib.stage.fib.iq",
        "http://fib.stage.fib.iq",
        "http://localhost.example.com",
        "https://user:pa55@fib.stage.fib.iq",
        "https://fib.stage.fib.iq?a=1",
        "https://fib.stage.fib.iq/{x}",
    ] {
        let error = boot_error("FIB_BASE_URL", address).await;

        assert!(
            error.contains("`FIB_BASE_URL`") && !error.contains("pa55"),
            "{address}: {error}"
        );
    }
}

#[laravel::test]
async fn a_wrong_callback_setting_stops_the_application() {
    for path in [
        "fib/callback",
        "//shop.example/fib",
        "/fib/{id}",
        "/fib?a=1",
        "/a b",
        "/a/../b",
    ] {
        let error = boot_error("FIB_CALLBACK_PATH", path).await;

        assert!(error.contains("`FIB_CALLBACK_PATH`"), "{path}: {error}");
    }
    for address in ["/fib/callback", "shop.example/fib", "ftp://shop.example/fib"] {
        let error = boot_error("FIB_CALLBACK_URL", address).await;

        assert!(error.contains("`FIB_CALLBACK_URL`"), "{address}: {error}");
    }
}

#[laravel::test]
async fn an_application_can_change_the_settings_in_code() {
    let app = configure()
        .with_config(|config, _| {
            config.section_mut::<FibConfig>().environment = FibEnvironment::Production;
        })
        .create();

    assert_eq!(app.config().section::<FibConfig>().server(), "https://fib.prod.fib.iq");
}

#[laravel::test]
async fn the_settings_hide_the_secrets_in_debug_output() {
    let app = with_credentials()
        .with_envs([
            ("FIB_SSO_CLIENT_ID", "sso-shop"),
            ("FIB_SSO_CLIENT_SECRET", "sso-s3cret"),
        ])
        .create();
    let shown = format!("{:?}", app.config().section::<FibConfig>());

    assert_eq!(shown.matches("[hidden]").count(), 4, "{shown}");
    assert!(!shown.contains("s3cret") && !shown.contains("shop"), "{shown}");
}
