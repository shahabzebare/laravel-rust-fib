use std::fmt;

use laravel::http::Method;
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::client::{Call, Kind};
use crate::payment::{invalid, is_id, lenient};
use crate::{Fib, FibError};

/// Names a payout's ID in errors.
const ID: &str = "payout ID";
/// How many characters an IBAN from Iraq has.
const IRAQI_IBAN: usize = 23;

/// A payout to create. Its debug output hides the IBAN and the description.
///
/// **Experimental:** FIB has no public docs for payouts. The calls come from unofficial packages, so
/// this can change.
///
/// ```
/// use laravel_fib::{Currency, NewPayout};
///
/// let payout = NewPayout::new(5000, Currency::Iqd, "IQ23FIQB004073628710001")
///     .description("Refund for order 1042");
/// ```
#[derive(Clone)]
#[must_use = "pass it to `Fib::create_payout`"]
pub struct NewPayout {
    amount: Decimal,
    currency: Currency,
    iban: String,
    description: String,
}

impl NewPayout {
    /// A payout of an amount to the account with this IBAN, which may hold spaces. The amount is an
    /// integer or a [`Decimal`], and a float doesn't compile.
    pub fn new(amount: impl Into<Decimal>, currency: Currency, iban: impl Into<String>) -> Self {
        Self {
            amount: amount.into(),
            currency,
            iban: iban.into(),
            description: String::new(),
        }
    }

    /// What the payout is for.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Checks the payout and returns what to send. FIB is left to refuse the rest, because it doesn't
    /// document any limits.
    fn body(&self) -> Result<PayoutBody<'_>, FibError> {
        if self.amount <= Decimal::default() {
            return Err(invalid("amount", "must be above zero"));
        }
        if self.currency.as_str().is_empty() {
            return Err(invalid("currency", "is missing"));
        }
        let iban = self.iban.replace(' ', "");
        if !is_iban(&iban) {
            return Err(invalid("IBAN", "isn't valid"));
        }

        Ok(PayoutBody {
            amount: Money {
                amount: json_number(&self.amount)?,
                currency: &self.currency,
            },
            target_account_iban: iban,
            description: &self.description,
        })
    }
}

impl fmt::Debug for NewPayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewPayout")
            .field("amount", &self.amount)
            .field("currency", &self.currency)
            .finish_non_exhaustive()
    }
}

/// The JSON that creates a payout.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PayoutBody<'a> {
    amount: Money<'a>,
    target_account_iban: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    description: &'a str,
}

#[derive(Serialize)]
struct Money<'a> {
    amount: Box<RawValue>,
    currency: &'a Currency,
}

/// A currency of a payout. The values come from unofficial packages.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
pub enum Currency {
    /// Iraqi dinars.
    Iqd,
    /// US dollars.
    Usd,
    /// Euros.
    Eur,
    /// A currency that this package doesn't know, as FIB spells it.
    #[serde(untagged)]
    Other(String),
}

impl Currency {
    /// The currency as FIB spells it, such as `IQD`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Iqd => "IQD",
            Self::Usd => "USD",
            Self::Eur => "EUR",
            Self::Other(currency) => currency,
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A payout that sends no money until [`Fib::authorize_payout`]. Save its ID before you authorize it.
///
/// **Experimental:** see [`NewPayout`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct CreatedPayout {
    /// FIB's ID for the payout.
    pub id: String,
}

/// What FIB says about a payout. Everything but the ID and the status is `None` when FIB didn't send
/// a value that can be read.
///
/// Its debug output hides the IBAN, the description and the reason of a failure. Serializing it
/// leaves out the IBAN and the reason.
///
/// **Experimental:** see [`NewPayout`].
#[derive(Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Payout {
    /// FIB's ID for the payout.
    pub id: String,
    /// The state of the payout.
    pub status: PayoutStatus,
    /// The amount in `currency`.
    pub amount: Option<Decimal>,
    /// The currency of the amount.
    pub currency: Option<Currency>,
    /// The account that receives the money.
    #[serde(skip)]
    pub iban: Option<String>,
    /// What the payout is for.
    pub description: Option<String>,
    /// When the payout was authorized.
    pub authorized_at: Option<Timestamp>,
    /// When the payout failed.
    pub failed_at: Option<Timestamp>,
    /// Why the payout failed, in FIB's own text, which could hold personal data.
    #[serde(skip)]
    pub failure_reason: Option<String>,
}

impl fmt::Debug for Payout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Payout")
            .field("id", &self.id)
            .field("status", &self.status)
            .field("amount", &self.amount)
            .field("currency", &self.currency)
            .field("authorized_at", &self.authorized_at)
            .field("failed_at", &self.failed_at)
            .finish_non_exhaustive()
    }
}

/// The state of a payout, as unofficial packages describe it.
///
/// FIB could send another state, which arrives as [`Other`](Self::Other), so treat a payout as
/// authorized only when its status is [`Authorized`](Self::Authorized).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum PayoutStatus {
    /// Nobody has authorized the payout, or FIB hasn't handled the authorization yet.
    Created,
    /// The payout is authorized. FIB doesn't say if the money has arrived by then.
    Authorized,
    /// The payout failed.
    Failed,
    /// A status that this package doesn't know, as FIB spells it.
    #[serde(untagged)]
    Other(String),
}

impl PayoutStatus {
    /// The status as FIB spells it, such as `AUTHORIZED`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Created => "CREATED",
            Self::Authorized => "AUTHORIZED",
            Self::Failed => "FAILED",
            Self::Other(status) => status,
        }
    }
}

impl fmt::Display for PayoutStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The payout calls.
impl Fib {
    /// Creates a payout, which sends no money yet.
    ///
    /// **Experimental:** see [`NewPayout`].
    ///
    /// # Errors
    ///
    /// Fails with [`FibError::InvalidInput`], before anything is sent, when the amount isn't above
    /// zero or the IBAN has a mistake. The call is sent once. When
    /// [`is_result_unknown`](FibError::is_result_unknown) is true, FIB may hold a payout whose ID you
    /// don't know. You can create a new one, as long as you only authorize the ID you saved.
    pub async fn create_payout(&self, payout: NewPayout) -> Result<CreatedPayout, FibError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            payout_id: String,
        }

        const OPERATION: &str = "create payout";

        let body = payout.body()?;
        let call = Call {
            operation: OPERATION,
            kind: Kind::Write,
            method: Method::POST,
            path: "/protected/v1/payouts",
            parameters: &[],
        };
        let response = self.send(call, Some(body)).await?;

        response
            .json::<Answer>()
            .ok()
            .filter(|answer| is_id(&answer.payout_id))
            .map(|answer| CreatedPayout { id: answer.payout_id })
            .ok_or_else(|| FibError::invalid_answer(&response, OPERATION, Kind::Write))
    }

    /// Tells FIB to send the money of a payout. **This moves real money**, and there's no known call
    /// to undo it.
    ///
    /// **Experimental:** see [`NewPayout`].
    ///
    /// # Errors
    ///
    /// Fails when FIB refuses. The call is sent once. When
    /// [`is_result_unknown`](FibError::is_result_unknown) is true, the money may be on its way, so
    /// call [`check_payout`](Self::check_payout) before you authorize again.
    pub async fn authorize_payout(&self, id: &str) -> Result<(), FibError> {
        let call = Call {
            operation: "authorize payout",
            kind: Kind::Write,
            method: Method::POST,
            path: "/protected/v1/payouts/{id}/authorize",
            parameters: &[("id", id)],
        };

        self.send_with_id(ID, call).await.map(drop)
    }

    /// Asks FIB for the status of a payout. This is the only payout call that's tried again when FIB
    /// doesn't answer.
    ///
    /// **Experimental:** see [`NewPayout`].
    ///
    /// # Errors
    ///
    /// Fails when FIB doesn't know the payout or can't be reached, and with
    /// [`FibError::InvalidAnswer`] when the answer has no status.
    pub async fn check_payout(&self, id: &str) -> Result<Payout, FibError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            status: PayoutStatus,
            amount: Option<Box<RawValue>>,
            #[serde(default, deserialize_with = "lenient")]
            target_account_iban: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            description: Option<String>,
            authorized_at: Option<Box<RawValue>>,
            failed_at: Option<Box<RawValue>>,
            #[serde(default, deserialize_with = "lenient")]
            failure_reason: Option<String>,
        }

        const OPERATION: &str = "payout status";

        let call = Call {
            operation: OPERATION,
            kind: Kind::Read,
            method: Method::GET,
            path: "/protected/v1/payouts/{id}",
            parameters: &[("id", id)],
        };
        let response = self.send_with_id(ID, call).await?;
        let answer = response
            .json::<Answer>()
            .ok()
            .filter(|answer| !answer.status.as_str().is_empty())
            .ok_or_else(|| FibError::invalid_answer(&response, OPERATION, Kind::Read))?;

        // The status is what tells an application not to pay twice, so an odd amount doesn't hide it...
        let (amount, currency) = answer.amount.as_deref().map(read_money).unwrap_or_default();

        Ok(Payout {
            id: id.to_owned(),
            status: answer.status,
            amount,
            currency,
            iban: answer.target_account_iban,
            description: answer.description,
            authorized_at: answer.authorized_at.as_deref().and_then(read_date),
            failed_at: answer.failed_at.as_deref().and_then(read_date),
            failure_reason: answer.failure_reason,
        })
    }
}

/// Writes a decimal as a JSON number with every digit. A [`Decimal`] encodes itself as text, but the
/// unofficial packages send payouts as numbers. Zeros at the end are left out, so `5000.00` from a
/// database column becomes `5000`.
fn json_number(decimal: &Decimal) -> Result<Box<RawValue>, FibError> {
    RawValue::from_string(decimal.normalized().to_string())
        .map_err(|_| invalid("amount", "can't be written as a number"))
}

/// Whether this has the form and the check digits of an IBAN. The check finds every single wrong
/// character.
fn is_iban(iban: &str) -> bool {
    let bytes = iban.as_bytes();
    let has_form = (15..=34).contains(&bytes.len())
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..4].iter().all(u8::is_ascii_digit)
        && bytes[4..]
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    if !has_form || iban.starts_with("IQ") && bytes.len() != IRAQI_IBAN {
        return false;
    }

    // The number to divide has the first four characters at the end, and letters count from A = 10 to
    // Z = 35...
    let remainder = bytes[4..].iter().chain(&bytes[..4]).fold(0, |remainder, &byte| {
        if byte.is_ascii_digit() {
            (remainder * 10 + u32::from(byte - b'0')) % 97
        } else {
            (remainder * 100 + u32::from(byte - b'A') + 10) % 97
        }
    });

    remainder == 1
}

/// Reads the amount in FIB's answer, which may be a number or text.
fn read_money(json: &RawValue) -> (Option<Decimal>, Option<Currency>) {
    #[derive(Default, Deserialize)]
    struct Answer {
        // Its text is read as it is, because a JSON number with a point would become a float...
        amount: Option<Box<RawValue>>,
        #[serde(default, deserialize_with = "lenient")]
        currency: Option<Currency>,
    }

    let money: Answer = serde_json::from_str(json.get()).unwrap_or_default();
    let amount = money.amount.and_then(|amount| text(&amount).parse().ok());

    (amount, money.currency.filter(|currency| !currency.as_str().is_empty()))
}

/// Reads a date that's ISO 8601 text or Unix seconds, because unofficial packages show both.
fn read_date(json: &RawValue) -> Option<Timestamp> {
    let written = json.get();
    if written.starts_with('"') {
        return text(json).parse().ok();
    }

    let (seconds, fraction) = written.split_once('.').unwrap_or((written, ""));
    let is_plain = seconds.len() <= 11 && fraction.bytes().all(|digit| digit.is_ascii_digit());

    // A date in milliseconds has more digits, and 0 is no date...
    is_plain
        .then(|| seconds.parse().ok())
        .flatten()
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
}

/// The content of a JSON text, or any other JSON as it's written.
fn text(json: &RawValue) -> String {
    serde_json::from_str(json.get()).unwrap_or_else(|_| json.get().to_owned())
}
