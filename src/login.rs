use std::fmt;

use laravel::http::client::Response;
use laravel::http::{Method, StatusCode};
use laravel::session::Session;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::client::{Call, Kind};
use crate::payment::{is_id, lenient};
use crate::{Fib, FibError};

/// Where the session keeps the login that waits for the customer.
const SESSION_KEY: &str = "fib_login";
/// Names the call that starts a login in errors.
const START_OPERATION: &str = "start login";
/// Names the call that gets the person in errors.
const DETAILS_OPERATION: &str = "login details";

/// What the session keeps. The code gives access to the customer's details, so it never goes to the
/// browser.
#[derive(Serialize, Deserialize)]
struct PendingLogin {
    code: String,
    valid_until: Option<Timestamp>,
}

/// A login that waits for the customer. It leaves out FIB's login code, which stays in the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct StartedLogin {
    /// The QR code, an image as a data URL.
    pub qr_code: Option<String>,
    /// Opens the personal FIB app on a phone.
    pub personal_app_link: Option<String>,
    /// Opens the business FIB app on a phone.
    pub business_app_link: Option<String>,
    /// Opens the corporate FIB app on a phone.
    pub corporate_app_link: Option<String>,
    /// An address that FIB may send. FIB doesn't document what it's for.
    pub redirection_url: Option<String>,
    /// When the login expires, or `None` if FIB didn't send a date that can be read.
    pub valid_until: Option<Timestamp>,
}

/// What [`Fib::check_login`] found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginCheck {
    /// The customer confirmed. You get the details once, because the login then leaves the session.
    Confirmed(Person),
    /// FIB has no details to give yet, so ask again in a few seconds. FIB doesn't document this
    /// answer, so a login that the customer refused can look the same.
    NotConfirmed,
    /// The visitor's session has no login to check. It was never started, it already gave its
    /// details, or it expired.
    NoLogin,
}

/// Who confirmed a login, as FIB describes them.
///
/// Its debug output hides every field, and it can't be serialized, so personal data doesn't end up in
/// a log or an answer by accident.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Person {
    /// The person's name.
    pub name: Option<String>,
    /// The person's IBAN, which is never empty.
    pub iban: String,
    /// The date of birth in FIB's own text, because FIB doesn't document how it writes it.
    pub date_of_birth: Option<String>,
    /// The phone number in FIB's own text.
    pub phone_number: Option<String>,
    /// The gender in FIB's own text.
    pub gender: Option<String>,
}

impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Person([hidden])")
    }
}

/// The calls of Login with FIB.
impl Fib {
    /// Starts a login with FIB, and keeps its code in the visitor's session for
    /// [`check_login`](Self::check_login). It replaces a login that already waited there.
    ///
    /// # Errors
    ///
    /// Fails when FIB refuses or can't be reached. The call is sent once. When
    /// [`is_result_unknown`](FibError::is_result_unknown) is true, starting a new login is safe,
    /// because the customer never saw the first one.
    pub async fn start_login(&self, session: &Session) -> Result<StartedLogin, FibError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            sso_authorization_code: String,
            #[serde(default, deserialize_with = "lenient")]
            qr_code: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            personal_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            business_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            corporate_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            redirection_url: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            valid_until: Option<Timestamp>,
        }

        let call = Call {
            operation: START_OPERATION,
            kind: Kind::Write,
            method: Method::POST,
            path: "/external/v1/sso",
            parameters: &[],
        };
        let response = self.send_for_login(call).await?;
        let answer = response
            .json::<Answer>()
            .ok()
            .filter(|answer| is_id(&answer.sso_authorization_code))
            .ok_or_else(|| FibError::invalid_answer(&response, START_OPERATION, Kind::Write))?;

        session.put(
            SESSION_KEY,
            PendingLogin {
                code: answer.sso_authorization_code,
                valid_until: answer.valid_until,
            },
        );

        Ok(StartedLogin {
            qr_code: answer.qr_code,
            personal_app_link: answer.personal_app_link,
            business_app_link: answer.business_app_link,
            corporate_app_link: answer.corporate_app_link,
            redirection_url: answer.redirection_url,
            valid_until: answer.valid_until,
        })
    }

    /// Asks FIB who confirmed the login that waits in the visitor's session. The login's code comes
    /// only from the session, never from the request.
    ///
    /// # Errors
    ///
    /// Fails when FIB refuses or can't be reached, and with [`FibError::InvalidAnswer`] when the
    /// details have no IBAN. The login then stays in the session, so you can check it again.
    pub async fn check_login(&self, session: &Session) -> Result<LoginCheck, FibError> {
        let Some(login) = session
            .get::<PendingLogin>(SESSION_KEY)
            .filter(|login| is_id(&login.code))
        else {
            return Ok(LoginCheck::NoLogin);
        };

        if let Some(person) = self.login_details(&login.code).await? {
            session.forget(SESSION_KEY);

            return Ok(LoginCheck::Confirmed(person));
        }
        // The customer may confirm at the last moment, so a login expires only after FIB was asked...
        if login.valid_until.is_some_and(|end| laravel::now().timestamp() >= end) {
            session.forget(SESSION_KEY);

            return Ok(LoginCheck::NoLogin);
        }

        Ok(LoginCheck::NotConfirmed)
    }

    /// Asks FIB for the person behind a login, or returns `None` when nobody has confirmed it.
    async fn login_details(&self, code: &str) -> Result<Option<Person>, FibError> {
        let call = Call {
            operation: DETAILS_OPERATION,
            kind: Kind::Read,
            method: Method::GET,
            path: "/external/v1/sso/{code}/details",
            parameters: &[("code", code)],
        };

        // FIB doesn't document its answer while the customer hasn't confirmed. An unofficial package
        // takes 404, 202 and an empty answer for it...
        match self.send_for_login(call).await {
            Err(FibError::Api(error)) if error.status() == StatusCode::NOT_FOUND => Ok(None),
            Err(error) => Err(error),
            Ok(response) if response.status() == StatusCode::ACCEPTED || response.bytes().is_empty() => Ok(None),
            Ok(response) => read_person(&response),
        }
    }
}

/// Reads the person in FIB's answer, or `None` if it holds no details.
fn read_person(response: &Response) -> Result<Option<Person>, FibError> {
    let invalid_answer = || FibError::invalid_answer(response, DETAILS_OPERATION, Kind::Read);
    let answer: Option<Map<String, Value>> = response.json().map_err(|_| invalid_answer())?;
    let text = |field| {
        answer
            .as_ref()?
            .get(field)?
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };

    let name = text("name");
    let iban = text("iban");
    let date_of_birth = text("dateOfBirth");
    let phone_number = text("phoneNumber");
    // An unofficial package shows this name with a capital...
    let gender = text("gender").or_else(|| text("Gender"));

    if [&name, &iban, &date_of_birth, &phone_number, &gender]
        .into_iter()
        .all(Option::is_none)
    {
        return Ok(None);
    }

    // Applications find the user by the IBAN, and an empty one could match a user who has none...
    Ok(Some(Person {
        name,
        iban: iban.ok_or_else(invalid_answer)?,
        date_of_birth,
        phone_number,
        gender,
    }))
}
