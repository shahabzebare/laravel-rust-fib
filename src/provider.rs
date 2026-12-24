use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::Fib;

/// Installs the package in an application. Add it in `with_providers`.
pub struct FibServiceProvider;

impl ServiceProvider for FibServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.instance(Fib {});
    }
}
