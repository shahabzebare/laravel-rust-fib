# Errors and repeated calls

## Errors

Every error is a `FibError`:

| Variant | When | Status in a handler |
| --- | --- | --- |
| `MissingSettings` | A credential isn't set. `variables` names it | 500 |
| `InvalidInput` | The package refused a value, such as an amount of 0 or a mistyped IBAN, and sent nothing. `field` names it | 422 |
| `Api` | FIB answered with a failure. It holds the `status()`, FIB's `trace_id()` and the `details()` | 502 |
| `NoAnswer` | No answer came. `reason` says why | 503 |
| `InvalidAnswer` | FIB reported success, but the answer can't be read | 502 |
| `NotSent` | The call is invalid or, in a test, no fake answers it | 500 |

The messages of these errors never hold your credentials, a token or the text of FIB's answer, so they're safe to log. `details()` holds FIB's own text, which could name a customer, so don't log it. Give FIB's support the `trace_id()` when you ask about a request.

## How calls to FIB work

- **Token.** The package gets FIB's token when it needs one, keeps it in memory, and replaces it 10 seconds before it ends. If FIB refuses a token, the package gets a new one and sends the call once more.
- **Login.** The two login calls use their own credentials and no token. The package keeps the login's code out of debug logs and traces.
- **Repeats.** Status checks of payments and payouts, and requests for a token or a login's details, are tried up to 3 times within 30 seconds when FIB doesn't answer, or answers `429` or 5xx. Every other call is sent once.

The package sends its calls with your application's HTTP client settings, such as a proxy, but it never follows a redirect.
