use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::client::Client;

use crate::{Fib, FibConfig};

/// Installs the package in an application. Add it in `with_providers`.
pub struct FibServiceProvider;

impl ServiceProvider for FibServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        app.singleton(async |app| {
            let http = app.resolve::<Client>().await?;
            let config = app.config().section::<FibConfig>();

            Ok(Fib::new(config.clone(), &app.config().app.url, &http))
        });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<FibConfig>()
            .validate()
            .map_err(laravel::Error::msg)
    }
}
