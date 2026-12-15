//! `payment/init` request builder and local eAPI rules.

use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};

use crate::dttm::format_dttm;
use crate::error::{Error, Result, validation};
use crate::metadata::{Customer, Order};
use crate::value::{Object, Value};

/// Currencies accepted by the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    /// Hungarian forint. Minor units must be whole forints (multiples of 100).
    Huf,
    /// Euro.
    Eur,
    /// US dollar.
    Usd,
}

impl Currency {
    /// The ISO 4217 code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Huf => "HUF",
            Self::Eur => "EUR",
            Self::Usd => "USD",
        }
    }
}

impl FromStr for Currency {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_uppercase().as_str() {
            "HUF" => Ok(Self::Huf),
            "EUR" => Ok(Self::Eur),
            "USD" => Ok(Self::Usd),
            _ => Err(validation("currency must be HUF, EUR or USD")),
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// How the gateway sends the payer back to `returnUrl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReturnMethod {
    /// Form POST (default, recommended).
    #[default]
    Post,
    /// Query string GET. Payer cancellations always use GET.
    Get,
}

/// The payment method offered on the gateway page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PayMethod {
    /// `card` (default).
    #[default]
    Card,
    /// `card#LVP`: card payment with low value payment.
    CardLowValue,
}

/// Languages accepted by the gateway page.
pub const LANGUAGES: [&str; 18] = [
    "hu", "en", "de", "fr", "cs", "it", "ja", "pl", "pt", "ro", "ru", "sk", "es", "tr", "vi", "hr", "sl", "sv",
];

/// One cart line. `amount` is the line total in minor units, not a unit price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartItem {
    /// At most 20 characters.
    pub name: String,
    /// At least 1.
    pub quantity: u32,
    /// Line total in minor units.
    pub amount: i64,
    /// Optional, at most 40 characters.
    pub description: Option<String>,
}

/// A `payment/init` request. All amounts are minor units: 201 Ft is `20100`.
#[derive(Debug, Clone)]
pub struct PaymentRequest {
    order_no: String,
    currency: Currency,
    total_amount: i64,
    return_url: String,
    return_method: ReturnMethod,
    cart: Vec<CartItem>,
    close_payment: bool,
    pay_method: PayMethod,
    custom_payment: bool,
    custom_expiry: Option<DateTime<Utc>>,
    language: String,
    ttl_sec: Option<u32>,
    merchant_data: Option<String>,
    customer: Option<Customer>,
    order: Option<Order>,
}

impl PaymentRequest {
    /// Starts a request. `order_no` is numeric with at most 10 digits,
    /// `total_amount` is in minor units, `return_url` is absolute http(s).
    #[must_use]
    pub fn new(
        order_no: impl Into<String>,
        currency: Currency,
        total_amount: i64,
        return_url: impl Into<String>,
    ) -> Self {
        Self {
            order_no: order_no.into(),
            currency,
            total_amount,
            return_url: return_url.into(),
            return_method: ReturnMethod::Post,
            cart: Vec::new(),
            close_payment: true,
            pay_method: PayMethod::Card,
            custom_payment: false,
            custom_expiry: None,
            language: "hu".to_owned(),
            ttl_sec: None,
            merchant_data: None,
            customer: None,
            order: None,
        }
    }

    /// Adds a cart line (1–2 allowed). `amount` is the line total in minor units.
    #[must_use]
    pub fn item(mut self, name: impl Into<String>, quantity: u32, amount: i64) -> Self {
        self.cart.push(CartItem {
            name: name.into(),
            quantity,
            amount,
            description: None,
        });
        self
    }

    /// Adds a cart line with a description (at most 40 characters).
    #[must_use]
    pub fn item_with_description(
        mut self,
        name: impl Into<String>,
        quantity: u32,
        amount: i64,
        description: impl Into<String>,
    ) -> Self {
        self.cart.push(CartItem {
            name: name.into(),
            quantity,
            amount,
            description: Some(description.into()),
        });
        self
    }

    /// POST (default) or GET.
    #[must_use]
    pub fn return_method(mut self, method: ReturnMethod) -> Self {
        self.return_method = method;
        self
    }

    /// Authorize only (`closePayment=false`): capture later with `close`.
    #[must_use]
    pub fn authorize_only(mut self) -> Self {
        self.close_payment = false;
        self
    }

    /// `card` (default) or `card#LVP`.
    #[must_use]
    pub fn pay_method(mut self, method: PayMethod) -> Self {
        self.pay_method = method;
        self
    }

    /// Pay-by-link (`customPayment`), valid until `expiry` (max 60 days, default 60 days).
    #[must_use]
    pub fn custom_payment(mut self, expiry: Option<DateTime<Utc>>) -> Self {
        self.custom_payment = true;
        self.custom_expiry = expiry;
        self
    }

    /// Gateway page language, `hu` by default.
    #[must_use]
    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into().to_ascii_lowercase();
        self
    }

    /// Payment lifetime in seconds, 300–1800.
    #[must_use]
    pub fn ttl_sec(mut self, seconds: u32) -> Self {
        self.ttl_sec = Some(seconds);
        self
    }

    /// Raw data returned on the return URL. Base64-encoded by the client (255 characters max after encoding).
    #[must_use]
    pub fn merchant_data(mut self, data: impl Into<String>) -> Self {
        self.merchant_data = Some(data.into());
        self
    }

    /// Optional 3-D Secure purchase metadata.
    #[must_use]
    pub fn customer(mut self, customer: Customer) -> Self {
        self.customer = Some(customer);
        self
    }

    /// Optional 3-D Secure order metadata.
    #[must_use]
    pub fn order(mut self, order: Order) -> Self {
        self.order = Some(order);
        self
    }

    /// The request currency.
    #[must_use]
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// The validated body without signature, in `TEXT_TO_SIGN` order.
    pub(crate) fn payload(&self, merchant_id: &str, dttm: &str, now: DateTime<Utc>) -> Result<Object> {
        let currency = self.currency;
        if self.order_no.is_empty() || self.order_no.len() > 10 || !self.order_no.bytes().all(|b| b.is_ascii_digit()) {
            return Err(validation("orderNo must be numeric with at most 10 digits"));
        }
        check_amount(self.total_amount, currency, "totalAmount", false)?;
        check_return_url(&self.return_url)?;
        if !LANGUAGES.contains(&self.language.as_str()) {
            return Err(validation("language is not supported by the gateway"));
        }
        if let Some(ttl) = self.ttl_sec
            && !(300..=1800).contains(&ttl)
        {
            return Err(validation("ttlSec must be between 300 and 1800"));
        }
        if !(1..=2).contains(&self.cart.len()) {
            return Err(validation("cart must contain 1 or 2 items"));
        }
        let mut cart = Vec::with_capacity(self.cart.len());
        let mut sum: i64 = 0;
        for (i, item) in self.cart.iter().enumerate() {
            let field = format!("cart[{i}]");
            check_text(&item.name, &format!("{field}.name"), 20, true)?;
            if item.quantity < 1 {
                return Err(validation(format!("{field}.quantity must be at least 1")));
            }
            check_amount(item.amount, currency, &format!("{field}.amount"), true)?;
            let mut line = Object::default();
            line.str("name", &item.name)
                .push("quantity", Value::Int(i64::from(item.quantity)))
                .push("amount", Value::Int(item.amount));
            if let Some(description) = item.description.as_deref().filter(|d| !d.is_empty()) {
                check_text(description, &format!("{field}.description"), 40, false)?;
                line.str("description", description);
            }
            cart.push(line);
            sum = sum
                .checked_add(item.amount)
                .ok_or_else(|| validation("cart amounts overflow"))?;
        }
        if sum != self.total_amount {
            return Err(validation(format!(
                "the cart amounts ({sum}) must add up to totalAmount ({})",
                self.total_amount
            )));
        }

        let mut body = Object::default();
        body.str("merchantId", merchant_id)
            .str("orderNo", &self.order_no)
            .str("dttm", dttm)
            .str(
                "payOperation",
                if self.custom_payment {
                    "customPayment"
                } else {
                    "payment"
                },
            )
            .str(
                "payMethod",
                match self.pay_method {
                    PayMethod::Card => "card",
                    PayMethod::CardLowValue => "card#LVP",
                },
            )
            .push("totalAmount", Value::Int(self.total_amount))
            .str("currency", currency.code())
            .push("closePayment", Value::Bool(self.close_payment))
            .str("returnUrl", &self.return_url)
            .str(
                "returnMethod",
                match self.return_method {
                    ReturnMethod::Post => "POST",
                    ReturnMethod::Get => "GET",
                },
            )
            .push("cart", Value::List(cart));
        if let Some(customer) = &self.customer {
            let customer = customer.object()?;
            if !customer.is_empty() {
                body.push("customer", Value::Object(customer));
            }
        }
        if let Some(order) = &self.order {
            let order = order.object()?;
            if !order.is_empty() {
                body.push("order", Value::Object(order));
            }
        }
        if let Some(data) = self.merchant_data.as_deref().filter(|d| !d.is_empty()) {
            let encoded = STANDARD.encode(data);
            if encoded.len() > 255 {
                return Err(validation(
                    "merchantData must be at most 255 characters after Base64 encoding",
                ));
            }
            body.str("merchantData", encoded);
        }
        body.str("language", &self.language);
        if let Some(ttl) = self.ttl_sec {
            body.push("ttlSec", Value::Int(i64::from(ttl)));
        }
        if self.custom_payment
            && let Some(expiry) = self.custom_expiry
        {
            if expiry <= now || expiry > now + chrono::Duration::days(60) {
                return Err(validation(
                    "customExpiry must be in the future and at most 60 days ahead",
                ));
            }
            body.str("customExpiry", format_dttm(expiry));
        }
        Ok(body)
    }
}

/// Minor units; HUF accepts whole forints only.
pub(crate) fn check_amount(amount: i64, currency: Currency, field: &str, allow_zero: bool) -> Result<()> {
    if amount < 0 || (!allow_zero && amount == 0) {
        return Err(validation(format!("{field} must be positive (minor units)")));
    }
    if currency == Currency::Huf && amount % 100 != 0 {
        return Err(validation(format!(
            "{field} is in minor units and HUF accepts whole forints only: use a multiple of 100 (201 Ft = 20100)"
        )));
    }
    Ok(())
}

/// Rejects `|` (the `TEXT_TO_SIGN` delimiter), control characters and over-long values.
pub(crate) fn check_text(value: &str, field: &str, max: usize, required: bool) -> Result<()> {
    if required && value.trim().is_empty() {
        return Err(validation(format!("{field} is required")));
    }
    if value.chars().count() > max {
        return Err(validation(format!("{field} must be at most {max} characters")));
    }
    if value.contains('|') {
        return Err(validation(format!("{field} must not contain the \"|\" character")));
    }
    if value.chars().any(char::is_control) {
        return Err(validation(format!("{field} must not contain control characters")));
    }
    Ok(())
}

fn check_return_url(url: &str) -> Result<()> {
    let parsed = reqwest::Url::parse(url).ok();
    let valid =
        parsed.is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| !h.is_empty()));
    if !valid || url.chars().count() > 300 {
        return Err(validation(
            "returnUrl must be an absolute http(s) URL of at most 300 characters",
        ));
    }
    check_text(url, "returnUrl", 300, true)
}

pub(crate) fn check_pay_id(pay_id: &str) -> Result<()> {
    let valid = (1..=64).contains(&pay_id.len())
        && pay_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(validation("payId must be the identifier returned by payment/init"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{Address, CustomerAccount, CustomerLogin};

    #[test]
    fn text_to_sign_matches_the_official_examples() {
        let request = PaymentRequest::new("5547", Currency::Huf, 123_400, "https://shop.example.com/return")
            .language("cs")
            .item("Wireless headphones", 1, 123_400)
            .item_with_description("Shipping", 1, 0, "DPL");
        let fixed_now = chrono::DateTime::parse_from_rfc3339("2022-01-25T12:15:59Z")
            .unwrap()
            .with_timezone(&Utc);
        let body = request.payload("M1MIPS0000", "20220125131559", fixed_now).unwrap();
        assert_eq!(
            body.text_to_sign(),
            "M1MIPS0000|5547|20220125131559|payment|card|123400|HUF|true|https://shop.example.com/return|POST|Wireless headphones|1|123400|Shipping|1|0|DPL|cs"
        );

        let nested = request
            .merchant_data("order=5547")
            .customer(Customer {
                name: Some("Jan Novák".into()),
                email: Some("jan.novak@example.com".into()),
                mobile_phone: Some("+420.800300300".into()),
                account: Some(CustomerAccount {
                    created_at: Some("2022-01-12T12:10:37+01:00".into()),
                    changed_at: Some("2022-01-15T15:10:12+01:00".into()),
                    ..CustomerAccount::default()
                }),
                login: Some(CustomerLogin {
                    auth: Some("account".into()),
                    auth_at: Some("2022-01-25T13:10:03+01:00".into()),
                    auth_data: None,
                }),
                ..Customer::default()
            })
            .order(Order {
                kind: Some("purchase".into()),
                availability: Some("now".into()),
                delivery: Some("shipping".into()),
                delivery_mode: Some("1".into()),
                address_match: Some(true),
                billing: Some(Address {
                    address1: Some("Karlova 1".into()),
                    city: Some("Praha".into()),
                    zip: Some("11000".into()),
                    country: Some("CZE".into()),
                    ..Address::default()
                }),
                ..Order::default()
            });
        let body = nested.payload("M1MIPS0000", "20220125131559", fixed_now).unwrap();
        let merchant_data = STANDARD.encode("order=5547");
        assert_eq!(
            body.text_to_sign(),
            format!(
                "M1MIPS0000|5547|20220125131559|payment|card|123400|HUF|true|https://shop.example.com/return|POST|Wireless headphones|1|123400|Shipping|1|0|DPL|Jan Novák|jan.novak@example.com|+420.800300300|2022-01-12T12:10:37+01:00|2022-01-15T15:10:12+01:00|account|2022-01-25T13:10:03+01:00|purchase|now|shipping|1|true|Karlova 1|Praha|11000|CZE|{merchant_data}|cs"
            )
        );
        let json = serde_json::to_string(&body.to_json()).unwrap();
        assert!(
            json.starts_with(
                r#"{"merchantId":"M1MIPS0000","orderNo":"5547","dttm":"20220125131559","payOperation":"payment""#
            ),
            "{json}"
        );
        assert!(json.contains(r#""name":"Jan Novák""#));
    }
}
