use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::client::Client;

use crate::{Fib, FibConfig, callback};

/// Installs the package in an application. Add it in `with_providers`.
#[derive(Debug)]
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

        // `boot` names the setting when its path is wrong, but the router would stop the application
        // before that...
        let config = app.config().section::<FibConfig>();
        if config.has_valid_callback_path() {
            let path = config.callback_path.clone();
            app.routing().routes(move |route| callback::routes(route, &path));
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<FibConfig>()
            .validate()
            .map_err(laravel::Error::msg)
    }
}
