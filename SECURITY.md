# Security

Report vulnerabilities privately through the repository's [Security tab](https://github.com/Appforge-Solution/laravel-rust-kh-payment/security/advisories/new). If private reporting is unavailable, contact [AppForge Solution Kft.](https://appforge.hu) to arrange a private channel. Include the crate version, impact and a minimal reproduction with synthetic keys and data. Keep reports private until a fix is released.

Never send merchant private keys, production signatures, card data or customer records. If a private key was exposed, generate a new pair with the K&H keygen, activate it in K&H POS 24 and retire the old one.

## Deployment checklist

- Load `KH_PAYMENT_*_PRIVATE_KEY` from a secret store or a mounted secret file. `Secret`, `MerchantConfig`, `KhPaymentConfig` and `Client` print `[redacted]` in `Debug`; never log the raw environment.
- Sandbox is the default. Set `KH_PAYMENT_SANDBOX=false` (or `Environment::Production`) only with production keys.
- Keep the clock in sync (NTP): the gateway rejects stale `dttm` values.
- Treat the browser return as a signal. Confirm with `status` before fulfilling, match `pay_id`, amount and currency with the stored order (note that `payment/status` omits amount and currency, so persist expected totals locally), and fulfill once inside a transaction. For two-step (`authorize_only()`) payments, state `4` (`PaymentStatus::Confirmed`) authorizes funds only and requires `close` before settlement.
- `Error::Api` answers are unsigned: never change payment state from them alone. After `Error::Transport`, query `status` before retrying a write.
- Override the gateway key only with a key obtained from K&H over a trusted channel. Restrict base URL overrides to trusted configuration.
