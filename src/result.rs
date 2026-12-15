//! Signature-verified gateway answers.

use std::collections::BTreeMap;

use crate::status::PaymentStatus;

/// A verified answer of a payment operation or a return callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentResult {
    /// Payment ID assigned by `payment/init`.
    pub pay_id: String,
    /// Answer time, `YYYYMMDDHHMMSS`.
    pub dttm: String,
    /// eAPI `resultCode`; 0 means processed.
    pub result_code: i64,
    /// eAPI `resultMessage`.
    pub result_message: String,
    /// Numeric `paymentStatus`, when sent.
    pub payment_status_code: Option<u32>,
    /// Authorization code (states 4, 7, 8, 9, 10).
    pub auth_code: Option<String>,
    /// Pay-by-link customer code.
    pub customer_code: Option<String>,
    /// Detailed status.
    pub status_detail: Option<String>,
    /// `merchantData`, decoded from Base64 on return callbacks.
    pub merchant_data: Option<String>,
    /// The verified fields exactly as received.
    pub raw: BTreeMap<String, String>,
}

impl PaymentResult {
    /// `resultCode == 0`.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.result_code == 0
    }

    /// The lifecycle state, or `None` when absent or unknown.
    #[must_use]
    pub fn status(&self) -> Option<PaymentStatus> {
        self.payment_status_code.and_then(PaymentStatus::from_code)
    }

    /// `resultCode == 0` and an authorized card payment (4, 7, 8).
    #[must_use]
    pub fn is_paid(&self) -> bool {
        self.is_ok() && self.status().is_some_and(PaymentStatus::is_paid)
    }
}

/// A verified `echo` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EchoResult {
    /// Answer time, `YYYYMMDDHHMMSS`.
    pub dttm: String,
    /// eAPI `resultCode`.
    pub result_code: i64,
    /// eAPI `resultMessage`.
    pub result_message: String,
}

impl EchoResult {
    /// `resultCode == 0`: the merchant key, the clock and the gateway key line up.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.result_code == 0
    }
}
