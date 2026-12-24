use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::http::StatusCode;

use crate::{Fib, FibConfig, FibError};

/// Show which FIB server is used and check the credentials.
#[command("fib:check")]
pub(crate) async fn check(console: &mut Console, config: Section<FibConfig>, fib: Inject<Fib>) -> u8 {
    let replaced = match config.base_url {
        Some(_) => " (replaces the environment's own server)",
        None => "",
    };
    console.line(format!("Environment: {}", config.environment));
    console.line(format!("Server: {}{replaced}", config.server()));

    // Failing a check isn't a bug in the application, so the command prints the problem instead of
    // returning it, which would report it...
    let Err(error) = fib.check_credentials().await else {
        console.success("FIB accepted the credentials.");

        return 0;
    };

    console.error(error.to_string());
    if refuses_credentials(&error) {
        console.error(
            "FIB refused the credentials. Check FIB_CLIENT_ID and FIB_CLIENT_SECRET, and that they belong to this server.",
        );
    }

    1
}

fn refuses_credentials(error: &FibError) -> bool {
    const REFUSALS: [StatusCode; 3] = [StatusCode::BAD_REQUEST, StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN];

    matches!(error, FibError::Api(error) if REFUSALS.contains(&error.status()))
}
