//! # laravel-kh-payment
//!
//! Async client for the **K&H Payment Gateway** (K&H Pénzforgalmi Szolgáltató,
//! `khpos.hu`) eAPI v1.0, with an optional [Laravel for Rust](https://laravel.com/rust)
//! service provider (default `laravel` feature).
//!
//! - Requests are signed with the merchant key: RSA PKCS#1 v1.5 with SHA-256 over
//!   the pipe-delimited `TEXT_TO_SIGN` of the specification.
//! - Every HTTP 200 answer and every return callback is verified against the
//!   bundled official K&H public key before any field is trusted.
//! - Amounts are minor units; HUF accepts whole forints only (201 Ft = `20100`).
//!
//! ```no_run
//! use laravel_kh_payment::{Client, Currency, MerchantConfig, PaymentRequest};
//!
//! # async fn run() -> laravel_kh_payment::Result<()> {
//! let kh = Client::new(MerchantConfig::new("M1TEST1234", "/run/secrets/kh_huf.key").currency(Currency::Huf))?;
//! let request = PaymentRequest::new("1042", Currency::Huf, 1_999_000, "https://shop.example.org/kh/return")
//!     .item("Order 1042", 1, 1_999_000)
//!     .merchant_data("1042");
//! let payment = kh.init(&request).await?;
//! if payment.is_ok() {
//!     let redirect_to = kh.process_url(&payment.pay_id)?;
//!     # let _ = redirect_to;
//! }
//! # Ok(()) }
//! ```

#![warn(missing_docs)]

mod client;
pub mod config;
mod crypto;
mod dttm;
mod environment;
mod error;
mod manager;
mod metadata;
#[cfg(feature = "laravel")]
mod provider;
mod request;
mod result;
mod secret;
mod status;
mod value;

pub use crate::client::{Client, MerchantConfig, RESPONSE_FIELDS, RETURN_FIELDS};
pub use crate::config::{AccountConfig, KhPaymentConfig};
pub use crate::crypto::{parse_private_key, parse_public_key, text_to_sign};
pub use crate::dttm::format_dttm;
pub use crate::environment::{Environment, PRODUCTION_PUBLIC_KEY, PRODUCTION_URL, SANDBOX_PUBLIC_KEY, SANDBOX_URL};
pub use crate::error::{Error, Result};
pub use crate::manager::KhPaymentManager;
pub use crate::metadata::{Address, Customer, CustomerAccount, CustomerLogin, GiftCards, Order};
#[cfg(feature = "laravel")]
pub use crate::provider::KhPaymentServiceProvider;
pub use crate::request::{CartItem, Currency, LANGUAGES, PayMethod, PaymentRequest, ReturnMethod};
pub use crate::result::{EchoResult, PaymentResult};
pub use crate::secret::Secret;
pub use crate::status::PaymentStatus;
