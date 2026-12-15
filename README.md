# K&H Payment Gateway for Rust and Laravel for Rust

[![CI](https://github.com/Appforge-Solution/laravel-rust-kh-payment/actions/workflows/ci.yml/badge.svg)](https://github.com/Appforge-Solution/laravel-rust-kh-payment/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/laravel-kh-payment.svg)](https://crates.io/crates/laravel-kh-payment)
[![docs.rs](https://img.shields.io/docsrs/laravel-kh-payment)](https://docs.rs/laravel-kh-payment)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Async client for the **K&H Payment Gateway** (K&H Pénzforgalmi Szolgáltató, `khpos.hu`, eAPI v1.0) on Tokio and `reqwest`, with a [Laravel for Rust](https://laravel.com/rust) `0.3` service provider behind the default `laravel` feature.

- Requests are signed with your merchant key (RSA PKCS#1 v1.5, SHA-256, pure-Rust `rsa` 0.10) over the exact pipe-delimited `TEXT_TO_SIGN` of the specification.
- Every HTTP 200 answer and every return callback is verified against the **bundled official K&H public key** (sandbox and production) before any field is trusted.
- Local validation: minor units, whole forints for HUF (`201 Ft = 20100`), cart of 1–2 lines adding up to the total, `orderNo`, `ttlSec`, field lengths and the `|` delimiter.
- `init`, `process_url`, `status`, `close` (capture, partial), `reverse`, `refund` (full or partial), `echo`, `echo_get`, `verify_return`, and a typed `PaymentStatus` for all ten states.
- `KhPaymentManager` for several terminals (HUF, EUR, USD). Keys are wrapped in `Secret` and print as `[redacted]`.

```toml
[dependencies]
laravel-kh-payment = "0.1"
# without Laravel for Rust:
# laravel-kh-payment = { version = "0.1", default-features = false }
```

## Laravel for Rust

```rust
use laravel::Application;
use laravel_kh_payment::KhPaymentServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(KhPaymentServiceProvider);
})
```

```dotenv
KH_PAYMENT_SANDBOX=true
KH_PAYMENT_HUF_MERCHANT_ID=
KH_PAYMENT_HUF_PRIVATE_KEY=/run/secrets/kh_huf.key   # or PEM text, "\n" escapes work
KH_PAYMENT_EUR_MERCHANT_ID=
KH_PAYMENT_EUR_PRIVATE_KEY=
KH_PAYMENT_USD_MERCHANT_ID=
KH_PAYMENT_USD_PRIVATE_KEY=
# optional: KH_PAYMENT_ACCOUNT (default), KH_PAYMENT_GATEWAY_PUBLIC_KEY, KH_PAYMENT_BASE_URL,
# KH_PAYMENT_ACCOUNTS=webshop2 with KH_PAYMENT_WEBSHOP2_MERCHANT_ID / _PRIVATE_KEY / _CURRENCY
```

Explicit false-like values (`false`, `0`, `no`, `off`) select `https://api.khpos.hu/api/v1.0`; anything else stays on sandbox. Blank accounts are skipped; a half-configured account stops the application at boot with the missing variables listed. Inject `Inject<KhPaymentManager>` into handlers, or adjust the `KhPaymentConfig` section in `with_config`.

## Quickstart

```rust
use laravel_kh_payment::{Currency, KhPaymentManager, PaymentRequest};

async fn checkout(kh: &KhPaymentManager, order_id: u64, total_minor: i64) -> Result<String, Box<dyn std::error::Error>> {
    let request = PaymentRequest::new(order_id.to_string(), Currency::Huf, total_minor, "https://shop.example.org/kh/return")
        .item(format!("Order {order_id}"), 1, total_minor) // line total, minor units
        .merchant_data(order_id.to_string());               // Base64-encoded for you
    let payment = kh.init(&request).await?;                 // routed to the HUF terminal
    if !payment.is_ok() {
        return Err(format!("gateway declined init ({}): {}", payment.result_code, payment.result_message).into());
    }
    // persist payment.pay_id, then redirect the browser:
    Ok(kh.for_currency(Currency::Huf)?.process_url(&payment.pay_id)?)
}
```

Builder options: `item_with_description`, `return_method(ReturnMethod::Get)`, `language("en")`, `ttl_sec(600)`, `authorize_only()` (capture later with `close`), `pay_method(PayMethod::CardLowValue)`, `custom_payment(expiry)` (pay-by-link), `customer(Customer {..})` and `order(Order {..})` for 3-D Secure metadata.

### Return callback

```rust
// form: the POST body or GET query decoded into (key, value) pairs
let result = kh.verify_return(form)?;            // Error::InvalidSignature / InvalidResponse → 400
let status = kh.for_currency(Currency::Huf)?.status(&result.pay_id).await?;
if status.is_paid() { /* fulfill once */ }
```

### Capture, reverse, refund

```rust
let huf = kh.for_currency(Currency::Huf)?;
huf.close(&pay_id, None).await?;               // capture in full; Some(amount) captures less
huf.reverse(&pay_id).await?;                   // cancel before settlement
huf.refund(&pay_id, Some(500_000)).await?;     // partial refund; None refunds in full
huf.echo().await?;                             // key, clock and gateway check
```

## Standalone

```rust
use laravel_kh_payment::{Client, Currency, Environment, MerchantConfig};

let kh = Client::new(
    MerchantConfig::new("M1TEST1234", "/run/secrets/kh_huf.key") // PEM text or path; PKCS#1 or PKCS#8, unencrypted
        .currency(Currency::Huf)
        .environment(Environment::Sandbox),
)?;
```

`gateway_public_key(..)` overrides the bundled key (for example after a K&H key rotation); `Client::with_http_client` and `with_clock` are there for tests. `KhPaymentManager::from_env()` reads the same `KH_PAYMENT_*` variables without Laravel.

## Payment states

| Code | `PaymentStatus` | Helpers |
| --- | --- | --- |
| 1 | `Initiated` | `is_pending` |
| 2 | `InProgress` | `is_pending` |
| 3 | `Cancelled` | `is_failed` |
| 4 | `Confirmed` | `is_paid`, `can_close`, `can_reverse` |
| 5 | `Reversed` | `is_failed` |
| 6 | `Denied` | `is_failed` |
| 7 | `WaitingForSettlement` | `is_paid`, `can_reverse` |
| 8 | `Settled` | `is_paid`, `can_refund` |
| 9 | `RefundProcessing` | `is_pending` |
| 10 | `Returned` | `is_refunded`, `can_refund` |

Note that `status()` omits amount and currency — persist expected amounts locally and call `close()` on state-4 authorizations before expecting settlement.

## Errors

`Error::Validation` (nothing sent), `Error::Config`, `Error::InvalidSignature`, `Error::InvalidResponse` (malformed or another `payId`), `Error::Transport` (outcome unknown: query `status` before retrying a write) and `Error::Api { http_status, result_code, result_message }` for unsigned non-200 answers. A 200 answer with `result_code != 0` (for example a declined init, state 6) is returned, not an error.

## Protocol notes

- `dttm` is `YYYYMMDDHHMMSS` in Europe/Budapest time (`chrono-tz`).
- GET operations carry the signature in path segments escaped per RFC 3986 (`@` → `%40`, `+` → `%2B`).
- Return callback signature order: `payId|dttm|resultCode|resultMessage|paymentStatus|authCode|merchantData|statusDetail`, absent fields skipped.
- Bundled keys: `keys/sandbox.pub` (SHA-256 of DER `222c8c9b…f411`), `keys/production.pub` (`016d9e8e…7c29`), from the official [K&H repository](https://github.com/khpos/Payment-gateway_EN/tree/main/keys).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo test --all-features && cargo test --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
```

Tests generate throwaway RSA-2048 keys and run an in-process fake gateway. No real merchant keys are used.

## AI coding agents

```sh
npx skills add Appforge-Solution/laravel-rust-kh-payment
```

See [`skills/laravel-rust-kh-payment/SKILL.md`](skills/laravel-rust-kh-payment/SKILL.md) and [`llms.txt`](llms.txt) (both ship in the crate).

## More AppForge open source

- K&H Payment Gateway for [PHP / Laravel](https://github.com/Appforge-Solution/laravel-kh-payment) and [Go / Laravel Go](https://github.com/Appforge-Solution/laravel-go-kh-payment)
- OTP SimplePay: [PHP / Laravel](https://github.com/Appforge-Solution/laravel-simplepay), [Go](https://github.com/Appforge-Solution/laravel-go-simplepay), [Rust](https://github.com/Appforge-Solution/laravel-rust-simplepay)
- CIB payment gateway: [PHP / Laravel](https://github.com/Appforge-Solution/laravel-cib-payment), [Go](https://github.com/Appforge-Solution/laravel-go-cib-payment), [Rust](https://github.com/Appforge-Solution/laravel-rust-cib-payment)
- Hungarian parcel carriers (GLS, MPL, Foxpost, Packeta): [PHP / Laravel](https://github.com/Appforge-Solution/laravel-hu-carriers), [Go](https://github.com/Appforge-Solution/laravel-go-hu-carriers), [Rust](https://github.com/Appforge-Solution/laravel-rust-hu-carriers)
- [EU Omnibus prior-price rules](https://github.com/Appforge-Solution/eu-omnibus-pricing) · [eMAG Marketplace for WooCommerce](https://github.com/Appforge-Solution/emag-marketplace-woocommerce)

This is an independent open-source client, not an official K&H Bank product. Protocol reference: [K&H Payment Gateway wiki](https://github.com/khpos/Payment-gateway_EN/wiki).

[MIT license](LICENSE) · [Security policy](SECURITY.md) · [Changelog](CHANGELOG.md)

---

<sub>Maintained by [AppForge Solution Kft.](https://appforge.hu) — custom enterprise ERP, e-commerce, and production AI engineering in Budapest & the EU.</sub>
