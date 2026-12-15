# Changelog

## 0.1.0 - 2026-12-15

- K&H Payment Gateway eAPI v1.0 async client: `init`, `process_url`, `status`, `close`, `reverse`, `refund`, `echo`, `echo_get`, `verify_return`.
- RSA PKCS#1 v1.5 SHA-256 request signing (`rsa` 0.10); verification of every 200 answer and return callback against the bundled official K&H sandbox and production keys.
- Local validation of minor units, HUF whole forints, cart, `orderNo`, `ttlSec`, lengths and the `|` delimiter.
- `PaymentStatus` for the ten lifecycle states, `KhPaymentManager` for several terminals, `KhPaymentServiceProvider` for Laravel for Rust 0.3 behind the default `laravel` feature.
