use std::fmt;

use laravel::http::Method;
use laravel::http::client::Response;
use laravel::time::{ExactDuration, Timestamp};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::client::{Call, Kind};
use crate::{Fib, FibError};

/// The only currency that FIB takes payments in.
const CURRENCY: &str = "IQD";
/// How many characters a payment's description may have.
const MAX_DESCRIPTION: usize = 50;
/// Names the status check in errors.
pub(crate) const STATUS_OPERATION: &str = "payment status";

/// A payment to create. Only the amount is required, and FIB never receives a field without a value.
///
/// ```
/// use laravel::time::ToSpan;
/// use laravel_fib::NewPayment;
///
/// let payment = NewPayment::new(5000)
///     .description("Order #1042")
///     .expires_in(15.minutes())
///     .extra_data("order_id", "1042");
/// ```
#[derive(Debug, Clone)]
#[must_use = "pass it to `Fib::create_payment`"]
pub struct NewPayment {
    amount: i64,
    description: String,
    redirect_uri: String,
    expires_in: Option<ExactDuration>,
    refundable_for: Option<ExactDuration>,
    extra_data: Vec<ExtraData>,
    category: Option<PaymentCategory>,
}

#[derive(Debug, Clone, Serialize)]
struct ExtraData {
    key: String,
    value: String,
}

impl NewPayment {
    /// A payment of an amount in whole Iraqi dinars.
    pub fn new(amount: i64) -> Self {
        Self {
            amount,
            description: String::new(),
            redirect_uri: String::new(),
            expires_in: None,
            refundable_for: None,
            extra_data: Vec::new(),
            category: None,
        }
    }

    /// What the customer sees in the FIB app, in up to 50 characters.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Where the customer goes after paying.
    pub fn redirect_uri(mut self, address: impl Into<String>) -> Self {
        self.redirect_uri = address.into();
        self
    }

    /// How long the payment can be paid, in whole seconds, such as `15.minutes()`.
    pub fn expires_in(mut self, duration: impl Into<ExactDuration>) -> Self {
        self.expires_in = Some(duration.into());
        self
    }

    /// How long the payment can be refunded, in whole seconds, such as `7.days()`.
    pub fn refundable_for(mut self, duration: impl Into<ExactDuration>) -> Self {
        self.refundable_for = Some(duration.into());
        self
    }

    /// Adds one of your own values, which FIB receives with the payment.
    pub fn extra_data(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_data.push(ExtraData {
            key: key.into(),
            value: value.into(),
        });
        self
    }

    /// The kind of payment. FIB doesn't document it.
    pub fn category(mut self, category: PaymentCategory) -> Self {
        self.category = Some(category);
        self
    }

    /// Checks the payment and returns what to send. FIB has more limits than the ones here, but
    /// doesn't document them, so it's left to refuse the rest.
    fn body<'a>(&'a self, callback_url: &'a str) -> Result<PaymentBody<'a>, FibError> {
        if self.amount <= 0 {
            return Err(invalid("amount", "must be above zero"));
        }
        let length = self.description.chars().count();
        if length > MAX_DESCRIPTION {
            return Err(invalid(
                "description",
                format!("has {length} characters, and the limit is {MAX_DESCRIPTION}"),
            ));
        }

        Ok(PaymentBody {
            monetary_value: MonetaryValue {
                amount: self.amount,
                currency: CURRENCY,
            },
            status_callback_url: callback_url,
            description: &self.description,
            redirect_uri: &self.redirect_uri,
            expires_in: iso_duration("expires_in duration", self.expires_in)?,
            refundable_for: iso_duration("refundable_for duration", self.refundable_for)?,
            extra_data: &self.extra_data,
            category: self.category,
        })
    }
}

/// The JSON that creates a payment.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PaymentBody<'a> {
    monetary_value: MonetaryValue,
    status_callback_url: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    description: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    redirect_uri: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_in: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refundable_for: Option<String>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    extra_data: &'a [ExtraData],
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<PaymentCategory>,
}

#[derive(Serialize)]
struct MonetaryValue {
    amount: i64,
    currency: &'static str,
}

/// A kind of payment. The values come from unofficial packages, so test one on FIB's stage server
/// before you rely on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
#[expect(missing_docs, reason = "FIB doesn't say what they mean")]
pub enum PaymentCategory {
    Erp,
    Pos,
    Ecommerce,
    Utility,
    Payroll,
    Supplier,
    Loan,
    Government,
    Miscellaneous,
    Other,
}

/// A payment that waits for the customer. Save its ID with the order, and show the customer the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct CreatedPayment {
    /// FIB's ID for the payment.
    pub id: String,
    /// A code to type into the FIB app when the customer can't scan the QR code.
    pub readable_code: Option<String>,
    /// The QR code, an image as a data URL.
    pub qr_code: Option<String>,
    /// Opens the personal FIB app on a phone.
    pub personal_app_link: Option<String>,
    /// Opens the business FIB app on a phone.
    pub business_app_link: Option<String>,
    /// Opens the corporate FIB app on a phone.
    pub corporate_app_link: Option<String>,
    /// When the payment expires, or `None` if FIB didn't send a date that can be read.
    pub valid_until: Option<Timestamp>,
}

/// What FIB says about a payment. A date is `None` when FIB didn't send one that can be read.
///
/// Its debug output hides the payer, and serializing it leaves the payer out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Payment {
    /// FIB's ID for the payment.
    pub id: String,
    /// The state of the payment.
    pub status: PaymentStatus,
    /// The amount in whole Iraqi dinars.
    pub amount: i64,
    /// When the customer paid.
    pub paid_at: Option<Timestamp>,
    /// When the payment was declined.
    pub declined_at: Option<Timestamp>,
    /// Why the payment was declined.
    pub declining_reason: Option<DecliningReason>,
    /// When the payment expires.
    pub valid_until: Option<Timestamp>,
    /// Who paid, or `None` until someone has.
    #[serde(skip)]
    pub paid_by: Option<Payer>,
}

/// The state of a payment.
///
/// FIB could add a state, which arrives as [`Other`](Self::Other), so treat a payment as paid only
/// when its status is [`Paid`](Self::Paid).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum PaymentStatus {
    /// The customer hasn't paid yet.
    Unpaid,
    /// The customer paid.
    Paid,
    /// The payment failed, expired or was canceled.
    Declined,
    /// FIB accepted a refund and is working on it.
    RefundRequested,
    /// The money went back.
    Refunded,
    /// A status that this package doesn't know, as FIB spells it.
    #[serde(untagged)]
    Other(String),
}

impl PaymentStatus {
    /// The status as FIB spells it, such as `PAID`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Unpaid => "UNPAID",
            Self::Paid => "PAID",
            Self::Declined => "DECLINED",
            Self::RefundRequested => "REFUND_REQUESTED",
            Self::Refunded => "REFUNDED",
            Self::Other(status) => status,
        }
    }
}

impl fmt::Display for PaymentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a payment was declined.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DecliningReason {
    /// FIB's server failed.
    #[serde(rename = "SERVER_FAILURE")]
    ServerFailure,
    /// Nobody paid in time.
    #[serde(rename = "PAYMENT_EXPIRATION")]
    Expiration,
    /// The payment was canceled.
    #[serde(rename = "PAYMENT_CANCELLATION")]
    Cancellation,
    /// A reason that this package doesn't know, as FIB spells it.
    #[serde(untagged)]
    Other(String),
}

/// The person or business that paid.
///
/// Its debug output hides both fields, and it can't be serialized, so personal data doesn't end up
/// in a log or an answer by accident.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Payer {
    /// The payer's name.
    pub name: Option<String>,
    /// The payer's IBAN.
    pub iban: Option<String>,
}

impl fmt::Debug for Payer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Payer([hidden])")
    }
}

/// The payment calls.
impl Fib {
    /// Creates a payment.
    ///
    /// # Errors
    ///
    /// Fails with [`FibError::InvalidInput`], before anything is sent, when the amount isn't above
    /// zero, the description is too long or a duration isn't in whole seconds. The call is sent once.
    /// When [`is_result_unknown`](FibError::is_result_unknown) is true, creating a new payment is
    /// safe, because the customer never saw the first one.
    pub async fn create_payment(&self, payment: NewPayment) -> Result<CreatedPayment, FibError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            payment_id: String,
            #[serde(default, deserialize_with = "lenient")]
            readable_code: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            qr_code: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            personal_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            business_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            corporate_app_link: Option<String>,
            #[serde(default, deserialize_with = "lenient")]
            valid_until: Option<Timestamp>,
        }

        const OPERATION: &str = "create payment";

        let body = payment.body(self.callback_url())?;
        let call = Call {
            operation: OPERATION,
            kind: Kind::Write,
            method: Method::POST,
            path: "/protected/v1/payments",
            parameters: &[],
        };
        let response = self.send(call, Some(body)).await?;
        let answer = response
            .json::<Answer>()
            .ok()
            .filter(|answer| is_id(&answer.payment_id))
            .ok_or_else(|| FibError::invalid_answer(&response, OPERATION, Kind::Write))?;

        Ok(CreatedPayment {
            id: answer.payment_id,
            readable_code: answer.readable_code,
            qr_code: answer.qr_code,
            personal_app_link: answer.personal_app_link,
            business_app_link: answer.business_app_link,
            corporate_app_link: answer.corporate_app_link,
            valid_until: answer.valid_until,
        })
    }

    /// Asks FIB for the status of a payment. This is the only payment call that's tried again when
    /// FIB doesn't answer.
    ///
    /// # Errors
    ///
    /// Fails when FIB doesn't know the payment or can't be reached, and with
    /// [`FibError::InvalidAnswer`] when the answer has no status or no amount in whole dinars.
    pub async fn check_payment(&self, id: &str) -> Result<Payment, FibError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            status: PaymentStatus,
            amount: Amount,
            #[serde(default, deserialize_with = "lenient")]
            paid_at: Option<Timestamp>,
            #[serde(default, deserialize_with = "lenient")]
            declined_at: Option<Timestamp>,
            #[serde(default, deserialize_with = "lenient")]
            declining_reason: Option<DecliningReason>,
            #[serde(default, deserialize_with = "lenient")]
            valid_until: Option<Timestamp>,
            #[serde(default)]
            paid_by: Value,
        }

        // Its text is read as it is, because a JSON number with a point would become a float...
        #[derive(Deserialize)]
        struct Amount {
            amount: Box<RawValue>,
            currency: String,
        }

        let path = "/protected/v1/payments/{id}/status";
        let response = self
            .send_for_payment(id, STATUS_OPERATION, Kind::Read, Method::GET, path)
            .await?;
        let invalid_answer = || FibError::invalid_answer(&response, STATUS_OPERATION, Kind::Read);
        let answer: Answer = response.json().map_err(|_| invalid_answer())?;

        // Applications compare the amount with the order's, so an answer without one in dinars is an
        // error, never an amount of 0...
        let amount = whole_dinars(answer.amount.amount.get())
            .filter(|_| answer.amount.currency == CURRENCY && !answer.status.as_str().is_empty())
            .ok_or_else(invalid_answer)?;

        Ok(Payment {
            id: id.to_owned(),
            status: answer.status,
            amount,
            paid_at: answer.paid_at,
            declined_at: answer.declined_at,
            declining_reason: answer.declining_reason,
            valid_until: answer.valid_until,
            paid_by: read_payer(&answer.paid_by),
        })
    }

    /// Cancels a payment that nobody has paid yet.
    ///
    /// # Errors
    ///
    /// Fails when FIB refuses, such as for a payment that's already paid. The call is sent once. When
    /// [`is_result_unknown`](FibError::is_result_unknown) is true, check the status before you cancel
    /// again.
    pub async fn cancel_payment(&self, id: &str) -> Result<(), FibError> {
        let path = "/protected/v1/payments/{id}/cancel";

        self.send_for_payment(id, "cancel payment", Kind::Write, Method::POST, path)
            .await
            .map(drop)
    }

    /// Asks FIB to refund the full amount of a payment. Success means that FIB accepted the request,
    /// not that the money is back: the status becomes [`PaymentStatus::RefundRequested`], and later
    /// [`PaymentStatus::Refunded`].
    ///
    /// # Errors
    ///
    /// Fails when FIB refuses. The call is sent once. When
    /// [`is_result_unknown`](FibError::is_result_unknown) is true, check the status before you refund
    /// again.
    pub async fn refund_payment(&self, id: &str) -> Result<(), FibError> {
        let path = "/protected/v1/payments/{id}/refund";

        self.send_for_payment(id, "refund payment", Kind::Write, Method::POST, path)
            .await
            .map(drop)
    }

    /// Sends a call without a body, whose path holds the ID of a payment.
    async fn send_for_payment(
        &self,
        id: &str,
        operation: &'static str,
        kind: Kind,
        method: Method,
        path: &str,
    ) -> Result<Response, FibError> {
        if !is_id(id) {
            return Err(invalid("payment ID", "must be 1 to 128 letters, digits, `-` or `_`"));
        }
        let call = Call {
            operation,
            kind,
            method,
            path,
            parameters: &[("id", id)],
        };

        self.send(call, None::<()>).await
    }
}

fn invalid(field: &'static str, problem: impl Into<String>) -> FibError {
    FibError::InvalidInput {
        field,
        problem: problem.into(),
    }
}

/// Whether this can be the ID of a payment or the code of a login. Each of them is checked before it
/// goes into an address.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Writes a duration in ISO 8601, such as `PT15M` or `PT48H`.
fn iso_duration(field: &'static str, duration: Option<ExactDuration>) -> Result<Option<String>, FibError> {
    let Some(duration) = duration else {
        return Ok(None);
    };
    let seconds = duration.as_secs();
    if seconds == 0 || duration.subsec_nanos() != 0 {
        return Err(invalid(field, "must be a positive number of whole seconds"));
    }

    let parts = [(seconds / 3600, 'H'), (seconds / 60 % 60, 'M'), (seconds % 60, 'S')];
    let written = parts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count}{unit}"));

    Ok(Some(format!("PT{}", written.collect::<String>())))
}

/// Reads a field, or `None` when it's missing or odd, so that it doesn't spoil the rest of an answer.
pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}

/// Reads an amount that FIB sends as a number or as text, such as `5000` or `"5000.00"`, or `None` if
/// it isn't a whole number.
fn whole_dinars(json: &str) -> Option<i64> {
    let text = json.trim_matches('"');
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
    let is_whole = !fraction.is_empty() && fraction.bytes().all(|digit| digit == b'0');

    // Parsing alone would accept a sign...
    (is_whole && whole.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| whole.parse().ok())
        .flatten()
}

/// Reads the payer, if there's one.
fn read_payer(paid_by: &Value) -> Option<Payer> {
    let text = |field| {
        paid_by
            .get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let name = text("name");
    // FIB's docs write it in both ways...
    let iban = text("iban").or_else(|| text("IBAN"));

    (name.is_some() || iban.is_some()).then_some(Payer { name, iban })
}
