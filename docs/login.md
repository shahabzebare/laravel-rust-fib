# Log in with FIB

Your visitors can log in with their FIB app instead of a password. You show a QR code or a link, they confirm in the app, and you get their details from FIB.

FIB gives you separate credentials for this. Put them in `.env`:

```ini
FIB_SSO_CLIENT_ID=your-login-client-id
FIB_SSO_CLIENT_SECRET=your-login-client-secret
```

`start_login` starts a login and returns what to show. `check_login` returns the person who confirmed it:

```rust
// src/http/handlers/fib_login.rs
use laravel::auth::Auth;
use laravel::model::create;
use laravel::prelude::*;
use laravel::view::View;
use laravel_fib::{Fib, LoginCheck};

use crate::models::User;

pub async fn store(fib: Inject<Fib>, session: Session) -> laravel::Result<View> {
    let login = fib.start_login(&session).await?;

    Ok(view("fib-login", data! { login }))
}

pub async fn check(fib: Inject<Fib>, session: Session, auth: Auth<User>) -> laravel::Result<StatusCode> {
    let person = match fib.check_login(&session).await? {
        LoginCheck::Confirmed(person) => person,
        LoginCheck::NotConfirmed => return Ok(StatusCode::ACCEPTED),
        LoginCheck::NoLogin => return Ok(StatusCode::GONE),
    };

    let name = person.name.unwrap_or_default();
    let user = User::first_or_create(User::iban.eq(&person.iban), create!(User { name, .. })).await?;
    auth.login(&user).await?;

    Ok(StatusCode::NO_CONTENT)
}
```

```rust
// src/routes/web.rs
route.post("/login/fib", fib_login::store);
route.get("/login/fib/check", fib_login::check);
```

The page asks your application every few seconds if the visitor has confirmed:

```html
<!-- resources/views/fib-login.html -->

<img src="{{ login.qr_code }}" alt="Scan this code with the FIB app">
<a href="{{ login.personal_app_link }}">Open the FIB app</a>

<script>
async function check() {
    const status = await fetch('/login/fib/check').then((response) => response.status, () => 0)

    if (status === 204) {
        location = '/dashboard'
    } else if (status === 410) {
        location = '/login'
    } else {
        setTimeout(check, 3000)
    }
}

setTimeout(check, 3000)
</script>
```

| Answer of `check_login` | Meaning |
| --- | --- |
| `LoginCheck::Confirmed` | The person confirmed, and it holds their details. You get them once, and the login then leaves the session |
| `LoginCheck::NotConfirmed` | Not confirmed yet, so ask again in a few seconds |
| `LoginCheck::NoLogin` | Nothing to wait for: the visitor's session has no login, it already gave its details, or it expired. Start a new one |
| An error | The call failed, as described in [Errors](errors.md#errors) |

Whoever has a login's code can get the person's details from FIB. That's why the package keeps the code in the visitor's session, never returns it, and never reads it from a request. Both methods take the visitor's `Session`, which every route in `src/routes/web.rs` has. Choose a [session driver](https://laravel.com/rust/docs/session#configuration) that stores sessions on your server, such as `database`, and not `cookie`. A session holds one login at a time, so a new one replaces the one before it.

`Person` has the `name`, `iban`, `date_of_birth`, `phone_number` and `gender`. All of them are text, as FIB sent it, and all but the `iban` are an `Option`, because FIB could leave them out. FIB sends no ID for a customer, so the example finds the user by IBAN. Its `users` table needs an `iban` column with a unique index, and must allow a user without an email address or a password. Because all of this is personal data, debug output hides it, and a `Person` can't be turned into JSON.

The call that starts a login is sent only once. When `is_result_unknown()` is true for its error, starting a new one is safe. `fib:check` doesn't try these credentials, because the only way to do that is to start a real login.

> [!NOTE]
> This is the login in FIB's own Node SDK. FIB's website describes a different one, based on OpenID Connect, which this package doesn't support.
