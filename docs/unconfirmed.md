# What FIB hasn't confirmed

FIB's public docs leave some things open. The package relies on these, and they could change:

- **The stage address.** FIB's SDK and FIB's docs give different ones, as [Settings](installation-and-setup.md#settings) explains.
- **The dev address.** It's only in FIB's SDK.
- **The shape of an error.** The trace ID and the list of details come from unofficial packages. If FIB sends something else, those fields stay empty and the status is still right.
- **Limits.** FIB doesn't publish its limits for the amount, `expires_in`, `refundable_for` and `extra_data`.
- **Refunds and categories.** FIB's own SDK has the refund call, but its public docs don't. The categories come only from unofficial packages.
- **Amounts.** FIB's docs send the amount as text and its SDK sends a number. The package sends a number, and reads both.
- **Callbacks.** FIB's docs don't say which answer it expects or how often it tries again. Unofficial packages say that it expects `202` and tries up to 5 times.
- **Login.** The calls come from FIB's Node SDK. Its public docs don't have them.
- **A login that isn't confirmed.** FIB doesn't say what it answers while the visitor hasn't confirmed, refuses or runs out of time. The package follows an unofficial one and takes `404`, `202` and an empty answer as "not confirmed yet", and also an answer without any details. A refused login therefore looks like one that still waits, until its time is over. If FIB sends no end time that can be read, `check_login` never says that the login expired.
- **The person's details.** FIB doesn't say how it writes the date of birth, the phone number or the gender, or whether a customer's IBAN can change. An answer with details but no IBAN is a `FibError::InvalidAnswer`, because it could match the wrong user.
- **`redirection_url`.** `start_login` returns it when FIB sends it, but FIB doesn't say what it's for.
- **Payouts.** Everything about them comes from three unofficial packages that agree on the calls: the addresses, the fields, the statuses and the currencies. FIB hasn't said how a business gets access.
- **A payout's amount.** The package sends it as a number, such as `5000` or `12.5`, as the unofficial packages do. FIB could want text instead. It reads both.
- **A payout's dates.** One unofficial package shows them as text and another as Unix seconds, so the package reads both.
- **What `AUTHORIZED` means.** FIB doesn't say if the money has arrived by then, if an authorized payout can still fail, or what happens to a payout that's authorized twice or never.
- **A payout's limits.** FIB doesn't publish any for the amount or the description, so the package passes on what FIB refuses.
