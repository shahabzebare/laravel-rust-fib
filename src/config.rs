use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use laravel::config::Section;
use laravel::http::client::reqwest::Url;

use crate::FibError;

/// The package's settings, read from the environment.
///
/// An application can change them in `with_config`, through `config.section_mut::<FibConfig>()`.
/// The debug output leaves out the client ID and the secret.
#[derive(Clone, Section)]
#[non_exhaustive]
pub struct FibConfig {
    /// The client ID that FIB gave you. The application starts without it, but the first call to
    /// FIB then fails with [`FibError::MissingSettings`].
    #[env("FIB_CLIENT_ID")]
    pub client_id: Option<String>,
    /// The client secret that belongs to the client ID.
    #[env("FIB_CLIENT_SECRET")]
    pub client_secret: Option<String>,
    /// Which of FIB's servers to use.
    #[env("FIB_ENVIRONMENT", default = FibEnvironment::Stage)]
    pub environment: FibEnvironment,
    /// Replaces the server address that belongs to the environment. It must use `https`, except on
    /// localhost.
    #[env("FIB_BASE_URL")]
    pub base_url: Option<String>,
    /// Where the application receives FIB's callbacks.
    #[env("FIB_CALLBACK_PATH", default = "/fib/callback")]
    pub callback_path: String,
    /// The full public address of the callback path. Without it, the address is `APP_URL` followed by
    /// the path.
    #[env("FIB_CALLBACK_URL")]
    pub callback_url: Option<String>,
}

impl FibConfig {
    /// The address of the FIB server that the package calls, without a trailing slash.
    #[must_use]
    pub fn server(&self) -> &str {
        self.base_url
            .as_deref()
            .unwrap_or_else(|| self.environment.server())
            .trim_end_matches('/')
    }

    /// Where FIB sends its callbacks. It comes from the settings and never from a request, so that a
    /// visitor's fake host can't redirect them.
    pub(crate) fn callback_address(&self, app_url: &str) -> String {
        self.callback_url
            .clone()
            .unwrap_or_else(|| format!("{}{}", app_url.trim_end_matches('/'), self.callback_path))
    }

    /// The client ID and secret, or an error that names the variables without a value.
    pub(crate) fn credentials(&self) -> Result<(&str, &str), FibError> {
        match (filled(&self.client_id), filled(&self.client_secret)) {
            (Some(id), Some(secret)) => Ok((id, secret)),
            (id, secret) => Err(FibError::MissingSettings {
                variables: [("FIB_CLIENT_ID", id), ("FIB_CLIENT_SECRET", secret)]
                    .into_iter()
                    .filter_map(|(variable, value)| value.is_none().then_some(variable))
                    .collect(),
            }),
        }
    }

    pub(crate) fn has_valid_callback_path(&self) -> bool {
        is_plain_path(&self.callback_path)
    }

    /// Reports every setting with a wrong value. Missing credentials aren't an error here, because
    /// developers run commands before they have any.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let mut problems = Vec::new();
        if let Some(address) = &self.base_url
            && let Err(problem) = check_server(address)
        {
            problems.push(format!("`FIB_BASE_URL` {problem}"));
        }
        if !self.has_valid_callback_path() {
            problems.push(format!(
                "`FIB_CALLBACK_PATH` is `{}`: use a plain path that starts with a slash, such as `/fib/callback`",
                self.callback_path
            ));
        }
        if let Some(address) = &self.callback_url
            && !Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "https" | "http"))
        {
            problems
                .push("`FIB_CALLBACK_URL` must be a full address, such as `https://shop.example/fib/callback`".into());
        }

        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }
}

fn filled(setting: &Option<String>) -> Option<&str> {
    setting.as_deref().filter(|value| !value.is_empty())
}

/// Says what's wrong with a server address. The message never quotes the address, which could hold
/// a password.
fn check_server(address: &str) -> Result<(), &'static str> {
    let url = Url::parse(address).map_err(|_| "must be a full address, such as `https://fib-stage.fib.iq`")?;
    let has_user = !url.username().is_empty() || url.password().is_some();

    // The HTTP client would read braces as the name of a URL parameter...
    if has_user || address.contains(['?', '#', '{', '}']) {
        return Err("must hold only a server address, without a user, a query string, a fragment or braces");
    }
    if !(url.scheme() == "https" || url.scheme() == "http" && is_local(&url)) {
        return Err("must use https, except on localhost");
    }

    Ok(())
}

fn is_local(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

/// Whether the path is literal, without a host, a query string or the braces of a route parameter.
fn is_plain_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && Url::parse("http://localhost").is_ok_and(|base| base.join(path).is_ok_and(|url| url.path() == path))
        && !path.contains(['{', '}', '?', '#'])
}

impl fmt::Debug for FibConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let presence = |setting| filled(setting).map_or("[not set]", |_| "[hidden]");

        f.debug_struct("FibConfig")
            .field("client_id", &presence(&self.client_id))
            .field("client_secret", &presence(&self.client_secret))
            .field("environment", &self.environment)
            .field("server", &self.server())
            .field("callback_path", &self.callback_path)
            .field("callback_url", &self.callback_url)
            .finish()
    }
}

/// One of FIB's environments, from `FIB_ENVIRONMENT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FibEnvironment {
    /// `dev`, FIB's development server.
    Dev,
    /// `stage`, FIB's server for testing an integration. The default.
    Stage,
    /// `production`, where payments move real money.
    Production,
}

impl FibEnvironment {
    /// The environment's name, as `FIB_ENVIRONMENT` spells it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Stage => "stage",
            Self::Production => "production",
        }
    }

    fn server(self) -> &'static str {
        match self {
            Self::Dev => "https://fib-dev.fib.iq",
            Self::Stage => "https://fib-stage.fib.iq",
            Self::Production => "https://fib.prod.fib.iq",
        }
    }
}

impl fmt::Display for FibEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FibEnvironment {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        [Self::Dev, Self::Stage, Self::Production]
            .into_iter()
            .find(|environment| environment.as_str() == value)
            .ok_or("use `dev`, `stage` or `production`")
    }
}
