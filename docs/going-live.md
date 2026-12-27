# Go live

1. Get production credentials from FIB. The ones for the stage server are separate.
2. On your server, set `FIB_CLIENT_ID` and `FIB_CLIENT_SECRET` to them, `FIB_SSO_CLIENT_ID` and `FIB_SSO_CLIENT_SECRET` to the ones for the login if you use it, and `FIB_ENVIRONMENT` to `production`. Remove `FIB_BASE_URL` and `FIB_CALLBACK_URL` if you set them while developing, because they replace the production addresses too.
3. Set `APP_URL` to your application's public https address. The address for FIB's callbacks starts with it. In production, Laravel answers `400` to a request for any other host, except a subdomain of this one. If `FIB_CALLBACK_URL` has another host, [trust that host](https://laravel.com/rust/docs/middleware#trusting-hosts) too.
4. If you send payouts, ask FIB if your production credentials allow them.
5. Run `fib:check` on the server. It should show `Environment: production` and `Server: https://fib.prod.fib.iq`.
