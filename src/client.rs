//! The eAPI v1.0 client for one merchant account.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use rsa::{PrivateKey, PublicKey};
use serde_json::Value as Json;

use crate::crypto::{parse_private_key, parse_public_key, sign, text_to_sign, verify};
use crate::dttm::{format_dttm, valid_dttm};
use crate::environment::Environment;
use crate::error::{Error, Result, config, invalid_response, validation};
use crate::request::{Currency, PaymentRequest, check_amount, check_pay_id};
use crate::result::{EchoResult, PaymentResult};
use crate::secret::Secret;
use crate::value::{Object, Value};

/// Signed items of payment answers, in `TEXT_TO_SIGN` order.
pub const RESPONSE_FIELDS: [&str; 9] = [
    "payId",
    "dttm",
    "resultCode",
    "resultMessage",
    "paymentStatus",
    "authCode",
    "customerCode",
    "merchantData",
    "statusDetail",
];

/// Signed items of the return redirect (GET query or POST form), in `TEXT_TO_SIGN` order.
pub const RETURN_FIELDS: [&str; 8] = [
    "payId",
    "dttm",
    "resultCode",
    "resultMessage",
    "paymentStatus",
    "authCode",
    "merchantData",
    "statusDetail",
];

/// One merchant account (vPOS terminal / gateway ID). `Debug` redacts the private key.
#[derive(Debug, Clone)]
pub struct MerchantConfig {
    /// Account name in a manager.
    pub name: String,
    /// vPOS terminal / gateway ID, for example `M1TEST1234`.
    pub merchant_id: String,
    /// Unencrypted PEM (PKCS#1 or PKCS#8), `\n`-escaped PEM, or a file path.
    pub private_key: Secret,
    /// Restricts the account to one currency (recommended: one terminal per currency).
    pub currency: Option<Currency>,
    /// Sandbox (default) or production.
    pub environment: Environment,
    /// Override of the bundled K&H key (PEM or path), for example after a key rotation.
    pub gateway_public_key: Option<String>,
    /// API base URL override (https; http only for loopback hosts).
    pub base_url: Option<String>,
    /// Total request timeout (default 30 s).
    pub timeout: Duration,
}

impl MerchantConfig {
    /// A sandbox account named `default`.
    #[must_use]
    pub fn new(merchant_id: impl Into<String>, private_key: impl Into<Secret>) -> Self {
        Self {
            name: "default".to_owned(),
            merchant_id: merchant_id.into(),
            private_key: private_key.into(),
            currency: None,
            environment: Environment::Sandbox,
            gateway_public_key: None,
            base_url: None,
            timeout: Duration::from_secs(30),
        }
    }

    /// Sets the account name.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Restricts the account to one currency.
    #[must_use]
    pub fn currency(mut self, currency: Currency) -> Self {
        self.currency = Some(currency);
        self
    }

    /// Selects sandbox or production.
    #[must_use]
    pub fn environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        self
    }

    /// Overrides the bundled gateway public key.
    #[must_use]
    pub fn gateway_public_key(mut self, pem_or_path: impl Into<String>) -> Self {
        self.gateway_public_key = Some(pem_or_path.into());
        self
    }

    /// Overrides the API base URL.
    #[must_use]
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }
}

type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Talks to the gateway for one merchant account. Cheap to clone; `Debug` redacts the key.
#[derive(Clone)]
pub struct Client {
    name: String,
    merchant_id: String,
    currency: Option<Currency>,
    environment: Environment,
    base_url: String,
    key: Arc<PrivateKey>,
    gateway: Arc<PublicKey>,
    http: reqwest::Client,
    clock: Clock,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("name", &self.name)
            .field("merchant_id", &self.merchant_id)
            .field("currency", &self.currency)
            .field("environment", &self.environment)
            .field("base_url", &self.base_url)
            .field("private_key", &"[redacted]")
            .finish()
    }
}

const MAX_RESPONSE_BYTES: usize = 1 << 20;

impl Client {
    /// Validates the configuration and parses the keys once.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] for an invalid merchant ID, key, currency or base URL.
    pub fn new(settings: MerchantConfig) -> Result<Self> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
        #[allow(
            deprecated,
            reason = "Laravel Rust 0.3 uses ring; client-scoped provider avoids mutating global rustls defaults"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls_config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| config("cannot initialize TLS configuration"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls_config)
            .connect_timeout(Duration::from_secs(5).min(settings.timeout))
            .timeout(settings.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("laravel-kh-payment/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| config("cannot build the HTTP client"))?;
        Self::with_http_client(settings, http)
    }

    /// Like [`Client::new`] with a caller-supplied HTTP client (it must not follow redirects).
    ///
    /// # Errors
    ///
    /// [`Error::Config`] for an invalid merchant ID, key, currency or base URL.
    pub fn with_http_client(settings: MerchantConfig, http: reqwest::Client) -> Result<Self> {
        let name = if settings.name.is_empty() {
            "default".to_owned()
        } else {
            settings.name.clone()
        };
        let id_ok = (1..=32).contains(&settings.merchant_id.len())
            && settings
                .merchant_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !id_ok {
            return Err(config(format!(
                "account [{name}]: merchant ID must be the vPOS terminal / gateway ID"
            )));
        }
        let base_url = check_base_url(settings.base_url.as_deref().unwrap_or(settings.environment.base_url()))
            .map_err(|e| config(format!("account [{name}]: {e}")))?;
        let key = parse_private_key(&settings.private_key).map_err(|e| config(format!("account [{name}]: {e}")))?;
        let gateway_pem = settings
            .gateway_public_key
            .as_deref()
            .filter(|k| !k.trim().is_empty())
            .unwrap_or(settings.environment.public_key_pem());
        let gateway = parse_public_key(gateway_pem).map_err(|e| config(format!("account [{name}]: {e}")))?;
        Ok(Self {
            name,
            merchant_id: settings.merchant_id,
            currency: settings.currency,
            environment: settings.environment,
            base_url,
            key: Arc::new(key),
            gateway: Arc::new(gateway),
            http,
            clock: Arc::new(Utc::now),
        })
    }

    /// Replaces the clock used for `dttm` (tests).
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// The account name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The vPOS terminal / gateway ID.
    #[must_use]
    pub fn merchant_id(&self) -> &str {
        &self.merchant_id
    }

    /// The account currency, if restricted.
    #[must_use]
    pub fn currency(&self) -> Option<Currency> {
        self.currency
    }

    /// Sandbox or production.
    #[must_use]
    pub fn environment(&self) -> Environment {
        self.environment
    }

    /// The API base URL in use.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub(crate) fn gateway_key(&self) -> &PublicKey {
        &self.gateway
    }

    fn dttm(&self) -> String {
        format_dttm((self.clock)())
    }

    /// `payment/init`. A 200 answer may still carry a declined payment (state 6): check [`PaymentResult::is_ok`].
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] before sending; [`Error::Api`], [`Error::InvalidSignature`],
    /// [`Error::InvalidResponse`] or [`Error::Transport`] after.
    pub async fn init(&self, request: &PaymentRequest) -> Result<PaymentResult> {
        if let Some(currency) = self.currency
            && request.currency() != currency
        {
            return Err(validation(format!(
                "account [{}] accepts {currency} payments only",
                self.name
            )));
        }
        let now = (self.clock)();
        let body = request.payload(&self.merchant_id, &format_dttm(now), now)?;
        let fields = self.call(reqwest::Method::POST, "/payment/init", body).await?;
        payment_result(fields, None, false)
    }

    /// The signed `payment/process` URL. Redirect the payer's browser here right after `init`.
    ///
    /// # Errors
    ///
    /// [`Error::Validation`] for a malformed `pay_id`.
    pub fn process_url(&self, pay_id: &str) -> Result<String> {
        check_pay_id(pay_id)?;
        self.signed_url("/payment/process", &[&self.merchant_id, pay_id, &self.dttm()])
    }

    /// `payment/status`.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn status(&self, pay_id: &str) -> Result<PaymentResult> {
        check_pay_id(pay_id)?;
        let url = self.signed_url("/payment/status", &[&self.merchant_id, pay_id, &self.dttm()])?;
        let fields = self.send(reqwest::Method::GET, url, None).await?;
        payment_result(fields, Some(pay_id), false)
    }

    /// `payment/close`: captures an authorized payment. `total_amount` (minor units) captures less.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn close(&self, pay_id: &str, total_amount: Option<i64>) -> Result<PaymentResult> {
        self.put("/payment/close", pay_id, "totalAmount", total_amount).await
    }

    /// `payment/reverse`: cancels an authorized payment before settlement.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn reverse(&self, pay_id: &str) -> Result<PaymentResult> {
        self.put("/payment/reverse", pay_id, "", None).await
    }

    /// `payment/refund`: full refund, or partial when `amount` (minor units) is given.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn refund(&self, pay_id: &str, amount: Option<i64>) -> Result<PaymentResult> {
        self.put("/payment/refund", pay_id, "amount", amount).await
    }

    async fn put(
        &self,
        path: &str,
        pay_id: &str,
        amount_field: &'static str,
        amount: Option<i64>,
    ) -> Result<PaymentResult> {
        check_pay_id(pay_id)?;
        let mut body = Object::default();
        body.str("merchantId", &self.merchant_id)
            .str("payId", pay_id)
            .str("dttm", self.dttm());
        if let Some(amount) = amount {
            let currency = self.currency.ok_or_else(|| {
                validation(format!(
                    "bind a currency to account [{}] before sending partial {amount_field} amounts",
                    self.name
                ))
            })?;
            check_amount(amount, currency, amount_field, false)?;
            body.push(amount_field, Value::Int(amount));
        }
        let fields = self.call(reqwest::Method::PUT, path, body).await?;
        payment_result(fields, Some(pay_id), false)
    }

    /// `POST /echo`: proves the merchant key, the clock and the gateway key line up.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn echo(&self) -> Result<EchoResult> {
        let mut body = Object::default();
        body.str("merchantId", &self.merchant_id).str("dttm", self.dttm());
        echo_result(&self.call(reqwest::Method::POST, "/echo", body).await?)
    }

    /// `GET /echo/{merchantId}/{dttm}/{signature}`.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn echo_get(&self) -> Result<EchoResult> {
        let url = self.signed_url("/echo", &[&self.merchant_id, &self.dttm()])?;
        echo_result(&self.send(reqwest::Method::GET, url, None).await?)
    }

    /// Verifies the browser redirect back to `returnUrl`. Pass the POST form or GET query pairs as received.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSignature`] or [`Error::InvalidResponse`].
    pub fn verify_return<I, K, V>(&self, params: I) -> Result<PaymentResult>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        verify_return(params, &[self.gateway_key()])
    }

    fn signed_url(&self, path: &str, segments: &[&str]) -> Result<String> {
        let signature = sign(&text_to_sign(segments), &self.key)?;
        let mut url = format!("{}{path}", self.base_url);
        for segment in segments.iter().copied().chain(std::iter::once(signature.as_str())) {
            url.push('/');
            url.push_str(&path_escape(segment));
        }
        Ok(url)
    }

    async fn call(&self, method: reqwest::Method, path: &str, mut body: Object) -> Result<BTreeMap<String, String>> {
        let signature = sign(&body.text_to_sign(), &self.key)?;
        body.str("signature", signature);
        let json = serde_json::to_string(&body.to_json()).map_err(|_| validation("cannot encode the request"))?;
        self.send(method, format!("{}{path}", self.base_url), Some(json)).await
    }

    async fn send(
        &self,
        method: reqwest::Method,
        url: String,
        body: Option<String>,
    ) -> Result<BTreeMap<String, String>> {
        let label = method.to_string();
        let mut request = self.http.request(method, url).header("Accept", "application/json");
        if let Some(body) = body {
            request = request.header("Content-Type", "application/json").body(body);
        }
        let mut response = request.send().await.map_err(|e| {
            Error::Transport(format!(
                "{label} request to {} failed: {}",
                self.base_url,
                e.without_url()
            ))
        })?;
        let status = response.status().as_u16();
        let mut raw = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| Error::Transport(format!("reading the answer failed: {}", e.without_url())))?
        {
            if raw.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err(invalid_response("the gateway answer exceeds 1 MiB limit"));
            }
            raw.extend_from_slice(&chunk);
        }
        decode(status, &raw, &self.gateway)
    }
}

fn check_base_url(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let url = reqwest::Url::parse(trimmed).map_err(|_| "base URL is invalid".to_owned())?;
    let loopback = match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => return Err("base URL is invalid".to_owned()),
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("base URL must use https (http is allowed only for loopback hosts)".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Escapes everything except RFC 3986 unreserved characters, so `@`, `+`, `/`
/// and `=` in `payId` and the Base64 signature are always encoded.
fn path_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Non-200 answers are unsigned errors. 200 answers must carry a valid signature over the known fields.
fn decode(status: u16, raw: &[u8], gateway: &PublicKey) -> Result<BTreeMap<String, String>> {
    let data: Option<serde_json::Map<String, Json>> = serde_json::from_slice(raw).ok();
    if status != 200 {
        let code = data.as_ref().and_then(|d| d.get("resultCode")).and_then(Json::as_i64);
        let message = data
            .as_ref()
            .and_then(|d| d.get("resultMessage"))
            .and_then(Json::as_str)
            .map(|m| m.chars().take(500).collect());
        return Err(Error::Api {
            http_status: status,
            result_code: code,
            result_message: message,
        });
    }
    let data = data.ok_or_else(|| invalid_response("the gateway answer is not a JSON object"))?;
    let signature = data
        .get("signature")
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::InvalidSignature("the gateway answer is not signed".into()))?;
    let mut fields = BTreeMap::new();
    let mut values = Vec::new();
    for name in RESPONSE_FIELDS {
        let text = match data.get(name) {
            None | Some(Json::Null) => continue,
            Some(Json::String(s)) => s.clone(),
            Some(Json::Number(n)) if n.is_i64() || n.is_u64() => n.to_string(),
            Some(_) => {
                return Err(invalid_response(format!(
                    "the gateway field {name} has an unexpected type"
                )));
            }
        };
        if text.contains('|') {
            return Err(invalid_response(format!(
                "the gateway field {name} must not contain \"|\""
            )));
        }
        fields.insert(name.to_owned(), text.clone());
        values.push(text);
    }
    if !verify(&text_to_sign(&values), signature, gateway) {
        return Err(Error::InvalidSignature(
            "the gateway answer signature is invalid".into(),
        ));
    }
    Ok(fields)
}

pub(crate) fn verify_return<I, K, V>(params: I, keys: &[&PublicKey]) -> Result<PaymentResult>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut received: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in params {
        let key = key.as_ref();
        let value = value.as_ref();
        if RETURN_FIELDS.contains(&key) {
            if value.contains('|') {
                return Err(invalid_response(format!(
                    "return parameter {key} must not contain \"|\""
                )));
            }
            if received.insert(key.to_owned(), value.to_owned()).is_some() {
                return Err(invalid_response(format!("return parameter {key} must appear once")));
            }
        } else if key == "signature" && received.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(invalid_response(format!("return parameter {key} must appear once")));
        }
    }
    let signature = received
        .remove("signature")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::InvalidSignature("the return callback is not signed".into()))?;
    for required in ["payId", "dttm", "resultCode", "resultMessage"] {
        if !received.contains_key(required) {
            return Err(invalid_response(format!("return parameter {required} is missing")));
        }
    }
    let values: Vec<&str> = RETURN_FIELDS
        .iter()
        .filter_map(|name| received.get(*name).map(String::as_str))
        .collect();
    let text = text_to_sign(&values);
    if keys.iter().any(|key| verify(&text, &signature, key)) {
        return payment_result(received, None, true);
    }
    Err(Error::InvalidSignature(
        "the return callback signature is invalid".into(),
    ))
}

fn int_field(fields: &BTreeMap<String, String>, name: &str) -> Result<Option<i64>> {
    match fields.get(name) {
        None => Ok(None),
        Some(v) if (1..=9).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()) => Ok(v.parse().ok()),
        Some(_) => Err(invalid_response(format!("the gateway field {name} is not a number"))),
    }
}

fn common(fields: &BTreeMap<String, String>) -> Result<(String, i64, String)> {
    let dttm = fields
        .get("dttm")
        .filter(|d| valid_dttm(d))
        .ok_or_else(|| invalid_response("the gateway field dttm is missing or not YYYYMMDDHHMMSS"))?;
    let code =
        int_field(fields, "resultCode")?.ok_or_else(|| invalid_response("the gateway field resultCode is missing"))?;
    let message = fields
        .get("resultMessage")
        .ok_or_else(|| invalid_response("the gateway field resultMessage is missing"))?;
    Ok((dttm.clone(), code, message.clone()))
}

fn payment_result(
    fields: BTreeMap<String, String>,
    expected_pay_id: Option<&str>,
    decode_merchant_data: bool,
) -> Result<PaymentResult> {
    let pay_id = fields
        .get("payId")
        .filter(|p| check_pay_id(p).is_ok())
        .cloned()
        .ok_or_else(|| invalid_response("the gateway field payId is missing or invalid"))?;
    if expected_pay_id.is_some_and(|expected| expected != pay_id) {
        return Err(invalid_response("the gateway answered for a different payId"));
    }
    let (dttm, result_code, result_message) = common(&fields)?;
    let payment_status_code = int_field(&fields, "paymentStatus")?.and_then(|c| u32::try_from(c).ok());
    let mut merchant_data = fields.get("merchantData").cloned();
    if decode_merchant_data {
        merchant_data = merchant_data
            .and_then(|d| STANDARD.decode(d).ok())
            .and_then(|b| String::from_utf8(b).ok());
    }
    Ok(PaymentResult {
        pay_id,
        dttm,
        result_code,
        result_message,
        payment_status_code,
        auth_code: fields.get("authCode").cloned(),
        customer_code: fields.get("customerCode").cloned(),
        status_detail: fields.get("statusDetail").cloned(),
        merchant_data,
        raw: fields,
    })
}

fn echo_result(fields: &BTreeMap<String, String>) -> Result<EchoResult> {
    let (dttm, result_code, result_message) = common(fields)?;
    Ok(EchoResult {
        dttm,
        result_code,
        result_message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_every_reserved_character() {
        assert_eq!(path_escape("ff41e84b7e33@HA"), "ff41e84b7e33%40HA");
        assert_eq!(path_escape("a+b/c=="), "a%2Bb%2Fc%3D%3D");
        assert!(check_base_url("http://api.example.org").is_err());
        assert!(check_base_url("http://127.0.0.1:8080/").is_ok());
    }
}
