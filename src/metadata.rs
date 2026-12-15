//! Optional purchase metadata (`customer`, `order`) that helps 3-D Secure risk scoring.
//! Fields are serialized and signed in the specification's order; `None` is omitted.

use crate::error::{Result, validation};
use crate::request::{Currency, check_text};
use crate::value::{Object, Value};
use std::str::FromStr;

const LOGIN_AUTH: &[&str] = &[
    "guest",
    "account",
    "federated",
    "issuer",
    "thirdparty",
    "fido",
    "fido_signed",
    "api",
];
const ORDER_TYPE: &[&str] = &["purchase", "balance", "prepaid", "cash", "check"];
const ORDER_DELIVERY: &[&str] = &["shipping", "shipping_verified", "instore", "digital", "ticket", "other"];
const ORDER_DELIVERY_MODE: &[&str] = &["0", "1", "2", "3"];
const ORDER_TRX_USAGE: &[&str] = &["default", "cash", "crypto", "quasiCash", "gaming", "gambling"];

/// The eAPI `customer` object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Customer {
    /// At most 45 characters.
    pub name: Option<String>,
    /// At most 100 characters.
    pub email: Option<String>,
    /// Landline, for example `+36.12345678`.
    pub home_phone: Option<String>,
    /// Business phone.
    pub work_phone: Option<String>,
    /// Mobile, for example `+36.301234567`.
    pub mobile_phone: Option<String>,
    /// The payer's account in the shop.
    pub account: Option<CustomerAccount>,
    /// How the payer logged in.
    pub login: Option<CustomerLogin>,
}

/// The eAPI `customer.account` object. Dates are ISO 8601.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomerAccount {
    /// Account creation date.
    pub created_at: Option<String>,
    /// Last account change.
    pub changed_at: Option<String>,
    /// Last password change.
    pub changed_pwd_at: Option<String>,
    /// Purchases in the last 180 days (0–9999).
    pub order_history: Option<u32>,
    /// Payment attempts in the last 24 hours (0–999).
    pub payments_day: Option<u32>,
    /// Payment attempts in the last year (0–999).
    pub payments_year: Option<u32>,
    /// Card additions in the last 24 hours (0–999).
    pub oneclick_adds: Option<u32>,
    /// Suspicious activity observed.
    pub suspicious: Option<bool>,
}

/// The eAPI `customer.login` object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomerLogin {
    /// `guest`, `account`, `federated`, `issuer`, `thirdparty`, `fido`, `fido_signed`, `api`.
    pub auth: Option<String>,
    /// Login time, ISO 8601.
    pub auth_at: Option<String>,
    /// Additional login data.
    pub auth_data: Option<String>,
}

/// The eAPI `order` object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Order {
    /// `type`: purchase, balance, prepaid, cash, check.
    pub kind: Option<String>,
    /// now, preorder or a date.
    pub availability: Option<String>,
    /// shipping, shipping_verified, instore, digital, ticket, other.
    pub delivery: Option<String>,
    /// 0 electronic, 1 same day, 2 next day, 3 later.
    pub delivery_mode: Option<String>,
    /// E-mail for electronic delivery.
    pub delivery_email: Option<String>,
    /// The customer name matches the shipping name.
    pub name_match: Option<bool>,
    /// Billing and shipping addresses match.
    pub address_match: Option<bool>,
    /// Billing address.
    pub billing: Option<Address>,
    /// Shipping address.
    pub shipping: Option<Address>,
    /// When the shipping address was added, ISO 8601.
    pub shipping_added_at: Option<String>,
    /// Repeat purchase.
    pub reorder: Option<bool>,
    /// Gift or prepaid cards in the purchase.
    pub giftcards: Option<GiftCards>,
    /// Specific transaction usage (for example `crypto`).
    pub trx_usage: Option<String>,
}

/// The eAPI `order.address` object. `country` is ISO 3166-1 alpha-3 (`HUN`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Address {
    /// First line, at most 50 characters.
    pub address1: Option<String>,
    /// Second line.
    pub address2: Option<String>,
    /// Third line.
    pub address3: Option<String>,
    /// City, at most 50 characters.
    pub city: Option<String>,
    /// Postal code, at most 16 characters.
    pub zip: Option<String>,
    /// ISO 3166-2 subdivision.
    pub state: Option<String>,
    /// ISO 3166-1 alpha-3.
    pub country: Option<String>,
}

/// The eAPI `order.giftcards` object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GiftCards {
    /// Total value in minor units (non-negative).
    pub total_amount: Option<i64>,
    /// HUF, EUR or USD.
    pub currency: Option<String>,
    /// 1–99.
    pub quantity: Option<u32>,
}

fn text(o: &mut Object, path: &str, key: &'static str, value: Option<&String>, max: usize) -> Result<()> {
    if let Some(value) = value.filter(|v| !v.is_empty()) {
        if value.trim() != value.as_str() {
            return Err(validation(format!(
                "{path}.{key} must not have leading or trailing whitespace"
            )));
        }
        check_text(value, &format!("{path}.{key}"), max, false)?;
        o.str(key, value.as_str());
    }
    Ok(())
}

fn bounded_int(o: &mut Object, path: &str, key: &'static str, value: Option<u32>, min: u32, max: u32) -> Result<()> {
    if let Some(value) = value {
        if !(min..=max).contains(&value) {
            return Err(validation(format!("{path}.{key} must be between {min} and {max}")));
        }
        o.push(key, Value::Int(i64::from(value)));
    }
    Ok(())
}

fn check_email(value: Option<&String>, field: &str) -> Result<()> {
    if let Some(v) = value.filter(|s| !s.is_empty()) {
        let mut parts = v.split('@');
        let local = parts.next().unwrap_or("");
        let domain = parts.next().unwrap_or("");
        let extra = parts.next();
        let valid = !local.is_empty()
            && !domain.is_empty()
            && extra.is_none()
            && !v.chars().any(char::is_whitespace)
            && domain.find('.').is_some_and(|i| i > 0 && i < domain.len() - 1);
        if !valid {
            return Err(validation(format!("{field} must be a valid email address")));
        }
    }
    Ok(())
}

fn check_enum(value: Option<&String>, field: &str, allowed: &[&str]) -> Result<()> {
    if let Some(v) = value.filter(|s| !s.is_empty())
        && !allowed.contains(&v.as_str())
    {
        return Err(validation(format!("{field} is not a documented eAPI value")));
    }
    Ok(())
}

fn boolean(o: &mut Object, key: &'static str, value: Option<bool>) {
    if let Some(value) = value {
        o.push(key, Value::Bool(value));
    }
}

fn nested(o: &mut Object, key: &'static str, child: Object) {
    if !child.is_empty() {
        o.push(key, Value::Object(child));
    }
}

impl Customer {
    pub(crate) fn object(&self) -> Result<Object> {
        let p = "customer";
        let mut o = Object::default();
        check_email(self.email.as_ref(), "customer.email")?;
        text(&mut o, p, "name", self.name.as_ref(), 45)?;
        text(&mut o, p, "email", self.email.as_ref(), 100)?;
        text(&mut o, p, "homePhone", self.home_phone.as_ref(), 20)?;
        text(&mut o, p, "workPhone", self.work_phone.as_ref(), 20)?;
        text(&mut o, p, "mobilePhone", self.mobile_phone.as_ref(), 20)?;
        if let Some(a) = &self.account {
            let p = "customer.account";
            let mut account = Object::default();
            text(&mut account, p, "createdAt", a.created_at.as_ref(), 30)?;
            text(&mut account, p, "changedAt", a.changed_at.as_ref(), 30)?;
            text(&mut account, p, "changedPwdAt", a.changed_pwd_at.as_ref(), 30)?;
            bounded_int(&mut account, p, "orderHistory", a.order_history, 0, 9999)?;
            bounded_int(&mut account, p, "paymentsDay", a.payments_day, 0, 999)?;
            bounded_int(&mut account, p, "paymentsYear", a.payments_year, 0, 999)?;
            bounded_int(&mut account, p, "oneclickAdds", a.oneclick_adds, 0, 999)?;
            boolean(&mut account, "suspicious", a.suspicious);
            nested(&mut o, "account", account);
        }
        if let Some(l) = &self.login {
            let p = "customer.login";
            check_enum(l.auth.as_ref(), "customer.login.auth", LOGIN_AUTH)?;
            let mut login = Object::default();
            text(&mut login, p, "auth", l.auth.as_ref(), 20)?;
            text(&mut login, p, "authAt", l.auth_at.as_ref(), 30)?;
            text(&mut login, p, "authData", l.auth_data.as_ref(), 2048)?;
            nested(&mut o, "login", login);
        }
        Ok(o)
    }
}

impl Address {
    fn object(&self, p: &str) -> Result<Object> {
        let mut o = Object::default();
        text(&mut o, p, "address1", self.address1.as_ref(), 50)?;
        text(&mut o, p, "address2", self.address2.as_ref(), 50)?;
        text(&mut o, p, "address3", self.address3.as_ref(), 50)?;
        text(&mut o, p, "city", self.city.as_ref(), 50)?;
        text(&mut o, p, "zip", self.zip.as_ref(), 16)?;
        text(&mut o, p, "state", self.state.as_ref(), 6)?;
        text(&mut o, p, "country", self.country.as_ref(), 3)?;
        if !o.is_empty() {
            for (field, val) in [
                ("address1", &self.address1),
                ("city", &self.city),
                ("zip", &self.zip),
                ("country", &self.country),
            ] {
                if val.as_deref().is_none_or(str::is_empty) {
                    return Err(validation(format!("{p}.{field} is required when address is provided")));
                }
            }
        }
        Ok(o)
    }
}

impl Order {
    pub(crate) fn object(&self) -> Result<Object> {
        let p = "order";
        check_enum(self.kind.as_ref(), "order.type", ORDER_TYPE)?;
        check_enum(self.delivery.as_ref(), "order.delivery", ORDER_DELIVERY)?;
        check_enum(self.delivery_mode.as_ref(), "order.deliveryMode", ORDER_DELIVERY_MODE)?;
        check_enum(self.trx_usage.as_ref(), "order.trxUsage", ORDER_TRX_USAGE)?;

        check_email(self.delivery_email.as_ref(), "order.deliveryEmail")?;
        let mut o = Object::default();
        text(&mut o, p, "type", self.kind.as_ref(), 20)?;
        text(&mut o, p, "availability", self.availability.as_ref(), 30)?;
        text(&mut o, p, "delivery", self.delivery.as_ref(), 20)?;
        text(&mut o, p, "deliveryMode", self.delivery_mode.as_ref(), 1)?;
        text(&mut o, p, "deliveryEmail", self.delivery_email.as_ref(), 100)?;
        boolean(&mut o, "nameMatch", self.name_match);
        boolean(&mut o, "addressMatch", self.address_match);
        if let Some(billing) = &self.billing {
            nested(&mut o, "billing", billing.object("order.billing")?);
        }
        if let Some(shipping) = &self.shipping {
            nested(&mut o, "shipping", shipping.object("order.shipping")?);
        }
        text(&mut o, p, "shippingAddedAt", self.shipping_added_at.as_ref(), 30)?;
        boolean(&mut o, "reorder", self.reorder);
        if let Some(g) = &self.giftcards {
            let mut cards = Object::default();
            if let Some(total) = g.total_amount {
                if total < 0 {
                    return Err(validation("order.giftcards.totalAmount must be non-negative"));
                }
                cards.push("totalAmount", Value::Int(total));
            }
            if let Some(cur) = g.currency.as_deref().filter(|c| !c.is_empty()) {
                let parsed = Currency::from_str(cur)?;
                cards.str("currency", parsed.code());
            }
            bounded_int(&mut cards, "order.giftcards", "quantity", g.quantity, 1, 99)?;
            nested(&mut o, "giftcards", cards);
        }
        text(&mut o, p, "trxUsage", self.trx_usage.as_ref(), 20)?;
        Ok(o)
    }
}
