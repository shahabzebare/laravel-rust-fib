//! Loads the package in a test application, as an application that installs it
//! would.

use laravel::container::Inject;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_fib::{Fib, FibServiceProvider};

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/host", async |_fib: Inject<Fib>| "ok");
            });
        })
}

fn create() -> Application {
    configure()
        .with_providers(|providers| {
            providers.add(FibServiceProvider);
        })
        .create()
}

#[laravel::test]
async fn an_application_boots_with_the_package() {
    create().boot().await.expect("the application should boot");
}

#[laravel::test(app = create)]
async fn a_handler_reaches_the_package(app: Application) {
    app.get("/host").await.assert_ok().assert_see("ok");
}

#[laravel::test(app = create)]
async fn code_outside_a_handler_reaches_the_package(_app: Application) -> laravel::Result<()> {
    laravel::resolve::<Fib>().await?;

    Ok(())
}

#[laravel::test(app = create)]
async fn debug_output_shows_nothing_that_the_client_holds(_app: Application) -> laravel::Result<()> {
    let fib = laravel::resolve::<Fib>().await?;

    assert_eq!(format!("{:?}", *fib), "Fib { .. }");

    Ok(())
}

#[laravel::test]
async fn a_handler_cannot_reach_the_package_when_it_is_not_installed() {
    configure().create().get("/host").await.assert_status(500);
}
