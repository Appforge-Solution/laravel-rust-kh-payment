---
name: laravel-rust-kh-payment
description: Integrate K&H Payment Gateway (khpos.hu eAPI v1.0) card payments into Rust or Laravel for Rust 0.3 applications with the laravel-kh-payment crate. Use for checkout redirects, signed return callbacks, payment status, capture (close), reversal, refunds and multi-currency merchant accounts.
---

# Wire K&H Payment Gateway into a Rust service

Read the order model, how amounts are stored, the checkout handler and the fulfillment step first, and reuse them. Develop against the sandbox with a fake gateway (local server plus `base_url` and `gateway_public_key` overrides). Live payments, captures, reversals and refunds need explicit authorization from the user.

## Setup

- `cargo add laravel-kh-payment` (default `laravel` feature) or with `--no-default-features` outside Laravel for Rust.
- Laravel for Rust: `providers.add(KhPaymentServiceProvider)` and inject `Inject<KhPaymentManager>`. Set `KH_PAYMENT_<HUF|EUR|USD>_MERCHANT_ID` and `KH_PAYMENT_<…>_PRIVATE_KEY` (PEM or secret file path) in the secret store. Leave `KH_PAYMENT_SANDBOX` unset until production keys are activated.
- Standalone: `Client::new(MerchantConfig::new(id, key_path).currency(Currency::Huf))` or `KhPaymentManager::from_env()`.
- Never commit keys, log them or paste them into tests. Full API: `llms.txt` in the crate.

## Checkout

- Amounts are minor units (`i64`). HUF needs whole forints: 201 Ft → `20100`. Compute on the server from the stored order.
- `order_no` is numeric, ≤10 digits. The cart has 1–2 lines whose amounts (line totals) sum to the total; names ≤20 characters without `|`.
- `kh.init(&request).await?`, check `is_ok()`, persist `pay_id`, then redirect to `for_currency(cur)?.process_url(&pay_id)?`.
- Use `authorize_only()` only when goods ship later, then `close(&pay_id, None)` (or `Some(smaller)`) while the status is `Confirmed`.

## Return handler

1. Accept GET and POST on one route (cancellations come back with GET); skip CSRF for it.
2. Decode the query or form into `(key, value)` pairs and call `kh.verify_return(pairs)`. Respond 400 on `Error::InvalidSignature` / `Error::InvalidResponse` and change nothing.
3. Load the order by `pay_id`, confirm with `status`, fulfill only when `is_paid()`, once, inside a DB transaction with a uniqueness guard.

## Operations and errors

- `reverse` for states 4/7 before settlement; `refund(&pay_id, Some(amount))` for settled payments (`None` = full).
- `Error::Api` is an unsigned non-200 answer: diagnostics only. `Error::Transport` means the outcome is unknown: call `status` before retrying any write.

## Tests

Generate RSA-2048 keys with `rsa::PrivateKey::new(&mut getrandom::SysRng, 2048)` in the test, serve signed JSON from a local server (signature over `payId|dttm|resultCode|resultMessage|paymentStatus[|authCode]` with the fake gateway key), and use `base_url`, `gateway_public_key` and `with_clock`. Never use real merchant keys.
